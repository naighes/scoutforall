//! The video of a match: its files, played one after the other as a single
//! video, and where each event is in it.
//!
//! The profile is saved in the database (`SqliteVideoProfiles`, TODO/001
//! step 15); the versions before it saved it in `video.json`, next to the
//! other files of the match (read by `legacy` for the migration). The
//! exports of a team or a match leave it out, since its paths are of this
//! computer; the one of a whole archive rewrites them (`whole_archive`).
//!
//! Where an event is: `offset = event.timestamp − anchor.at +
//! anchor.offset_ms`. The anchor is chosen by the user (an event and the
//! moment of the video it happens at) or found by itself:
//! - a match imported from DataVolley with the scout linked to its video:
//!   the times of the events are the seconds in the video from midnight
//!   (`MatchEntry::video_clock`);
//! - otherwise, the start of the first file, from its name (e.g.
//!   `20261101 175252.mp4`): the events scouted here have the time of the
//!   clock.
//!
//! An event can then be put at its own time, the others where they are: a
//! correction, saved as how far from where the anchor puts it, so that it
//! moves with the anchor. While the events don't line up, a time written
//! ties the video (an anchor); once they do, a time written moves only its
//! event, a correction (`with_time`): the anchor moves by tying the video to
//! an event at a moment of it, or by shifting it.

use crate::{
    domain::Side, errors::AppError, shapes::r#match::MatchEntry, storage::layout,
    video_copy::Content,
};
use async_trait::async_trait;
use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
};
use uuid::Uuid;

/// The version of the profile this version reads (`video.json` of the
/// versions before the database): a newer one is left as it is.
pub const VIDEO_PROFILE_VERSION: u8 = 1;

/// The name of the profile, in the folder of its match.
pub const VIDEO_PROFILE_FILE_NAME: &str = "video.json";

/// The files of the video of a match and how its events line up with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoProfile {
    pub version: u8,
    /// In the order they're played.
    pub files: Vec<VideoFile>,
    /// Chosen by the user; none: found by itself (`anchor`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    /// The events put at their own time by the user.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub corrections: Vec<Correction>,
}

impl Default for VideoProfile {
    fn default() -> Self {
        VideoProfile {
            version: VIDEO_PROFILE_VERSION,
            files: vec![],
            anchor: None,
            corrections: vec![],
        }
    }
}

/// An event put at its own time: `by_ms` later than where the anchor puts it
/// (earlier when negative).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Correction {
    pub event: EventRef,
    pub by_ms: i64,
}

/// What a time written for an event does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeEffect {
    /// all the events move with it: the video tied to it
    AlignAll,
    /// it alone, the others where they are
    OnlyThis,
}

impl TimeEffect {
    /// Of an event the sync puts at `placed_ms` (none: the events don't
    /// line up): it alone once placed, the video tied to it until then.
    pub fn of(placed_ms: Option<i64>) -> TimeEffect {
        match placed_ms {
            Some(_) => TimeEffect::OnlyThis,
            None => TimeEffect::AlignAll,
        }
    }
}

impl VideoProfile {
    /// How far the event was put from where the anchor puts it, if at all.
    pub fn correction(&self, event: EventRef) -> Option<i64> {
        self.corrections
            .iter()
            .find(|c| c.event == event)
            .map(|c| c.by_ms)
    }

    /// The profile with its events as `moved` tells them: a reference
    /// moved to `None` is left out, the anchor keeping its time.
    pub fn with_events(&self, moved: impl Fn(EventRef) -> Option<EventRef>) -> VideoProfile {
        VideoProfile {
            anchor: self.anchor.as_ref().map(|a| Anchor {
                event: a.event.and_then(&moved),
                ..a.clone()
            }),
            corrections: self
                .corrections
                .iter()
                .filter_map(|c| {
                    moved(c.event).map(|event| Correction {
                        event,
                        by_ms: c.by_ms,
                    })
                })
                .collect(),
            ..self.clone()
        }
    }

    /// The event at `at_ms` in the video (`TimeEffect::of`): it alone put
    /// there, `placed_ms` being where the anchor puts it; none (not lined
    /// up): the video tied to it.
    pub fn with_time(
        &self,
        event: EventRef,
        timestamp: DateTime<Utc>,
        placed_ms: Option<i64>,
        at_ms: i64,
    ) -> VideoProfile {
        match placed_ms {
            Some(placed) => self.corrected(event, at_ms - placed),
            None => self.tied_to(event, timestamp, at_ms),
        }
    }

    /// The video tied to the event at `at_ms`: the others move with it, its
    /// own correction gone.
    pub fn tied_to(&self, event: EventRef, timestamp: DateTime<Utc>, at_ms: i64) -> VideoProfile {
        VideoProfile {
            anchor: Some(anchor_on(event, timestamp, at_ms)),
            ..self.corrected(event, 0)
        }
    }

    /// The event `by_ms` from where the anchor puts it; 0: back there.
    pub fn corrected(&self, event: EventRef, by_ms: i64) -> VideoProfile {
        let others = self
            .corrections
            .iter()
            .filter(|c| c.event != event)
            .copied();
        let this = (by_ms != 0).then_some(Correction { event, by_ms });
        VideoProfile {
            corrections: others.chain(this).collect(),
            ..self.clone()
        }
    }

    /// Back to the sync found by itself: no anchor, no correction.
    pub fn automatic(&self) -> VideoProfile {
        VideoProfile {
            anchor: None,
            corrections: vec![],
            ..self.clone()
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VideoFile {
    /// Relative to the folder of the data when in it (`stored_path`), so
    /// that the folder can be moved; absolute otherwise.
    pub path: String,
    /// As it was chosen, when the path doesn't tell it (a document of
    /// Android): what a file moved is found again by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// When it starts: from its name or given by the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<DateTime<FixedOffset>>,
    /// Size in bytes, when known: what tells a file from another of the
    /// same name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// SHA-256 of the content (64 lowercase hex digits), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

/// The time of an event and the moment of the video it happens at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub at: DateTime<Utc>,
    /// From the start of the first file, in milliseconds.
    pub offset_ms: i64,
    /// The event chosen by the user, if any: the time is its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<EventRef>,
}

/// An event of the match: the set and its index among the events of the
/// stream of its side.
///
/// A touch of a match scouted on both sides gives an event to each side.
/// The correction of the video is kept by the touch: an event of B born
/// from a touch that A's stream has too is asked and written by A's event
/// (`side` A), the other ones of B (its attack, its dig) by their own
/// (`side` B).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventRef {
    pub set_number: u8,
    pub index: usize,
    /// A when not written: the profiles of the matches on one side.
    #[serde(default, skip_serializing_if = "is_a")]
    pub side: Side,
}

fn is_a(side: &Side) -> bool {
    *side == Side::A
}

impl EventRef {
    /// The event `index` of the stream of A.
    pub fn of_a(set_number: u8, index: usize) -> Self {
        EventRef {
            set_number,
            index,
            side: Side::A,
        }
    }

    /// The event `index` of the stream of B.
    pub fn of_b(set_number: u8, index: usize) -> Self {
        EventRef {
            set_number,
            index,
            side: Side::B,
        }
    }
}

/// The profile of a match, if any.
#[derive(Debug, Clone, PartialEq)]
pub enum StoredProfile {
    Missing,
    /// Written by a newer version: not read, and not to overwrite.
    Newer(u8),
    Profile(VideoProfile),
}

/// A file of the video of a match, with what tells the match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoUse {
    pub match_id: Uuid,
    /// of team A
    pub team: String,
    pub opponent: String,
    pub start: DateTime<FixedOffset>,
    /// as saved
    pub path: String,
    /// as the user named it, when told
    pub name: Option<String>,
    /// in bytes, when known
    pub size: Option<u64>,
}

/// The matches among `uses` with the file of the saved path, `own` left
/// out, each once.
pub fn users_of<'a>(
    archive_folder: &Path,
    uses: &'a [VideoUse],
    stored: &str,
    own: Option<Uuid>,
) -> Vec<&'a VideoUse> {
    let file = resolved_path(archive_folder, stored);
    uses.iter()
        .filter(|u| Some(u.match_id) != own && resolved_path(archive_folder, &u.path) == file)
        .fold(vec![], |mut users, one| {
            if users.iter().all(|u| u.match_id != one.match_id) {
                users.push(one);
            }
            users
        })
}

/// The files outside the archive among `uses`, the ones to collect into it:
/// each once, by its first use (`users_of` tells all its matches).
pub fn outside<'a>(archive_folder: &Path, uses: &'a [VideoUse]) -> Vec<&'a VideoUse> {
    files_where(archive_folder, uses, false)
}

/// The files of the archive among `uses`, the ones to copy out of it, as
/// `outside`.
pub fn inside<'a>(archive_folder: &Path, uses: &'a [VideoUse]) -> Vec<&'a VideoUse> {
    files_where(archive_folder, uses, true)
}

fn files_where<'a>(archive_folder: &Path, uses: &'a [VideoUse], held: bool) -> Vec<&'a VideoUse> {
    let mut seen = HashSet::new();
    uses.iter()
        .filter(|u| {
            in_archive(archive_folder, &u.path) == held
                && seen.insert(resolved_path(archive_folder, &u.path))
        })
        .collect()
}

/// The files of the videos of the matches `removed`, to tell about deleting
/// them: each once, by its first use among them, with the matches using it
/// that stay (`users_of`).
pub fn of_matches<'a>(
    archive_folder: &Path,
    uses: &'a [VideoUse],
    removed: &HashSet<Uuid>,
) -> Vec<(&'a VideoUse, Vec<&'a VideoUse>)> {
    let mut seen = HashSet::new();
    uses.iter()
        .filter(|u| {
            removed.contains(&u.match_id) && seen.insert(resolved_path(archive_folder, &u.path))
        })
        .map(|first| {
            let staying = users_of(archive_folder, uses, &first.path, None)
                .into_iter()
                .filter(|u| !removed.contains(&u.match_id))
                .collect();
            (first, staying)
        })
        .collect()
}

/// A file of the videos that is now somewhere else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repoint {
    /// Every way the file is saved as.
    pub from: Vec<String>,
    pub to: String,
    pub name: String,
    /// Size of the file at `to`, when known: kept by the files that don't
    /// know it yet.
    pub size: Option<u64>,
    /// What the file at `to` is, when the copy told it: kept by the files
    /// there that don't know it yet.
    pub content: Option<Content>,
}

/// A file of the videos whose SHA-256 is not known yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingIdentity {
    /// as saved
    pub path: String,
    /// in bytes, when known
    pub size: Option<u64>,
}

/// Where the profiles of the videos of the matches are kept.
#[async_trait]
pub trait VideoProfiles: Send + Sync {
    /// The profile of the match of team A `team_id`.
    async fn read(&self, team_id: &Uuid, match_id: &str) -> Result<StoredProfile, AppError>;

    /// The files of the videos of all the matches, the oldest match first:
    /// only of this archive, the others are never read.
    async fn uses(&self) -> Result<Vec<VideoUse>, AppError>;

    /// Every `Repoint` applied, in every match, all at once or none of
    /// them: the files saved as one of its `from` are the one saved as
    /// its `to` from now on; `name` kept by the ones without.
    async fn repoint_all(&self, all: &[Repoint]) -> Result<(), AppError>;

    /// The files without an identity yet (no SHA-256) of the matches not
    /// removed, each path once, the oldest match first. The work of the job
    /// that reads them is this query: nothing else is kept.
    async fn pending_identities(&self) -> Result<Vec<PendingIdentity>, AppError>;

    /// What the files saved as one of `paths` are, known from reading
    /// them: kept by the ones that don't know it yet. A file of another
    /// size, or with another digest, is another file: left as it is. How
    /// many files learned something: none when all knew it already or are
    /// other files.
    async fn identify(&self, paths: &[String], content: &Content) -> Result<usize, AppError>;

    /// Saves the profile of the match of team A `team_id`.
    async fn write(
        &self,
        team_id: &Uuid,
        match_id: &str,
        profile: &VideoProfile,
    ) -> Result<(), AppError>;
}

/// The extensions of a video, the raw one of a recording cut short too.
const VIDEO_EXTENSIONS: [&str; 8] = ["mp4", "m4v", "mov", "mkv", "avi", "webm", "ts", "h264"];

/// Whether the name is of a video.
pub fn is_video(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| VIDEO_EXTENSIONS.iter().any(|v| v.eq_ignore_ascii_case(e)))
}

/// When the file starts, from its name: the date and the time, as
/// `YYYYMMDD HHMMSS` (e.g. `20261101 175252.mp4`, `VID_20261101_175252.mp4`),
/// in the time zone of `offset` (the cameras write the local time).
pub fn start_from_name(path: &Path, offset: FixedOffset) -> Option<DateTime<FixedOffset>> {
    let stem = path.file_stem()?.to_str()?;
    let pattern = Regex::new(r"(?:^|\D)(\d{8})[ _\-T]?(\d{6})(?:\D|$)").ok()?;
    pattern
        .captures_iter(stem)
        .find_map(|c| local_time(c.get(1)?.as_str(), c.get(2)?.as_str(), offset))
}

fn local_time(date: &str, time: &str, offset: FixedOffset) -> Option<DateTime<FixedOffset>> {
    let date = NaiveDate::parse_from_str(date, "%Y%m%d").ok()?;
    let time = NaiveTime::parse_from_str(time, "%H%M%S").ok()?;
    offset
        .from_local_datetime(&NaiveDateTime::new(date, time))
        .single()
}

/// The files in the order to play them: by start, the ones without it
/// after, in the order given.
pub fn in_order(mut files: Vec<VideoFile>) -> Vec<VideoFile> {
    files.sort_by_key(|f| (f.start.is_none(), f.start));
    files
}

/// Where the anchor comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorSource {
    /// the user's
    Chosen,
    /// the times of the events are the seconds in the video (DataVolley)
    VideoClock,
    /// the start of the first file, from its name
    FileStart(DateTime<FixedOffset>),
}

/// Where the anchor the events line up with comes from, if any: the user's,
/// or found by itself (see the module).
pub fn anchor_source(profile: &VideoProfile, m: &MatchEntry) -> Option<AnchorSource> {
    match (&profile.anchor, m.video_clock, profile.files.first()) {
        (Some(_), _, _) => Some(AnchorSource::Chosen),
        (None, true, _) => Some(AnchorSource::VideoClock),
        (None, false, Some(VideoFile { start: Some(s), .. })) => Some(AnchorSource::FileStart(*s)),
        (None, false, _) => None,
    }
}

/// The anchor the events line up with, if any (`anchor_source`).
pub fn anchor(profile: &VideoProfile, m: &MatchEntry) -> Option<Anchor> {
    let found = |at: DateTime<Utc>| Anchor {
        at,
        offset_ms: 0,
        event: None,
    };
    match anchor_source(profile, m)? {
        AnchorSource::Chosen => profile.anchor.clone(),
        AnchorSource::VideoClock => Some(found(video_midnight(m))),
        AnchorSource::FileStart(start) => Some(found(start.to_utc())),
    }
}

/// The time of the start of the video for a match on the video clock: the
/// midnight its import counts the seconds from (`dvw::translate`).
pub fn video_midnight(m: &MatchEntry) -> DateTime<Utc> {
    m.date.date_naive().and_time(NaiveTime::MIN).and_utc()
}

/// Where the event of the time is in the video, in milliseconds from the
/// start of the first file: before it when negative.
pub fn offset_ms(anchor: &Anchor, timestamp: DateTime<Utc>) -> i64 {
    (timestamp - anchor.at).num_milliseconds() + anchor.offset_ms
}

/// Where the event of the time is in the video (the files one after the
/// other, each `durations_ms` long), as `anchor_source` lines it up; none
/// when not lined up. From the starts of the files, each event in the file
/// recording at its time: the pauses between the files don't count, a time
/// in one of them at the start of the next file. Otherwise from the anchor,
/// as a single video.
pub fn place(
    profile: &VideoProfile,
    m: &MatchEntry,
    durations_ms: &[u64],
    timestamp: DateTime<Utc>,
) -> Option<i64> {
    let starts: Option<Vec<DateTime<Utc>>> = profile
        .files
        .iter()
        .map(|f| f.start.map(|s| s.to_utc()))
        .collect();
    match (anchor_source(profile, m)?, starts) {
        (AnchorSource::FileStart(_), Some(starts)) if starts.len() == durations_ms.len() => {
            Some(by_file(&starts, durations_ms, timestamp))
        }
        _ => anchor(profile, m).map(|a| offset_ms(&a, timestamp)),
    }
}

// the time in the file recording at it: before the first, before the
// video; past the last, past its end
fn by_file(starts: &[DateTime<Utc>], durations_ms: &[u64], timestamp: DateTime<Utc>) -> i64 {
    let ms = |d: u64| i64::try_from(d).unwrap_or(i64::MAX);
    let mut before = 0i64;
    let mut last = None;
    for (start, duration) in starts.iter().zip(durations_ms) {
        let into = (timestamp - *start).num_milliseconds();
        match (into < 0, into <= ms(*duration)) {
            // in a pause (or before the first): the start of this file
            (true, _) if last.is_some() => return before,
            (true, _) => return into,
            (false, true) => return before + into,
            (false, false) => {}
        }
        last = Some((before, into));
        before += ms(*duration);
    }
    last.map_or(0, |(start, into)| start + into)
}

/// The anchor of the user: the event of the time happens at `offset_ms`.
pub fn anchor_on(event: EventRef, timestamp: DateTime<Utc>, offset_ms: i64) -> Anchor {
    Anchor {
        at: timestamp,
        offset_ms,
        event: Some(event),
    }
}

/// The path to save: relative to the folder of the data when in it.
pub fn stored_path(data_folder: &Path, file: &Path) -> String {
    under(data_folder, file)
        .as_deref()
        .unwrap_or(file)
        .to_string_lossy()
        .into_owned()
}

/// `file` from `folder` on, when under it: on Windows whatever the case of
/// the letters, as its file systems (`C:\Users` is `c:\users`).
pub fn under(folder: &Path, file: &Path) -> Option<PathBuf> {
    under_folding(folder, file, cfg!(windows))
}

/// `under`, the case of the letters ignored when `fold`.
pub(crate) fn under_folding(folder: &Path, file: &Path, fold: bool) -> Option<PathBuf> {
    let same = |a: Component, b: Component| match fold {
        true => {
            a.as_os_str().to_string_lossy().to_lowercase()
                == b.as_os_str().to_string_lossy().to_lowercase()
        }
        false => a == b,
    };
    let mut rest = file.components();
    let held = folder
        .components()
        .all(|part| rest.next().is_some_and(|other| same(part, other)));
    held.then(|| rest.collect())
}

/// The file of a saved path: in the folder of the data unless absolute, or
/// a document of Android, kept as it is.
pub fn resolved_path(data_folder: &Path, stored: &str) -> PathBuf {
    match Path::new(stored) {
        p if p.is_absolute() || is_document(stored) => p.to_path_buf(),
        p => data_folder.join(p),
    }
}

/// Whether the saved path is a document of Android (`content://`), readable
/// only through the system.
pub fn is_document(stored: &str) -> bool {
    stored.starts_with("content://")
}

/// The end of a path, or of a `content://` (its last part, decoded): a file
/// of the disk keeps its name as it is (`%` and `:` included).
pub fn file_name(path: &str) -> String {
    let last = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match is_document(path) {
        false => last.to_string(),
        true => {
            let decoded = percent_decoded(last);
            // a document of Android: "primary:Movies/20261101 175252.mp4"
            decoded
                .rsplit(['/', ':'])
                .next()
                .unwrap_or(&decoded)
                .to_string()
        }
    }
}

fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes.get(i), hex) {
            (Some(b'%'), Some(b)) => {
                out.push(b);
                i += 3;
            }
            (Some(b), _) => {
                out.push(*b);
                i += 1;
            }
            (None, _) => break,
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether the file of the saved path is of the archive of `archive_folder`:
/// under it, the folders of the other archives left out (the default one is
/// the folder they are in).
pub fn in_archive(archive_folder: &Path, stored: &str) -> bool {
    !is_document(stored)
        && under(archive_folder, &resolved_path(archive_folder, stored)).is_some_and(|rest| {
            !rest.starts_with(layout::ARCHIVES)
                && rest.components().all(|c| matches!(c, Component::Normal(_)))
        })
}
