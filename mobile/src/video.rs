//! The video of a match, for the apps (001): where each event is in it, the
//! event being seen, how the match stands at a moment, the actions picked
//! in the statistics as clips and the pieces of their montage. The apps
//! play the files (the desktop with its own decoder, Android with its
//! player) and ask the review the rest: the logic is the same on both.

use crate::clock::ClockExt;
use crate::{
    AnalysisPeriod, ClipPick, MatchSide, MobileError, Origins, Scout4All, SetEvent, VideoEvent,
    clips_of, count_of, parse_id,
    strip::{ClipSpan, clip_spans},
};
use chrono::FixedOffset;
use scout4all_core::{
    shapes::{enums::PhaseEnum, r#match::MatchEntry},
    video::{
        self, Anchor, AnchorSource, EventRef, StoredProfile, VideoFile, VideoProfile, VideoUse,
        file_name,
    },
    video_copy::{self, Content, CopyError},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
};
use uuid::Uuid;

/// The seconds of a clip before and after its action, at most.
pub const MAX_MARGIN_SECONDS: u32 = 30;

/// Where the margins of the clips are saved, in the folder of the data.
const MARGINS_FILE: &str = "clips.json";

/// The seconds of a clip before its action and after it, and whether the
/// match is shown over the video: saved in `clips.json` (the same for every
/// match, on the desktop as on Android).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ClipMargins {
    pub before_s: u32,
    pub after_s: u32,
    #[serde(default = "on")]
    pub overlay: bool,
}

fn on() -> bool {
    true
}

impl Default for ClipMargins {
    fn default() -> Self {
        ClipMargins {
            before_s: 5,
            after_s: 5,
            overlay: true,
        }
    }
}

impl ClipMargins {
    /// In their bounds: before 0 to 30 s, after 1 to 30 s.
    pub fn bounded(self) -> ClipMargins {
        ClipMargins {
            before_s: self.before_s.min(MAX_MARGIN_SECONDS),
            after_s: self.after_s.clamp(1, MAX_MARGIN_SECONDS),
            ..self
        }
    }
}

/// A file chosen to add to the video of a match: where it is (a path, or
/// the `content://` of Android) and its name, which may tell when it
/// starts (`20261101 175252.mp4`).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct NewVideoFile {
    pub path: String,
    pub name: String,
    /// how many bytes it has, when known: what tells a video from another
    /// of the same name
    #[uniffi(default = None)]
    pub size: Option<u64>,
    /// its SHA-256, in lowercase hexadecimal, when a copy read it already
    #[uniffi(default = None)]
    pub sha256: Option<String>,
}

/// A file of the video, in the order played.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct VideoFileRow {
    /// as saved
    pub path: String,
    /// where it is now, what the player opens: the path in the folder of
    /// the archive, or the `content://`
    pub source: String,
    /// whether the archive holds it, to go with it
    pub in_archive: bool,
    /// as the user named it, when told; the end of the path otherwise
    pub name: String,
    /// whether the name was told: the one of a document of Android is
    /// asked to the system while it can still be read (`name_files`)
    pub named: bool,
    /// `HH:MM:SS`, when it starts, if known
    pub start: Option<String>,
    /// once read by the player
    pub duration_ms: Option<u64>,
    /// how many bytes it has, when known
    pub size: Option<u64>,
    /// its SHA-256, in lowercase hexadecimal, when known
    pub sha256: Option<String>,
}

/// A match of the archive using a file of a video.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct VideoUser {
    /// of team A
    pub team: String,
    pub opponent: String,
    /// `YYYY-MM-DD`
    pub day: String,
}

/// A file of a video used by other matches too.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SharedVideo {
    /// as saved
    pub path: String,
    pub users: Vec<VideoUser>,
}

/// What looking for the missing files of the video found.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Relinked {
    /// how many are linked again
    pub found: u32,
    /// the ones still missing, as the user knows them
    pub left: Vec<String>,
}

/// Where the events are lined up with the video from.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum VideoAlignment {
    /// no way to line them up yet: an event to tie by hand
    Missing,
    /// the seconds in the video of DataVolley
    DataVolley,
    /// the start of the first file, `HH:MM:SS`, from its name
    FileName { start: String },
    /// tied by hand
    Chosen,
}

/// An event of the match beside its video.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct VideoEventRow {
    pub set_number: u8,
    pub event: SetEvent,
    /// where it is in the video, from the start of the first file: none
    /// when not lined up, before the start when negative
    pub offset_ms: Option<i64>,
    /// in the video (not before its start nor after its end)
    pub inside: bool,
    /// the event tied to the video by hand
    pub anchored: bool,
    /// put at its own time by the user: how far from where the anchor puts
    /// it
    pub corrected_ms: Option<i64>,
}

/// How the match stands at a moment of the video: after the last event
/// passed (the score turns when the point is scouted, as on TV after the
/// rally), with the sets won before its set.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct VideoStanding {
    pub set_number: u8,
    /// the sets won before this one
    pub sets_us: u8,
    pub sets_them: u8,
    pub score_us: u8,
    pub score_them: u8,
    /// after the event, for the rally to come: ours, "-" without the
    /// setter on the court
    pub rotation: String,
    pub phase: PhaseEnum,
}

/// The logos drawn by how the match stands (`VideoStanding`): of the team
/// the video is told by and of its opponent, none without one.
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct VideoLogos {
    pub team: Option<Vec<u8>>,
    pub opponent: Option<Vec<u8>>,
}

/// A piece of the video of the actions picked: from its margin before to
/// its margin after, the actions overlapping as one (the first one's card,
/// the others counted).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MontagePiece {
    pub from_ms: u64,
    pub to_ms: u64,
    /// the first action in it
    pub event: VideoEventRow,
    /// the score before it, in its set
    pub before_us: u8,
    pub before_them: u8,
    /// which piece, from 1, of how many
    pub number: u32,
    pub count: u32,
    /// the actions in it, 1 at least
    pub actions: u32,
}

/// A stretch of a file: a piece of the video, in the file it's in.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FileSpan {
    /// the file, from 0, in the order played
    pub file: u32,
    /// in the file
    pub from_ms: u64,
    pub to_ms: u64,
}

/// A match of the period with actions picked in the statistics of its
/// team.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct TeamClipMatch {
    pub match_id: String,
    /// team A of the match, whose video it is (`video_review`): empty
    /// when saved by a version without it (`restore_clips`)
    #[serde(default)]
    pub team_id: String,
    /// the side the actions are of: B's in a match scouted on both sides
    #[serde(default)]
    pub side: MatchSide,
    pub opponent: String,
    /// `YYYY-MM-DD`
    pub day: String,
    pub actions: u32,
    /// the match has files of its video: the others can't be watched
    pub has_video: bool,
}

/// The video of a match with its events: the files and how they line up,
/// changed and saved here (`video.json`), and what the player asks. With
/// the actions picked in the statistics, only them.
#[derive(uniffi::Object)]
pub struct VideoReview {
    core: Arc<Scout4All>,
    state: Mutex<Review>,
}

struct Review {
    the_match: MatchEntry,
    /// team A: the profile is its, whichever side is shown
    team_id: String,
    /// B's, seen by the events of B, each told by the event of A of its
    /// touch when A's has one
    of_b: Option<Origins>,
    /// none: written by a newer version, left as it is
    profile: Option<VideoProfile>,
    durations: Vec<u64>,
    /// all of them, for how the match stands
    all: Vec<VideoEvent>,
    /// the actions picked, if any
    picked: Option<Vec<EventRef>>,
}

pub(crate) fn video_user(u: &VideoUse) -> VideoUser {
    VideoUser {
        team: u.team.clone(),
        opponent: u.opponent.clone(),
        day: u.start.format("%Y-%m-%d").to_string(),
    }
}

fn content(size: u64, sha256: &str) -> Content {
    Content {
        size,
        digest: sha256.to_ascii_lowercase(),
    }
}

/// What the app tells in its words: how much room is missing, a copy
/// stopped, a copy that isn't the original. The system errors of the disk
/// stay as they are said.
fn copy_failed(e: CopyError) -> MobileError {
    match e {
        CopyError::NoSpace { needed, free } => MobileError::CopyNoSpace { needed, free },
        CopyError::Cancelled => MobileError::CopyCancelled,
        CopyError::Mismatch => MobileError::CopyDiffers,
        CopyError::Io(e) => MobileError::Failed {
            reason: e.to_string(),
        },
    }
}

#[uniffi::export]
impl Scout4All {
    /// The video of the match: all its events, or only the ones the pick
    /// keeps (the actions of a statistic). Of the side B, as it is told by
    /// its events, the corrections kept by their touches (`EventRef`).
    pub fn video_review(
        self: Arc<Self>,
        team_id: String,
        match_id: String,
        side: MatchSide,
        pick: Option<ClipPick>,
    ) -> Result<Arc<VideoReview>, MobileError> {
        let (the_match, stored) = self.video_of(&team_id, &match_id, side)?;
        let of_b = (side == MatchSide::B)
            .then(|| self.origins_of_b(&team_id, &match_id))
            .transpose()?;
        let profile = match stored {
            StoredProfile::Missing => Some(VideoProfile::default()),
            StoredProfile::Profile(p) => Some(p),
            StoredProfile::Newer(_) => None,
        };
        let picked = pick.map(|p| clips_of(&the_match, &p)).transpose()?;
        let mut review = Review {
            the_match,
            team_id,
            of_b,
            profile,
            durations: vec![],
            all: vec![],
            picked,
        };
        review.all = self.video_events(
            &review.the_match,
            &review.current_profile(),
            &review.durations,
            review.of_b.as_ref(),
        )?;
        Ok(Arc::new(VideoReview {
            core: self,
            state: Mutex::new(review),
        }))
    }

    /// How many actions of the match the pick keeps.
    pub fn match_clip_count(
        &self,
        team_id: String,
        match_id: String,
        side: MatchSide,
        pick: ClipPick,
    ) -> Result<u32, MobileError> {
        self.match_clips_of(&team_id, &match_id, side, &pick)
            .map(|c| count_of(c.len()))
    }

    /// The matches of the period with actions the pick keeps (every set),
    /// in the order of the analysis; with `opponent`, its actions in the
    /// matches scouted on both sides (`opponent_analysis`).
    pub fn team_clip_matches(
        &self,
        team_id: String,
        period: AnalysisPeriod,
        competition: Option<Uuid>,
        opponent: Option<Uuid>,
        pick: ClipPick,
    ) -> Result<Vec<TeamClipMatch>, MobileError> {
        Ok(self
            .team_clips(&team_id, &period, competition, opponent, &pick)?
            .into_iter()
            .map(|m| TeamClipMatch {
                actions: count_of(m.events.len()),
                match_id: m.match_id,
                team_id: m.team_id,
                side: m.side,
                opponent: m.opponent,
                day: m.day,
                has_video: m.has_video,
            })
            .collect())
    }

    /// Which of the files (as saved) other matches of the archive use too,
    /// to tell choosing them for `match_id`: never of the other archives.
    pub fn shared_videos(
        &self,
        match_id: String,
        paths: Vec<String>,
    ) -> Result<Vec<SharedVideo>, MobileError> {
        let own = parse_id(&match_id)?;
        let uses = self.video_uses()?;
        Ok(paths
            .into_iter()
            .filter_map(|path| {
                let users: Vec<VideoUser> =
                    video::users_of(self.archive_folder(), &uses, &path, Some(own))
                        .into_iter()
                        .map(video_user)
                        .collect();
                (!users.is_empty()).then_some(SharedVideo { path, users })
            })
            .collect())
    }

    /// Whether a copy of a video named `name` of `size` bytes may be in
    /// the archive already: then the app reads the original to compare
    /// them (`reusable_video`) before copying it.
    pub fn video_may_reuse(&self, name: String, size: u64) -> bool {
        video_copy::may_reuse(self.archive_folder(), &name, size)
    }

    /// The path to save of the copy already in the archive with the name
    /// and the content (`sha256` in hexadecimal), if any.
    pub fn reusable_video(
        &self,
        name: String,
        size: u64,
        sha256: String,
    ) -> Result<Option<String>, MobileError> {
        let content = content(size, &sha256);
        video_copy::reusable(self.archive_folder(), &name, &content, &mut |_| true)
            .map_err(copy_failed)
    }

    /// The temporary file the app writes a copy of `size` bytes to, `free`
    /// bytes left on the disk (refused without room): then
    /// `finish_video_copy`, or deleted by the app to cancel. One copy at a
    /// time.
    pub fn start_video_copy(
        &self,
        name: String,
        size: u64,
        free: u64,
    ) -> Result<String, MobileError> {
        video_copy::start(self.archive_folder(), &name, size, free)
            .map(|part| part.to_string_lossy().into_owned())
            .map_err(copy_failed)
    }

    /// The copy written to `part`, verified against the size and the
    /// `sha256` of the original and given its name: the path to save, for
    /// `add_files` or `use_copy`. None when the copy read back differs from
    /// the original, told by the app in its words.
    pub fn finish_video_copy(
        &self,
        part: String,
        name: String,
        size: u64,
        sha256: String,
    ) -> Result<Option<String>, MobileError> {
        let content = content(size, &sha256);
        let done = video_copy::finish(
            self.archive_folder(),
            Path::new(&part),
            &name,
            &content,
            &mut |_| true,
        );
        match done {
            Ok(path) => Ok(Some(path)),
            Err(CopyError::Mismatch) => Ok(None),
            Err(e) => Err(copy_failed(e)),
        }
    }

    /// Whether the match has files of its video.
    pub fn has_video(&self, team_id: String, match_id: String) -> Result<bool, MobileError> {
        let (_, stored) = self.video(&team_id, &match_id)?;
        Ok(matches!(stored, StoredProfile::Profile(p) if !p.files.is_empty()))
    }

    /// The seconds of the clips before and after their action, and whether
    /// the match is shown over the video.
    pub fn clip_margins(&self) -> ClipMargins {
        self.runtime
            .block_on(self.store.read(MARGINS_FILE))
            .ok()
            .flatten()
            .and_then(|bytes| serde_json::from_slice::<ClipMargins>(&bytes).ok())
            .map(ClipMargins::bounded)
            .unwrap_or_default()
    }

    /// Saves the margins of the clips, in their bounds: the ones saved.
    pub fn save_clip_margins(&self, margins: ClipMargins) -> Result<ClipMargins, MobileError> {
        let bounded = margins.bounded();
        let failed = |reason: String| MobileError::Failed { reason };
        let json = serde_json::to_vec_pretty(&bounded).map_err(|e| failed(e.to_string()))?;
        self.runtime
            .block_on(self.store.write(MARGINS_FILE, &json))
            .map_err(|e| failed(e.to_string()))?;
        Ok(bounded)
    }
}

impl Scout4All {
    /// Copies the file `source` into the archive, for the apps written in
    /// Rust: the path to save, with what the original is
    /// (`video_copy::copy`).
    pub fn copy_video(
        &self,
        source: &Path,
        name: &str,
        free: u64,
        proceed: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(String, Content), CopyError> {
        video_copy::copy(self.archive_folder(), source, name, free, proceed)
    }

    /// The files of `folder` (not of its folders) as candidates to find
    /// missing videos again, for the apps written in Rust.
    pub fn video_candidates(&self, folder: &Path) -> Result<Vec<NewVideoFile>, MobileError> {
        let archive = self.archive_folder();
        Ok(std::fs::read_dir(folder)
            .map_err(|e| MobileError::Failed {
                reason: e.to_string(),
            })?
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
            .filter_map(|path| {
                // a name that isn't text couldn't be saved
                path.to_str()?;
                Some(NewVideoFile {
                    sha256: None,
                    name: path.file_name()?.to_str()?.to_string(),
                    size: path.metadata().ok().map(|m| m.len()),
                    path: video::stored_path(archive, &path),
                })
            })
            .collect())
    }

    /// The logos of the teams of the match, as the team of `the_match`
    /// sees them (of the side B, its own first).
    pub fn video_logos(&self, the_match: &MatchEntry) -> Result<VideoLogos, MobileError> {
        let team = the_match.team.id.to_string();
        Ok(VideoLogos {
            team: self.team_logo(team.clone())?,
            opponent: scout4all_core::assets::opponent_logo(&self.db, &the_match.id, &team)?
                .map(|image| image.data),
        })
    }
}

/// A missing file to find again: the saved path, how it may be named, and
/// the files it can't be (the ones its matches have already).
pub(crate) struct Sought<'a> {
    pub path: &'a str,
    /// as the user knows it
    pub names: Vec<&'a str>,
    pub taken: HashSet<&'a str>,
    /// as saved, when known: a file of another size is another video
    pub size: Option<u64>,
}

/// The file among `candidates` of each of `sought`: the one named as the
/// end of the path, which a file moved keeps (`a (2).mp4` of a copy), or
/// else as the user knows it, of the size saved when both are known. One wanted by two missing files, or two with
/// the same name, are left.
pub(crate) fn found_by_name<'a>(
    sought: &[Option<Sought>],
    candidates: &'a [NewVideoFile],
) -> Vec<Option<&'a NewVideoFile>> {
    let named = |sought: &Sought, name: &str| match candidates
        .iter()
        .filter(|c| {
            c.name == name
                && !sought.taken.contains(c.path.as_str())
                && sought.size.zip(c.size).is_none_or(|(a, b)| a == b)
        })
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] => None,
        [one] => Some(Some(*one)),
        _ => Some(None),
    };
    let wanted: Vec<Option<&NewVideoFile>> = sought
        .iter()
        .map(|sought| {
            sought.as_ref().and_then(|s| {
                std::iter::once(file_name(s.path).as_str())
                    .chain(s.names.iter().copied())
                    .find_map(|name| named(s, name))
                    .flatten()
            })
        })
        .collect();
    wanted
        .iter()
        .map(|found| {
            found.filter(|c| wanted.iter().flatten().filter(|o| o.path == c.path).count() == 1)
        })
        .collect()
}

/// `files` with the ones saved as one of `missing` pointing to their file
/// among `candidates` (`found_by_name`), none of them a file of the video
/// already.
fn relinked(
    files: &[VideoFile],
    missing: &[String],
    candidates: &[NewVideoFile],
) -> Vec<VideoFile> {
    let sought: Vec<Option<Sought>> = files
        .iter()
        .map(|f| {
            missing.contains(&f.path).then(|| Sought {
                path: &f.path,
                names: f.name.as_deref().into_iter().collect(),
                taken: files.iter().map(|f| f.path.as_str()).collect(),
                size: f.size,
            })
        })
        .collect();
    files
        .iter()
        .zip(found_by_name(&sought, candidates))
        .map(|(f, found)| match found {
            Some(c) => VideoFile {
                path: c.path.clone(),
                name: f.name.clone().or_else(|| Some(c.name.clone())),
                size: f.size.or(c.size),
                ..f.clone()
            },
            None => f.clone(),
        })
        .collect()
}

impl VideoReview {
    /// Looks in `folder` (not in its folders) for the missing files of the
    /// match, for the apps written in Rust (`relink`).
    pub fn relink_in(&self, folder: &Path) -> Result<Relinked, MobileError> {
        let candidates = self.core.video_candidates(folder)?;
        let missing = self.missing_files().into_iter().map(|f| f.path).collect();
        self.relink(missing, candidates)
    }
}

#[uniffi::export]
impl VideoReview {
    /// Whether a newer version wrote the profile: shown, not changed.
    pub fn newer(&self) -> bool {
        self.state().profile.is_none()
    }

    pub fn opponent(&self) -> String {
        self.state().the_match.opponent.clone()
    }

    pub fn team(&self) -> String {
        self.state().the_match.team.name.clone()
    }

    pub fn logos(&self) -> Result<VideoLogos, MobileError> {
        let the_match = self.state().the_match.clone();
        self.core.video_logos(&the_match)
    }

    /// Whether only the actions picked in the statistics are shown.
    pub fn is_clips(&self) -> bool {
        self.state().picked.is_some()
    }

    pub fn files(&self) -> Vec<VideoFileRow> {
        let st = self.state();
        st.current_profile()
            .files
            .iter()
            .enumerate()
            .map(|(i, f)| VideoFileRow {
                path: f.path.clone(),
                source: video::resolved_path(self.core.archive_folder(), &f.path)
                    .to_string_lossy()
                    .into_owned(),
                in_archive: video::in_archive(self.core.archive_folder(), &f.path),
                name: f.name.clone().unwrap_or_else(|| file_name(&f.path)),
                named: f.name.is_some(),
                start: f.start.map(|t| t.format("%H:%M:%S").to_string()),
                duration_ms: st.durations.get(i).copied(),
                size: f.size,
                sha256: f.sha256.clone(),
            })
            .collect()
    }

    pub fn alignment(&self) -> VideoAlignment {
        let st = self.state();
        match video::anchor_source(&st.current_profile(), &st.the_match) {
            None => VideoAlignment::Missing,
            Some(AnchorSource::Chosen) => VideoAlignment::Chosen,
            Some(AnchorSource::VideoClock) => VideoAlignment::DataVolley,
            Some(AnchorSource::FileStart(start)) => VideoAlignment::FileName {
                start: start.format("%H:%M:%S").to_string(),
            },
        }
    }

    /// How long each file is, once the player read them: the events placed
    /// in them.
    pub fn set_durations(&self, durations_ms: Vec<u64>) -> Result<(), MobileError> {
        let mut st = self.state();
        st.durations = durations_ms;
        self.reload(&mut st)
    }

    /// The whole video, the files one after the other.
    pub fn total_ms(&self) -> u64 {
        self.state().total()
    }

    /// The events shown: all of them, or the actions picked.
    pub fn events(&self) -> Vec<VideoEventRow> {
        let st = self.state();
        st.shown().map(|e| st.row(e)).collect()
    }

    /// Where the first event of the match is in the video, once lined up:
    /// the video before it (the warm-up) left out.
    pub fn first_ms(&self) -> Option<i64> {
        self.state().all.iter().filter_map(|e| e.offset_ms).min()
    }

    /// The files chosen added, the ones already there skipped, all in the
    /// order of their starts (from their names, in the time zone of the
    /// phone, `utc_offset_s` east of UTC).
    pub fn add_files(
        &self,
        files: Vec<NewVideoFile>,
        utc_offset_s: i32,
    ) -> Result<(), MobileError> {
        let offset =
            FixedOffset::east_opt(utc_offset_s).unwrap_or_else(|| self.core.clock.offset());
        let mut st = self.state();
        let Some(profile) = st.profile.clone() else {
            return Ok(());
        };
        let fresh: Vec<VideoFile> = files
            .iter()
            .filter(|f| !profile.files.iter().any(|there| there.path == f.path))
            .map(|f| VideoFile {
                path: f.path.clone(),
                name: Some(f.name.clone()),
                start: video::start_from_name(Path::new(&f.name), offset),
                size: f.size,
                sha256: f.sha256.clone(),
            })
            .collect();
        let files = video::in_order([profile.files.clone(), fresh].concat());
        // the durations read again by the player
        st.durations.clear();
        self.save(&mut st, VideoProfile { files, ..profile })
    }

    /// The file saved as `path` is the copy saved as `copy` from now on:
    /// the same video, where it was and with what is known of it, and what
    /// the copy told of it (`size`, `sha256`) where it wasn't.
    pub fn use_copy(
        &self,
        path: String,
        copy: String,
        size: Option<u64>,
        sha256: Option<String>,
    ) -> Result<(), MobileError> {
        let mut st = self.state();
        let Some(profile) = st.profile.clone() else {
            return Ok(());
        };
        let files: Vec<VideoFile> = profile
            .files
            .iter()
            .map(|f| match f.path == path {
                true => VideoFile {
                    path: copy.clone(),
                    size: f.size.or(size),
                    sha256: f.sha256.clone().or_else(|| sha256.clone()),
                    ..f.clone()
                },
                false => f.clone(),
            })
            .collect();
        match files == profile.files {
            true => Ok(()),
            false => self.save(&mut st, VideoProfile { files, ..profile }),
        }
    }

    /// The files not found where they are saved, for `relink`. Of the
    /// documents of Android only the app can tell: none of them here.
    pub fn missing_files(&self) -> Vec<VideoFileRow> {
        self.files()
            .into_iter()
            .filter(|f| !video::is_document(&f.path) && !Path::new(&f.source).is_file())
            .collect()
    }

    /// The files of this match saved as one of `missing` found again by
    /// name among `candidates`, the files of the folder chosen: only where
    /// they are changes, and only here. Left missing without a file of
    /// their name, or when it isn't clear which one is theirs.
    pub fn relink(
        &self,
        missing: Vec<String>,
        candidates: Vec<NewVideoFile>,
    ) -> Result<Relinked, MobileError> {
        let mut st = self.state();
        let Some(profile) = st.profile.clone() else {
            return Ok(Relinked {
                found: 0,
                left: vec![],
            });
        };
        let files = relinked(&profile.files, &missing, &candidates);
        let (found, left): (Vec<_>, Vec<_>) = profile
            .files
            .iter()
            .zip(&files)
            .filter(|(before, _)| missing.contains(&before.path))
            .partition(|(before, after)| before.path != after.path);
        let outcome = Relinked {
            found: count_of(found.len()),
            left: left
                .into_iter()
                .map(|(f, _)| f.name.clone().unwrap_or_else(|| file_name(&f.path)))
                .collect(),
        };
        if outcome.found > 0 {
            // the durations read again by the player
            st.durations.clear();
            self.save(&mut st, VideoProfile { files, ..profile })?;
        }
        Ok(outcome)
    }

    /// The names of files that have none, the others left as they are:
    /// the ones added before the names were kept.
    pub fn name_files(&self, names: Vec<NewVideoFile>) -> Result<(), MobileError> {
        let mut st = self.state();
        let Some(profile) = st.profile.clone() else {
            return Ok(());
        };
        let files: Vec<VideoFile> = profile
            .files
            .iter()
            .map(|f| VideoFile {
                name: f.name.clone().or_else(|| {
                    names
                        .iter()
                        .find(|n| n.path == f.path)
                        .map(|n| n.name.clone())
                }),
                ..f.clone()
            })
            .collect();
        match files == profile.files {
            true => Ok(()),
            false => self.save(&mut st, VideoProfile { files, ..profile }),
        }
    }

    /// The file at `index` one place earlier (`earlier`) or later.
    pub fn move_file(&self, index: u32, earlier: bool) -> Result<(), MobileError> {
        let mut st = self.state();
        let Some(profile) = st.profile.clone() else {
            return Ok(());
        };
        let i = index as usize;
        let other = match earlier {
            true => i.checked_sub(1),
            false => Some(i + 1).filter(|j| *j < profile.files.len()),
        };
        let Some(j) = other.filter(|_| i < profile.files.len()) else {
            return Ok(());
        };
        let mut files = profile.files.clone();
        files.swap(i, j);
        if i < st.durations.len() && j < st.durations.len() {
            st.durations.swap(i, j);
        }
        self.save(&mut st, VideoProfile { files, ..profile })
    }

    pub fn remove_file(&self, index: u32) -> Result<(), MobileError> {
        let mut st = self.state();
        let Some(profile) = st.profile.clone() else {
            return Ok(());
        };
        let i = index as usize;
        if i >= profile.files.len() {
            return Ok(());
        }
        let mut files = profile.files.clone();
        files.remove(i);
        if i < st.durations.len() {
            st.durations.remove(i);
        }
        self.save(&mut st, VideoProfile { files, ..profile })
    }

    /// The event shown at `index` happens at `ms` in the video: all of
    /// them lined up with it (its own correction gone).
    pub fn anchor_here(&self, index: u32, ms: u64) -> Result<(), MobileError> {
        self.with_event(index, |profile, e| {
            profile.tied_to(event_ref(e), e.timestamp, millis(ms))
        })
    }

    /// The event shown at `index` alone at `ms` in the video, the others
    /// where they are.
    pub fn correct_here(&self, index: u32, ms: u64) -> Result<(), MobileError> {
        self.with_event(index, |profile, e| match uncorrected(e) {
            Some(placed) => profile.corrected(event_ref(e), millis(ms) - placed),
            None => profile.clone(),
        })
    }

    /// The event shown at `index` back where the anchor puts it.
    pub fn uncorrect(&self, index: u32) -> Result<(), MobileError> {
        self.with_event(index, |profile, e| profile.corrected(event_ref(e), 0))
    }

    /// Whether a time written for the event shown at `index` moves it
    /// alone (the events lined up) rather than all of them.
    pub fn time_only_this(&self, index: u32) -> bool {
        let st = self.state();
        st.shown()
            .nth(index as usize)
            .is_some_and(|e| video::TimeEffect::of(uncorrected(e)) == video::TimeEffect::OnlyThis)
    }

    /// The time written of the event at `index` (`m:ss`, `m:ss.s`,
    /// `h:mm:ss` or seconds): while the events don't line up it ties the
    /// video, then the event alone (`VideoProfile::with_time`); false when
    /// it isn't a time.
    pub fn anchor_written(&self, index: u32, written: String) -> Result<bool, MobileError> {
        match parse_time(&written) {
            Some(ms) => self
                .with_event(index, |profile, e| {
                    profile.with_time(event_ref(e), e.timestamp, uncorrected(e), millis(ms))
                })
                .map(|()| true),
            None => Ok(false),
        }
    }

    /// The time of the event at `index` to write: where it is, or where the
    /// video is (`position_ms`).
    pub fn written_time(&self, index: u32, position_ms: u64) -> String {
        let st = self.state();
        let at = st
            .shown()
            .nth(index as usize)
            .and_then(|e| e.offset_ms)
            .filter(|ms| *ms >= 0)
            .map_or(position_ms, i64::unsigned_abs);
        written(at)
    }

    /// All the events `ms` later in the video (earlier when negative): the
    /// sync found by itself becomes the user's.
    pub fn shift(&self, ms: i64) -> Result<(), MobileError> {
        let mut st = self.state();
        let current = st
            .profile
            .as_ref()
            .and_then(|p| video::anchor(p, &st.the_match));
        match current {
            Some(anchor) => self.save_anchor(
                &mut st,
                Some(Anchor {
                    offset_ms: anchor.offset_ms + ms,
                    ..anchor
                }),
            ),
            None => Ok(()),
        }
    }

    /// Back to the sync found by itself, no event corrected.
    pub fn automatic(&self) -> Result<(), MobileError> {
        let mut st = self.state();
        match st.profile.clone() {
            Some(profile) => self.save(&mut st, profile.automatic()),
            None => Ok(()),
        }
    }

    /// Where the video goes for the event shown at `index`: `lead_ms` before
    /// it, not before the start; none when not lined up.
    pub fn target(&self, index: u32, lead_ms: i64) -> Option<u64> {
        let st = self.state();
        st.shown()
            .nth(index as usize)
            .and_then(|e| target(e, lead_ms))
    }

    /// The event shown being seen at `position_ms` (`current`).
    pub fn current(&self, position_ms: u64, lead_ms: i64) -> Option<u32> {
        let st = self.state();
        let shown: Vec<&VideoEvent> = st.shown().collect();
        current(&shown, position_ms, lead_ms).map(count_of)
    }

    /// With the actions picked, the one after `index` to play at the end of
    /// its clip: in the video, not at the same time as it (DataVolley gives
    /// the touches of a rally the same second, the clip already seen).
    pub fn next_clip(&self, index: u32, lead_ms: i64) -> Option<u32> {
        let st = self.state();
        let total = Some(st.total()).filter(|t| *t > 0);
        let shown: Vec<&VideoEvent> = st.shown().collect();
        let seen = shown.get(index as usize).and_then(|e| target(e, lead_ms));
        (index as usize + 1..shown.len())
            .find(|i| {
                shown
                    .get(*i)
                    .is_some_and(|e| inside(e.offset_ms, total) && target(e, lead_ms) != seen)
            })
            .map(count_of)
    }

    /// With the actions picked, where their clips are in the video, from
    /// `lead_ms` before each to `after_ms` after it, for the strip under
    /// the bar (`strip`): the one of the action `selected` playing.
    pub fn clip_spans(&self, lead_ms: i64, after_ms: u64, selected: u32) -> Vec<ClipSpan> {
        let st = self.state();
        match st.picked {
            Some(_) => {
                let shown: Vec<&VideoEvent> = st.shown().collect();
                clip_spans(&shown, lead_ms, after_ms, selected as usize)
            }
            None => vec![],
        }
    }

    /// How the match stands at `position_ms`: from all its events, also
    /// with the actions picked.
    pub fn standing(&self, position_ms: u64) -> Option<VideoStanding> {
        let st = self.state();
        standing(&st.all, position_ms)
    }

    /// How many of the actions shown aren't in the video, left out of its
    /// `pieces`.
    pub fn outside(&self) -> u32 {
        let st = self.state();
        let total = Some(st.total()).filter(|t| *t > 0);
        count_of(st.shown().filter(|e| !inside(e.offset_ms, total)).count())
    }

    /// The pieces of the video of the actions shown: each from `before_s`
    /// before it to `after_s` after it, the ones overlapping as one; the
    /// ones not in the video left out.
    pub fn pieces(&self, before_s: u32, after_s: u32) -> Vec<MontagePiece> {
        let st = self.state();
        let shown: Vec<&VideoEvent> = st.shown().collect();
        let total = Some(st.total()).filter(|t| *t > 0);
        pieces(&shown, &st.all, before_s, after_s, total)
            .into_iter()
            .map(|p| MontagePiece {
                event: st.row(p.event),
                from_ms: p.from_ms,
                to_ms: p.to_ms,
                before_us: p.before.0,
                before_them: p.before.1,
                number: p.number,
                count: p.count,
                actions: p.actions,
            })
            .collect()
    }

    /// The stretch of the video from `from_ms` to `to_ms` in its files: in
    /// two when it crosses from one to the next.
    pub fn spans(&self, from_ms: u64, to_ms: u64) -> Vec<FileSpan> {
        spans(&self.state().durations, from_ms, to_ms)
    }

    /// Where the video at `ms` is: the file and the time in it (the last
    /// file past the end).
    pub fn locate(&self, ms: u64) -> FileSpan {
        let durations = &self.state().durations;
        let mut before = 0u64;
        for (i, d) in durations.iter().enumerate() {
            if ms < before + d || i + 1 == durations.len() {
                let into = ms.saturating_sub(before).min(*d);
                return FileSpan {
                    file: count_of(i),
                    from_ms: into,
                    to_ms: into,
                };
            }
            before += d;
        }
        FileSpan {
            file: 0,
            from_ms: ms,
            to_ms: ms,
        }
    }
}

impl VideoReview {
    /// The core and the id of the match, whichever side is shown.
    pub(crate) fn core_and_match(&self) -> (&Scout4All, String) {
        (&self.core, self.state().the_match.id.clone())
    }

    fn state(&self) -> MutexGuard<'_, Review> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The events placed again, as the profile and the durations say.
    fn reload(&self, st: &mut Review) -> Result<(), MobileError> {
        st.all = self.core.video_events(
            &st.the_match,
            &st.current_profile(),
            &st.durations,
            st.of_b.as_ref(),
        )?;
        Ok(())
    }

    /// The profile changed for the event shown at `index`, saved.
    fn with_event(
        &self,
        index: u32,
        change: impl FnOnce(&VideoProfile, &VideoEvent) -> VideoProfile,
    ) -> Result<(), MobileError> {
        let mut st = self.state();
        let (Some(profile), Some(e)) =
            (st.profile.clone(), st.shown().nth(index as usize).cloned())
        else {
            return Ok(());
        };
        let changed = change(&profile, &e);
        self.save(&mut st, changed)
    }

    fn save(&self, st: &mut Review, profile: VideoProfile) -> Result<(), MobileError> {
        self.core
            .save_video_of(&st.team_id, &st.the_match, &profile)?;
        st.profile = Some(profile);
        self.reload(st)
    }

    fn save_anchor(&self, st: &mut Review, anchor: Option<Anchor>) -> Result<(), MobileError> {
        match st.profile.clone() {
            Some(profile) => self.save(st, VideoProfile { anchor, ..profile }),
            None => Ok(()),
        }
    }
}

impl Review {
    fn current_profile(&self) -> VideoProfile {
        self.profile.clone().unwrap_or_default()
    }

    fn total(&self) -> u64 {
        self.durations.iter().sum()
    }

    fn shown(&self) -> impl Iterator<Item = &VideoEvent> {
        self.all.iter().filter(|e| {
            self.picked
                .as_ref()
                .is_none_or(|picked| picked.contains(&own_ref(e)))
        })
    }

    fn anchored(&self) -> Option<EventRef> {
        self.profile
            .as_ref()
            .and_then(|p| p.anchor.as_ref())
            .and_then(|a| a.event)
    }

    fn row(&self, e: &VideoEvent) -> VideoEventRow {
        let total = Some(self.total()).filter(|t| *t > 0);
        VideoEventRow {
            set_number: e.set_number,
            event: e.event.clone(),
            offset_ms: e.offset_ms,
            inside: inside(e.offset_ms, total),
            anchored: self.anchored() == Some(event_ref(e)),
            corrected_ms: e.corrected_ms,
        }
    }
}

/// The event as an anchor names it.
/// Where the anchor puts the event, without its correction.
pub fn uncorrected(e: &VideoEvent) -> Option<i64> {
    e.offset_ms.map(|ms| ms - e.corrected_ms.unwrap_or(0))
}

fn millis(ms: u64) -> i64 {
    i64::try_from(ms).unwrap_or(i64::MAX)
}

/// What the profile keeps the event by (`VideoEvent::stored`).
pub fn event_ref(e: &VideoEvent) -> EventRef {
    e.stored
}

/// The event by its own place in the stream of the side shown: what the
/// clips (`ClipPick`) are told by.
pub fn own_ref(e: &VideoEvent) -> EventRef {
    EventRef::of_a(e.set_number, e.event.index as usize)
}

/// Where the video goes for the event: `lead_ms` before it, not before the
/// start; none when not lined up.
pub fn target(e: &VideoEvent, lead_ms: i64) -> Option<u64> {
    e.offset_ms.map(|ms| (ms - lead_ms).max(0).unsigned_abs())
}

/// The event being seen at `position_ms`: the latest whose target the video
/// passed (the one gone to stays the one seen); the later in the list when
/// two have the same time. None before the first.
pub fn current<E: std::borrow::Borrow<VideoEvent>>(
    events: &[E],
    position_ms: u64,
    lead_ms: i64,
) -> Option<usize> {
    events
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            target(e.borrow(), lead_ms)
                .filter(|t| *t <= position_ms)
                .map(|t| (t, i))
        })
        .max()
        .map(|(_, i)| i)
}

/// Whether the event is in the video, `duration_ms` long when known.
pub fn inside(offset_ms: Option<i64>, duration_ms: Option<u64>) -> bool {
    match (offset_ms, duration_ms) {
        (Some(ms), Some(d)) => ms >= 0 && ms.unsigned_abs() <= d,
        (Some(ms), None) => ms >= 0,
        (None, _) => false,
    }
}

/// How the match stands at `position_ms`, from all its events (see
/// `VideoStanding`); none before the first.
pub fn standing(events: &[VideoEvent], position_ms: u64) -> Option<VideoStanding> {
    let at = events.get(current(events, position_ms, 0)?)?;
    // the last event of each set before: who won it
    let sets = events
        .iter()
        .zip(events.iter().skip(1).map(Some).chain([None]))
        .filter(|(e, next)| {
            e.set_number < at.set_number && next.is_none_or(|n| n.set_number != e.set_number)
        })
        .fold((0, 0), |(us, them), (e, _)| {
            match e.event.score_us.cmp(&e.event.score_them) {
                std::cmp::Ordering::Greater => (us + 1, them),
                std::cmp::Ordering::Less => (us, them + 1),
                std::cmp::Ordering::Equal => (us, them),
            }
        });
    Some(VideoStanding {
        set_number: at.set_number,
        sets_us: sets.0,
        sets_them: sets.1,
        score_us: at.event.score_us,
        score_them: at.event.score_them,
        rotation: at.rotation.clone(),
        phase: at.phase,
    })
}

/// A piece of the montage, before it's a record.
pub struct Piece<'a> {
    pub from_ms: u64,
    pub to_ms: u64,
    pub event: &'a VideoEvent,
    /// the score before it, in its set
    pub before: (u8, u8),
    pub number: u32,
    pub count: u32,
    pub actions: u32,
}

/// The pieces of the actions `picked`: each from `before_s` before it to
/// `after_s` after it, the ones overlapping as one, the ones not in the
/// video (`total_ms` long when known) left out; the score before each from
/// `all` the events.
pub fn pieces<'a>(
    picked: &[&'a VideoEvent],
    all: &[VideoEvent],
    before_s: u32,
    after_s: u32,
    total_ms: Option<u64>,
) -> Vec<Piece<'a>> {
    let (before, after) = (i64::from(before_s) * 1000, u64::from(after_s) * 1000);
    let mut sorted: Vec<(u64, u64, &VideoEvent)> = picked
        .iter()
        .filter(|e| inside(e.offset_ms, total_ms))
        .filter_map(|e| {
            Some((
                target(e, before)?,
                e.offset_ms?.max(0).unsigned_abs() + after,
                *e,
            ))
        })
        .collect();
    sorted.sort_by_key(|(from, _, _)| *from);
    let mut merged: Vec<(u64, u64, &VideoEvent, u32)> = vec![];
    for (from, to, e) in sorted {
        match merged.last_mut() {
            Some(last) if from <= last.1 => {
                last.1 = last.1.max(to);
                last.3 += 1;
            }
            _ => merged.push((from, to, e, 1)),
        }
    }
    let count = count_of(merged.len());
    merged
        .into_iter()
        .enumerate()
        .map(|(i, (from_ms, to_ms, event, actions))| Piece {
            from_ms,
            to_ms,
            event,
            before: score_before(all, event),
            number: count_of(i + 1),
            count,
            actions,
        })
        .collect()
}

/// The score before the event: after the one before it in its set.
fn score_before(all: &[VideoEvent], e: &VideoEvent) -> (u8, u8) {
    all.iter()
        .take_while(|other| event_ref(other) != event_ref(e))
        .filter(|other| other.set_number == e.set_number)
        .last()
        .map_or((0, 0), |other| {
            (other.event.score_us, other.event.score_them)
        })
}

/// The stretch from `from_ms` to `to_ms` of the files one after the other,
/// `durations_ms` long, in each file it crosses.
pub fn spans(durations_ms: &[u64], from_ms: u64, to_ms: u64) -> Vec<FileSpan> {
    let mut before = 0u64;
    let mut found = vec![];
    for (i, d) in durations_ms.iter().enumerate() {
        let (start, end) = (before, before + d);
        let (from, to) = (from_ms.max(start), to_ms.min(end));
        if from < to {
            found.push(FileSpan {
                file: count_of(i),
                from_ms: from - start,
                to_ms: to - start,
            });
        }
        before = end;
    }
    found
}

/// The video of the actions picked in the statistics, as asked: Android
/// saves it with the screen, to open it again after the system closed the
/// app in the background.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct SavedClips {
    pub team_id: String,
    pub pick: ClipPick,
    /// what they are, over the video
    pub title: String,
    /// with a video
    pub matches: Vec<TeamClipMatch>,
    /// without a video: left out, said
    pub left_out: Vec<TeamClipMatch>,
}

/// What the versions before the team and the side of each match saved:
/// one side for all of them (missing in older ones: A).
#[derive(Deserialize)]
struct SavedSide {
    #[serde(default)]
    side: MatchSide,
}

/// The actions picked written to be saved (empty if they can't be: then
/// nothing is restored).
#[uniffi::export]
pub fn save_clips(clips: SavedClips) -> String {
    serde_json::to_string(&clips).unwrap_or_default()
}

/// The actions picked as `save_clips` wrote them; none when they can't be
/// read (written empty, by another version).
#[uniffi::export]
pub fn restore_clips(saved: &str) -> Option<SavedClips> {
    let mut clips: SavedClips = serde_json::from_str(saved).ok()?;
    let side = serde_json::from_str::<SavedSide>(saved).ok()?.side;
    let team_id = clips.team_id.clone();
    clips
        .matches
        .iter_mut()
        .chain(clips.left_out.iter_mut())
        .filter(|m| m.team_id.is_empty())
        .for_each(|m| {
            m.team_id = team_id.clone();
            m.side = side;
        });
    Some(clips)
}

/// The name of the video of the actions picked, from what they are: the
/// letters, the digits and the dashes, the rest a space ("scout4all" when
/// nothing's left).
#[uniffi::export]
pub fn montage_name(title: &str) -> String {
    let name = title
        .chars()
        .map(|c| match c.is_alphanumeric() || c == ' ' || c == '-' {
            true => c,
            false => ' ',
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    match name.is_empty() {
        true => "scout4all".to_string(),
        false => name,
    }
}

/// `h:mm:ss`, or `m:ss` under the hour.
#[uniffi::export]
pub fn video_clock(ms: u64) -> String {
    let seconds = ms / 1000;
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match h {
        0 => format!("{m}:{s:02}"),
        h => format!("{h}:{m:02}:{s:02}"),
    }
}

/// The time written in the video: `m:ss`, `h:mm:ss` or seconds, with
/// tenths after a point or a comma; none when it isn't one.
pub fn parse_time(written: &str) -> Option<u64> {
    let written = written.trim().replace(',', ".");
    let parts: Vec<&str> = written.split(':').collect();
    let (whole, seconds) = match parts.split_last()? {
        (seconds, whole) if whole.len() <= 2 => (whole, *seconds),
        _ => return None,
    };
    let seconds: f64 = match seconds {
        s if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '.') => {
            s.parse().ok()?
        }
        _ => return None,
    };
    // the seconds under a minute when minutes are written
    let bounded = whole.is_empty() || seconds < 60.0;
    let units = whole
        .iter()
        .map(
            |p| match p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty() {
                true => p.parse::<u64>().ok(),
                false => None,
            },
        )
        .collect::<Option<Vec<u64>>>()?;
    let minutes_bounded = match units.as_slice() {
        [_, minutes] => *minutes < 60,
        _ => true,
    };
    let whole_seconds = units.iter().fold(0u64, |total, u| total * 60 + u) * 60;
    match bounded && minutes_bounded && seconds.is_finite() {
        true => Some(whole_seconds * 1000 + (seconds * 1000.0).round() as u64),
        false => None,
    }
}

/// The time to write in the field: with the tenths.
pub fn written(ms: u64) -> String {
    let tenths = ms / 100 % 10;
    format!("{}.{tenths}", video_clock(ms))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::tests::PNG;
    use crate::{DetailFilter, DvwChoice, DvwOpponent, DvwSide, StatsScope};
    use scout4all_core::shapes::{
        country::CountryCode,
        enums::{EventTypeEnum, GenderEnum, TeamClassificationEnum},
    };

    /// The actions picked, saved by Android with the screen, come back as
    /// they were: every filter, the matches with and without a video;
    /// something else, none.
    #[test]
    fn the_clips_saved_come_back() {
        use scout4all_core::shapes::{
            court_zone::{CourtZoneEnum, ServeStartEnum},
            enums::{EvalEnum, RoleEnum},
            flags::ReceptionSchemeEnum,
            stats::DigsEnum,
            technique::SetTypeEnum,
        };
        let filter = DetailFilter {
            phase: Some(PhaseEnum::SideOut),
            rotations: vec![3, 4],
            players: vec!["p-18".to_string(), "p-7".to_string()],
            roles: vec![RoleEnum::OppositeHitter],
            reception: vec![EvalEnum::Perfect, EvalEnum::Positive],
            previous: vec![EvalEnum::Exclamative],
            set_types: vec![SetTypeEnum::Quick],
            scheme: Some(ReceptionSchemeEnum::Four),
            inverted_p1: Some(true),
            late: Some(false),
            close: Some(true),
            serve_start: Some(ServeStartEnum::Z6),
            digs: Some(DigsEnum::Cover),
        };
        let clips = SavedClips {
            team_id: "t".to_string(),
            pick: ClipPick {
                scope: StatsScope::Set { number: 2 },
                event: EventTypeEnum::A,
                filter,
                evals: vec![EvalEnum::Perfect],
                zone: Some(4),
                target: Some(CourtZoneEnum::Z43),
            },
            title: "Attack · #".to_string(),
            matches: vec![TeamClipMatch {
                match_id: "m1".to_string(),
                team_id: "t".to_string(),
                side: MatchSide::A,
                opponent: "Brasile".to_string(),
                day: "2026-11-01".to_string(),
                actions: 7,
                has_video: true,
            }],
            left_out: vec![TeamClipMatch {
                match_id: "m2".to_string(),
                team_id: "a".to_string(),
                side: MatchSide::B,
                opponent: "Japan".to_string(),
                day: "2026-11-02".to_string(),
                actions: 2,
                has_video: false,
            }],
        };
        assert_eq!(
            restore_clips(&save_clips(clips.clone())),
            Some(clips.clone())
        );
        // saved before the team and the side of each match: the team of
        // the clips, their one side (A when not saved either)
        let old = |side: &str| {
            let saved = save_clips(clips.clone())
                .replace(r#""team_id":"t","side":"A","#, "")
                .replace(r#""team_id":"a","side":"B","#, "")
                .replace(r#""left_out""#, &format!(r#"{side}"left_out""#));
            restore_clips(&saved).map(|c| {
                c.matches
                    .iter()
                    .chain(&c.left_out)
                    .map(|m| (m.team_id.clone(), m.side))
                    .collect::<Vec<_>>()
            })
        };
        let t = |side| ("t".to_string(), side);
        assert_eq!(
            old(r#""side":"B","#),
            Some(vec![t(MatchSide::B), t(MatchSide::B)])
        );
        assert_eq!(old(""), Some(vec![t(MatchSide::A), t(MatchSide::A)]));
        assert_eq!(restore_clips(""), None);
        assert_eq!(restore_clips("{\"team_id\": 3}"), None);
    }

    const THREE_SETS: &[u8] = include_bytes!("../../core/src/tests/fixtures/three_sets.dvw");

    /// The file of the fixture with a time to each line of the scout (it
    /// has none), ten seconds apart: the events at different moments.
    fn timed() -> Vec<u8> {
        let text = String::from_utf8_lossy(THREE_SETS);
        let mut n = 0u32;
        let lines: Vec<String> = text
            .lines()
            .map(
                |line| match line.starts_with('*') || line.starts_with('a') {
                    true if line.split(';').count() > 8 => {
                        let mut fields: Vec<String> = line.split(';').map(str::to_string).collect();
                        let t = 18 * 3600 + n * 10;
                        n += 1;
                        fields[7] = format!("{:02}.{:02}.{:02}", t / 3600, t / 60 % 60, t % 60);
                        fields.join(";")
                    }
                    _ => line.to_string(),
                },
            )
            .collect();
        lines
            .join(
                "
",
            )
            .into_bytes()
    }

    /// What the match saved of its files: the path, the size and the SHA-256.
    pub(crate) fn identities(
        app: &Arc<Scout4All>,
        team: &str,
        m: &str,
    ) -> Vec<(String, Option<u64>, Option<String>)> {
        let (_, stored) = app.video(team, m).unwrap();
        let StoredProfile::Profile(profile) = stored else {
            panic!("a profile");
        };
        profile
            .files
            .into_iter()
            .map(|f| (f.path, f.size, f.sha256))
            .collect()
    }

    /// The match of the fixture imported, its team and its id.
    pub(crate) fn imported(dir: &tempfile::TempDir) -> (Arc<Scout4All>, String, String) {
        let app =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "en".into()).unwrap();
        let choice = DvwChoice {
            opponent: DvwOpponent::Name,
            side: DvwSide::Home,
            day: "2015-01-25".into(),
            max_substitutions: 6,
            team_id: None,
            classification: Some(TeamClassificationEnum::Regional),
            gender: Some(GenderEnum::Women),
            country: CountryCode::known("SI"),
        };
        let done = app.import_dvw(timed(), choice).unwrap();
        (app, done.team_id, done.match_id)
    }

    fn file(path: &str) -> NewVideoFile {
        NewVideoFile {
            sha256: None,
            size: None,
            path: format!("content://docs/document/{path}"),
            name: path.to_string(),
        }
    }

    /// Files added by their `content://`, in the order of the times in
    /// their names, kept in `video.json`; moved and removed.
    #[test]
    fn the_files_of_the_video() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let review = app
            .clone()
            .video_review(team.clone(), m.clone(), MatchSide::A, None)
            .unwrap();
        assert!(!review.newer());
        assert!(review.files().is_empty());
        review
            .add_files(
                vec![file("20150125 185442.mp4"), file("20150125 175252.mp4")],
                3600,
            )
            .unwrap();
        let names: Vec<String> = review.files().into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["20150125 175252.mp4", "20150125 185442.mp4"]);
        assert_eq!(review.files()[0].start.as_deref(), Some("17:52:52"));
        // the same again: skipped
        review
            .add_files(vec![file("20150125 175252.mp4")], 3600)
            .unwrap();
        assert_eq!(review.files().len(), 2);
        assert!(app.has_video(team.clone(), m.clone()).unwrap());
        // read again: the names kept
        let again = app
            .clone()
            .video_review(team.clone(), m.clone(), MatchSide::A, None)
            .unwrap();
        assert_eq!(again.files()[1].name, "20150125 185442.mp4");
        assert_eq!(
            again.files()[1].path,
            "content://docs/document/20150125 185442.mp4"
        );
        assert!(again.files()[1].named);
        again.move_file(1, true).unwrap();
        assert_eq!(again.files()[0].name, "20150125 185442.mp4");
        again.move_file(0, true).unwrap();
        assert_eq!(
            again.files()[0].name,
            "20150125 185442.mp4",
            "no place before"
        );
        again.remove_file(0).unwrap();
        assert_eq!(again.files().len(), 1);
        again.remove_file(5).unwrap();
        assert_eq!(again.files().len(), 1);
    }

    /// The size of a file is kept when it is added, and told for the
    /// candidates of a folder: what tells two videos of one name apart.
    #[test]
    fn the_size_of_the_files_added_and_of_the_candidates() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("GOPR0001.mp4"), b"12345").unwrap();

        let candidates = app.video_candidates(folder.path()).unwrap();
        assert_eq!(
            candidates.iter().map(|c| c.size).collect::<Vec<_>>(),
            [Some(5)]
        );

        let review = app.video_review(team, m, MatchSide::A, None).unwrap();
        let unknown = NewVideoFile {
            sha256: None,
            size: None,
            path: "/elsewhere/b.mp4".into(),
            name: "b.mp4".into(),
        };
        review
            .add_files(vec![candidates[0].clone(), unknown], 0)
            .unwrap();
        let sizes: Vec<Option<u64>> = review
            .state()
            .profile
            .iter()
            .flat_map(|p| p.files.iter().map(|f| f.size))
            .collect();
        assert_eq!(sizes, [Some(5), None]);
    }

    /// The missing files of the match found by name in the folder chosen:
    /// only their paths changed, the other match using one left as it was.
    #[test]
    fn the_missing_files_found_in_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let (_, other_team, other) = imported(&dir);
        let (old, new) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let at = |dir: &tempfile::TempDir, name: &str| dir.path().join(name).display().to_string();
        let added = |name: &str| NewVideoFile {
            sha256: None,
            size: None,
            path: at(&old, name),
            name: name.to_string(),
        };
        let review = |team: &str, m: &str| {
            app.clone()
                .video_review(team.into(), m.into(), MatchSide::A, None)
                .unwrap()
        };
        std::fs::write(at(&old, "here.mp4"), b"here").unwrap();
        let one = review(&team, &m);
        one.add_files(
            vec![
                added("20150125 175442.mp4"),
                added("b.mp4"),
                added("here.mp4"),
            ],
            0,
        )
        .unwrap();
        review(&other_team, &other)
            .add_files(vec![added("b.mp4")], 0)
            .unwrap();
        let before = one.files();
        let missing: Vec<String> = one.missing_files().into_iter().map(|f| f.name).collect();
        assert_eq!(missing, ["20150125 175442.mp4", "b.mp4"]);

        // one of the two there, with one the video has already
        std::fs::write(at(&new, "b.mp4"), b"b").unwrap();
        std::fs::write(at(&new, "here.mp4"), b"copy").unwrap();
        let outcome = one.relink_in(new.path()).unwrap();
        assert_eq!(
            outcome,
            Relinked {
                found: 1,
                left: vec!["20150125 175442.mp4".into()]
            }
        );
        let paths: Vec<String> = one.files().into_iter().map(|f| f.path).collect();
        assert_eq!(
            paths,
            [
                before[0].path.clone(),
                at(&new, "b.mp4"),
                at(&old, "here.mp4")
            ]
        );
        assert_eq!(
            review(&other_team, &other).files()[0].path,
            at(&old, "b.mp4")
        );

        // in the folder of the archive, saved relative to it
        let inside = dir.path().join("moved");
        std::fs::create_dir(&inside).unwrap();
        std::fs::write(inside.join("20150125 175442.mp4"), b"a").unwrap();
        assert_eq!(one.relink_in(&inside).unwrap().found, 1);
        assert_eq!(one.files()[0].path, "moved/20150125 175442.mp4");
        assert_eq!(one.files()[0].start, before[0].start);
        assert!(one.missing_files().is_empty());

        assert!(one.relink_in(&dir.path().join("nowhere")).is_err());
    }

    /// A file of another size is another video: not found again (a video
    /// cut by the user); size not known on one side, as before; the size
    /// is taken from the file found when it was missing.
    #[test]
    fn a_file_of_another_size_is_not_found_again() {
        let file = |path: &str, size| VideoFile {
            path: path.into(),
            size,
            ..VideoFile::default()
        };
        let candidate = |name: &str, size| NewVideoFile {
            sha256: None,
            size,
            path: format!("/new/{name}"),
            name: name.into(),
        };
        let files = [file("/old/a.mp4", Some(10)), file("/old/b.mp4", None)];
        let missing: Vec<String> = files.iter().map(|f| f.path.clone()).collect();
        let found = |candidates: &[NewVideoFile]| -> Vec<(String, Option<u64>)> {
            relinked(&files, &missing, candidates)
                .into_iter()
                .map(|f| (f.path, f.size))
                .collect()
        };
        assert_eq!(
            found(&[candidate("a.mp4", Some(11)), candidate("b.mp4", Some(7))]),
            [
                ("/old/a.mp4".into(), Some(10)),
                ("/new/b.mp4".into(), Some(7))
            ]
        );
        assert_eq!(
            found(&[candidate("a.mp4", None), candidate("b.mp4", None)]),
            [("/new/a.mp4".into(), Some(10)), ("/new/b.mp4".into(), None)]
        );
        assert_eq!(
            found(&[candidate("a.mp4", Some(10))])[0],
            ("/new/a.mp4".into(), Some(10))
        );
    }

    /// The end of the path before the name; nothing when it isn't clear.
    #[test]
    fn the_file_of_a_missing_one() {
        let kept = |path: &str, name: &str| VideoFile {
            path: path.to_string(),
            name: Some(name.to_string()),
            ..Default::default()
        };
        let there = |path: &str, name: &str| NewVideoFile {
            sha256: None,
            size: None,
            path: path.to_string(),
            name: name.to_string(),
        };
        let paths = |files: &[VideoFile], candidates: &[NewVideoFile]| -> Vec<String> {
            let missing: Vec<String> = files.iter().map(|f| f.path.clone()).collect();
            relinked(files, &missing, candidates)
                .into_iter()
                .map(|f| f.path)
                .collect()
        };
        let copy = [kept(".videos/a (2).mp4", "a.mp4")];
        let both = [
            there("/n/a.mp4", "a.mp4"),
            there("/n/a (2).mp4", "a (2).mp4"),
        ];
        assert_eq!(paths(&copy, &both), ["/n/a (2).mp4"]);
        assert_eq!(paths(&copy, &both[..1]), ["/n/a.mp4"]);
        // a document of Android, found by its name
        let document = [kept("content://media/document/video%3A1", "a.mp4")];
        assert_eq!(
            paths(&document, &[there("content://tree/new", "a.mp4")]),
            ["content://tree/new"]
        );
        // two missing with the same name, one file: whose?
        let twins = [kept("/o/1/a.mp4", "a.mp4"), kept("/o/2/a.mp4", "a.mp4")];
        assert_eq!(paths(&twins, &both[..1]), ["/o/1/a.mp4", "/o/2/a.mp4"]);
        // two files with the name of one missing: which?
        let two = [there("content://1", "a.mp4"), there("content://2", "a.mp4")];
        assert_eq!(paths(&document, &two), [document[0].path.clone()]);
    }

    /// The same video chosen for two matches: each told of the other.
    #[test]
    fn the_matches_sharing_a_video() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let review = app
            .clone()
            .video_review(team, m.clone(), MatchSide::A, None)
            .unwrap();
        review
            .add_files(vec![file("a.mp4"), file("b.mp4")], 0)
            .unwrap();
        let paths: Vec<String> = review.files().into_iter().map(|f| f.path).collect();
        // its own doesn't count
        assert_eq!(app.shared_videos(m, paths.clone()).unwrap(), []);
        let other = Uuid::new_v4().to_string();
        let shared = app
            .shared_videos(other, [paths.clone(), vec!["c.mp4".into()]].concat())
            .unwrap();
        let named: Vec<&String> = shared.iter().map(|s| &s.path).collect();
        assert_eq!(named, [&paths[0], &paths[1]]);
        let users = &shared[0].users;
        assert_eq!(users.len(), 1);
        assert_eq!(users[0].day, "2015-01-25");
        assert!(!users[0].team.is_empty() && !users[0].opponent.is_empty());
    }

    /// A file with no name kept takes the one told, once.
    #[test]
    fn the_files_without_a_name_take_the_one_told() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let (the_match, _) = app.video(&team, &m).unwrap();
        let document = "content://media/document/video%3A1";
        let unnamed = VideoFile {
            name: None,
            path: document.to_string(),
            ..Default::default()
        };
        let profile = VideoProfile {
            files: vec![unnamed],
            ..VideoProfile::default()
        };
        app.save_video_of(&team, &the_match, &profile).unwrap();
        let review = || {
            app.clone()
                .video_review(team.clone(), m.clone(), MatchSide::A, None)
                .unwrap()
        };
        let told = |name: &str| {
            vec![NewVideoFile {
                sha256: None,
                size: None,
                path: document.to_string(),
                name: name.to_string(),
            }]
        };
        let named = || {
            let row = review().files().remove(0);
            (row.name, row.named)
        };
        assert_eq!(named(), ("1".to_string(), false));
        review().name_files(told("finale.mp4")).unwrap();
        assert_eq!(named(), ("finale.mp4".to_string(), true));
        review().name_files(told("altro.mp4")).unwrap();
        assert_eq!(named(), ("finale.mp4".to_string(), true));
    }

    /// A file of the archive is saved from its folder: played from where
    /// the folder is, as the documents and the files outside are.
    #[test]
    fn where_the_files_of_the_video_are() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let review = app
            .clone()
            .video_review(team, m, MatchSide::A, None)
            .unwrap();
        let outside = if cfg!(windows) {
            r"C:\videos\b.mp4"
        } else {
            "/videos/b.mp4"
        };
        let new = |path: &str| NewVideoFile {
            sha256: None,
            size: None,
            path: path.to_string(),
            name: file_name(path),
        };
        review
            .add_files(vec![new(".videos/a.mp4"), new(outside), file("c.mp4")], 0)
            .unwrap();
        let rows: Vec<(String, String, bool)> = review
            .files()
            .into_iter()
            .map(|f| (f.path, f.source, f.in_archive))
            .collect();
        let inside = dir.path().join(".videos/a.mp4").display().to_string();
        let document = "content://docs/document/c.mp4";
        assert_eq!(
            rows,
            [
                (".videos/a.mp4".to_string(), inside, true),
                (outside.to_string(), outside.to_string(), false),
                (document.to_string(), document.to_string(), false),
            ]
        );
    }

    /// Told apart, not in English words: the app tells each in its own.
    #[test]
    fn the_failures_of_a_copy_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let app =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let refused = app.start_video_copy("a.mp4".into(), 6, 5).unwrap_err();
        assert!(
            matches!(refused, MobileError::CopyNoSpace { needed: 6, free: 5 }),
            "{refused:?}"
        );
        assert!(matches!(
            copy_failed(CopyError::Cancelled),
            MobileError::CopyCancelled
        ));
        assert!(matches!(
            copy_failed(CopyError::Mismatch),
            MobileError::CopyDiffers
        ));
    }

    /// The match points to the copy only once made and verified, with the
    /// name and the start of the file it was; the original is left there.
    #[test]
    fn a_file_of_the_video_copied_into_the_archive() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let (team_id, match_id) = (team.clone(), m.clone());
        let review = app
            .clone()
            .video_review(team, m, MatchSide::A, None)
            .unwrap();
        let source = dir.path().join("20261101 175252.mp4");
        std::fs::write(&source, b"first").unwrap();
        let path = source.display().to_string();
        review
            .add_files(
                vec![NewVideoFile {
                    sha256: None,
                    size: None,
                    path: path.clone(),
                    name: file_name(&path),
                }],
                0,
            )
            .unwrap();
        let before = review.files().remove(0);
        let name = before.name.clone();
        let part = app.start_video_copy(name.clone(), 5, 5).unwrap();
        std::fs::write(&part, b"first").unwrap();
        assert_eq!(review.files(), std::slice::from_ref(&before));
        let digest = "A7937B64B8CAA58F03721BB6BACF5C78CB235FEBE0E70B1B84CD99541461A08E";
        let copy = app
            .finish_video_copy(part, name.clone(), 5, digest.to_string())
            .unwrap()
            .unwrap();
        // not what was read: told apart from the other failures
        let part = app.start_video_copy(name.clone(), 5, 5).unwrap();
        std::fs::write(&part, b"other").unwrap();
        let differs = app.finish_video_copy(part, name.clone(), 5, digest.to_string());
        assert_eq!(differs.unwrap(), None);
        assert!(app.video_may_reuse(name.clone(), 5));
        assert_eq!(
            app.reusable_video(name.clone(), 5, digest.to_string())
                .unwrap(),
            Some(copy.clone())
        );
        // the copy tells what the original is
        let (again, content) = app.copy_video(&source, &name, 0, &mut |_| true).unwrap();
        assert_eq!(again, copy);
        assert_eq!(content.size, 5);
        assert_eq!(content.digest, digest.to_lowercase());
        review
            .use_copy(
                path,
                copy.clone(),
                Some(content.size),
                Some(content.digest.clone()),
            )
            .unwrap();
        let after = review.files().remove(0);
        assert_eq!(
            (after.path, after.in_archive, after.name, after.start),
            (copy.clone(), true, before.name, before.start)
        );
        let (_, stored) = app.video(&team_id, &match_id).unwrap();
        let StoredProfile::Profile(profile) = stored else {
            panic!("a profile");
        };
        assert_eq!(
            (profile.files[0].size, profile.files[0].sha256.clone()),
            (Some(5), Some(content.digest))
        );
        assert!(source.exists());
    }

    /// Tied by hand, the events line up with the video; shifted, back to
    /// automatic; the event seen as the video goes, how the match stands.
    #[test]
    fn the_events_lined_up_with_the_video() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let review = app
            .clone()
            .video_review(team, m, MatchSide::A, None)
            .unwrap();
        review.add_files(vec![file("partita.mp4")], 0).unwrap();
        review.set_durations(vec![3 * 3600 * 1000]).unwrap();
        assert_eq!(review.alignment(), VideoAlignment::Missing);
        let events = review.events();
        assert!(events.len() > 20, "{}", events.len());
        assert!(events.iter().all(|e| e.offset_ms.is_none() && !e.inside));
        assert_eq!(review.target(0, 2000), None);
        review.anchor_here(0, 60_000).unwrap();
        assert_eq!(review.alignment(), VideoAlignment::Chosen);
        let events = review.events();
        assert_eq!(events[0].offset_ms, Some(60_000));
        assert!(events[0].anchored && !events[1].anchored);
        assert!(events.iter().all(|e| e.offset_ms.is_some()));
        assert_eq!(review.target(0, 2000), Some(58_000));
        assert!(review.first_ms().is_some_and(|first| first <= 60_000));
        // the first event seen from its target on, not before
        assert_eq!(review.current(57_999, 2000), None);
        let seen = review.current(58_000, 2000).unwrap();
        assert_eq!(review.target(seen, 2000), Some(58_000));
        let last = u32::try_from(events.len() - 1).unwrap();
        let end = u64::try_from(events.last().unwrap().offset_ms.unwrap()).unwrap();
        assert_eq!(review.current(end + 10_000, 2000), Some(last));
        // over the video: the match at its end, the sets before the last
        let standing = review.standing(end + 10_000).unwrap();
        assert_eq!(standing.set_number, 3);
        assert_eq!(standing.sets_us + standing.sets_them, 2);
        let after = events.last().unwrap();
        assert_eq!(
            (standing.score_us, standing.score_them),
            (after.event.score_us, after.event.score_them)
        );
        assert_eq!(review.standing(0), None);
        // shifted half a second later
        review.shift(500).unwrap();
        assert_eq!(review.events()[0].offset_ms, Some(60_500));
        // the time written
        assert!(!review.anchor_written(0, "6:6x".into()).unwrap());
        assert!(review.anchor_written(0, "1:30.5".into()).unwrap());
        assert_eq!(review.events()[0].offset_ms, Some(90_500));
        assert_eq!(review.written_time(0, 0), "1:30.5");
        review.automatic().unwrap();
        assert_eq!(review.alignment(), VideoAlignment::Missing);
    }

    /// The first time written ties the video; then a time written, or the
    /// moment of the video, puts the event alone there; it moves with the
    /// video, comes back where the video puts it, goes with automatic.
    #[test]
    fn an_event_put_at_its_own_time() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let review = app
            .clone()
            .video_review(team, m, MatchSide::A, None)
            .unwrap();
        review.add_files(vec![file("partita.mp4")], 0).unwrap();
        review.set_durations(vec![3 * 3600 * 1000]).unwrap();
        let at = |i: usize| review.events()[i].offset_ms;
        assert!(!review.time_only_this(1));
        assert!(review.anchor_written(0, "1:00".into()).unwrap());
        assert_eq!(at(0), Some(60_000));
        let placed: Vec<Option<i64>> = review.events().iter().map(|e| e.offset_ms).collect();
        // lined up: a time for any, it alone
        assert!(review.time_only_this(1) && review.time_only_this(0));
        assert!(review.anchor_written(1, "1:05".into()).unwrap());
        let events = review.events();
        assert_eq!(events[1].offset_ms, Some(65_000));
        assert_eq!(
            events[1].corrected_ms,
            placed[1].map(|p| 65_000 - p),
            "how far from where the video put it"
        );
        assert_eq!((at(0), at(2)), (placed[0], placed[2]));
        assert!(events[0].anchored && events[0].corrected_ms.is_none());
        // at the moment of the video
        review.correct_here(2, 80_000).unwrap();
        assert_eq!(at(2), Some(80_000));
        // shifted: the ones corrected with the others
        review.shift(500).unwrap();
        assert_eq!((at(0), at(1)), (Some(60_500), Some(65_500)));
        // back where the video puts it
        review.uncorrect(1).unwrap();
        assert_eq!(at(1), placed[1].map(|p| p + 500));
        assert_eq!(review.events()[1].corrected_ms, None);
        // the video tied to a corrected one: its correction gone
        review.anchor_here(2, 90_000).unwrap();
        assert_eq!(at(2), Some(90_000));
        assert!(review.events()[2].anchored && review.events()[2].corrected_ms.is_none());
        review.correct_here(3, 100_000).unwrap();
        review.automatic().unwrap();
        assert!(review.events().iter().all(|e| e.corrected_ms.is_none()));
    }

    /// The video of B's side (a match imported on both sides): its events
    /// placed by their touches, the ones born from a touch of A with the
    /// correction of A's event of the same touch, corrected the same way;
    /// the others with a correction of their own.
    #[test]
    fn the_video_of_b_is_corrected_by_the_touches() {
        let dir = tempfile::tempdir().unwrap();
        let app =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "en".into()).unwrap();
        let choice = DvwChoice {
            opponent: DvwOpponent::NewTeam,
            side: DvwSide::Home,
            day: "2015-01-25".into(),
            max_substitutions: 6,
            team_id: None,
            classification: Some(TeamClassificationEnum::Regional),
            gender: Some(GenderEnum::Women),
            country: CountryCode::known("SI"),
        };
        let done = app.import_dvw(timed(), choice).unwrap();
        let (team, m) = (done.team_id, done.match_id);
        let of_a = app
            .clone()
            .video_review(team.clone(), m.clone(), MatchSide::A, None)
            .unwrap();
        of_a.add_files(vec![file("a.mp4")], 0).unwrap();
        of_a.set_durations(vec![9_000_000]).unwrap();
        of_a.anchor_here(0, 10_000).unwrap();
        let origins = app.origins_of_b(&team, &m).unwrap();
        let (set, of_set) = origins.first().cloned().unwrap();
        assert_eq!(set, 1);
        let (b_index, a_index) = of_set
            .iter()
            .enumerate()
            .find_map(|(b, a)| a.map(|a| (b, a)))
            .unwrap();
        let alone = of_set.iter().position(Option::is_none).unwrap();
        of_a.correct_here(u32::try_from(a_index).unwrap(), 200_000)
            .unwrap();
        of_a.correct_here(u32::try_from(alone).unwrap(), 300_000)
            .unwrap();
        let of_b = app
            .clone()
            .video_review(team.clone(), m.clone(), MatchSide::B, None)
            .unwrap();
        // over the video each side sees its own logo first
        assert_eq!(of_a.logos().unwrap(), VideoLogos::default());
        let b = app.analysis_opponents(team.clone()).unwrap()[0].id;
        app.set_team_logo(b.to_string(), Some(PNG.to_vec()))
            .unwrap();
        let theirs = of_a.logos().unwrap();
        assert_eq!((theirs.team, theirs.opponent.is_some()), (None, true));
        let ours = of_b.logos().unwrap();
        assert_eq!((ours.team.is_some(), ours.opponent), (true, None));
        // the video is A's: B's events are placed in it
        assert_eq!(of_b.files().len(), 1);
        of_b.set_durations(vec![9_000_000]).unwrap();
        let (a_events, b_events) = (of_a.events(), of_b.events());
        assert!(b_events.iter().all(|e| e.offset_ms.is_some()));
        // the same touch, the same instant: A's correction
        assert_eq!(
            b_events[b_index].offset_ms, a_events[a_index].offset_ms,
            "B's event {b_index} comes from A's {a_index}"
        );
        assert_eq!(a_events[a_index].offset_ms, Some(200_000));
        // an event of B with no event of A at its touch: not the one of
        // A at the same index
        assert_ne!(b_events[alone].offset_ms, Some(300_000));
        // B's events are corrected too: the one born from A's touch by A's
        // event, the other one by its own (side B)
        let b_index_u32 = u32::try_from(b_index).unwrap();
        let alone_u32 = u32::try_from(alone).unwrap();
        of_b.correct_here(b_index_u32, 250_000).unwrap();
        of_b.correct_here(alone_u32, 50_000).unwrap();
        let fresh = |side| {
            let review = app
                .clone()
                .video_review(team.clone(), m.clone(), side, None)
                .unwrap();
            review.set_durations(vec![9_000_000]).unwrap();
            review.events()
        };
        let (a_after, b_after) = (fresh(MatchSide::A), fresh(MatchSide::B));
        assert_eq!(a_after[a_index].offset_ms, Some(250_000));
        assert_eq!(b_after[b_index].offset_ms, Some(250_000));
        assert_eq!(b_after[alone].offset_ms, Some(50_000));
        assert!(b_after[alone].corrected_ms.is_some());
        // A's event at the same index is not the one of B
        assert_eq!(a_after[alone].offset_ms, Some(300_000));
        // the clips of B are B's own
        let pick = ClipPick {
            scope: StatsScope::Match,
            event: EventTypeEnum::S,
            filter: DetailFilter::default(),
            evals: vec![],
            zone: None,
            target: None,
        };
        let count = |side| {
            app.match_clip_count(team.clone(), m.clone(), side, pick.clone())
                .unwrap()
        };
        assert!(count(MatchSide::B) > 0);
        let shown = app
            .clone()
            .video_review(team.clone(), m.clone(), MatchSide::B, Some(pick.clone()))
            .unwrap();
        assert_eq!(
            u32::try_from(shown.events().len()).unwrap(),
            count(MatchSide::B)
        );
    }

    /// The actions of a statistic: only them, the next clip not at the
    /// same time, the pieces of their montage, in the files.
    #[test]
    fn the_actions_picked_as_clips() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let whole = app
            .clone()
            .video_review(team.clone(), m.clone(), MatchSide::A, None)
            .unwrap();
        whole
            .add_files(vec![file("a.mp4"), file("b.mp4")], 0)
            .unwrap();
        whole.set_durations(vec![1_800_000, 9_000_000]).unwrap();
        whole.anchor_here(0, 10_000).unwrap();
        let pick = ClipPick {
            scope: StatsScope::Match,
            event: EventTypeEnum::S,
            filter: DetailFilter::default(),
            evals: vec![],
            zone: None,
            target: None,
        };
        let count = app
            .match_clip_count(team.clone(), m.clone(), MatchSide::A, pick.clone())
            .unwrap();
        let period = AnalysisPeriod::LastMatches { count: 4 };
        let matches = app
            .team_clip_matches(team.clone(), period, None, None, pick.clone())
            .unwrap();
        assert_eq!(matches.len(), 1);
        assert_eq!((matches[0].actions, matches[0].has_video), (count, true));
        let review = app
            .clone()
            .video_review(team, m, MatchSide::A, Some(pick))
            .unwrap();
        review.set_durations(vec![1_800_000, 9_000_000]).unwrap();
        assert!(review.is_clips());
        let events = review.events();
        assert_eq!(u32::try_from(events.len()).unwrap(), count);
        assert!(
            events
                .iter()
                .all(|e| e.event.event.event == EventTypeEnum::S)
        );
        assert!(events.len() > 10);
        let next = review.next_clip(0, 5000).unwrap();
        // their clips on the strip: in order, apart, the one chosen playing
        let spans = review.clip_spans(5000, 5000, next);
        assert!(spans.len() > 5);
        assert!(spans.windows(2).all(|w| w[0].to_ms < w[1].from_ms));
        assert_eq!(spans.iter().filter(|sp| sp.playing).count(), 1, "{spans:?}");
        let playing = spans.iter().find(|sp| sp.playing).unwrap();
        assert_eq!(Some(playing.from_ms), review.target(playing.event, 5000));
        assert!(playing.event <= next);
        // margins wider than the gaps: one clip
        assert_eq!(review.clip_spans(600_000, 600_000, 0).len(), 1);
        assert!(
            whole.clip_spans(5000, 5000, 0).is_empty(),
            "the whole match: no strip"
        );
        assert!(next > 0);
        assert_ne!(review.target(next, 5000), review.target(0, 5000));
        let pieces = review.pieces(5, 5);
        assert!(!pieces.is_empty());
        assert_eq!(pieces.iter().map(|p| p.actions).sum::<u32>(), count);
        assert!(pieces.windows(2).all(|w| w[0].to_ms < w[1].from_ms));
        let first = &pieces[0];
        assert_eq!(
            (first.number, first.count),
            (1, u32::try_from(pieces.len()).unwrap())
        );
        assert!(first.to_ms - first.from_ms >= 10_000);
        // a piece across the two files: in two
        let across = review.spans(1_795_000, 1_805_000);
        assert_eq!(across.len(), 2);
        assert_eq!(
            (across[0].file, across[0].from_ms, across[0].to_ms),
            (0, 1_795_000, 1_800_000)
        );
        assert_eq!(
            (across[1].file, across[1].from_ms, across[1].to_ms),
            (1, 0, 5_000)
        );
        let at = review.locate(1_805_000);
        assert_eq!((at.file, at.from_ms), (1, 5_000));
        assert_eq!(review.locate(99_999_999).file, 1);
    }

    #[test]
    fn the_actions_outside_the_video_are_in_no_piece() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, id) = imported(&dir);
        let review = app.video_review(team, id, MatchSide::A, None).unwrap();
        review.add_files(vec![file("a.mp4")], 0).unwrap();
        review.set_durations(vec![3 * 3600 * 1000]).unwrap();
        review.anchor_here(0, 10_000).unwrap();
        assert_eq!(review.outside(), 0);
        let count = u32::try_from(review.events().len()).unwrap();
        // a video that ends half way through the events
        let half = review.events()[count as usize / 2].offset_ms.unwrap();
        review.set_durations(vec![half.unsigned_abs()]).unwrap();
        let outside = review.outside();
        assert!(outside > 0 && outside < count, "{outside} of {count}");
        let pieces = review.pieces(5, 5);
        assert_eq!(
            pieces.iter().map(|p| p.actions).sum::<u32>(),
            count - outside
        );
        assert!(pieces.iter().all(|p| p.from_ms < half.unsigned_abs()));
    }

    #[test]
    fn the_margins_saved_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _, _) = imported(&dir);
        assert_eq!(app.clip_margins(), ClipMargins::default());
        let saved = app
            .save_clip_margins(ClipMargins {
                before_s: 8,
                after_s: 0,
                overlay: false,
            })
            .unwrap();
        assert_eq!((saved.before_s, saved.after_s), (8, 1));
        assert_eq!(app.clip_margins(), saved);
        // the desktop writes it as well
        std::fs::write(
            dir.path().join(MARGINS_FILE),
            r#"{"before_s": 90, "after_s": 3}"#,
        )
        .unwrap();
        let read = app.clip_margins();
        assert_eq!(
            (read.before_s, read.after_s, read.overlay),
            (MAX_MARGIN_SECONDS, 3, true)
        );
    }

    #[test]
    fn the_time_in_the_video() {
        assert_eq!(video_clock(0), "0:00");
        assert_eq!(video_clock(378_400), "6:18");
        assert_eq!(video_clock(5_686_000), "1:34:46");
    }

    #[test]
    fn the_times_written() {
        assert_eq!(parse_time("6:18"), Some(378_000));
        assert_eq!(parse_time(" 6:18.5 "), Some(378_500));
        assert_eq!(parse_time("6:18,25"), Some(378_250));
        assert_eq!(parse_time("1:34:46"), Some(5_686_000));
        assert_eq!(parse_time("378"), Some(378_000));
        assert_eq!(parse_time("378.5"), Some(378_500));
        assert_eq!(parse_time("0:00"), Some(0));
        for wrong in [
            "", "6:", ":18", "6:60", "1:60:00", "a:18", "6:1x", "1:2:3:4", "-5", "6:18.5.1",
        ] {
            assert_eq!(parse_time(wrong), None, "{wrong:?}");
        }
        assert_eq!(written(378_560), "6:18.5");
        assert_eq!(parse_time(&written(378_560)), Some(378_500));
    }

    #[test]
    fn the_name_of_the_video_made() {
        assert_eq!(montage_name("Battuta · #"), "Battuta");
        assert_eq!(
            montage_name("Attacco · # · 4 Giovanni Sposato"),
            "Attacco 4 Giovanni Sposato"
        );
        assert_eq!(montage_name("#/"), "scout4all");
    }

    #[test]
    fn the_margins_in_their_bounds() {
        let m = ClipMargins::default();
        assert_eq!((m.before_s, m.after_s, m.overlay), (5, 5, true));
        let wide = ClipMargins {
            before_s: 99,
            after_s: 0,
            overlay: false,
        }
        .bounded();
        assert_eq!((wide.before_s, wide.after_s), (MAX_MARGIN_SECONDS, 1));
    }

    #[test]
    fn a_stretch_in_its_files() {
        let durations = [10_000, 5_000, 20_000];
        assert_eq!(
            spans(&durations, 2_000, 4_000),
            vec![FileSpan {
                file: 0,
                from_ms: 2_000,
                to_ms: 4_000
            }]
        );
        assert_eq!(
            spans(&durations, 8_000, 17_000),
            vec![
                FileSpan {
                    file: 0,
                    from_ms: 8_000,
                    to_ms: 10_000
                },
                FileSpan {
                    file: 1,
                    from_ms: 0,
                    to_ms: 5_000
                },
                FileSpan {
                    file: 2,
                    from_ms: 0,
                    to_ms: 2_000
                },
            ]
        );
        assert!(spans(&durations, 40_000, 50_000).is_empty());
    }

    #[test]
    fn the_names_of_the_files_of_android() {
        assert_eq!(
            file_name(
                "content://com.android.externalstorage.documents/document/primary%3ADownload%2F20261101%20175252.mp4"
            ),
            "20261101 175252.mp4"
        );
        assert_eq!(file_name("/Users/me/Movies/a.mp4"), "a.mp4");
        // a file of the disk is named as it is: nothing decoded, nor cut
        assert_eq!(
            file_name("/Users/me/Movies/100%25 a:b.mp4"),
            "100%25 a:b.mp4"
        );
        assert_eq!(file_name("C:\\Users\\me\\a.mp4"), "a.mp4");
    }
}
