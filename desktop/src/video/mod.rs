//! The video of a match (001): its file played in the app, Space plays and
//! pauses, ← → go back and forward a few seconds, `-` `+` change the speed,
//! the bar goes anywhere; `c` adds files, played one after the other as a
//! single video (in the order of their starts, then as moved). Beside it the events of the
//! match, at their time in the video when it lines up with them (`video`
//! in the core: DataVolley, or the start of the file from its name): ↑ ↓
//! choose one, Enter (or a click) goes a little before it. By hand (when
//! the clocks differ): `a` ties the event chosen to the moment of the
//! video, `t` to a time written (while they don't line up), `[` `]` shift
//! all by half a second, `r`
//! goes back to the sync found by itself. With the actions picked, their
//! clips on a strip under the bar: a click on one plays it (`strip`).
//! Once the events line up, an event can be put alone at its time (`t`, or
//! `e` at the moment of the video), the others where they are; Backspace
//! puts it back. The commands of the sync and of clip mode are in panels
//! over the video (`Panel`), opened by their buttons: the video keeps its
//! size. The profile (`video.json`) is saved next to the match.

pub(crate) mod copy;
mod files;
mod list;
mod margins;
mod montage;
mod player;
pub use player::Frame as Picture;
pub mod source;
mod strip;

use {
    crate::{
        notice::{self, Level},
        strings::Strings,
        theme::{self, Colors, SIZE_SMALL},
        ui,
        video_removal::{self, Removal},
    },
    iced::{
        Alignment, ContentFit, Element, Length,
        widget::{Row, column, container, image, row, slider, space, stack, text},
    },
    iced_runtime::image::Allocation,
    margins::{Margin, Margins},
    player::{Player, Status},
    scout4all_core::{
        settings::VideoSeconds,
        shapes::{enums::PhaseEnum, r#match::MatchEntry},
        video::{
            self, Anchor, AnchorSource, EventRef, StoredProfile, TimeEffect, VideoFile,
            VideoProfile,
        },
        video_copy::{Content, CopyError},
    },
    scout4all_keys::{BACK_KEY, KeyCombination, key},
    scout4all_mobile::{
        MatchClips, MatchSide, MobileError, Origins, Scout4All, VideoEvent,
        strip::{ClipSpan, StripClick, clip_spans},
        video::{
            Piece, Relinked, VideoStanding as Standing, VideoUser, current, event_ref, inside,
            own_ref, parse_time, pieces, standing, target, uncorrected, written,
        },
    },
    std::{
        path::{Path, PathBuf},
        sync::Arc,
        time::{Duration, Instant},
    },
};

/// The fields of the seconds of a clip before and after its action.
const BEFORE_FIELD: &str = "video-clip-before";
const AFTER_FIELD: &str = "video-clip-after";

/// How far `[` and `]` shift the sync.
const SHIFT_MS: i64 = 500;

/// The width of a panel over the video.
const PANEL_WIDTH: f32 = 380.0;

/// The field of the time of the event.
const TIME_FIELD: &str = "video-anchor-time";

/// The speeds, `-` and `+` among them.
const SPEEDS: [f32; 4] = [0.5, 1.0, 1.5, 2.0];

/// After a command, the frames of the window keep coming this long: the
/// frame asked for is decoded meanwhile.
const AWAKE: Duration = Duration::from_millis(1500);

/// A panel over the video, opened by its button: the video keeps its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    /// how the events line up with the video, by hand
    Sync,
    /// clip mode and the seconds of each clip
    Clip,
}

#[derive(Debug, Clone)]
pub enum Message {
    /// a frame of the window: the frame of the video at its time
    Tick,
    PlayPause,
    Step(bool),
    Seek(f64),
    Speed(f32),
    /// clip mode on or off
    Clip,
    /// a panel over the video opened, or closed when it's the one open
    Panel(Panel),
    /// how the match stands over the video, or not
    Overlay,
    /// the video in its own window, or back in the screen
    Detach,
    Choose,
    /// the files chosen, to add
    Chosen(Vec<PathBuf>),
    /// the file one place earlier (`true`) or later
    MoveFile(usize, bool),
    RemoveFile(usize),
    /// the file taken off deleted too, or not
    ToggleRemoved,
    /// that removal confirmed, or given up
    ConfirmRemoval,
    CancelRemoval,
    /// the files added copied into the archive, or not
    CopyAdded,
    /// the files of the match outside the archive copied into it
    CopyFiles,
    /// the copy no longer wanted
    StopCopy,
    /// the folder of the files not found to choose
    Relink,
    /// that folder: `None` when given up
    RelinkIn(Option<PathBuf>),
    /// the file shown in the file manager
    ShowFile(usize),
    /// a frame ready to be drawn at once, if it could be
    Allocated(Arc<player::Frame>, image::Handle, Option<Allocation>),
    /// an event of the list: chosen, and the video at it
    Event(usize),
    /// the event chosen tied to the moment of the video
    AnchorHere,
    /// the event chosen alone at the moment of the video
    CorrectHere,
    /// the event chosen back where the sync puts it
    Uncorrect,
    /// the sync shifted, the events later in the video when positive
    Shift(i64),
    /// back to the sync found by itself
    Automatic,
    /// the video before the first event shown, to tie it again, or not
    WholeVideo,
    /// the time of the event chosen, to write
    EditTime,
    TimeInput(String),
    TimeSubmit,
    /// the actions one after the other, or each stopping
    Sequence,
    /// the actions picked made a video, to share
    Montage,
    /// the video of the actions of the team made, as summed up
    MakeMontage,
    /// the video not made, or no longer
    StopMontage,
    /// with the actions of a team, the match after (`true`) or before
    OtherMatch(bool),
    /// the seconds of the clip before or after its action, one more (`1`)
    /// or less
    MarginStep(Margin, i32),
    /// the seconds being written
    MarginInput(Margin, String),
    /// the seconds written, done
    MarginSubmit,
    /// the strip of the clips clicked
    Strip(StripClick),
}

pub enum Outcome {
    Stay,
    Back,
    /// the files to choose (`Message::Chosen`)
    Choose,
    /// the folder of the files not found to choose (`Message::RelinkIn`)
    Relink,
    /// a new frame to allocate before showing it (`Message::Allocated`):
    /// iced draws a handle only once it's allocated, so a new handle at
    /// every frame would never be drawn
    Allocate(Arc<player::Frame>, image::Handle),
    /// the video of the actions picked to make (`start_montage`)
    Montage,
    /// the video of the actions picked made: to share, what it shows
    Share(PathBuf, String),
}

/// What of the actions picked their video can't hold, as said.
#[derive(Debug, PartialEq)]
enum Outside {
    Some(String),
    /// none in the video: nothing to make
    All(String),
}

/// How many of the actions aren't in the video, `duration_ms` long.
fn outside_count(events: &[VideoEvent], duration_ms: Option<u64>) -> usize {
    events
        .iter()
        .filter(|e| !inside(e.offset_ms, duration_ms))
        .count()
}

fn outside_said(outside: usize, count: usize, s: &Strings) -> String {
    ui::fill(s.montage_outside, &[outside.to_string(), count.to_string()])
}

fn left_out_said(left_out: &[(String, LeftOut)], s: &Strings) -> Option<String> {
    let said: Vec<String> = left_out
        .iter()
        .map(|(opponent, why)| {
            let why = match why {
                LeftOut::NoVideo => s.left_out_no_video,
                LeftOut::Unreadable => s.left_out_unreadable,
                LeftOut::NotLinedUp => s.left_out_not_lined_up,
            };
            format!("{opponent} ({why})")
        })
        .collect();
    (!said.is_empty()).then(|| ui::fill(s.montage_left_out, &[said.join(", ")]))
}

fn not_said(added: bool, files: Vec<(String, CopyError)>) -> Option<Told> {
    (!files.is_empty()).then_some(Told::NotCopied { added, files })
}

/// A file known only by where it is saved.
fn at(path: &str) -> VideoFile {
    VideoFile {
        path: path.to_string(),
        name: None,
        start: None,
        ..Default::default()
    }
}

pub(crate) fn no_space_said(needed: u64, free: u64, s: &Strings) -> String {
    let size = crate::archive_list::size;
    ui::fill(s.copy_no_space, &[size(needed), size(free)])
}

pub(crate) fn why_said(e: &CopyError, s: &Strings) -> String {
    match e {
        CopyError::NoSpace { needed, free } => no_space_said(*needed, *free, s),
        CopyError::Mismatch => s.copy_mismatch.to_string(),
        e => e.to_string(),
    }
}

fn told_said(told: &Told, s: &Strings) -> (Level, String) {
    match told {
        Told::NoSpace { needed, free } => (Level::Error, no_space_said(*needed, *free, s)),
        Told::NotCopied { added, files } => {
            let said: Vec<String> = files
                .iter()
                .map(|(name, e)| format!("{name} ({})", why_said(e, s)))
                .collect();
            let what = match added {
                true => s.not_copied_not_added,
                false => s.not_copied,
            };
            (Level::Error, ui::fill(what, &[said.join(", ")]))
        }
        Told::Originals(paths) => (
            Level::Info,
            ui::fill(s.copied_originals, &[paths.join(", ")]),
        ),
        Told::UsedBy(files) => {
            let said: Vec<String> = files
                .iter()
                .map(|(name, users)| {
                    let users: Vec<String> = users
                        .iter()
                        .map(|u| format!("{} – {} ({})", u.team, u.opponent, s.day(&u.day)))
                        .collect();
                    ui::fill(s.video_used_by, &[name.clone(), users.join(", ")])
                })
                .collect();
            (Level::Warning, said.join("\n"))
        }
        Told::NotDeleted(left) => (
            Level::Error,
            ui::fill(s.video_not_deleted, &[left.join(", ")]),
        ),
        Told::Relinked(Relinked { found, left }) => {
            let count = usize::try_from(*found).unwrap_or(usize::MAX);
            let linked = (count > 0).then(|| s.count(s.relinked_files, count));
            let not_linked =
                (!left.is_empty()).then(|| ui::fill(s.relink_left, &[left.join(", ")]));
            let level = match left.is_empty() {
                true => Level::Info,
                false => Level::Warning,
            };
            let said: Vec<String> = linked.into_iter().chain(not_linked).collect();
            (level, said.join("\n"))
        }
    }
}

/// The piece of the video of an action, after its card: what it is, who,
/// the set and the score before it, which (`n`) of how many.
fn piece(p: &Piece, n: usize, count: usize, s: &Strings) -> montage::Piece {
    let e = p.event;
    let name = ui::capitalized(&e.event.event.name);
    let title = [Some(name), e.event.event.technique.clone()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    let title = match &e.event.event.symbol {
        Some(symbol) => format!("{title}  {symbol}"),
        None => title,
    };
    let which = match p.actions {
        0 | 1 => format!("{n} / {count}"),
        more => format!("{n} / {count}  (+{})", more - 1),
    };
    let lines = e
        .event
        .event
        .player
        .as_ref()
        .map(|p| format!("{} {}", p.number, p.name))
        .into_iter()
        .chain([
            format!(
                "{} {} · {}–{}",
                s.set_n, e.set_number, p.before.0, p.before.1
            ),
            which,
        ])
        .collect();
    montage::Piece {
        from_ms: p.from_ms,
        to_ms: p.to_ms,
        card: montage::Card { title, lines },
    }
}

/// A frame of the video and its handle, to allocate.
pub type Frame = (Arc<player::Frame>, image::Handle);

/// The frame allocated, to show.
pub fn allocate(frame: Arc<player::Frame>, handle: image::Handle) -> iced::Task<Message> {
    iced_runtime::image::allocate(handle.clone())
        .map(move |allocated| Message::Allocated(frame.clone(), handle.clone(), allocated.ok()))
}

/// The frame on screen and the one it was made from.
struct Shown {
    frame: Arc<player::Frame>,
    handle: image::Handle,
    /// keeps it drawn
    _allocation: Option<Allocation>,
}

pub struct VideoScreen {
    core: Arc<Scout4All>,
    /// the folder of the data, for the settings of every archive
    dir: PathBuf,
    pub team_id: String,
    pub match_id: String,
    the_match: MatchEntry,
    /// beside the names over the video: ours, then the opponent's
    pictures: [ui::TeamPicture; 2],
    /// beside who touched in the events, by player id: only who has one
    photos: std::collections::HashMap<String, image::Handle>,
    /// the match of B: its events told by the touches (`Scout4All::
    /// origins_of_b`) the profile of A keeps them by
    of_b: Option<Origins>,
    /// none: written by a newer version, left as it is
    profile: Option<VideoProfile>,
    player: Option<Player>,
    status: Option<Status>,
    shown: Option<Shown>,
    /// the last frame asked to allocate: several at once, as allocating
    /// takes a few frames of the window
    requested: u64,
    awake_until: Instant,
    error: Option<String>,
    /// the places of the files not found, once looked for
    missing: Vec<usize>,
    /// the events of the match, at their time in the video: the ones
    /// picked, with some
    events: Vec<VideoEvent>,
    /// all of them, for how the match stands over the video
    all_events: Vec<VideoEvent>,
    selected: usize,
    /// the list to scroll to the event chosen
    scroll: bool,
    /// the event chosen follows the video: off once chosen with the keys,
    /// on again when the video is moved or played
    follow: bool,
    /// the time of the event gone to (the video a little before it): that
    /// one stays chosen until the video reaches an event after it (also
    /// when the seek lands on the frame a little before, or the position
    /// read is still the old one)
    gone_to: Option<i64>,
    /// clip mode: going to an event plays it and stops a little after
    clip: bool,
    /// where the clip playing stops
    clip_end: Option<u64>,
    /// the video in its own window (the app opens and closes it)
    detached: bool,
    /// the time of the event chosen, being written
    editing: Option<String>,
    /// the time written isn't one
    invalid_time: bool,
    /// only some actions of the match, picked in its statistics
    clips: Option<Clips>,
    /// with the actions picked, at the end of a clip the next one starts
    sequence: bool,
    /// the actions picked of a team, match after match: this one of them
    tour: Option<Tour>,
    /// the seconds of a clip before and after its action, as chosen
    margins: Margins,
    /// how far ← and → go, and how long before an event the video goes to
    /// it out of clip mode (the serve seen coming): from the settings
    seconds: VideoSeconds,
    /// the seconds of one of them being written
    margin_text: Option<(Margin, String)>,
    /// where the first event of the match is in the video, when lined up:
    /// the video before it (the warm-up) left out
    first_ms: Option<i64>,
    /// the video before the first event shown, to tie the events again
    whole: bool,
    /// the panel open over the video, if any
    panel: Option<Panel>,
    /// the video of the actions picked being made
    montage: Option<montage::Montage>,
    /// the video of the actions of the team, before making it
    summary: Option<Summary>,
    /// why the video of the actions picked wasn't made
    /// what went wrong saving or making something: the app tells it
    failed: Option<String>,
    /// the files added are copied into the archive, as last chosen
    copy_added: bool,
    copying: Option<Copying>,
    /// to know once the files changed
    told: Vec<Told>,
    /// taking off a file the archive holds: its place, and whether to
    /// delete it too
    removing: Option<(usize, Removal)>,
    /// "video not made", in the language the montage was asked in
    not_made: &'static str,
}

/// Files being copied into the archive, and what for.
struct Copying {
    job: copy::Job,
    count: usize,
    then: Then,
}

/// What to know once files were added or copied.
enum Told {
    /// not started: the disk hasn't room
    NoSpace { needed: u64, free: u64 },
    /// the ones not copied, and why; `added` when they were being added,
    /// so they aren't
    NotCopied {
        added: bool,
        files: Vec<(String, CopyError)>,
    },
    /// copied: the originals where they were
    Originals(Vec<String>),
    /// used by other matches of the archive too: a file and its matches
    UsedBy(Vec<(String, Vec<VideoUser>)>),
    /// the missing files found again in the folder chosen, and not
    Relinked(Relinked),
    /// taken off the match, but not deleted: where they are, and why
    NotDeleted(Vec<String>),
}

/// What the copies are made for.
enum Then {
    /// the files chosen, to add: the ones with `true` copied, in this order
    Add(Vec<(VideoFile, bool)>),
    /// files of the match, to point to their copies, in this order
    Replace(Vec<VideoFile>),
}

/// The matches of a team with actions picked in its statistics, each with
/// a video, and the one shown.
struct Tour {
    matches: Vec<MatchClips>,
    at: usize,
    /// the ones without a video, left out
    without_video: Vec<MatchClips>,
}

/// Why a match of the team is left out of the video of its actions.
#[derive(Debug, Clone, Copy, PartialEq)]
enum LeftOut {
    NoVideo,
    /// a file of its video not there, or not one to read
    Unreadable,
    /// the events not lined up with the video: no action in it
    NotLinedUp,
}

/// A match of the team in the video of its actions.
struct TourMatch {
    the_match: MatchEntry,
    day: String,
    files: Vec<PathBuf>,
    duration_ms: u64,
    /// all its events in its video, for the score
    all: Vec<VideoEvent>,
    picked: Vec<VideoEvent>,
}

/// The video of the actions of a team, made once seen what's in it: the
/// actions and the matches, the ones left out and why.
struct Summary {
    plan: montage::Plan,
    actions: usize,
    /// the actions of the matches in it not in their video
    outside: usize,
    left_out: Vec<(String, LeftOut)>,
}

/// The actions of the match picked in its statistics, to watch one after
/// the other.
struct Clips {
    /// what they are: the fundamental, the filters
    title: String,
    events: Vec<EventRef>,
}

impl VideoScreen {
    pub fn new(
        core: Arc<Scout4All>,
        dir: PathBuf,
        team_id: String,
        match_id: String,
        side: MatchSide,
    ) -> Result<VideoScreen, MobileError> {
        let (the_match, stored) = core.video_of(&team_id, &match_id, side)?;
        let of_b = (side == MatchSide::B)
            .then(|| core.origins_of_b(&team_id, &match_id))
            .transpose()?;
        let profile = match stored {
            StoredProfile::Missing => Some(VideoProfile::default()),
            StoredProfile::Profile(p) => Some(p),
            StoredProfile::Newer(_) => None,
        };
        let seconds = core.video_seconds();
        let pictures = team_pictures(&core, &the_match);
        let mut screen = VideoScreen {
            core,
            dir,
            team_id,
            match_id,
            the_match,
            pictures,
            photos: Default::default(),
            of_b,
            profile,
            player: None,
            status: None,
            shown: None,
            requested: 0,
            awake_until: Instant::now(),
            error: None,
            missing: vec![],
            events: vec![],
            all_events: vec![],
            selected: 0,
            scroll: false,
            follow: true,
            gone_to: None,
            clip: false,
            clip_end: None,
            detached: false,
            editing: None,
            invalid_time: false,
            clips: None,
            sequence: true,
            tour: None,
            margins: Margins::default(),
            seconds,
            margin_text: None,
            first_ms: None,
            whole: false,
            panel: None,
            montage: None,
            summary: None,
            failed: None,
            removing: None,
            copy_added: false,
            copying: None,
            told: vec![],
            not_made: "",
        };
        screen.copy_added = copy::chosen(&screen.dir);
        screen.margins = Margins::read(&screen.dir);
        // the durations of the files first: the events in them
        screen.open_player();
        screen.load_events()?;
        let players = screen.all_events.iter();
        screen.photos = crate::editors::person_photos(
            &screen.core,
            players.filter_map(|e| Some(e.event.event.player.as_ref()?.id.clone())),
        );
        screen.after_start();
        Ok(screen)
    }

    /// Only the actions picked in the statistics (`events`, `title` says
    /// what they are), in clip mode, one after the other: the first one
    /// played at once.
    pub fn with_clips(
        core: Arc<Scout4All>,
        dir: PathBuf,
        team_id: String,
        match_id: String,
        side: MatchSide,
        events: Vec<EventRef>,
        title: String,
    ) -> Result<VideoScreen, MobileError> {
        let mut screen = VideoScreen::new(core, dir, team_id, match_id, side)?;
        screen.clips = Some(Clips { title, events });
        screen.clip = true;
        screen.load_events()?;
        if let Some(first) = (0..screen.events.len()).find(|i| screen.event_target(*i).is_some()) {
            screen.go_to_event(first);
        }
        Ok(screen)
    }

    /// The actions picked in the statistics of a team, match after match
    /// (`matches`, the ones with a video watched): the first one played at
    /// once.
    pub fn with_tour(
        core: Arc<Scout4All>,
        dir: PathBuf,
        matches: Vec<MatchClips>,
        title: String,
    ) -> Result<VideoScreen, MobileError> {
        let (matches, without_video): (Vec<MatchClips>, Vec<MatchClips>) =
            matches.into_iter().partition(|m| m.has_video);
        let first = matches
            .first()
            .cloned()
            .ok_or_else(|| MobileError::Failed {
                reason: "no match with actions to watch".to_string(),
            })?;
        let mut screen = VideoScreen::with_clips(
            core,
            dir,
            first.team_id,
            first.match_id,
            first.side,
            first.events,
            title,
        )?;
        screen.tour = Some(Tour {
            matches,
            at: 0,
            without_video,
        });
        Ok(screen)
    }

    /// The match `at` of the tour in place of this one, its first action
    /// played; the mode, the speed and the own window kept.
    fn open_match(&mut self, at: usize) {
        if self.copying() {
            return;
        }
        let (Some(tour), Some(clips)) = (self.tour.take(), &self.clips) else {
            return;
        };
        let Some(m) = tour.matches.get(at).cloned() else {
            self.tour = Some(tour);
            return;
        };
        let opened = VideoScreen::with_clips(
            self.core.clone(),
            self.dir.clone(),
            m.team_id,
            m.match_id,
            m.side,
            m.events,
            clips.title.clone(),
        );
        match opened {
            Ok(mut next) => {
                next.tour = Some(Tour { at, ..tour });
                next.sequence = self.sequence;
                next.detached = self.detached;
                next.speed(self.current_speed());
                *self = next;
            }
            Err(e) => {
                self.tour = Some(tour);
                self.failed = Some(e.to_string());
            }
        }
    }

    /// The match of the tour after (or before) this one, if any.
    fn other_match(&self, after: bool) -> Option<usize> {
        let tour = self.tour.as_ref()?;
        match after {
            true => Some(tour.at + 1).filter(|i| *i < tour.matches.len()),
            false => tour.at.checked_sub(1),
        }
    }

    /// Whether only the actions picked in the statistics are shown.
    pub fn is_clips(&self) -> bool {
        self.clips.is_some()
    }

    /// The events at their time in the video, as the profile lines them up:
    /// only the ones picked, with some.
    fn load_events(&mut self) -> Result<(), MobileError> {
        let profile = self.profile.clone().unwrap_or_default();
        let durations = self.durations();
        self.events =
            self.core
                .video_events(&self.the_match, &profile, &durations, self.of_b.as_ref())?;
        self.first_ms = self.events.iter().filter_map(|e| e.offset_ms).min();
        self.all_events = self.events.clone();
        if let Some(clips) = &self.clips {
            self.events.retain(|e| clips.events.contains(&own_ref(e)));
        }
        self.selected = self.selected.min(self.events.len().saturating_sub(1));
        Ok(())
    }

    /// What the actions picked are, as the statistics named them.
    fn clips_title(&self) -> String {
        self.clips
            .as_ref()
            .map(|c| c.title.clone())
            .unwrap_or_default()
    }

    /// The video of the actions picked of this match: their pieces, each
    /// from its margin before to its margin after, the ones overlapping as
    /// one (the card of the first, the others counted), as on Android.
    fn match_plan(&self, s: &Strings) -> montage::MatchPlan {
        let picked: Vec<&VideoEvent> = self.events.iter().collect();
        let pieces = pieces(
            &picked,
            &self.all_events,
            self.margins.before_s,
            self.margins.after_s,
            self.status.as_ref().map(|st| st.duration_ms),
        );
        let count = pieces.len();
        montage::MatchPlan {
            files: self.paths(),
            pieces: pieces
                .iter()
                .enumerate()
                .map(|(i, p)| piece(p, i + 1, count, s))
                .collect(),
            board: self.board(&self.the_match, self.all_events.clone(), s),
            title: None,
        }
    }

    /// How the match stands over the video made, if shown.
    fn board(
        &self,
        the_match: &MatchEntry,
        events: Vec<VideoEvent>,
        s: &Strings,
    ) -> Option<montage::Board> {
        self.margins.overlay.then(|| montage::Board {
            team: the_match.team.name.clone(),
            opponent: the_match.opponent.clone(),
            emblems: emblems(&self.core, the_match),
            set_n: s.set_n,
            side_out: s.side_out_phase,
            break_point: s.break_phase,
            at: Box::new(move |ms| standing(&events, ms)),
        })
    }

    /// The video of the actions of each match of the team, one after the
    /// other, each after its card, the actions counted across all; the
    /// matches without a video, with its files gone or not lined up left
    /// out.
    fn tour_summary(&self, tour: &Tour, s: &Strings) -> Summary {
        let mut left_out: Vec<(String, LeftOut)> = tour
            .without_video
            .iter()
            .map(|m| (m.opponent.clone(), LeftOut::NoVideo))
            .collect();
        let mut kept = vec![];
        for m in &tour.matches {
            match self.tour_match(m) {
                Ok(t) if self.tour_pieces(&t).is_empty() => {
                    left_out.push((m.opponent.clone(), LeftOut::NotLinedUp));
                }
                Ok(t) => kept.push(t),
                Err(why) => left_out.push((m.opponent.clone(), why)),
            }
        }
        let count: usize = kept.iter().map(|t| self.tour_pieces(t).len()).sum();
        let outside = kept
            .iter()
            .map(|t| outside_count(&t.picked, Some(t.duration_ms)))
            .sum();
        let mut n = 0;
        let mut actions = 0;
        let matches = kept
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let pieces = self.tour_pieces(t);
                let of_match: usize = pieces.iter().map(|p| p.actions as usize).sum();
                actions += of_match;
                montage::MatchPlan {
                    files: t.files.clone(),
                    title: Some(montage::Card {
                        title: t.the_match.opponent.clone(),
                        lines: vec![
                            s.day(&t.day),
                            format!(
                                "{} · {}",
                                ui::fill(
                                    s.clips_match_of,
                                    &[(i + 1).to_string(), kept.len().to_string()]
                                ),
                                ui::fill(s.clips_count, &[of_match.to_string()]),
                            ),
                        ],
                    }),
                    pieces: pieces
                        .iter()
                        .map(|p| {
                            n += 1;
                            piece(p, n, count, s)
                        })
                        .collect(),
                    board: self.board(&t.the_match, t.all.clone(), s),
                }
            })
            .collect();
        Summary {
            plan: montage::Plan {
                matches,
                output: montage::output(&self.clips_title()),
            },
            actions,
            outside,
            left_out,
        }
    }

    /// The pieces of the actions picked of a match of the team.
    fn tour_pieces<'a>(&self, t: &'a TourMatch) -> Vec<Piece<'a>> {
        let picked: Vec<&VideoEvent> = t.picked.iter().collect();
        pieces(
            &picked,
            &t.all,
            self.margins.before_s,
            self.margins.after_s,
            Some(t.duration_ms),
        )
    }

    /// A match of the team: its files, all its events in its video and the
    /// ones picked; or why it's left out.
    fn tour_match(&self, m: &MatchClips) -> Result<TourMatch, LeftOut> {
        let (the_match, stored) = self
            .core
            .video_of(&m.team_id, &m.match_id, m.side)
            .map_err(|_| LeftOut::Unreadable)?;
        let of_b = (m.side == MatchSide::B)
            .then(|| self.core.origins_of_b(&m.team_id, &m.match_id))
            .transpose()
            .map_err(|_| LeftOut::Unreadable)?;
        let profile = match stored {
            StoredProfile::Profile(p) if !p.files.is_empty() => p,
            StoredProfile::Missing | StoredProfile::Profile(_) => return Err(LeftOut::NoVideo),
            StoredProfile::Newer(_) => return Err(LeftOut::Unreadable),
        };
        let files: Vec<PathBuf> = profile
            .files
            .iter()
            .map(|f| video::resolved_path(self.core.archive_folder(), &f.path))
            .collect();
        let durations = files
            .iter()
            .map(|f| source::Source::open(f).map(|s| s.duration_ms))
            .collect::<Result<Vec<u64>, String>>()
            .map_err(|_| LeftOut::Unreadable)?;
        let all = self
            .core
            .video_events(&the_match, &profile, &durations, of_b.as_ref())
            .map_err(|_| LeftOut::Unreadable)?;
        let picked = all
            .iter()
            .filter(|e| m.events.contains(&own_ref(e)))
            .cloned()
            .collect();
        Ok(TourMatch {
            duration_ms: durations.iter().sum(),
            the_match,
            day: m.day.clone(),
            files,
            all,
            picked,
        })
    }

    /// The video of the actions picked to make, when some are and it isn't
    /// being made; once summed up, made.
    fn montage_asked(&mut self) -> Outcome {
        match (&self.clips, &self.montage, &self.summary) {
            (Some(_), None, None) => Outcome::Montage,
            (Some(_), None, Some(_)) => {
                self.make_montage();
                Outcome::Stay
            }
            _ => Outcome::Stay,
        }
    }

    /// The video of the actions picked: of this match made at once on its
    /// thread; of the matches of a team summed up first (what's in, what's
    /// left out), made once asked (`make_montage`).
    pub fn start_montage(&mut self, s: &'static Strings) {
        self.not_made = s.video_not_made;
        match self.several() {
            Some(tour) => self.summary = Some(self.tour_summary(tour, s)),
            None => {
                let plan = montage::Plan {
                    matches: vec![self.match_plan(s)],
                    output: montage::output(&self.clips_title()),
                };
                self.make(plan);
            }
        }
    }

    /// The matches of a team, when the actions picked are of more than
    /// one.
    fn several(&self) -> Option<&Tour> {
        self.tour
            .as_ref()
            .filter(|t| t.matches.len() + t.without_video.len() > 1)
    }

    /// With the actions of a single match picked and its video open, what
    /// of them its video can't hold, to say before making it: how many are
    /// outside, or that all are. Of several matches said when summed up.
    fn outside_notice(&self, s: &Strings) -> Option<Outside> {
        let status = self.status.as_ref()?;
        match (&self.clips, self.several()) {
            (Some(_), None) => {
                let count = self.events.len();
                match outside_count(&self.events, Some(status.duration_ms)) {
                    0 => None,
                    n if n == count => Some(Outside::All(s.montage_none.to_string())),
                    n => Some(Outside::Some(outside_said(n, count, s))),
                }
            }
            _ => None,
        }
    }

    /// What went wrong doing something: the app tells it over the screen.
    pub fn failure(&self) -> &Option<String> {
        &self.failed
    }

    pub fn failure_mut(&mut self) -> &mut Option<String> {
        &mut self.failed
    }

    fn montage_failed(&mut self, why: String) {
        self.failed = Some(format!("{}: {why}", self.not_made));
    }

    /// The video of the actions of the team made, as summed up.
    fn make_montage(&mut self) {
        if let Some(summary) = self.summary.take() {
            self.make(summary.plan);
        }
    }

    fn make(&mut self, plan: montage::Plan) {
        if plan.matches.iter().all(|m| m.pieces.is_empty()) {
            return;
        }
        if let Err(e) = montage::prepare(&plan.output) {
            self.montage_failed(e);
            return;
        }
        self.montage = Some(montage::Montage::start(plan));
    }

    /// How the match stands at the moment of the video: from all its
    /// events, not only the ones picked.
    fn standing(&self) -> Option<Standing> {
        standing(&self.all_events, self.position())
    }

    /// Where the list goes, to keep the event chosen in sight, once the
    /// keys moved it.
    pub fn take_scroll(&mut self) -> Option<(iced::widget::Id, f32)> {
        let last = self.events.len().saturating_sub(1).max(1);
        std::mem::take(&mut self.scroll).then(|| {
            (
                iced::widget::Id::new(list::LIST),
                self.selected as f32 / last as f32,
            )
        })
    }

    fn select(&mut self, i: usize) {
        self.selected = i.min(self.events.len().saturating_sub(1));
        self.scroll = true;
    }

    /// Where the video goes for the event: a little before it, not before
    /// the start; none when not lined up.
    fn event_target(&self, i: usize) -> Option<u64> {
        self.events.get(i).and_then(|e| target(e, self.lead_ms()))
    }

    /// How long before an event the video goes to it: in clip mode (always
    /// with the actions picked), the seconds chosen.
    fn lead_ms(&self) -> i64 {
        match self.clip || self.clips.is_some() {
            true => i64::from(self.margins.before_s) * 1000,
            false => self.seconds.lead_ms(),
        }
    }

    /// In clip mode, how long after the event gone to the video stops.
    fn after_ms(&self) -> u64 {
        u64::from(self.margins.after_s) * 1000
    }

    /// The seconds before or after the actions at `seconds`, saved.
    fn set_margin(&mut self, margin: Margin, seconds: u32) {
        self.margins = self.margins.with(margin, seconds);
        if let Err(e) = self.margins.write(&self.dir) {
            self.failed = Some(e);
        }
    }

    /// How the match stands over the video, or not: kept for the next
    /// time.
    fn toggle_overlay(&mut self) {
        self.margins.overlay = !self.margins.overlay;
        if let Err(e) = self.margins.write(&self.dir) {
            self.failed = Some(e);
        }
    }

    fn step_margin(&mut self, margin: Margin, by: i32) {
        self.margin_text = None;
        let seconds = self.margins.get(margin).saturating_add_signed(by);
        self.set_margin(margin, seconds);
    }

    /// The seconds written: kept while they're a number (empty: being
    /// written), the field showing them.
    fn write_margin(&mut self, margin: Margin, text: String) {
        let digits: String = text.chars().filter(char::is_ascii_digit).take(2).collect();
        if let Ok(seconds) = digits.parse::<u32>() {
            self.set_margin(margin, seconds);
        }
        self.margin_text = Some((margin, digits));
    }

    /// The event being seen chosen, the list after it, while following.
    /// The event seen is the last whose time the video reached: at its time,
    /// not before (going to it, the video starts a little before).
    fn follow_video(&mut self, position_ms: u64) {
        let seen = current(&self.events, position_ms, 0);
        let offset = |i: usize| self.events.get(i).and_then(|e| e.offset_ms);
        let past = |i: usize, gone: i64| offset(i).is_some_and(|t| t > gone);
        let seen = match (self.gone_to, seen) {
            (Some(gone), Some(i)) if past(i, gone) => {
                self.gone_to = None;
                Some(i)
            }
            (Some(_), _) => None,
            (None, seen) => seen,
        };
        // the one chosen at the same time as the one seen stays
        let same_time = seen.is_some_and(|i| offset(i) == offset(self.selected));
        match (self.follow && !same_time, seen) {
            (true, Some(i)) if i != self.selected => {
                self.selected = i;
                self.scroll = true;
            }
            _ => {}
        }
    }

    /// The field the keys go to, while the time is written.
    pub fn focus_id(&self) -> Option<iced::widget::Id> {
        match (&self.editing, &self.margin_text) {
            (Some(_), _) => Some(iced::widget::Id::new(TIME_FIELD)),
            (None, Some((Margin::Before, _))) => Some(iced::widget::Id::new(BEFORE_FIELD)),
            (None, Some((Margin::After, _))) => Some(iced::widget::Id::new(AFTER_FIELD)),
            (None, None) => None,
        }
    }

    /// The event of the list tied to the video, if any.
    fn anchored(&self) -> Option<EventRef> {
        self.profile
            .as_ref()
            .and_then(|p| p.anchor.as_ref())
            .and_then(|a| a.event)
    }

    /// The profile changed saved: the events lined up again.
    fn save_profile(&mut self, change: impl FnOnce(&VideoProfile) -> VideoProfile) {
        let Some(profile) = &self.profile else {
            return;
        };
        let profile = change(profile);
        match self
            .core
            .save_video_of(&self.team_id, &self.the_match, &profile)
        {
            Ok(()) => {
                self.profile = Some(profile);
                if let Err(e) = self.load_events() {
                    self.failed = Some(e.to_string());
                }
            }
            Err(e) => self.failed = Some(e.to_string()),
        }
    }

    /// The profile changed for the event chosen, saved.
    fn save_for_event(&mut self, change: impl FnOnce(&VideoProfile, &VideoEvent) -> VideoProfile) {
        if let Some(e) = self.events.get(self.selected).cloned() {
            self.save_profile(|profile| change(profile, &e));
        }
    }

    /// The video tied to the event chosen at `ms`: all of them move.
    fn anchor_event(&mut self, ms: u64) {
        self.save_for_event(|profile, e| profile.tied_to(event_ref(e), e.timestamp, millis(ms)));
        self.whole = false;
    }

    /// The event chosen alone at `ms`, the others where they are.
    fn correct_event(&mut self, ms: u64) {
        self.save_for_event(|profile, e| match uncorrected(e) {
            Some(placed) => profile.corrected(event_ref(e), millis(ms) - placed),
            None => profile.clone(),
        });
    }

    /// The event chosen back where the sync puts it.
    fn uncorrect_event(&mut self) {
        self.save_for_event(|profile, e| profile.corrected(event_ref(e), 0));
    }

    /// What a time for the event chosen does: it alone once the events
    /// line up, the video tied to it while they don't; none without events.
    fn time_effect(&self) -> Option<TimeEffect> {
        self.events.get(self.selected)?;
        Some(TimeEffect::of(self.chosen_placed()))
    }

    /// Where the sync puts the event chosen, its correction aside: none
    /// while the events don't line up.
    fn chosen_placed(&self) -> Option<i64> {
        self.events.get(self.selected).and_then(uncorrected)
    }

    /// How far the event chosen was put from where the sync puts it.
    fn chosen_correction(&self) -> Option<i64> {
        self.events.get(self.selected).and_then(|e| e.corrected_ms)
    }

    /// Back to the sync found by itself: no anchor, no correction.
    fn automatic(&mut self) {
        self.save_profile(VideoProfile::automatic);
        self.after_start();
    }

    /// All the events shifted by `ms` in the video: the sync found by
    /// itself becomes the user's.
    fn shift(&mut self, ms: i64) {
        let current = self
            .profile
            .as_ref()
            .and_then(|p| video::anchor(p, &self.the_match));
        if let Some(anchor) = current {
            self.save_profile(|profile| VideoProfile {
                anchor: Some(Anchor {
                    offset_ms: anchor.offset_ms + ms,
                    ..anchor
                }),
                ..profile.clone()
            });
        }
    }

    /// Writing the time of the event chosen: where it is now, or where the
    /// video is.
    fn edit_time(&mut self) {
        let now = self
            .events
            .get(self.selected)
            .and_then(|e| e.offset_ms)
            .filter(|ms| *ms >= 0)
            .map(i64::unsigned_abs)
            .unwrap_or_else(|| self.position());
        if !self.events.is_empty() {
            self.editing = Some(written(now));
        }
    }

    fn submit_time(&mut self) {
        match self.editing.as_deref().map(parse_time) {
            Some(Some(ms)) => {
                self.editing = None;
                self.invalid_time = false;
                self.save_for_event(|profile, e| {
                    profile.with_time(event_ref(e), e.timestamp, uncorrected(e), millis(ms))
                });
                self.whole = false;
                self.go_to_event(self.selected);
            }
            Some(None) => self.invalid_time = true,
            None => {}
        }
    }

    fn go_to_event(&mut self, i: usize) {
        self.selected = i.min(self.events.len().saturating_sub(1));
        if let Some(ms) = self.event_target(self.selected) {
            self.seek(ms);
            self.gone_to = self.events.get(self.selected).and_then(|e| e.offset_ms);
            self.play_clip();
        }
    }

    /// In clip mode, the event gone to played up to a little after it.
    fn play_clip(&mut self) {
        let end = self
            .events
            .get(self.selected)
            .and_then(|e| e.offset_ms)
            .map(|ms| ms.max(0).unsigned_abs() + self.after_ms());
        if let (true, Some(end)) = (self.clip, end) {
            self.clip_end = Some(end);
            if let Some(player) = &self.player {
                player.play();
            }
        }
    }

    /// Whether the clip playing is over at `position_ms`: then no more
    /// clip, the video to stop.
    fn clip_over(&mut self, position_ms: u64) -> bool {
        match self.clip_end {
            Some(end) if position_ms >= end => {
                self.clip_end = None;
                true
            }
            _ => false,
        }
    }

    /// The video at `position_ms`: the event seen chosen; the clip over,
    /// the next one played (in sequence) or the video stopped.
    /// With the actions picked, the one whose clip is playing stays chosen
    /// (the next one may start before it ends): the next one is the one
    /// after it.
    fn reached(&mut self, position_ms: u64) {
        let playing = self.clips.is_some() && self.clip_end.is_some();
        match (self.clip_over(position_ms), playing) {
            (true, _) => match (self.next_clip(), self.next_match()) {
                (Some(next), _) => self.go_to_event(next),
                (None, Some(at)) => self.open_match(at),
                (None, None) => {
                    if let Some(player) = &self.player {
                        player.pause();
                    }
                }
            },
            (false, true) => {}
            (false, false) => self.follow_video(position_ms),
        }
    }

    /// With the actions of a team in sequence, the match after this one
    /// when its last action is over.
    fn next_match(&self) -> Option<usize> {
        match self.sequence {
            true => self.other_match(true),
            false => None,
        }
    }

    /// The action after the one chosen, in the video, to play at the end
    /// of its clip: only with the actions picked, in sequence. The ones at
    /// the same time as it skipped, the clip already seen (DataVolley gives
    /// the touches of a rally the same second of the video).
    fn next_clip(&self) -> Option<usize> {
        let duration = self.status.as_ref().map(|st| st.duration_ms);
        let seen = self.event_target(self.selected);
        match (self.clips.is_some(), self.sequence) {
            (true, true) => (self.selected + 1..self.events.len()).find(|i| {
                self.events
                    .get(*i)
                    .is_some_and(|e| inside(e.offset_ms, duration) && self.event_target(*i) != seen)
            }),
            _ => None,
        }
    }

    /// Whether the video wants its own window.
    pub fn detached(&self) -> bool {
        self.detached
    }

    /// Its window closed: the video back in the screen.
    pub fn attach(&mut self) {
        self.detached = false;
    }

    fn toggle_panel(&mut self, panel: Panel) {
        self.panel = match self.panel {
            Some(open) if open == panel => None,
            _ => Some(panel),
        };
        self.editing = None;
        self.invalid_time = false;
        self.margin_text = None;
    }

    fn toggle_clip(&mut self) {
        self.clip = !self.clip;
        self.clip_end = None;
    }

    pub fn title(&self, s: &Strings) -> String {
        format!("{} – {}", s.video, self.the_match.opponent)
    }

    /// Of each file, once read by the player.
    fn durations(&self) -> Vec<u64> {
        self.player
            .as_ref()
            .map(|p| p.durations_ms().to_vec())
            .unwrap_or_default()
    }

    fn paths(&self) -> Vec<PathBuf> {
        self.profile
            .iter()
            .flat_map(|p| &p.files)
            .map(|f| video::resolved_path(self.core.archive_folder(), &f.path))
            .collect()
    }

    /// The player of the files of the profile, if they're there.
    fn open_player(&mut self) {
        self.player = None;
        self.status = None;
        self.shown = None;
        self.requested = 0;
        self.error = None;
        let paths = self.paths();
        self.missing = paths
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.is_file())
            .map(|(i, _)| i)
            .collect();
        if paths.is_empty() || !self.missing.is_empty() {
            return;
        }
        match Player::open(&paths) {
            Ok(player) => {
                self.player = Some(player);
                self.wake();
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// The file at `i` in the file manager; gone meanwhile, looked for
    /// again and said.
    fn show_file(&mut self, i: usize) {
        match self.paths().get(i) {
            Some(path) if path.is_file() => {
                self.failed = crate::file_manager::show(path).err().map(|e| e.to_string());
            }
            Some(_) => self.open_player(),
            None => {}
        }
    }

    /// Whether the frames of the window are wanted: playing, or a frame on
    /// its way.
    pub fn awake(&self) -> bool {
        self.montage.is_some()
            || self.copying()
            || self.player.is_some()
                && (self.status.as_ref().is_some_and(|s| s.playing)
                    || Instant::now() < self.awake_until)
    }

    fn wake(&mut self) {
        self.awake_until = Instant::now() + AWAKE;
    }

    /// Whether the video is playing: the disk is read for it.
    pub fn playing(&self) -> bool {
        self.player.is_some() && self.status.as_ref().is_some_and(|s| s.playing)
    }

    /// Whether files are being copied into the archive: the screen isn't
    /// left, nor the files changed.
    pub fn copying(&self) -> bool {
        self.copying.is_some()
    }

    /// Said when asked to leave while copying.
    pub fn refuse_leaving(&mut self, s: &Strings) {
        self.failed = Some(s.copy_in_progress.to_string());
    }

    /// The frame of the player, to allocate once it's a new one.
    fn tick(&mut self) -> Outcome {
        self.copied();
        if let Some(made) = self.montage.as_ref().and_then(|m| m.progress().result) {
            self.montage = None;
            match made {
                Ok(path) => return Outcome::Share(path, self.clips_title()),
                Err(e) => self.montage_failed(e),
            }
        }
        self.status = self.player.as_ref().and_then(Player::status);
        if let Some(position) = self.status.as_ref().map(|s| s.position_ms) {
            self.reached(position);
        }
        match self.status.as_ref().and_then(|s| s.frame.clone()) {
            Some(frame) if frame.serial > self.requested => {
                self.requested = frame.serial;
                let handle =
                    image::Handle::from_rgba(frame.width, frame.height, frame.rgba.clone());
                Outcome::Allocate(frame, handle)
            }
            _ => Outcome::Stay,
        }
    }

    /// A frame allocated: on screen, unless a newer one is already.
    fn allocated(
        &mut self,
        frame: Arc<player::Frame>,
        handle: image::Handle,
        allocation: Option<Allocation>,
    ) {
        let newer = self
            .shown
            .as_ref()
            .is_none_or(|shown| shown.frame.serial < frame.serial);
        if newer {
            self.shown = Some(Shown {
                frame,
                handle,
                _allocation: allocation,
            });
        }
    }

    fn position(&self) -> u64 {
        self.status.as_ref().map_or(0, |s| s.position_ms)
    }

    fn play_pause(&mut self) {
        self.follow = true;
        if let Some(player) = &self.player {
            match self.status.as_ref().is_some_and(|s| s.playing) {
                true => player.pause(),
                false => player.play(),
            }
        }
        self.wake();
    }

    fn step(&mut self, forward: bool) {
        let step = self.seconds.step_ms();
        let to = match forward {
            true => self.position() + step,
            false => self.position().saturating_sub(step),
        };
        self.seek(to);
    }

    /// Where the video starts: a little before the first event of the
    /// match once lined up (the warm-up left out), unless the whole video
    /// is asked for, to tie the events again.
    fn start_ms(&self) -> u64 {
        match (self.whole, self.first_ms) {
            (false, Some(first)) => (first - self.lead_ms()).max(0).unsigned_abs(),
            _ => 0,
        }
    }

    /// The video before its start taken to it.
    fn after_start(&mut self) {
        let start = self.start_ms();
        if self.player.is_some() && self.position() < start {
            self.seek(start);
        }
    }

    fn seek(&mut self, ms: u64) {
        let ms = ms.max(self.start_ms());
        self.follow = true;
        self.gone_to = None;
        // moved by hand: no clip to stop at
        self.clip_end = None;
        if let Some(player) = &self.player {
            player.seek(ms);
        }
        // the bar follows at once
        if let Some(status) = &mut self.status {
            status.position_ms = ms.min(status.duration_ms);
        }
        self.wake();
    }

    fn speed(&mut self, speed: f32) {
        if let Some(player) = &self.player {
            player.speed(speed);
        }
        self.wake();
    }

    fn current_speed(&self) -> f32 {
        self.status.as_ref().map_or(1.0, |s| s.speed)
    }

    /// The next speed, or the one before: none past the ends.
    fn next_speed(&self, faster: bool) -> Option<f32> {
        let current = self.current_speed();
        match faster {
            true => SPEEDS.iter().find(|s| **s > current + 0.01).copied(),
            false => SPEEDS.iter().rev().find(|s| **s < current - 0.01).copied(),
        }
    }

    /// The paths saved changed meanwhile (the videos collected into the
    /// archive): read again, from where it was.
    pub fn reread(&mut self) {
        let side = match self.of_b {
            Some(_) => MatchSide::B,
            None => MatchSide::A,
        };
        match self.core.video_of(&self.team_id, &self.match_id, side) {
            Ok((_, StoredProfile::Profile(profile))) => {
                let at = self.position();
                self.profile = Some(profile);
                self.open_player();
                if let Err(e) = self.load_events() {
                    self.failed = Some(e.to_string());
                }
                self.seek(at);
            }
            Ok(_) => {}
            Err(e) => self.failed = Some(e.to_string()),
        }
    }

    /// The files saved in place of the ones there: played, the events
    /// lined up with them.
    /// Whether the files were saved.
    fn save_files(&mut self, files: Vec<VideoFile>) -> bool {
        let Some(profile) = &self.profile else {
            return false;
        };
        let profile = VideoProfile {
            files,
            ..profile.clone()
        };
        match self
            .core
            .save_video_of(&self.team_id, &self.the_match, &profile)
        {
            Ok(()) => {
                self.profile = Some(profile);
                self.open_player();
                if let Err(e) = self.load_events() {
                    self.failed = Some(e.to_string());
                }
                self.after_start();
                true
            }
            Err(e) => {
                self.failed = Some(e.to_string());
                false
            }
        }
    }

    /// The file at `i` asked to go: one the archive holds would stay there
    /// unseen, so whether to delete it too is asked; of one outside only
    /// the link goes, at once.
    fn remove_asked(&mut self, i: usize) {
        self.told.clear();
        let side = match self.of_b {
            Some(_) => MatchSide::B,
            None => MatchSide::A,
        };
        let removable = self
            .core
            .clone()
            .video_review(self.team_id.clone(), self.match_id.clone(), side, None)
            .and_then(|review| review.removable_file(u32::try_from(i).unwrap_or(u32::MAX)));
        match removable.map(|file| Removal::of(file.into_iter().collect())) {
            Ok(removal) if removal.files.is_empty() => {
                self.remove_file(i);
            }
            Ok(removal) => {
                if self.player.is_some() && self.status.as_ref().is_some_and(|s| s.playing) {
                    self.play_pause();
                }
                self.removing = Some((i, removal));
            }
            Err(e) => self.failed = Some(e.to_string()),
        }
    }

    /// Whether the file at `i` is off the match.
    fn remove_file(&mut self, i: usize) -> bool {
        let mut files = self.files();
        if i >= files.len() {
            return false;
        }
        files.remove(i);
        self.save_files(files)
    }

    /// The removal confirmed: the file off the match, then deleted when
    /// asked and warned a second time.
    fn confirm_removal(&mut self) {
        let Some((i, removal)) = &mut self.removing else {
            return;
        };
        let i = *i;
        let Some(doomed) = removal.confirm() else {
            return;
        };
        self.removing = None;
        if self.remove_file(i) {
            let left = video_removal::delete(doomed);
            if !left.is_empty() {
                self.told.push(Told::NotDeleted(left));
            }
        }
    }

    fn toggle_removed(&mut self) {
        if let Some((_, removal)) = &mut self.removing {
            removal.toggle();
        }
    }

    /// The keys of the question on the file taken off.
    fn removal_key(&mut self, ck: KeyCombination) -> Outcome {
        match ck {
            k if k == key!(enter) => self.confirm_removal(),
            k if k == key!(v) => self.toggle_removed(),
            k if k == BACK_KEY => self.removing = None,
            _ => {}
        }
        Outcome::Stay
    }

    fn files(&self) -> Vec<VideoFile> {
        self.profile
            .as_ref()
            .map(|p| p.files.clone())
            .unwrap_or_default()
    }

    /// The files chosen, with when each starts from its name: added at
    /// once, or after their copies into the archive when asked for.
    fn chosen(&mut self, paths: &[PathBuf]) {
        let offset = *self.the_match.date.offset();
        let archive = self.core.archive_folder();
        let there = self.files();
        let new: Vec<(VideoFile, bool)> = paths
            .iter()
            .map(|path| {
                let stored = video::stored_path(archive, path);
                // the ones there already skipped, the archive's not copied
                let copy = self.copy_added
                    && !video::in_archive(archive, &stored)
                    && !there.iter().any(|f| f.path == stored);
                let file = VideoFile {
                    // a copy may be saved under another name
                    name: path
                        .file_name()
                        .filter(|_| copy)
                        .map(|n| n.to_string_lossy().into_owned()),
                    path: stored,
                    start: video::start_from_name(path, offset),
                    size: path.metadata().ok().map(|m| m.len()),
                    ..Default::default()
                };
                (file, copy)
            })
            .collect();
        let wanted: Vec<copy::Wanted> = new
            .iter()
            .filter(|(_, copy)| *copy)
            .map(|(file, _)| self.wanted(file))
            .collect();
        match wanted.is_empty() {
            true => self.add(new.into_iter().map(|(file, _)| file).collect(), vec![]),
            false => self.start_copy(wanted, Then::Add(new)),
        }
    }

    fn wanted(&self, file: &VideoFile) -> copy::Wanted {
        copy::Wanted {
            source: video::resolved_path(self.core.archive_folder(), &file.path),
            name: files::name(file),
        }
    }

    /// The files of the match to copy: outside the archive, and there.
    fn outside_archive(&self) -> Vec<VideoFile> {
        let archive = self.core.archive_folder();
        self.files()
            .into_iter()
            .filter(|f| {
                !video::in_archive(archive, &f.path)
                    && video::resolved_path(archive, &f.path).is_file()
            })
            .collect()
    }

    fn copy_files(&mut self) {
        let outside = self.outside_archive();
        let wanted: Vec<copy::Wanted> = outside.iter().map(|f| self.wanted(f)).collect();
        if !wanted.is_empty() {
            self.start_copy(wanted, Then::Replace(outside));
        }
    }

    /// The copies started, unless the disk hasn't room for all of them.
    fn start_copy(&mut self, wanted: Vec<copy::Wanted>, then: Then) {
        let needed = copy::needed(&self.core, &wanted);
        match crate::live::space::free(self.core.archive_folder()) {
            Some(free) if needed > free => self.told = vec![Told::NoSpace { needed, free }],
            _ => {
                self.copying = Some(Copying {
                    count: wanted.len(),
                    job: copy::Job::start(self.core.clone(), wanted),
                    then,
                });
            }
        }
    }

    /// Once the copies are over (or cancelled), the files pointing to the
    /// ones made.
    fn copied(&mut self) {
        let Some(done) = self.copying.as_ref().and_then(|c| c.job.done()) else {
            return;
        };
        let Some(copying) = self.copying.take() else {
            return;
        };
        let mut done = done.into_iter();
        let mut not_copied = vec![];
        match copying.then {
            Then::Add(new) => {
                let mut originals = vec![];
                let mut added: Vec<VideoFile> = vec![];
                for (file, copy) in new {
                    let file = match copy {
                        false => Some(file),
                        true => match done.next() {
                            Some(Ok((path, content))) => {
                                originals.push(file.path.clone());
                                // what the original is, read to copy it
                                Some(VideoFile {
                                    path,
                                    size: Some(content.size),
                                    sha256: Some(content.digest),
                                    ..file
                                })
                            }
                            Some(Err(e)) => {
                                not_copied.push((files::name(&file), e));
                                None
                            }
                            // cancelled before it
                            None => None,
                        },
                    };
                    // two of the same content: one copy, added once
                    added.extend(file.filter(|f| !added.iter().any(|a| a.path == f.path)));
                }
                self.add(added, originals);
                self.told.extend(not_said(true, not_copied));
            }
            Then::Replace(replaced) => {
                let mut copies = vec![];
                for file in replaced {
                    match done.next() {
                        Some(Ok((path, content))) => copies.push((file, path, content)),
                        Some(Err(e)) => not_copied.push((files::name(&file), e)),
                        None => {}
                    }
                }
                self.replace(&copies);
                self.told.extend(not_said(false, not_copied));
            }
        }
    }

    /// The files added, and said which are used by other matches too:
    /// under the path saved or, copied, the one of their `originals`.
    fn add(&mut self, new: Vec<VideoFile>, originals: Vec<String>) {
        self.told.clear();
        if new.is_empty() {
            return;
        }
        let names: Vec<(String, String)> = new
            .iter()
            .map(|f| (f.path.clone(), files::name(f)))
            .collect();
        let paths = names.iter().map(|(p, _)| p.clone()).chain(originals);
        let shared = self
            .core
            .shared_videos(self.the_match.id.clone(), paths.collect());
        let files = files::added(&self.files(), new);
        self.save_files(files);
        match shared {
            Ok(shared) if !shared.is_empty() => {
                let used = shared.into_iter().map(|v| {
                    let name = names
                        .iter()
                        .find(|(path, _)| *path == v.path)
                        .map_or_else(|| files::name(&at(&v.path)), |(_, name)| name.clone());
                    (name, v.users)
                });
                self.told.push(Told::UsedBy(used.collect()));
            }
            Ok(_) => {}
            Err(e) => self.failed = Some(e.to_string()),
        }
    }

    /// The files of the match pointing to their copies from now on: the
    /// same videos, so the player goes on where it is.
    fn replace(&mut self, copies: &[(VideoFile, String, Content)]) {
        self.told.clear();
        let Some(profile) = &self.profile else {
            return;
        };
        if copies.is_empty() {
            return;
        }
        let files = profile
            .files
            .iter()
            .map(
                |f| match copies.iter().find(|(old, ..)| old.path == f.path) {
                    Some((_, copy, content)) => VideoFile {
                        name: Some(files::name(f)),
                        path: copy.clone(),
                        // the same video: what is known of it kept, what the copy read otherwise
                        size: f.size.or(Some(content.size)),
                        sha256: f.sha256.clone().or_else(|| Some(content.digest.clone())),
                        ..f.clone()
                    },
                    None => f.clone(),
                },
            )
            .collect();
        let profile = VideoProfile {
            files,
            ..profile.clone()
        };
        match self
            .core
            .save_video_of(&self.team_id, &self.the_match, &profile)
        {
            Ok(()) => {
                self.profile = Some(profile);
                let archive = self.core.archive_folder();
                let originals = copies.iter().map(|(old, ..)| {
                    video::resolved_path(archive, &old.path)
                        .display()
                        .to_string()
                });
                self.told.push(Told::Originals(originals.collect()));
            }
            Err(e) => self.failed = Some(e.to_string()),
        }
    }

    fn toggle_copy_added(&mut self) {
        self.copy_added = !self.copy_added;
        if let Err(e) = copy::choose(&self.dir, self.copy_added) {
            self.failed = Some(e);
        }
    }

    pub fn update(&mut self, message: Message) -> Outcome {
        match message {
            // the question on a file taken off answered before anything
            Message::Chosen(_)
            | Message::MoveFile(..)
            | Message::RemoveFile(_)
            | Message::PlayPause
            | Message::OtherMatch(_)
                if self.removing.is_some() => {}
            Message::Tick => return self.tick(),
            Message::Allocated(frame, handle, allocation) => {
                self.allocated(frame, handle, allocation)
            }
            Message::PlayPause => self.play_pause(),
            Message::Step(forward) => self.step(forward),
            Message::Seek(ms) => self.seek(ms.max(0.0) as u64),
            Message::Speed(speed) => self.speed(speed),
            Message::Clip => self.toggle_clip(),
            Message::Panel(panel) => self.toggle_panel(panel),
            Message::Overlay => self.toggle_overlay(),
            Message::Detach => self.detached = !self.detached,
            Message::Choose => return self.choose(),
            // the files being copied left as they are meanwhile
            Message::Chosen(_) | Message::MoveFile(..) | Message::RemoveFile(_)
                if self.copying() => {}
            Message::Chosen(paths) if paths.is_empty() => {}
            Message::Chosen(paths) => self.chosen(&paths),
            Message::MoveFile(i, earlier) => {
                self.told.clear();
                let files = files::moved(&self.files(), i, earlier);
                self.save_files(files);
            }
            Message::RemoveFile(i) => self.remove_asked(i),
            Message::ToggleRemoved => self.toggle_removed(),
            Message::ConfirmRemoval => self.confirm_removal(),
            Message::CancelRemoval => self.removing = None,
            Message::CopyAdded => self.toggle_copy_added(),
            Message::CopyFiles if !self.copying() => self.copy_files(),
            Message::CopyFiles => {}
            Message::StopCopy => {
                if let Some(copying) = &self.copying {
                    copying.job.cancel();
                }
            }
            Message::ShowFile(i) => self.show_file(i),
            Message::Relink => return self.relink_asked(),
            Message::RelinkIn(Some(folder)) if !self.copying() => self.relink_in(&folder),
            Message::RelinkIn(_) => {}
            Message::Event(i) => self.go_to_event(i),
            Message::AnchorHere => self.anchor_event(self.position()),
            Message::CorrectHere => self.correct_event(self.position()),
            Message::Uncorrect => self.uncorrect_event(),
            Message::Shift(ms) => self.shift(ms),
            Message::Automatic => self.automatic(),
            Message::WholeVideo => {
                self.whole = !self.whole;
                self.after_start();
            }
            Message::EditTime => self.edit_time(),
            Message::TimeInput(text) => {
                self.invalid_time = false;
                self.editing = Some(text);
            }
            Message::TimeSubmit => self.submit_time(),
            Message::Sequence => self.sequence = !self.sequence,
            Message::Montage => return self.montage_asked(),
            Message::MakeMontage => self.make_montage(),
            Message::StopMontage => {
                self.montage = None;
                self.summary = None;
            }
            Message::OtherMatch(after) => {
                if let Some(at) = self.other_match(after) {
                    self.open_match(at);
                }
            }
            Message::MarginStep(margin, by) => self.step_margin(margin, by),
            Message::MarginInput(margin, text) => self.write_margin(margin, text),
            Message::MarginSubmit => self.margin_text = None,
            Message::Strip(StripClick::Clip { event }) => self.go_to_event(event as usize),
            Message::Strip(StripClick::At { ms }) => self.seek(ms),
        }
        Outcome::Stay
    }

    fn choose(&self) -> Outcome {
        match (&self.profile, self.copying()) {
            (Some(_), false) => Outcome::Choose,
            _ => Outcome::Stay,
        }
    }

    /// Whether there are files not found to look for.
    fn can_relink(&self) -> bool {
        self.profile.is_some() && !self.missing.is_empty() && !self.copying()
    }

    fn relink_asked(&self) -> Outcome {
        match self.can_relink() {
            true => Outcome::Relink,
            false => Outcome::Stay,
        }
    }

    /// The files of this match not found looked for by name in `folder`
    /// (`VideoReview::relink_in`), then played from where they are.
    fn relink_in(&mut self, folder: &Path) {
        self.told.clear();
        let side = match self.of_b {
            Some(_) => MatchSide::B,
            None => MatchSide::A,
        };
        let relinked = self
            .core
            .clone()
            .video_review(self.team_id.clone(), self.match_id.clone(), side, None)
            .and_then(|review| review.relink_in(folder));
        match relinked {
            Ok(relinked) => {
                if relinked.found > 0 {
                    self.reread();
                    self.after_start();
                }
                self.told.push(Told::Relinked(relinked));
            }
            Err(e) => self.failed = Some(e.to_string()),
        }
    }

    pub fn key(&mut self, ck: KeyCombination) -> Outcome {
        if self.removing.is_some() {
            return self.removal_key(ck);
        }
        // the seconds being written take the keys; Esc leaves them
        if self.margin_text.is_some() {
            if ck == BACK_KEY {
                self.margin_text = None;
            }
            return Outcome::Stay;
        }
        // the time being written takes the keys; Esc leaves it
        if self.editing.is_some() {
            if ck == BACK_KEY {
                self.editing = None;
                self.invalid_time = false;
            }
            return Outcome::Stay;
        }
        match (ck, self.panel) {
            (k, Some(_)) if k == BACK_KEY => {
                self.panel = None;
                return Outcome::Stay;
            }
            _ => {}
        }
        match ck {
            k if k == BACK_KEY => return Outcome::Back,
            k if k == key!(space) => self.play_pause(),
            k if k == key!(left) => self.step(false),
            k if k == key!(right) => self.step(true),
            k if k == key!('-') => {
                if let Some(speed) = self.next_speed(false) {
                    self.speed(speed);
                }
            }
            k if k == key!('+') || k == key!('=') => {
                if let Some(speed) = self.next_speed(true) {
                    self.speed(speed);
                }
            }
            k if k == key!(c) => return self.choose(),
            k if k == key!(up) => {
                self.follow = false;
                self.select(self.selected.saturating_sub(1));
            }
            k if k == key!(down) => {
                self.follow = false;
                self.select(self.selected + 1);
            }
            k if k == key!(enter) => self.go_to_event(self.selected),
            k if k == key!(a) => self.anchor_event(self.position()),
            k if k == key!(t) => {
                self.edit_time();
                if self.editing.is_some() {
                    self.panel = Some(Panel::Sync);
                }
            }
            k if k == key!('[') => self.shift(-SHIFT_MS),
            k if k == key!(']') => self.shift(SHIFT_MS),
            k if k == key!(r) => self.automatic(),
            k if k == key!(e) && self.chosen_placed().is_some() => {
                self.correct_event(self.position());
            }
            k if (k == key!(backspace) || k == key!(delete))
                && self.chosen_correction().is_some() =>
            {
                self.uncorrect_event();
            }
            k if k == key!(k) => self.toggle_clip(),
            k if k == key!(i) => self.toggle_overlay(),
            k if k == key!(w) => self.detached = !self.detached,
            k if k == key!(s) && self.clips.is_some() => self.sequence = !self.sequence,
            k if k == key!(x) => return self.montage_asked(),
            k if k == key!(pageup) || k == key!(pagedown) => {
                if let Some(at) = self.other_match(k == key!(pagedown)) {
                    self.open_match(at);
                }
            }
            _ => {}
        }
        Outcome::Stay
    }

    /// The keys, the short way: the ones with a button of their own on
    /// screen (the speed `-` `+`, the file `c` once chosen, `r`, `e` and
    /// Backspace, said in the tips of their buttons) left out,
    /// for the bar to fit.
    pub fn hints(&self, s: &Strings) -> Vec<(String, String)> {
        if let Some((_, removal)) = &self.removing {
            let yes = match removal.warned {
                true => s.video_delete_yes,
                false => video_removal::file_yes(removal, s),
            };
            return video_removal::hints(removal, s)
                .into_iter()
                .map(|(key, what)| match key.as_str() {
                    "Enter" => (key, yes.to_string()),
                    _ => (key, what),
                })
                .collect();
        }
        if self.margin_text.is_some() {
            return vec![
                ("0–9".to_string(), s.clip_margins_explained.to_string()),
                ("Esc".to_string(), s.back.to_string()),
            ];
        }
        if self.editing.is_some() {
            return vec![
                ("Enter".to_string(), s.anchor_time.to_string()),
                ("Esc".to_string(), s.back.to_string()),
            ];
        }
        let hint = |key: &str, what: String| (key.to_string(), what);
        let playing = match self.player {
            Some(_) => vec![
                hint(s.space, format!("{} / {}", s.play, s.pause)),
                hint("← →", format!("±{} s", self.seconds.step_s)),
            ],
            None => vec![hint("c", s.choose_video.to_string())],
        };
        let events = match (self.events.is_empty(), &self.player) {
            (true, _) => vec![],
            (false, None) => vec![hint("↑ ↓ Enter", s.go_to_event.to_string())],
            // with the actions picked, the sync left to its buttons
            (false, Some(_)) if self.clips.is_some() => vec![
                hint("↑ ↓ Enter", s.go_to_event.to_string()),
                hint("k", s.clip.to_string()),
            ],
            (false, Some(_)) => vec![
                hint("↑ ↓ Enter", s.go_to_event.to_string()),
                hint("a", s.anchor_here.to_string()),
                hint("t", s.anchor_time.to_string()),
                hint("[ ]", format!("±{} s", SHIFT_MS as f64 / 1000.0)),
                hint("k", s.clip.to_string()),
            ],
        };
        let sequence = match (&self.clips, &self.player) {
            (Some(_), Some(_)) => vec![
                hint("s", s.in_sequence.to_string()),
                hint("x", s.share_video.to_string()),
            ],
            _ => vec![],
        };
        let matches = match &self.tour {
            Some(tour) if tour.matches.len() > 1 => {
                vec![hint("PgUp PgDn", s.other_match.to_string())]
            }
            _ => vec![],
        };
        let window = match (self.events.is_empty(), &self.player) {
            (false, Some(_)) => vec![
                hint("i", s.match_overlay.to_string()),
                hint(
                    "w",
                    match self.detached {
                        true => s.attach_video,
                        false => s.detach_video,
                    }
                    .to_string(),
                ),
            ],
            _ => vec![],
        };
        [
            playing,
            events,
            sequence,
            matches,
            window,
            vec![hint("Esc", s.back.to_string())],
        ]
        .concat()
    }

    pub fn view<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Message> {
        if let Some((_, removal)) = &self.removing {
            return video_removal::file_question(
                removal,
                Message::ToggleRemoved,
                Message::ConfirmRemoval,
                Message::CancelRemoval,
                s,
                c,
            );
        }
        let missing = (!self.missing.is_empty())
            .then(|| files::not_found(&self.files(), &self.paths(), &self.missing, s));
        let notice: Option<String> = match (&self.profile, missing, &self.error, &self.status) {
            (None, ..) => Some(s.video_newer.to_string()),
            (_, Some(missing), ..) => Some(missing),
            (_, None, Some(e), _) => Some(format!("{}: {e}", s.video_unplayable)),
            (_, None, None, Some(Status { error: Some(e), .. })) => {
                Some(format!("{}: {e}", s.video_unplayable))
            }
            _ => None,
        };
        let screen: Element<'a, Message> = match self.detached {
            true => container(
                column![
                    ui::body(s.video_in_window).color(c.muted),
                    ui::pill(s.attach_video, true, Some(Message::Detach), c),
                ]
                .spacing(12)
                .align_x(Alignment::Center),
            )
            .center(Length::Fill)
            .into(),
            false => self.frame_view(s, c),
        };
        let screen: Element<'a, Message> = match self.panel_view(s, c) {
            Some(panel) => stack![black(screen), panel].into(),
            None => black(screen).into(),
        };
        let files = self.files();
        let file_line = self.files_view(&files, s, c);
        let controls: Element<'a, Message> = match &self.status {
            Some(status) => self.controls(status, s, c),
            None => space::vertical().height(0).into(),
        };
        let level = match self.profile {
            Some(_) => Level::Error,
            None => Level::Warning,
        };
        let notice: Element<'a, Message> = match notice {
            Some(n) => notice::banner(level, &n, c),
            None => space::vertical().height(0).into(),
        };
        let told = self.told.iter().map(|told| {
            let (level, said) = told_said(told, s);
            notice::banner(level, &said, c)
        });
        let video = column![notice]
            .extend(told)
            .push(screen)
            .push(controls)
            .push(file_line)
            .spacing(10);
        let beside = Length::Fixed(list::width(!self.photos.is_empty()));
        let events: Element<'a, Message> = match (self.events.is_empty(), &self.clips) {
            (true, None) => space::horizontal().width(0).into(),
            (true, Some(_)) => iced::widget::container(ui::panel(
                Some(s.clips_title),
                ui::body(s.clips_none).color(c.muted),
                c,
            ))
            .width(beside)
            .into(),
            (false, None) => {
                iced::widget::container(ui::panel(Some(s.match_events), self.events_view(s, c), c))
                    .width(beside)
                    .into()
            }
            (false, Some(clips)) => iced::widget::container(ui::panel(
                Some(s.clips_title),
                column![
                    text(clips.title.clone())
                        .size(theme::SIZE_BODY)
                        .font(theme::fonts().bold),
                    self.tour_view(s, c),
                    text(ui::fill(s.clips_count, &[self.events.len().to_string()]))
                        .size(SIZE_SMALL)
                        .color(c.muted),
                    self.events_view(s, c),
                ]
                .spacing(6),
                c,
            ))
            .width(beside)
            .into(),
        };
        row![video.width(Length::Fill), events].spacing(14).into()
    }

    /// The files of the video: added (copied into the archive or not),
    /// copied there, moved, removed; or how far their copy is.
    fn files_view<'a>(
        &'a self,
        files: &[VideoFile],
        s: &'static Strings,
        c: Colors,
    ) -> Element<'a, Message> {
        let title = text(match files.is_empty() {
            true => "",
            false => s.video_files_title,
        })
        .size(SIZE_SMALL)
        .color(c.muted)
        .width(Length::Fill);
        let head: Element<'a, Message> = match &self.copying {
            Some(copying) => {
                let (file, percent) = copying.job.progress();
                row![
                    title,
                    text(ui::fill(
                        s.copying_video,
                        &[
                            percent.to_string(),
                            (file + 1).to_string(),
                            copying.count.to_string(),
                        ]
                    ))
                    .size(SIZE_SMALL)
                    .font(theme::fonts().bold)
                    .color(c.accent),
                    ui::pill(s.cancel, false, Some(Message::StopCopy), c),
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .into()
            }
            None => {
                let choice = ui::tip(
                    row![
                        ui::mark_box(self.copy_added, Message::CopyAdded, c),
                        text(s.copy_into_archive).size(SIZE_SMALL),
                    ]
                    .align_y(Alignment::Center),
                    s.copy_into_archive_explained,
                    c,
                );
                let add = ui::pill(
                    match files.is_empty() {
                        true => s.choose_video,
                        false => s.add_videos,
                    },
                    self.player.is_none(),
                    Some(Message::Choose),
                    c,
                );
                match self.profile {
                    Some(_) => row![title, choice, add],
                    // newer than this app: nothing to add
                    None => row![title],
                }
                .spacing(10)
                .align_y(Alignment::Center)
                .into()
            }
        };
        // under the files they act on
        let relink = self
            .can_relink()
            .then(|| ui::pill(s.relink_files, false, Some(Message::Relink), c))
            .map(|button| ui::tip(button, s.relink_files_explained, c));
        let copy_there = (self.copying.is_none() && !self.outside_archive().is_empty())
            .then(|| ui::pill(s.copy_files, false, Some(Message::CopyFiles), c));
        let below: Vec<Element<'a, Message>> = relink.into_iter().chain(copy_there).collect();
        let below: Option<Element<'a, Message>> = (!below.is_empty()).then(|| {
            container(Row::with_children(below).spacing(10))
                .width(Length::Fill)
                .align_x(Alignment::End)
                .into()
        });
        match files.is_empty() {
            true => head,
            false => column![
                head,
                files::view(
                    files,
                    &self.durations(),
                    &self.missing,
                    self.copying(),
                    s,
                    c
                ),
            ]
            .extend(below)
            .spacing(6)
            .into(),
        }
    }

    /// With the actions of a team: which match of how many, against whom
    /// and when, and the ones before and after.
    fn tour_view<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Message> {
        let Some(tour) = &self.tour else {
            return space::vertical().height(0).into();
        };
        let day = tour
            .matches
            .get(tour.at)
            .map(|m| s.day(&m.day))
            .unwrap_or_default();
        let which = ui::fill(
            s.clips_match_of,
            &[(tour.at + 1).to_string(), tour.matches.len().to_string()],
        );
        let arrow = |label: &str, what: &str, after: bool| {
            ui::tip(
                ui::pill(
                    label,
                    false,
                    self.other_match(after).map(|_| Message::OtherMatch(after)),
                    c,
                ),
                what,
                c,
            )
        };
        row![
            arrow("◀", s.previous_match, false),
            column![
                text(which).size(SIZE_SMALL).font(theme::fonts().bold),
                text(format!("{} · {day}", self.the_match.opponent))
                    .size(SIZE_SMALL)
                    .color(c.muted),
            ]
            .width(Length::Fill),
            arrow("▶", s.next_match, true),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    }

    /// How the events line up with the video, and how many are outside it.
    fn alignment(&self, s: &Strings) -> (String, bool) {
        let profile = self.profile.clone().unwrap_or_default();
        let source = video::anchor_source(&profile, &self.the_match);
        let said = match source {
            Some(AnchorSource::VideoClock) => s.aligned_dvw.to_string(),
            Some(AnchorSource::Chosen) => s.aligned_chosen.to_string(),
            Some(AnchorSource::FileStart(start)) => {
                ui::fill(s.aligned_file, &[s.date_time(&start)])
            }
            None => s.not_aligned.to_string(),
        };
        let duration = self.status.as_ref().map(|st| st.duration_ms);
        let outside = self
            .events
            .iter()
            .filter(|e| e.offset_ms.is_some() && !inside(e.offset_ms, duration))
            .count();
        let said = match profile.corrections.len() {
            0 => said,
            n => format!(
                "{said} · {}",
                ui::fill(s.corrections_count, &[n.to_string()])
            ),
        };
        match (source, outside) {
            (None, _) => (said, false),
            (Some(_), 0) => (said, true),
            (Some(_), n) => (
                format!("{said} · {}", ui::fill(s.outside_video, &[n.to_string()])),
                false,
            ),
        }
    }

    fn events_view<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Message> {
        let (said, fine) = self.alignment(s);
        let said = text(said).size(SIZE_SMALL).color(match fine {
            true => c.muted,
            false => c.danger,
        });
        let duration = self.status.as_ref().map(|st| st.duration_ms);
        let anchored = self.anchored();
        column![
            said,
            list::view(
                &self.events,
                &self.photos,
                self.selected,
                anchored,
                duration,
                s,
                c,
            ),
        ]
        .spacing(10)
        .height(Length::Fill)
        .into()
    }

    /// The frame shown, as large as it fits.
    fn frame_view<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Message> {
        match (&self.shown, &self.player) {
            (Some(shown), _) => {
                let frame = image(shown.handle.clone())
                    .content_fit(ContentFit::Contain)
                    .width(Length::Fill)
                    .height(Length::Fill);
                match self.standing().filter(|_| self.margins.overlay) {
                    Some(st) => stack![
                        frame,
                        container(overlay_view(st, &self.the_match, &self.pictures, s, c))
                            .padding(16)
                            .width(Length::Fill)
                            .height(Length::Fill)
                    ]
                    .into(),
                    None => frame.into(),
                }
            }
            (None, Some(_)) => space::vertical().height(Length::Fill).into(),
            (None, None) if self.files().is_empty() => {
                container(ui::body(s.no_video).color(c.muted))
                    .center(Length::Fill)
                    .into()
            }
            // files there but not played: the banner says why
            (None, None) => space::vertical().height(Length::Fill).into(),
        }
    }

    /// The own window of the video: the frame alone, the keys as in the
    /// screen.
    pub fn window_view<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Message> {
        black(self.frame_view(s, c)).into()
    }

    /// Whether the user chose the sync.
    fn anchored_by_hand(&self) -> bool {
        self.profile.as_ref().is_some_and(|p| p.anchor.is_some())
    }

    /// The panel open over the video, on its right: its title, a button to
    /// close it, what it holds; none when closed or with nothing to hold.
    fn panel_view<'a>(&'a self, s: &'static Strings, c: Colors) -> Option<Element<'a, Message>> {
        let (panel, title, body) = match (self.panel?, self.events.is_empty(), &self.clips) {
            (Panel::Sync, false, None) => (Panel::Sync, s.sync_title, self.sync_view(s, c)),
            (Panel::Sync, _, _) => return None,
            (Panel::Clip, _, _) => (Panel::Clip, s.clip, self.clip_view(s, c)),
        };
        let head = row![
            text(title)
                .size(theme::SIZE_TITLE)
                .font(theme::fonts().bold)
                .width(Length::Fill),
            ui::tip(
                ui::pill("×", false, Some(Message::Panel(panel)), c),
                s.close_panel,
                c
            ),
        ]
        .align_y(Alignment::Center);
        let card = ui::panel(
            None,
            iced::widget::scrollable(column![head, body].spacing(14).padding([0, 12])),
            c,
        );
        Some(
            container(iced::widget::opaque(
                container(card).width(Length::Fixed(PANEL_WIDTH)),
            ))
            .padding(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::End)
            .align_y(Alignment::Start)
            .into(),
        )
    }

    /// Clip mode on or off, what it does, the seconds of each clip.
    fn clip_view<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Message> {
        let toggle: Element<'a, Message> = match self.clips {
            // the actions picked play as clips anyway
            Some(_) => space::vertical().height(0).into(),
            None => column![
                ui::pill(s.clip_on, self.clip, Some(Message::Clip), c),
                text(ui::fill(
                    s.clip_explained,
                    &[self.margins.after_s.to_string()]
                ))
                .size(SIZE_SMALL)
                .color(c.muted),
            ]
            .spacing(6)
            .into(),
        };
        column![toggle, self.margins_view(s, c)].spacing(14).into()
    }

    /// The sync by hand: how the events line up, then what moves them all
    /// and what moves only the event chosen.
    fn sync_view<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Message> {
        let explained = |what: &str| text(what.to_string()).size(SIZE_SMALL).color(c.muted);
        let nothing = || -> Element<'a, Message> { space::vertical().height(0).into() };
        let (said, fine) = self.alignment(s);
        let automatic: Element<'a, Message> = match self.anchored_by_hand()
            || self
                .profile
                .as_ref()
                .is_some_and(|p| !p.corrections.is_empty())
        {
            true => column![
                ui::pill(s.automatic_sync, false, Some(Message::Automatic), c),
                explained(s.automatic_sync_explained),
            ]
            .spacing(4)
            .into(),
            false => nothing(),
        };
        let status = column![
            text(said).size(SIZE_SMALL).color(match fine {
                true => c.muted,
                false => c.danger,
            }),
            automatic,
        ]
        .spacing(8);
        let time: Element<'a, Message> = match &self.editing {
            Some(written) => column![
                iced::widget::text_input("m:ss.s", written)
                    .id(iced::widget::Id::new(TIME_FIELD))
                    .on_input(Message::TimeInput)
                    .on_submit(Message::TimeSubmit)
                    .size(theme::SIZE_BODY)
                    .padding(iced::Padding::from([6, 10]))
                    .width(Length::Fixed(140.0))
                    .style(move |_, _| iced::widget::text_input::Style {
                        background: c.background.into(),
                        border: iced::Border {
                            color: c.accent,
                            width: 1.0,
                            radius: 8.0.into(),
                        },
                        icon: c.muted,
                        placeholder: c.muted,
                        value: c.text,
                        selection: iced::Color {
                            a: 0.35,
                            ..c.accent
                        },
                    }),
                match (self.invalid_time, self.time_effect()) {
                    (true, _) => notice::field_note(s.invalid_time, c),
                    (false, Some(TimeEffect::OnlyThis)) => text(s.time_only_this)
                        .size(SIZE_SMALL)
                        .color(c.muted)
                        .into(),
                    (false, _) => text(s.time_aligns_all)
                        .size(SIZE_SMALL)
                        .color(c.muted)
                        .into(),
                },
            ]
            .spacing(4)
            .into(),
            None => ui::pill(s.anchor_time, false, Some(Message::EditTime), c),
        };
        let placed = self.chosen_placed();
        let lined_up = self
            .profile
            .as_ref()
            .and_then(|p| video::anchor(p, &self.the_match))
            .is_some();
        // the whole match: the video tied to the event chosen, all shifted,
        // the video before the first event to find it again
        let here: Element<'a, Message> = match self.player {
            Some(_) => ui::pill(s.anchor_here, true, Some(Message::AnchorHere), c),
            None => nothing(),
        };
        // the time written ties the video while the events don't line up
        let (time_whole, time_event): (Element<'a, Message>, Element<'a, Message>) = match placed {
            Some(_) => (nothing(), time),
            None => (time, nothing()),
        };
        let here_explained: Element<'a, Message> = match self.player {
            Some(_) => explained(s.anchor_here_explained).into(),
            None => nothing(),
        };
        let half = SHIFT_MS as f64 / 1000.0;
        let shift: Element<'a, Message> = match lined_up {
            true => column![
                text(s.shift_sync).size(SIZE_SMALL),
                row![
                    ui::pill(
                        &format!("−{half} s"),
                        false,
                        Some(Message::Shift(-SHIFT_MS)),
                        c
                    ),
                    ui::pill(
                        &format!("+{half} s"),
                        false,
                        Some(Message::Shift(SHIFT_MS)),
                        c
                    ),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .wrap(),
                explained(s.shift_sync_explained),
            ]
            .spacing(4)
            .into(),
            false => nothing(),
        };
        let redo: Element<'a, Message> = match (self.player.is_some(), self.first_ms) {
            (true, Some(first)) if first > 0 => column![
                ui::pill(s.redo_anchor, self.whole, Some(Message::WholeVideo), c),
                explained(s.redo_anchor_explained),
            ]
            .spacing(4)
            .into(),
            _ => nothing(),
        };
        let whole = column![
            ui::section(s.sync_whole, c),
            row![here, time_whole]
                .spacing(8)
                .align_y(Alignment::Center)
                .wrap(),
            here_explained,
            shift,
            redo,
        ]
        .spacing(8);
        // only the event chosen: put at the moment of the video or at a
        // time written, and back
        let only: Element<'a, Message> = match (&self.player, placed) {
            (Some(_), Some(_)) => ui::pill(s.correct_here, false, Some(Message::CorrectHere), c),
            _ => nothing(),
        };
        let corrected: Element<'a, Message> = match self.chosen_correction() {
            Some(by) => row![
                text(ui::fill(s.corrected_by, &[list::seconds(by)]))
                    .size(SIZE_SMALL)
                    .color(c.muted),
                ui::tip(
                    ui::pill(s.uncorrect, false, Some(Message::Uncorrect), c),
                    "⌫",
                    c,
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .wrap()
            .into(),
            None => nothing(),
        };
        let event_explained: Element<'a, Message> = match placed {
            Some(_) => explained(s.correct_here_explained).into(),
            None => explained(s.sync_event_unplaced).into(),
        };
        let event = column![
            ui::section(s.sync_event, c),
            row![only, time_event]
                .spacing(8)
                .align_y(Alignment::Center)
                .wrap(),
            event_explained,
            corrected,
        ]
        .spacing(8);
        column![status, whole, event].spacing(18).into()
    }

    fn controls<'a>(
        &'a self,
        status: &Status,
        s: &'static Strings,
        c: Colors,
    ) -> Element<'a, Message> {
        let (play_icon, play) = match status.playing {
            true => (theme::icons::PAUSE, s.pause),
            false => (theme::icons::PLAY, s.play),
        };
        let step = self.seconds.step_s.to_string();
        let duration = status.duration_ms as f64;
        let bar = slider(
            0.0..=duration.max(1.0),
            status.position_ms as f64,
            Message::Seek,
        )
        .step(100.0);
        let speeds = SPEEDS.iter().map(|speed| {
            let chosen = (status.speed - speed).abs() < 0.01;
            ui::pill(
                &format!("{speed}×"),
                chosen,
                Some(Message::Speed(*speed)),
                c,
            )
        });
        let time = format!(
            "{} / {}",
            clock(status.position_ms),
            clock(status.duration_ms)
        );
        let playback = row![
            ui::icon_button(
                theme::icons::REWIND,
                &ui::fill(s.back_seconds, std::slice::from_ref(&step)),
                Message::Step(false),
                false,
                c
            ),
            ui::icon_button(play_icon, play, Message::PlayPause, true, c),
            ui::icon_button(
                theme::icons::FORWARD,
                &ui::fill(s.forward_seconds, std::slice::from_ref(&step)),
                Message::Step(true),
                false,
                c
            ),
            text(time).size(SIZE_SMALL).font(theme::fonts().bold),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let overlay = ui::tip(
            ui::pill(
                s.match_overlay,
                self.margins.overlay,
                Some(Message::Overlay),
                c,
            ),
            s.match_overlay_explained,
            c,
        );
        let detach = ui::pill(
            match self.detached {
                true => s.attach_video,
                false => s.detach_video,
            },
            self.detached,
            Some(Message::Detach),
            c,
        );
        let sequence = self.clips.as_ref().map(|_| {
            ui::tip(
                ui::pill(s.in_sequence, self.sequence, Some(Message::Sequence), c),
                s.in_sequence_explained,
                c,
            )
        });
        let sync = (!self.events.is_empty() && self.clips.is_none()).then(|| {
            ui::pill(
                s.sync_title,
                self.panel == Some(Panel::Sync),
                Some(Message::Panel(Panel::Sync)),
                c,
            )
        });
        let clip = ui::pill(
            &match self.clip || self.clips.is_some() {
                true => format!("{} ✓", s.clip),
                false => s.clip.to_string(),
            },
            self.panel == Some(Panel::Clip),
            Some(Message::Panel(Panel::Clip)),
            c,
        );
        let speed = row![text(s.speed).size(SIZE_SMALL).color(c.muted)]
            .extend(speeds)
            .spacing(6)
            .align_y(Alignment::Center);
        // what doesn't fit beside the playback goes on the lines below
        let choices = [Some(overlay), Some(detach), sequence, sync, Some(clip)]
            .into_iter()
            .flatten()
            .fold(row![], |choices, choice| choices.push(choice))
            .push(speed)
            .spacing(10)
            .align_y(Alignment::Center)
            .wrap()
            .vertical_spacing(8)
            .align_x(Alignment::End);
        column![
            bar,
            self.spans_view(status.duration_ms, c),
            files::band(&self.files(), &self.durations(), c),
            row![playback, container(choices).align_right(Length::Fill)]
                .spacing(10)
                .align_y(Alignment::Center),
            self.montage_view(s, c),
        ]
        .spacing(8)
        .into()
    }

    /// What the video of the actions of the team holds before making it:
    /// how many actions of how many matches, the ones left out and why.
    fn summary_view<'a>(
        &'a self,
        summary: &'a Summary,
        s: &'static Strings,
        c: Colors,
    ) -> Element<'a, Message> {
        let held = ui::fill(
            s.clips_in_matches,
            &[
                summary.actions.to_string(),
                summary.plan.matches.len().to_string(),
            ],
        );
        let make = ui::pill(
            s.make_video,
            true,
            (summary.actions > 0).then_some(Message::MakeMontage),
            c,
        );
        let line = row![
            text(held)
                .size(SIZE_SMALL)
                .font(theme::fonts().bold)
                .color(c.accent),
            make,
            ui::pill(s.cancel, false, Some(Message::StopMontage), c),
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        let outside = (summary.outside > 0)
            .then(|| outside_said(summary.outside, summary.actions + summary.outside, s));
        outside
            .into_iter()
            .chain(left_out_said(&summary.left_out, s))
            .fold(column![line].spacing(4), |col, said| {
                col.push(text(said).size(SIZE_SMALL).color(c.muted))
            })
            .into()
    }

    /// With the actions picked: their video to share, or how far it got
    /// being made, or why it wasn't.
    fn montage_view<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Message> {
        if let (Some(_), None, Some(summary)) = (&self.clips, &self.montage, &self.summary) {
            return self.summary_view(summary, s, c);
        }
        let said = |said: String| text(said).size(SIZE_SMALL).color(c.muted);
        let notice = self.outside_notice(s);
        let line: Element<'a, Message> = match (&self.clips, &self.montage) {
            (None, _) => return space::vertical().height(0).into(),
            (Some(_), None) if matches!(notice, Some(Outside::All(_))) => {
                space::vertical().height(0).into()
            }
            (Some(_), Some(montage)) => row![
                text(ui::fill(
                    s.making_video,
                    &[montage.progress().percent().to_string()]
                ))
                .size(SIZE_SMALL)
                .font(theme::fonts().bold)
                .color(c.accent),
                ui::pill(s.cancel, false, Some(Message::StopMontage), c),
            ]
            .spacing(10)
            .align_y(Alignment::Center)
            .into(),
            (Some(_), None) => ui::action(
                theme::icons::SHARE,
                s.share_video,
                Message::Montage,
                false,
                c,
            )
            .into(),
        };
        match notice {
            Some(Outside::Some(notice) | Outside::All(notice)) => {
                column![line, said(notice)].spacing(4).into()
            }
            None => line,
        }
    }

    /// With the actions picked, where their clips are in the video, from
    /// its start: the ones overlapping as one, in order. The one playing
    /// told apart (`clip_spans`, the same on Android).
    fn spans(&self) -> Vec<ClipSpan> {
        match &self.clips {
            Some(_) => clip_spans(&self.events, self.lead_ms(), self.after_ms(), self.selected),
            None => vec![],
        }
    }

    /// The clips of the actions picked, under the bar of the video, to
    /// click (`strip`).
    fn spans_view<'a>(&self, duration_ms: u64, c: Colors) -> Element<'a, Message> {
        let spans = self.spans();
        if spans.is_empty() || duration_ms == 0 {
            return space::vertical().height(0).into();
        }
        let strip = iced::widget::canvas(strip::Strip {
            spans,
            duration_ms,
            colors: c,
        })
        .width(Length::Fill)
        .height(Length::Fixed(strip::HEIGHT));
        // the handle of the bar goes from half its width to the other end
        container(Element::from(strip).map(Message::Strip))
            .padding(iced::Padding::from([0.0, HANDLE_HALF]))
            .width(Length::Fill)
            .into()
    }

    /// The seconds of each clip before and after its action: written, or
    /// one more or less.
    fn margins_view<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Message> {
        let field = |margin: Margin, id: &'static str, name: &str| -> Element<'a, Message> {
            let shown = match &self.margin_text {
                Some((m, text)) if *m == margin => text.clone(),
                _ => self.margins.get(margin).to_string(),
            };
            row![
                text(name.to_string()).size(SIZE_SMALL).color(c.muted),
                ui::pill("−", false, Some(Message::MarginStep(margin, -1)), c),
                iced::widget::text_input("0", &shown)
                    .id(iced::widget::Id::new(id))
                    .on_input(move |t| Message::MarginInput(margin, t))
                    .on_submit(Message::MarginSubmit)
                    .size(theme::SIZE_BODY)
                    .align_x(Alignment::Center)
                    .padding(iced::Padding::from([4, 6]))
                    .width(Length::Fixed(48.0))
                    .style(move |_, _| iced::widget::text_input::Style {
                        background: c.background.into(),
                        border: iced::Border {
                            color: c.border,
                            width: 1.0,
                            radius: 8.0.into(),
                        },
                        icon: c.muted,
                        placeholder: c.muted,
                        value: c.text,
                        selection: iced::Color {
                            a: 0.35,
                            ..c.accent
                        },
                    }),
                ui::pill("+", false, Some(Message::MarginStep(margin, 1)), c),
                text("s").size(SIZE_SMALL).color(c.muted),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .into()
        };
        column![
            ui::section(s.clip_margins_explained, c),
            field(Margin::Before, BEFORE_FIELD, s.clip_before),
            field(Margin::After, AFTER_FIELD, s.clip_after),
        ]
        .spacing(8)
        .into()
    }
}

/// The files of the video, chosen by the user: none when given up.
pub async fn pick(filter: &'static str) -> Vec<PathBuf> {
    rfd::AsyncFileDialog::new()
        .add_filter(filter, &["mp4", "MP4", "mov", "MOV", "m4v", "M4V"])
        .pick_files()
        .await
        .unwrap_or_default()
        .iter()
        .map(|f| f.path().to_path_buf())
        .collect()
}

/// Half the width of the handle of the bar of the video (iced's default):
/// where its start and its end are.
const HANDLE_HALF: f32 = 7.0;

/// The video on black, filling its place.
fn black<'a>(content: Element<'a, Message>) -> container::Container<'a, Message> {
    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(iced::Color::BLACK.into()),
            ..container::Style::default()
        })
}

/// The side of the logo of a team over the video.
const OVERLAY_PICTURE: f32 = 24.0;

/// What stands for the teams of the match beside their names, ours first:
/// their logos, or their initials (also when the logos can't be read).
fn team_pictures(core: &Scout4All, the_match: &MatchEntry) -> [ui::TeamPicture; 2] {
    let logos = core.video_logos(the_match).unwrap_or_default();
    [
        ui::TeamPicture::from_png(logos.team.as_deref(), &the_match.team.name),
        ui::TeamPicture::from_png(logos.opponent.as_deref(), &the_match.opponent),
    ]
}

/// `team_pictures` as drawn on the video made.
fn emblems(core: &Scout4All, the_match: &MatchEntry) -> [montage::Emblem; 2] {
    let logos = core.video_logos(the_match).unwrap_or_default();
    [
        montage::Emblem::of(logos.team.as_deref(), &the_match.team.name),
        montage::Emblem::of(logos.opponent.as_deref(), &the_match.opponent),
    ]
}

/// How the match stands, over the corner of the video: on a veil, not a
/// box, the letters as large as the body's or more. A line a team, ours
/// first, as on TV: the ball by the one to serve, its name, the sets won
/// and the points; beside them the set, the phase in its color and with
/// its icon, as while scouting, and the rotation.
fn overlay_view<'a>(
    st: Standing,
    m: &MatchEntry,
    pictures: &[ui::TeamPicture; 2],
    s: &'static Strings,
    c: Colors,
) -> Element<'a, Message> {
    let white = iced::Color::WHITE;
    let soft = iced::Color { a: 0.8, ..white };
    let (color, icon, name) = match st.phase {
        PhaseEnum::Break => (c.break_point, theme::icons::BREAK, s.break_phase),
        PhaseEnum::SideOut => (c.side_out, theme::icons::SIDE_OUT, s.side_out_phase),
    };
    let bold = theme::fonts().bold;
    let names = [overlay_name(&m.team.name), overlay_name(&m.opponent)];
    // the font is monospaced: the names, the sets and the points in
    // columns, as long as the longer
    let letters = names.iter().map(|n| n.chars().count()).max().unwrap_or(0);
    let letter = theme::SIZE_BODY * 0.6;
    let score_letter = (theme::SIZE_TITLE + 4.0) * 0.6;
    let team = |serving: bool, picture: &ui::TeamPicture, name: String, sets: u8, points: u8| {
        let ball: Element<'a, Message> = match serving {
            true => ui::icon(theme::icons::VOLLEYBALL, 16.0, white).into(),
            false => space::horizontal().width(Length::Fixed(16.0)).into(),
        };
        row![
            container(ball).width(Length::Fixed(16.0)),
            // on the veil, dark in both themes
            ui::team_picture(picture, OVERLAY_PICTURE, theme::DARK),
            text(name)
                .size(theme::SIZE_BODY)
                .font(bold)
                .color(white)
                .width(Length::Fixed(letter * letters as f32 + 2.0)),
            text(sets.to_string())
                .size(theme::SIZE_BODY)
                .color(soft)
                .width(Length::Fixed(letter * 2.0))
                .align_x(Alignment::End),
            text(points.to_string())
                .size(theme::SIZE_TITLE + 4.0)
                .font(bold)
                .color(white)
                .width(Length::Fixed(score_letter * 2.0 + 2.0))
                .align_x(Alignment::End),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
    };
    let [us, them] = names;
    let [ours, theirs] = pictures;
    let serving_us = st.phase == PhaseEnum::Break;
    let divider = container(space::vertical().height(Length::Fixed(44.0)))
        .width(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(iced::Color { a: 0.35, ..white }.into()),
            ..container::Style::default()
        });
    container(
        row![
            column![
                team(serving_us, ours, us, st.sets_us, st.score_us),
                team(!serving_us, theirs, them, st.sets_them, st.score_them),
            ]
            .spacing(2),
            divider,
            column![
                text(format!("{} {}", s.set_n, st.set_number))
                    .size(theme::SIZE_BODY)
                    .color(soft),
                row![
                    ui::icon(icon, 18.0, color),
                    text(name).size(theme::SIZE_BODY).font(bold).color(color),
                    ui::tip(
                        text(st.rotation)
                            .size(theme::SIZE_BODY)
                            .font(bold)
                            .color(white),
                        s.rotation,
                        c
                    ),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            ]
            .spacing(4),
        ]
        .spacing(14)
        .align_y(Alignment::Center),
    )
    .padding(iced::Padding::from([8, 14]))
    .style(move |_| container::Style {
        background: Some(
            iced::Color {
                a: 0.55,
                ..iced::Color::BLACK
            }
            .into(),
        ),
        border: iced::Border {
            radius: 10.0.into(),
            ..iced::Border::default()
        },
        ..container::Style::default()
    })
    .into()
}

/// The name of a team over the video: whole up to a point, then cut, so
/// that the corner stays a corner.
fn overlay_name(name: &str) -> String {
    const ROOM: usize = 22;
    match name.chars().count() > ROOM {
        true => format!(
            "{}…",
            name.chars().take(ROOM - 1).collect::<String>().trim_end()
        ),
        false => name.to_string(),
    }
}

pub use scout4all_mobile::video::video_clock as clock;

fn millis(ms: u64) -> i64 {
    i64::try_from(ms).unwrap_or(i64::MAX)
}

#[cfg(test)]
pub(crate) mod screen_tests {
    use {
        super::*,
        scout4all_core::video::{offset_ms, start_from_name},
        scout4all_mobile::{DvwChoice, DvwOpponent, DvwSide},
    };

    /// How long before an event the video goes to it, by default.
    const LEAD_MS: i64 = 2000;

    /// The match of the tests of the TUI, three sets, imported: the file
    /// has no video column, the events are on the clock.
    pub(crate) fn imported(dir: &tempfile::TempDir) -> (Arc<Scout4All>, String, String) {
        imported_with(dir, DvwOpponent::Name)
    }

    /// The same match, with the opponent of the file as `opponent` says:
    /// `NewTeam` scouts it on both sides.
    fn imported_with(
        dir: &tempfile::TempDir,
        opponent: DvwOpponent,
    ) -> (Arc<Scout4All>, String, String) {
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let bytes = include_bytes!("../../../core/src/tests/fixtures/three_sets.dvw").to_vec();
        let choice = DvwChoice {
            opponent,
            side: DvwSide::Home,
            day: "2015-01-25".into(),
            max_substitutions: 6,
            team_id: None,
            classification: core.classifications().first().map(|c| c.value),
            gender: core.genders().first().map(|g| g.value),
            country: core.countries("Ital".into()).first().map(|c| c.value),
        };
        let imported = core.import_dvw(bytes, choice).unwrap();
        (core, imported.team_id, imported.match_id)
    }

    /// The actions of B in the video of the match (imported on both
    /// sides): B's own events, with the video of A.
    #[test]
    fn the_actions_of_b_open_in_the_video() {
        let dir = tempfile::tempdir().unwrap();
        let (core, team, m) = imported_with(&dir, DvwOpponent::NewTeam);
        let (the_match, _) = core.video(&team, &m).unwrap();
        let path = dir.path().join("a.mp4");
        let profile = VideoProfile {
            files: vec![VideoFile {
                name: None,
                path: video::stored_path(dir.path(), &path),
                start: start_from_name(&path, *the_match.date.offset()),
                ..Default::default()
            }],
            ..Default::default()
        };
        core.save_video(&the_match, &profile).unwrap();
        let pick = scout4all_mobile::ClipPick {
            scope: scout4all_mobile::StatsScope::Match,
            event: scout4all_core::shapes::enums::EventTypeEnum::S,
            filter: scout4all_mobile::DetailFilter::default(),
            evals: vec![],
            zone: None,
            target: None,
        };
        let refs = core.match_clips_of(&team, &m, MatchSide::B, &pick).unwrap();
        assert!(!refs.is_empty());
        let screen = VideoScreen::with_clips(
            core.clone(),
            dir.path().to_path_buf(),
            team.clone(),
            m.clone(),
            MatchSide::B,
            refs.clone(),
            "Serve".into(),
        )
        .unwrap();
        assert!(screen.is_clips());
        assert_eq!(screen.events.len(), refs.len());
    }

    /// The actions of team B in its analysis, match after match: the match
    /// scouted on both sides is in it, its video A's, the actions B's.
    #[test]
    fn the_actions_of_a_team_seen_as_b() {
        let dir = tempfile::tempdir().unwrap();
        let (core, team, m) = imported_with(&dir, DvwOpponent::NewTeam);
        let (the_match, _) = core.video(&team, &m).unwrap();
        let path = dir.path().join("a.mp4");
        std::fs::copy(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/video/testdata/two_seconds.mp4"
            ),
            &path,
        )
        .unwrap();
        let profile = VideoProfile {
            files: vec![VideoFile {
                name: None,
                path: video::stored_path(dir.path(), &path),
                start: None,
                ..Default::default()
            }],
            ..Default::default()
        };
        core.save_video(&the_match, &profile).unwrap();
        let team_b = core.analysis_opponents(team.clone()).unwrap()[0]
            .id
            .to_string();
        let pick = scout4all_mobile::ClipPick {
            scope: scout4all_mobile::StatsScope::Match,
            event: scout4all_core::shapes::enums::EventTypeEnum::S,
            filter: scout4all_mobile::DetailFilter::default(),
            evals: vec![],
            zone: None,
            target: None,
        };
        let refs = core.match_clips_of(&team, &m, MatchSide::B, &pick).unwrap();
        let period = scout4all_mobile::AnalysisPeriod::LastMatches { count: 4 };
        let matches = core
            .team_clips(&team_b, &period, None, None, &pick)
            .unwrap();
        assert_eq!(
            matches
                .iter()
                .map(|c| (c.match_id.as_str(), c.team_id.as_str(), c.side, c.has_video))
                .collect::<Vec<_>>(),
            [(m.as_str(), team.as_str(), MatchSide::B, true)]
        );
        assert_eq!(matches[0].events, refs);
        // the same, from team A with B the opponent chosen
        let b = core.analysis_opponents(team.clone()).unwrap()[0].id;
        assert_eq!(
            core.team_clips(&team, &period, None, Some(b), &pick)
                .unwrap(),
            matches
        );
        let screen = VideoScreen::with_tour(
            core,
            dir.path().to_path_buf(),
            matches.clone(),
            "Serve".into(),
        )
        .unwrap();
        assert_eq!(screen.events.len(), refs.len());
        // in the video made: B's match, its actions
        let made = screen.tour_match(&matches[0]).unwrap();
        assert_eq!(made.the_match.team.id.to_string(), team_b);
        assert_eq!(made.picked.len(), refs.len());
    }

    /// The video seen from B is changed too: the profile is A's, so it's
    /// saved under A's team and the event of B told by its own touch.
    #[test]
    fn the_video_from_b_saves_the_profile_of_a() {
        let dir = tempfile::tempdir().unwrap();
        let (core, team, m) = imported_with(&dir, DvwOpponent::NewTeam);
        let mut screen = VideoScreen::new(
            core.clone(),
            dir.path().to_path_buf(),
            team.clone(),
            m.clone(),
            MatchSide::B,
        )
        .unwrap();
        let origins = core.origins_of_b(&team, &m).unwrap();
        let alone = origins[0].1.iter().position(Option::is_none).unwrap();
        let event = EventRef::of_b(1, alone);
        screen.save_profile(|p| p.corrected(event, 5_000));
        assert_eq!(screen.error, None);
        let (_, stored) = core.video(&team, &m).unwrap();
        let StoredProfile::Profile(saved) = stored else {
            panic!("no profile saved");
        };
        assert_eq!(saved.correction(event), Some(5_000));
    }

    /// Over the video each team has its logo or its initials; seen from B,
    /// B's are first.
    #[test]
    fn the_teams_over_the_video_have_their_logos() {
        let dir = tempfile::tempdir().unwrap();
        let (core, team, m) = imported_with(&dir, DvwOpponent::NewTeam);
        let open = |side| {
            VideoScreen::new(
                core.clone(),
                dir.path().to_path_buf(),
                team.clone(),
                m.clone(),
                side,
            )
            .unwrap()
        };
        let logos = |screen: &VideoScreen| {
            screen
                .pictures
                .each_ref()
                .map(|p| matches!(p, ui::TeamPicture::Logo(_)))
        };
        assert_eq!(logos(&open(MatchSide::A)), [false, false]);
        let b = core.analysis_opponents(team.clone()).unwrap()[0].id;
        core.set_team_logo(b.to_string(), Some(crate::scouting::tests::PNG.to_vec()))
            .unwrap();
        assert_eq!(logos(&open(MatchSide::A)), [false, true]);
        assert_eq!(logos(&open(MatchSide::B)), [true, false]);
        // and on the video made
        let screen = open(MatchSide::A);
        let s = crate::strings::strings(scout4all_core::shapes::enums::LanguageEnum::It);
        let board = screen
            .board(&screen.the_match, screen.all_events.clone(), s)
            .unwrap();
        assert!(matches!(
            board.emblems,
            [montage::Emblem::Initials(_), montage::Emblem::Logo(..)]
        ));
    }

    /// Beside the events the photo of who touched, read for who has one.
    #[test]
    fn the_photos_of_the_players_in_the_events() {
        let dir = tempfile::tempdir().unwrap();
        let (core, team, m) = imported_with(&dir, DvwOpponent::NewTeam);
        let open = || {
            VideoScreen::new(
                core.clone(),
                dir.path().to_path_buf(),
                team.clone(),
                m.clone(),
                MatchSide::A,
            )
            .unwrap()
        };
        let screen = open();
        assert!(screen.photos.is_empty());
        let player = screen
            .events
            .iter()
            .find_map(|e| Some(e.event.event.player.as_ref()?.id.clone()))
            .unwrap();
        core.set_person_photo(player.clone(), Some(crate::scouting::tests::PNG.to_vec()))
            .unwrap();
        assert_eq!(open().photos.keys().collect::<Vec<_>>(), vec![&player]);
    }

    fn with_file(dir: &tempfile::TempDir, name: &str) -> VideoScreen {
        let (core, team, m) = imported(dir);
        let (the_match, _) = core.video(&team, &m).unwrap();
        let path = dir.path().join(name);
        let profile = VideoProfile {
            files: vec![VideoFile {
                name: None,
                path: video::stored_path(dir.path(), &path),
                start: start_from_name(&path, *the_match.date.offset()),
                ..Default::default()
            }],
            ..Default::default()
        };
        core.save_video(&the_match, &profile).unwrap();
        VideoScreen::new(core, dir.path().to_path_buf(), team, m, MatchSide::A).unwrap()
    }

    /// The time written for the event chosen, as with the field.
    fn write_time(screen: &mut VideoScreen, written: &str) {
        screen.update(Message::EditTime);
        screen.update(Message::TimeInput(written.into()));
        screen.update(Message::TimeSubmit);
    }

    /// The case of the user: the serve at 0:00 ties the video; the block
    /// written at 0:06 moves alone, the serve stays at 0:00 (it went to
    /// before the video, the block tied in its place); `e` at the moment of
    /// the video, Backspace back; once lined up a time written moves only
    /// its event, the one tied too; automatic without corrections.
    #[test]
    fn the_first_time_ties_the_video_then_each_event_alone() {
        let dir = tempfile::tempdir().unwrap();
        let mut screen = with_file(&dir, "match.mp4");
        let s = crate::strings::strings(scout4all_core::shapes::enums::LanguageEnum::It);
        assert!(screen.events.iter().all(|e| e.offset_ms.is_none()));
        write_time(&mut screen, "0:00.0");
        assert_eq!(screen.events[0].offset_ms, Some(0));
        let block = screen
            .events
            .iter()
            .position(|e| e.offset_ms > Some(6_000))
            .unwrap();
        let placed: Vec<Option<i64>> = screen.events.iter().map(|e| e.offset_ms).collect();
        screen.go_to_event(block);
        assert_eq!(screen.time_effect(), Some(TimeEffect::OnlyThis));
        write_time(&mut screen, "0:6.0");
        assert_eq!(screen.events[block].offset_ms, Some(6_000));
        assert_eq!(screen.events[0].offset_ms, Some(0), "the serve stays");
        assert_eq!(screen.anchored(), Some(event_ref(&screen.events[0])));
        assert_eq!(screen.events[block + 1].offset_ms, placed[block + 1]);
        assert_eq!(screen.chosen_correction(), placed[block].map(|p| 6_000 - p));
        let (said, _) = screen.alignment(s);
        assert!(
            said.contains(&ui::fill(s.corrections_count, &["1".into()])),
            "{said}"
        );
        // back where the video puts it
        screen.key(key!(backspace));
        assert_eq!(screen.events[block].offset_ms, placed[block]);
        assert_eq!(screen.chosen_correction(), None);
        // `e`: at the moment of the video (no file here: its start)
        screen.key(key!(e));
        assert_eq!(screen.events[block].offset_ms, Some(0));
        // the serve chosen: its time moves all, the correction with them
        screen.key(key!(up));
        while screen.selected > 0 {
            screen.key(key!(up));
        }
        assert_eq!(screen.time_effect(), Some(TimeEffect::OnlyThis));
        write_time(&mut screen, "0:01.0");
        assert_eq!(screen.events[0].offset_ms, Some(1_000));
        assert_eq!(screen.events[block].offset_ms, Some(0), "only the serve");
        assert_eq!(screen.anchored(), Some(event_ref(&screen.events[0])));
        // back to automatic: no correction (and here not lined up)
        screen.key(key!(r));
        assert!(screen.profile.as_ref().unwrap().corrections.is_empty());
        assert!(screen.events.iter().all(|e| e.corrected_ms.is_none()));
    }

    /// The file starting at midnight of the match: each event at its time
    /// from it, the video a little before it.
    #[test]
    fn the_events_lined_up_from_the_start_of_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut screen = with_file(&dir, "20150125 000000.mp4");
        let m = &screen.the_match;
        let start = start_from_name(
            std::path::Path::new("20150125 000000.mp4"),
            *m.date.offset(),
        )
        .unwrap();
        let anchor = video::anchor(screen.profile.as_ref().unwrap(), m).unwrap();
        assert_eq!(anchor.at, start.to_utc());
        let mut sets: Vec<_> = m.sets.iter().collect();
        sets.sort_by_key(|s| s.set_number);
        let expected: Vec<Option<i64>> = sets
            .iter()
            .flat_map(|s| {
                s.events
                    .iter()
                    .map(|e| Some(offset_ms(&anchor, e.timestamp)))
            })
            .collect();
        let offsets: Vec<Option<i64>> = screen.events.iter().map(|e| e.offset_ms).collect();
        assert_eq!(offsets, expected);
        assert_eq!(screen.events.first().map(|e| e.set_number), Some(1));
        assert_eq!(screen.events.last().map(|e| e.set_number), Some(3));
        // the keys choose, Enter goes 2 s before (not before the start)
        screen.key(key!(down));
        screen.key(key!(down));
        assert_eq!(screen.selected, 2);
        assert!(screen.take_scroll().is_some());
        assert!(screen.take_scroll().is_none());
        let at = expected[2].unwrap();
        assert_eq!(
            screen.event_target(2),
            Some((at - 2000).max(0).unsigned_abs())
        );
        screen.key(key!(up));
        screen.key(key!(up));
        screen.key(key!(up));
        assert_eq!(screen.selected, 0);
        // the file isn't there: said, no player
        assert!(screen.player.is_none());
        assert_eq!(screen.missing, [0]);
        // asked to be shown: still not there, nothing opened
        screen.update(Message::ShowFile(0));
        assert_eq!(screen.missing, [0]);
        assert_eq!(screen.failed, None);
        let s = crate::strings::strings(scout4all_core::shapes::enums::LanguageEnum::It);
        assert_eq!(
            screen.alignment(s).0,
            ui::fill(s.aligned_file, &[s.date_time(&start)])
        );
        // taken out: nothing left to miss, or to show
        screen.update(Message::RemoveFile(0));
        assert!(screen.missing.is_empty());
        screen.update(Message::ShowFile(0));
    }

    /// By hand: a time written moves only the event chosen; tied to a
    /// moment of the video, the others the same distance from it as their
    /// times; shifted, then back to the start of the file. Kept when the
    /// screen opens again.
    #[test]
    fn the_events_lined_up_by_hand() {
        let dir = tempfile::tempdir().unwrap();
        let mut screen = with_file(&dir, "20150125 000000.mp4");
        let automatic: Vec<Option<i64>> = screen.events.iter().map(|e| e.offset_ms).collect();
        let distance = |events: &[VideoEvent]| -> Vec<i64> {
            events
                .iter()
                .map(|e| (e.timestamp - events[0].timestamp).num_milliseconds())
                .collect()
        };
        screen.key(key!(down));
        screen.key(key!(down));
        screen.key(key!(t));
        assert!(screen.focus_id().is_some());
        // while written, the keys don't choose
        screen.key(key!(down));
        assert_eq!(screen.selected, 2);
        screen.update(Message::TimeInput("1:0x".into()));
        screen.update(Message::TimeSubmit);
        assert!(screen.invalid_time && screen.editing.is_some());
        screen.update(Message::TimeInput("1:00.5".into()));
        screen.update(Message::TimeSubmit);
        assert!(screen.editing.is_none() && !screen.invalid_time);
        assert_eq!(screen.events[2].offset_ms, Some(60_500));
        assert_eq!(
            screen.events[1].offset_ms, automatic[1],
            "only the one chosen"
        );
        assert_eq!(screen.anchored(), None);
        screen.key(key!(backspace));
        assert_eq!(screen.events[2].offset_ms, automatic[2]);
        // tied: all of them move
        screen.anchor_event(60_500);
        assert_eq!(screen.events[2].offset_ms, Some(60_500));
        assert_eq!(screen.anchored(), Some(event_ref(&screen.events[2])));
        let first = screen.events[0].offset_ms.unwrap();
        let offsets: Vec<i64> = screen
            .events
            .iter()
            .map(|e| e.offset_ms.unwrap() - first)
            .collect();
        assert_eq!(offsets, distance(&screen.events));
        // half a second later, all of them
        screen.key(key!(']'));
        assert_eq!(screen.events[2].offset_ms, Some(61_000));
        screen.key(key!('['));
        screen.key(key!('['));
        assert_eq!(screen.events[2].offset_ms, Some(60_000));
        // opened again: as left
        let (core, team, m) = (
            screen.core.clone(),
            screen.team_id.clone(),
            screen.match_id.clone(),
        );
        let mut again =
            VideoScreen::new(core, dir.path().to_path_buf(), team, m, MatchSide::A).unwrap();
        assert_eq!(again.events[2].offset_ms, Some(60_000));
        again.key(key!(r));
        let back: Vec<Option<i64>> = again.events.iter().map(|e| e.offset_ms).collect();
        assert_eq!(back, automatic);
        assert_eq!(again.anchored(), None);
    }

    /// The screen ticked until the copies are over.
    fn copied(screen: &mut VideoScreen) {
        for _ in 0..1000 {
            if !screen.copying() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            screen.update(Message::Tick);
        }
        panic!("still copying");
    }

    fn saved(screen: &VideoScreen) -> Vec<String> {
        screen.files().iter().map(|f| f.path.clone()).collect()
    }

    /// Off at first; chosen, kept, and the files added are copied before
    /// the match points to them, the originals left. Meanwhile the files
    /// aren't touched.
    #[test]
    fn the_files_added_copied_into_the_archive() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let original = outside.path().join("gara.mp4");
        std::fs::write(&original, b"video").unwrap();
        let mut screen = with_file(&dir, "there.mp4");
        assert!(!screen.copy_added);
        screen.update(Message::CopyAdded);
        assert!(copy::chosen(dir.path()));
        screen.update(Message::Chosen(vec![original.clone()]));
        assert!(screen.copying() && screen.awake());
        assert_eq!(saved(&screen), ["there.mp4"], "not before the copy");
        screen.update(Message::RemoveFile(0));
        assert_eq!(saved(&screen), ["there.mp4"]);
        assert!(matches!(screen.key(key!(c)), Outcome::Stay));
        copied(&mut screen);
        assert!(saved(&screen).contains(&".videos/gara.mp4".to_string()));
        assert_eq!(
            std::fs::read(dir.path().join(".videos/gara.mp4")).unwrap(),
            b"video"
        );
        // the copy told what the original is
        let copy = screen
            .files()
            .into_iter()
            .find(|f| f.path == ".videos/gara.mp4");
        assert_eq!(
            copy.map(|f| (f.size, f.sha256)),
            Some((
                Some(5),
                Some(
                    "0cab1c9617404faf2b24e221e189ca5945813e14d3f766345b09ca13bbe28ffc".to_string()
                )
            ))
        );
        assert!(original.exists());
        assert!(screen.told.is_empty() && screen.failed.is_none());
    }

    /// Taking off a file the archive holds asks whether to delete it: off
    /// every time, then a second warning; Esc leaves everything. One
    /// outside goes at once, only the link.
    #[test]
    fn a_file_of_the_archive_taken_off_and_deleted_when_asked() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let held = dir.path().join("held.mp4");
        let external = outside.path().join("external.mp4");
        std::fs::write(&held, b"video").unwrap();
        std::fs::write(&external, b"video").unwrap();
        let mut screen = with_file(&dir, "held.mp4");
        screen.update(Message::RemoveFile(0));
        assert!(screen.removing.is_some());
        screen.key(BACK_KEY);
        assert!(screen.removing.is_none());
        assert_eq!(saved(&screen), ["held.mp4"]);

        // only taken off
        screen.update(Message::RemoveFile(0));
        screen.key(key!(enter));
        assert!(saved(&screen).is_empty());
        assert!(held.is_file());

        screen.update(Message::Chosen(vec![external.clone()]));
        screen.update(Message::RemoveFile(0));
        assert!(screen.removing.is_none() && saved(&screen).is_empty());
        assert!(external.is_file());

        screen.update(Message::Chosen(vec![held.clone()]));
        screen.update(Message::RemoveFile(0));
        screen.key(key!(v));
        screen.key(key!(enter));
        assert!(held.is_file(), "not before the second warning");
        assert_eq!(saved(&screen), ["held.mp4"]);
        screen.key(BACK_KEY);
        assert_eq!(saved(&screen), ["held.mp4"]);
        screen.update(Message::RemoveFile(0));
        screen.update(Message::ToggleRemoved);
        screen.update(Message::ConfirmRemoval);
        screen.update(Message::ConfirmRemoval);
        assert!(saved(&screen).is_empty() && screen.told.is_empty());
        assert!(!held.exists());
        assert!(dir.path().join("held.mp4.trashed").is_file() || cfg!(windows));
    }

    /// The files already of the match copied when asked: only the ones
    /// outside the archive and there, under their names, and said where
    /// the originals are.
    #[test]
    fn the_files_of_the_match_copied_into_the_archive() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let original = outside.path().join("gara.mp4");
        std::fs::write(&original, b"video").unwrap();
        let missing = outside.path().join("lost.mp4");
        let mut screen = with_file(&dir, "there.mp4");
        screen.update(Message::RemoveFile(0));
        screen.update(Message::Chosen(vec![original.clone(), missing.clone()]));
        assert_eq!(screen.outside_archive().len(), 1);
        screen.update(Message::CopyFiles);
        copied(&mut screen);
        let mut now = saved(&screen);
        now.sort();
        let mut expected = vec![
            ".videos/gara.mp4".to_string(),
            missing.display().to_string(),
        ];
        expected.sort();
        assert_eq!(now, expected);
        assert!(screen.outside_archive().is_empty());
        let s = crate::strings::strings(scout4all_core::shapes::enums::LanguageEnum::It);
        let said: Vec<(Level, String)> = screen.told.iter().map(|t| told_said(t, s)).collect();
        assert_eq!(
            said,
            [(
                Level::Info,
                ui::fill(s.copied_originals, &[original.display().to_string()])
            )]
        );
        assert!(original.exists());
    }

    /// The files not found looked for by name in the folder chosen: linked
    /// again and said, the ones not there still missing.
    #[test]
    fn the_missing_files_found_again_in_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let moved = tempfile::tempdir().unwrap();
        let mut screen = with_file(&dir, "lost.mp4");
        assert!(matches!(screen.update(Message::Relink), Outcome::Relink));
        let s = crate::strings::strings(scout4all_core::shapes::enums::LanguageEnum::It);
        let said = |screen: &VideoScreen| -> Vec<(Level, String)> {
            screen.told.iter().map(|t| told_said(t, s)).collect()
        };
        // given up, then a folder without it
        screen.update(Message::RelinkIn(None));
        assert!(screen.told.is_empty());
        screen.update(Message::RelinkIn(Some(moved.path().to_path_buf())));
        let left = ui::fill(s.relink_left, &["lost.mp4".to_string()]);
        assert_eq!(said(&screen), [(Level::Warning, left)]);
        assert_eq!(saved(&screen), ["lost.mp4"]);
        let there = moved.path().join("lost.mp4");
        std::fs::write(&there, b"video").unwrap();
        screen.update(Message::RelinkIn(Some(moved.path().to_path_buf())));
        assert_eq!(saved(&screen), [there.display().to_string()]);
        assert!(screen.missing.is_empty() && screen.failed.is_none());
        assert_eq!(
            said(&screen),
            [(Level::Info, "1 file ricollegato".to_string())]
        );
        assert!(matches!(screen.update(Message::Relink), Outcome::Stay));
    }

    /// A file used by another match of the archive: added all the same,
    /// and said which match.
    #[test]
    fn the_other_matches_using_a_file_said() {
        let dir = tempfile::tempdir().unwrap();
        let (core, team, one) = imported(&dir);
        let (_, other_team, two) = imported(&dir);
        let path = dir.path().join("torneo.mp4");
        let open = |team: &str, m: &str| {
            VideoScreen::new(
                core.clone(),
                dir.path().to_path_buf(),
                team.to_string(),
                m.to_string(),
                MatchSide::A,
            )
            .unwrap()
        };
        let mut first = open(&team, &one);
        first.update(Message::Chosen(vec![path.clone()]));
        assert!(first.told.is_empty());
        let mut second = open(&other_team, &two);
        second.update(Message::Chosen(vec![path]));
        assert_eq!(saved(&second), ["torneo.mp4"]);
        let s = crate::strings::strings(scout4all_core::shapes::enums::LanguageEnum::It);
        let (level, said) = told_said(&second.told[0], s);
        assert_eq!(level, Level::Warning);
        assert!(
            said.starts_with("“torneo.mp4”") && said.contains(&first.the_match.opponent),
            "{said}"
        );
    }

    /// Files added at once in the order of their starts, then moved and
    /// taken out: saved each time.
    #[test]
    fn the_files_of_the_video() {
        let dir = tempfile::tempdir().unwrap();
        let mut screen = with_file(&dir, "20150125 190000.mp4");
        let names = |screen: &VideoScreen| -> Vec<String> {
            screen.files().iter().map(|f| f.path.clone()).collect()
        };
        screen.update(Message::Chosen(vec![
            dir.path().join("20150125 200000.mp4"),
            dir.path().join("20150125 180000.mp4"),
            dir.path().join("20150125 190000.mp4"),
        ]));
        assert_eq!(
            names(&screen),
            [
                "20150125 180000.mp4",
                "20150125 190000.mp4",
                "20150125 200000.mp4"
            ]
        );
        screen.update(Message::MoveFile(2, true));
        screen.update(Message::RemoveFile(0));
        let saved = ["20150125 200000.mp4", "20150125 190000.mp4"];
        assert_eq!(names(&screen), saved);
        let (core, team, m) = (
            screen.core.clone(),
            screen.team_id.clone(),
            screen.match_id.clone(),
        );
        let again =
            VideoScreen::new(core, dir.path().to_path_buf(), team, m, MatchSide::A).unwrap();
        assert_eq!(names(&again), saved);
        // the first file starts the video: the events from it
        let first = video::anchor(again.profile.as_ref().unwrap(), &again.the_match).unwrap();
        let start = start_from_name(
            std::path::Path::new(saved[0]),
            *again.the_match.date.offset(),
        );
        assert_eq!(Some(first.at), start.map(|t| t.to_utc()));
    }

    /// The event seen chosen as the video goes, at its time (not the 2 s
    /// before the video goes to), from the one gone to; the keys stop it,
    /// going to an event starts it again.
    #[test]
    fn the_event_chosen_follows_the_video() {
        let dir = tempfile::tempdir().unwrap();
        let mut screen = with_file(&dir, "20150125 000000.mp4");
        let rally = screen
            .events
            .iter()
            .position(|e| e.offset_ms > screen.events[0].offset_ms)
            .unwrap();
        let at =
            |screen: &VideoScreen, i: usize| screen.events[i].offset_ms.unwrap().unsigned_abs();
        // gone to: that one, even with an event 2 s before
        screen.go_to_event(rally);
        screen.follow_video(at(&screen, rally));
        assert_eq!(screen.selected, rally);
        // played from 2 s before it (moved by hand): not yet it, the one
        // before; at its time, it
        screen.seek(at(&screen, rally) - LEAD_MS.unsigned_abs());
        screen.follow_video(at(&screen, rally) - LEAD_MS.unsigned_abs());
        assert!(at(&screen, screen.selected) < at(&screen, rally));
        screen.follow_video(at(&screen, rally));
        assert_eq!(at(&screen, screen.selected), at(&screen, rally));
        // the seek on the frame a little before, or the old position still
        // read: the one gone to stays chosen (clicked, it wasn't chosen)
        screen.go_to_event(rally);
        screen.follow_video(at(&screen, rally) - 16);
        assert_eq!(screen.selected, rally);
        screen.follow_video(0);
        assert_eq!(screen.selected, rally);
        // the video past an event after it: that one
        let next = (0..screen.events.len())
            .filter(|i| at(&screen, *i) > at(&screen, rally))
            .min_by_key(|i| at(&screen, *i))
            .unwrap();
        screen.follow_video(at(&screen, next));
        assert_eq!(at(&screen, screen.selected), at(&screen, next));
        // moved by hand a little before its time: the latest one before it
        screen.seek(at(&screen, rally) - 1);
        screen.follow_video(at(&screen, rally) - 1);
        let before = screen.selected;
        assert_ne!(before, rally);
        assert!(at(&screen, before) < at(&screen, rally));
        assert!(
            (0..screen.events.len())
                .all(|i| at(&screen, i) <= at(&screen, before)
                    || at(&screen, i) >= at(&screen, rally))
        );
        assert!(screen.take_scroll().is_some());
        // at its time again: one at that time (the fixture has events of
        // other sets at the same times)
        screen.follow_video(at(&screen, rally));
        assert_eq!(at(&screen, screen.selected), at(&screen, rally));
        // chosen with the keys: the video doesn't move it
        screen.key(key!(down));
        let chosen = screen.selected;
        screen.follow_video(0);
        assert_eq!(screen.selected, chosen);
        // going to an event follows again, from it
        screen.key(key!(enter));
        screen.follow_video(at(&screen, rally));
        assert_eq!(screen.selected, chosen);
        let later = (0..screen.events.len())
            .filter(|i| at(&screen, *i) > at(&screen, chosen))
            .min_by_key(|i| at(&screen, *i))
            .unwrap();
        screen.follow_video(at(&screen, later));
        assert_eq!(at(&screen, screen.selected), at(&screen, later));
    }

    #[test]
    fn the_event_seen() {
        let dir = tempfile::tempdir().unwrap();
        let screen = with_file(&dir, "20150125 000000.mp4");
        let events = &screen.events;
        let first = target(&events[0], LEAD_MS).unwrap();
        // the later in the list of the ones at the same time
        let same = events
            .iter()
            .rposition(|e| e.offset_ms == events[0].offset_ms)
            .unwrap();
        assert_eq!(current(events, first, LEAD_MS), Some(same));
        let unplaced = with_file(&tempfile::tempdir().unwrap(), "match.mp4");
        assert_eq!(current(&unplaced.events, 10_000_000, LEAD_MS), None);
    }

    /// In clip mode, the event gone to stops a little after it; moved by
    /// hand, no stop; mode off, no clip.
    #[test]
    fn a_clip_of_the_event() {
        let dir = tempfile::tempdir().unwrap();
        let mut screen = with_file(&dir, "20150125 000000.mp4");
        let i = 3;
        let end = screen.events[i].offset_ms.unwrap().unsigned_abs() + screen.after_ms();
        screen.key(key!(enter));
        assert_eq!(screen.clip_end, None);
        screen.key(key!(k));
        screen.go_to_event(i);
        assert!(!screen.clip_over(end - 1));
        assert!(screen.clip_over(end));
        // once
        assert!(!screen.clip_over(end + 1));
        screen.go_to_event(i);
        screen.update(Message::Step(true));
        assert!(!screen.clip_over(end));
        screen.go_to_event(i);
        screen.update(Message::Clip);
        assert!(!screen.clip && !screen.clip_over(end));
    }

    /// The serves of the match picked in its statistics (the fixture has
    /// only aces): only those in
    /// With the actions picked, their clips on the bar: in order, from the
    /// margin before to the margin after, the overlapping ones as one, the
    /// one playing told apart.
    #[test]
    fn the_clips_of_the_actions_picked_on_the_bar() {
        let dir = tempfile::tempdir().unwrap();
        let screen = with_file(&dir, "20150125 000000.mp4");
        assert!(screen.spans().is_empty(), "no actions picked: no clips");
        let (core, team, m) = (
            screen.core.clone(),
            screen.team_id.clone(),
            screen.match_id.clone(),
        );
        let pick = scout4all_mobile::ClipPick {
            scope: scout4all_mobile::StatsScope::Match,
            event: scout4all_core::shapes::enums::EventTypeEnum::S,
            filter: scout4all_mobile::DetailFilter::default(),
            evals: vec![],
            zone: None,
            target: None,
        };
        let refs = core.match_clips(&team, &m, &pick).unwrap();
        let mut screen = VideoScreen::with_clips(
            core,
            dir.path().to_path_buf(),
            team,
            m,
            MatchSide::A,
            refs,
            "Serve".into(),
        )
        .unwrap();
        let spans = screen.spans();
        assert!(!spans.is_empty());
        // in order, apart, each from its margin before to its margin after
        assert!(spans.windows(2).all(|w| w[0].to_ms < w[1].from_ms));
        let first = screen
            .events
            .iter()
            .filter_map(|e| e.offset_ms)
            .min()
            .unwrap();
        // from the margin before, not before the start of the video
        assert_eq!(spans[0].from_ms, first.unsigned_abs().saturating_sub(5000));
        assert!(spans[0].to_ms >= first.unsigned_abs() + 5000);
        // the clips playing: the one with the action chosen in it
        let playing = |screen: &VideoScreen, at: u64| {
            let playing: Vec<ClipSpan> =
                screen.spans().into_iter().filter(|sp| sp.playing).collect();
            playing.len() == 1 && playing[0].from_ms <= at && at <= playing[0].to_ms
        };
        let chosen = screen.event_target(screen.selected).unwrap();
        assert!(playing(&screen, chosen), "the one chosen playing");
        // the next one playing
        let next = screen.next_clip().unwrap();
        screen.go_to_event(next);
        let chosen = screen.event_target(next).unwrap();
        assert!(playing(&screen, chosen));
        // the margins chosen
        screen.update(Message::MarginInput(Margin::Before, "30".into()));
        screen.update(Message::MarginInput(Margin::After, "20".into()));
        let wider = screen.spans();
        assert_eq!(
            wider[0].from_ms,
            first.unsigned_abs().saturating_sub(30_000)
        );
        assert!(wider[0].to_ms >= first.unsigned_abs() + 20_000);
    }

    /// With the actions picked, a click on the strip: on a clip, it goes
    /// to its start and plays it, the one playing on the strip; between
    /// them, to that point of the video, no clip to stop at. On wide and
    /// narrow windows.
    #[test]
    fn the_strip_clicked() {
        use scout4all_mobile::strip::{MOUSE_REACH, strip_bars, strip_clicked};
        let dir = tempfile::tempdir().unwrap();
        let screen = with_file(&dir, "20150125 000000.mp4");
        let (core, team, m) = (
            screen.core.clone(),
            screen.team_id.clone(),
            screen.match_id.clone(),
        );
        let pick = scout4all_mobile::ClipPick {
            scope: scout4all_mobile::StatsScope::Match,
            event: scout4all_core::shapes::enums::EventTypeEnum::S,
            filter: scout4all_mobile::DetailFilter::default(),
            evals: vec![],
            zone: None,
            target: None,
        };
        let refs = core.match_clips(&team, &m, &pick).unwrap();
        let mut screen = VideoScreen::with_clips(
            core,
            dir.path().to_path_buf(),
            team,
            m,
            MatchSide::A,
            refs,
            "Serve".into(),
        )
        .unwrap();
        // the actions 2 s apart: clips of 1 s, apart
        screen.update(Message::MarginInput(Margin::Before, "0".into()));
        screen.update(Message::MarginInput(Margin::After, "1".into()));
        let spans = screen.spans();
        assert!(spans.len() > 2);
        let duration = spans.iter().map(|sp| sp.to_ms).max().unwrap() + 60_000;
        screen.status = Some(Status {
            frame: None,
            position_ms: 0,
            duration_ms: duration,
            playing: false,
            speed: 1.0,
            error: None,
        });
        assert_eq!(screen.selected, 0);
        for width in [1600.0_f32, 700.0, 240.0] {
            let bars = strip_bars(&spans, duration, width);
            // the middle of each clip: the clip there
            for (sp, bar) in spans.iter().zip(&bars) {
                let middle = (bar.from + bar.to) / 2.0;
                let click = strip_clicked(&spans, duration, width, middle, MOUSE_REACH);
                let StripClick::Clip { event } = click else {
                    panic!("{width}: {click:?} on the clip of {}", sp.event)
                };
                let near = bars[spans.iter().position(|s| s.event == event).unwrap()];
                assert!(near.from <= middle + 4.0 && middle - 4.0 <= near.to);
            }
        }
        // the third clip clicked: chosen, from its start, played to its end
        let third = spans[2];
        let bar = strip_bars(&spans, duration, 1600.0)[2];
        let click = strip_clicked(
            &spans,
            duration,
            1600.0,
            (bar.from + bar.to) / 2.0,
            MOUSE_REACH,
        );
        assert_eq!(click, StripClick::Clip { event: third.event });
        screen.update(Message::Strip(click));
        assert_eq!(screen.selected, third.event as usize);
        assert_eq!(screen.position(), third.from_ms);
        assert!(screen.clip_end.is_some(), "played to its end");
        let now = screen.spans();
        assert_eq!(
            now.iter()
                .filter(|sp| sp.playing)
                .map(|sp| sp.event)
                .collect::<Vec<_>>(),
            [third.event],
            "the one playing on the strip"
        );
        // between the first two: the video there, no clip to stop at
        let bars = strip_bars(&spans, duration, 1600.0);
        let x = (bars[0].to + bars[1].from) / 2.0;
        assert!(bars[1].from - bars[0].to > 10.0, "room between them");
        let StripClick::At { ms } = strip_clicked(&spans, duration, 1600.0, x, MOUSE_REACH) else {
            panic!("between the clips")
        };
        assert!(spans[0].to_ms < ms && ms < spans[1].from_ms);
        screen.update(Message::Strip(StripClick::At { ms }));
        assert_eq!(screen.position(), ms);
        assert!(screen.clip_end.is_none());
    }

    /// the list, the first one played at once in clip mode, then the next
    /// one at the end of each clip; out of sequence (`s`), it stops.
    #[test]
    fn the_actions_picked_one_after_the_other() {
        let dir = tempfile::tempdir().unwrap();
        let screen = with_file(&dir, "20150125 000000.mp4");
        let (core, team, m) = (
            screen.core.clone(),
            screen.team_id.clone(),
            screen.match_id.clone(),
        );
        let pick = scout4all_mobile::ClipPick {
            scope: scout4all_mobile::StatsScope::Match,
            event: scout4all_core::shapes::enums::EventTypeEnum::S,
            filter: scout4all_mobile::DetailFilter::default(),
            evals: vec![],
            zone: None,
            target: None,
        };
        let refs = core.match_clips(&team, &m, &pick).unwrap();
        assert_eq!(refs.len(), 72, "the aces of the match");
        let mut screen = VideoScreen::with_clips(
            core,
            dir.path().to_path_buf(),
            team,
            m,
            MatchSide::A,
            refs.clone(),
            "Serve".into(),
        )
        .unwrap();
        assert!(screen.is_clips());
        assert_eq!(
            screen.events.iter().map(event_ref).collect::<Vec<_>>(),
            refs
        );
        // the first one played, in clip mode, from 5 s before it
        assert!(screen.clip);
        assert_eq!(screen.selected, 0);
        let first = screen.events[0].offset_ms.unwrap();
        assert_eq!(
            screen.event_target(0),
            Some((first - 5000).max(0).unsigned_abs())
        );
        let end = |screen: &VideoScreen| screen.clip_end.unwrap();
        let first_end = end(&screen);
        // its clip over: the next one
        screen.reached(first_end);
        assert_eq!(screen.selected, 1);
        assert!(end(&screen) > first_end);
        // out of sequence: the clip over, it stays and stops
        screen.key(key!(s));
        assert!(!screen.sequence);
        screen.reached(end(&screen));
        assert_eq!(screen.selected, 1);
        assert_eq!(screen.clip_end, None);
        // the last one: nothing after it
        screen.key(key!(s));
        let last = screen.events.len() - 1;
        screen.go_to_event(last);
        screen.reached(end(&screen));
        assert_eq!(screen.selected, last);
        assert_eq!(screen.clip_end, None);
        // two at the same time (DataVolley, a rally): seen once
        screen.events[2].offset_ms = screen.events[1].offset_ms;
        screen.go_to_event(1);
        screen.reached(end(&screen));
        assert_eq!(screen.selected, 3);
        // `s` does nothing with the whole match
        let mut whole = with_file(&tempfile::tempdir().unwrap(), "20150125 000000.mp4");
        whole.key(key!(s));
        assert!(whole.sequence && !whole.is_clips());
    }

    /// The real match (TODO/001, files in ~/Downloads): the attacks from 4
    /// of the outside hitter with the most, their time in the video, to
    /// look at the frames with ffmpeg. `cargo test -p scout4all-desktop --
    /// --ignored real_clips --nocapture`
    #[test]
    #[ignore]
    fn real_clips() {
        let home = std::env::var("HOME").unwrap();
        let downloads = PathBuf::from(home).join("Downloads");
        // `S4A_CLIPS_DIR`: the data kept there, to open in the app
        let temp = tempfile::tempdir().unwrap();
        let kept = std::env::var("S4A_CLIPS_DIR").map(PathBuf::from).ok();
        let dir = kept.as_deref().unwrap_or(temp.path());
        let core = Scout4All::for_tests(dir.to_string_lossy().into_owned(), "it".into()).unwrap();
        let bytes = std::fs::read(downloads.join("&And03 CORTONA V vs POLISPORTIV.dvw")).unwrap();
        let day = core.preview_dvw(bytes.clone()).unwrap().days[0].clone();
        let choice = DvwChoice {
            opponent: DvwOpponent::Name,
            side: DvwSide::Home,
            day,
            max_substitutions: 6,
            team_id: None,
            classification: core.classifications().first().map(|c| c.value),
            gender: core.genders().first().map(|g| g.value),
            country: core.countries("Ital".into()).first().map(|c| c.value),
        };
        let imported = core.import_dvw(bytes, choice.clone()).unwrap();
        let (team, m) = (imported.team_id, imported.match_id);
        // another match of the team, without its video
        let cascina = std::fs::read(downloads.join("&And01 CORTONA V vs CASCINA 2.dvw")).unwrap();
        let other = DvwChoice {
            team_id: Some(team.clone()),
            day: core.preview_dvw(cascina.clone()).unwrap().days[0].clone(),
            ..choice
        };
        if let Err(e) = core.import_dvw(cascina, other) {
            println!("Cascina not imported: {e}");
        }
        let (the_match, _) = core.video(&team, &m).unwrap();
        let files = ["20261101 175252.mp4", "20261101 185442.mp4"]
            .iter()
            .map(|name| {
                let path = downloads.join(name);
                VideoFile {
                    name: None,
                    path: video::stored_path(dir, &path),
                    start: start_from_name(&path, *the_match.date.offset()),
                    ..Default::default()
                }
            })
            .collect();
        let profile = VideoProfile {
            files,
            ..Default::default()
        };
        core.save_video(&the_match, &profile).unwrap();
        use scout4all_core::shapes::enums::EventTypeEnum::A;
        use scout4all_mobile::{ClipPick, DetailFilter, MatchSide, StatsScope};
        let detail = core
            .match_detail(
                team.clone(),
                m.clone(),
                MatchSide::A,
                StatsScope::Match,
                A,
                DetailFilter::default(),
            )
            .unwrap();
        let f = detail.fundamental.unwrap();
        for p in &f.players {
            println!(
                "{} {} {}: {} attacks",
                p.player.number, p.player.name, p.player.role, p.total
            );
        }
        for set in &the_match.sets {
            let all = set.events.len();
            let inverted = set.events.iter().filter(|e| e.flags.inverted_p1()).count();
            println!(
                "set {}: {inverted} of {all} events with the P1 inverted",
                set.set_number
            );
        }
        let zone4 = f.zones.iter().find(|z| z.zone == 4).map(|z| z.share);
        println!("zone 4: {zone4:?}");
        let best = f
            .players
            .iter()
            .filter_map(|p| {
                let pick = ClipPick {
                    scope: StatsScope::Match,
                    event: A,
                    filter: DetailFilter {
                        players: vec![p.player.id.clone()],
                        ..DetailFilter::default()
                    },
                    evals: vec![],
                    zone: Some(4),
                    target: None,
                };
                let n = core.match_clips(&team, &m, &pick).ok()?.len();
                Some((n, p.player.name.clone(), pick))
            })
            .max_by_key(|(n, _, _)| *n)
            .unwrap();
        println!("from 4: {} by {}", best.0, best.1);
        let refs = core.match_clips(&team, &m, &best.2).unwrap();
        let screen = VideoScreen::with_clips(
            core,
            dir.to_path_buf(),
            team,
            m,
            MatchSide::A,
            refs,
            best.1.clone(),
        )
        .unwrap();
        for e in &screen.events {
            println!(
                "set {} #{} {} {:?} {}-{} at {:?} ms",
                e.set_number,
                e.event.index,
                e.event.event.name,
                e.event.event.symbol,
                e.event.score_us,
                e.event.score_them,
                e.offset_ms
            );
        }
    }

    /// The serves of a team in two matches, each with its video: the first
    /// match played, at the end of its last clip the next match opened
    /// (in sequence), PgUp back to the first.
    #[test]
    fn the_actions_of_a_team_match_after_match() {
        use crate::stats::tests::{match_against, team_with_two_matches, with_a_video};
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let team = team_with_two_matches(&core);
        let (arezzo, siena) = (
            match_against(&core, &team, "Arezzo"),
            match_against(&core, &team, "Siena"),
        );
        with_a_video(&core, &team, &arezzo);
        with_a_video(&core, &team, &siena);
        let pick = scout4all_mobile::ClipPick {
            scope: scout4all_mobile::StatsScope::Match,
            event: scout4all_core::shapes::enums::EventTypeEnum::S,
            filter: scout4all_mobile::DetailFilter::default(),
            evals: vec![],
            zone: None,
            target: None,
        };
        let period = scout4all_mobile::AnalysisPeriod::LastMatches { count: 4 };
        let matches = core.team_clips(&team, &period, None, None, &pick).unwrap();
        assert_eq!(matches.len(), 2);
        let mut screen =
            VideoScreen::with_tour(core, dir.path().to_path_buf(), matches, "Serve".into())
                .unwrap();
        assert_eq!(screen.match_id, arezzo);
        assert_eq!(screen.events.len(), 3);
        // the clips of Arezzo one after the other, then Siena
        for _ in 0..3 {
            let end = screen.clip_end.unwrap();
            screen.reached(end);
        }
        assert_eq!(screen.match_id, siena);
        assert_eq!(screen.events.len(), 2);
        assert_eq!(screen.selected, 0);
        assert!(screen.clip_end.is_some(), "its first clip playing");
        // the last one: nothing after
        assert_eq!(screen.other_match(true), None);
        screen.key(key!(pageup));
        assert_eq!(screen.match_id, arezzo);
        assert!(screen.is_clips() && screen.sequence);
        // out of sequence, the last clip of Arezzo stays there
        screen.key(key!(s));
        screen.go_to_event(2);
        screen.reached(screen.clip_end.unwrap());
        assert_eq!(screen.match_id, arezzo);
        // by hand, PgDn
        screen.key(key!(pagedown));
        assert_eq!(screen.match_id, siena);
        assert!(!screen.sequence, "the mode kept");
    }

    /// The video of the serves of a team in its matches: summed up before
    /// making it, each match after its card, the serves counted across the
    /// matches; a match without a video, with its file gone or not lined up
    /// left out and said why.
    #[test]
    fn the_video_of_the_actions_of_a_team() {
        use crate::stats::tests::{match_against, team_with_two_matches};
        let s = crate::strings::strings(scout4all_core::shapes::enums::LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let team = team_with_two_matches(&core);
        let (arezzo, siena) = (
            match_against(&core, &team, "Arezzo"),
            match_against(&core, &team, "Siena"),
        );
        // a file of the video starting just before the first event, or not
        // lined up (no start); the file there or not
        let video = |m: &str, lined_up: bool, there: bool| {
            let (the_match, _) = core.video(&team, m).unwrap();
            let first = the_match
                .sets
                .iter()
                .flat_map(|set| set.events.iter().map(|e| e.timestamp))
                .min()
                .unwrap();
            let path = dir.path().join(format!("{m}.mp4"));
            let _ = std::fs::remove_file(&path);
            if there {
                std::fs::copy(
                    concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/src/video/testdata/two_seconds.mp4"
                    ),
                    &path,
                )
                .unwrap();
            }
            let start =
                lined_up.then(|| (first - chrono::TimeDelta::milliseconds(500)).fixed_offset());
            let profile = VideoProfile {
                files: vec![VideoFile {
                    name: None,
                    path: video::stored_path(dir.path(), &path),
                    start,
                    ..Default::default()
                }],
                ..Default::default()
            };
            core.save_video(&the_match, &profile).unwrap();
        };
        let pick = scout4all_mobile::ClipPick {
            scope: scout4all_mobile::StatsScope::Match,
            event: scout4all_core::shapes::enums::EventTypeEnum::S,
            filter: scout4all_mobile::DetailFilter::default(),
            evals: vec![],
            zone: None,
            target: None,
        };
        let period = scout4all_mobile::AnalysisPeriod::LastMatches { count: 4 };
        let summed = |core: &Arc<Scout4All>| {
            let matches = core.team_clips(&team, &period, None, None, &pick).unwrap();
            let mut screen = VideoScreen::with_tour(
                core.clone(),
                dir.path().to_path_buf(),
                matches,
                "Battute".into(),
            )
            .unwrap();
            assert!(matches!(screen.key(key!(x)), Outcome::Montage));
            screen.start_montage(s);
            assert!(screen.montage.is_none(), "summed up first");
            screen
        };
        // both lined up: Arezzo then Siena, each after its card; its serves
        // a second apart at most, one piece a match, counted across
        video(&arezzo, true, true);
        video(&siena, true, true);
        let screen = summed(&core);
        let summary = screen.summary.as_ref().unwrap();
        assert_eq!(summary.actions, 5);
        assert!(summary.left_out.is_empty());
        let cards: Vec<(String, Vec<String>)> = summary
            .plan
            .matches
            .iter()
            .map(|m| {
                let title = m.title.clone().unwrap();
                let pieces = m
                    .pieces
                    .iter()
                    .map(|p| p.card.lines.last().unwrap().clone());
                (
                    title.title,
                    title.lines.into_iter().skip(1).chain(pieces).collect(),
                )
            })
            .collect();
        assert_eq!(
            cards,
            [
                (
                    "Arezzo".to_string(),
                    vec![
                        "Partita 1 di 2 · Azioni: 3".to_string(),
                        "1 / 2  (+2)".into()
                    ]
                ),
                (
                    "Siena".to_string(),
                    vec![
                        "Partita 2 di 2 · Azioni: 2".to_string(),
                        "2 / 2  (+1)".into()
                    ]
                ),
            ]
        );
        assert_eq!(
            left_out_said(&summary.left_out, s),
            None,
            "nothing left out, nothing said"
        );
        // the file of Siena gone, then Siena not lined up
        for (lined_up, there, why) in [
            (true, false, LeftOut::Unreadable),
            (false, true, LeftOut::NotLinedUp),
        ] {
            video(&siena, lined_up, there);
            let mut screen = summed(&core);
            let summary = screen.summary.as_ref().unwrap();
            assert_eq!(summary.actions, 3);
            assert_eq!(summary.plan.matches.len(), 1);
            assert_eq!(summary.left_out, [("Siena".to_string(), why)]);
            // cancelled: nothing made
            screen.update(Message::StopMontage);
            assert!(screen.summary.is_none() && screen.montage.is_none());
        }
        // Siena without a video: left out, said; Arezzo made, `x` again
        core.save_video(
            &core.video(&team, &siena).unwrap().0,
            &VideoProfile::default(),
        )
        .unwrap();
        let mut screen = summed(&core);
        let summary = screen.summary.as_ref().unwrap();
        assert_eq!(
            left_out_said(&summary.left_out, s).unwrap(),
            "Escluse: Siena (senza video)"
        );
        assert!(matches!(screen.key(key!(x)), Outcome::Stay));
        assert!(screen.summary.is_none() && screen.montage.is_some());
    }

    /// The seconds chosen in the settings: ← → (and the hints, the
    /// buttons) jump by them; out of clip mode the video goes that long
    /// before an event, in clip mode the margin before still counts.
    #[test]
    fn the_seconds_chosen_in_the_settings() {
        let dir = tempfile::tempdir().unwrap();
        Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into())
            .unwrap()
            .set_video_seconds(VideoSeconds {
                step_s: 12,
                lead_s: 0,
            })
            .unwrap();
        let mut screen = with_file(&dir, "20150125 000000.mp4");
        screen.status = Some(Status {
            frame: None,
            position_ms: 0,
            duration_ms: u64::MAX / 2,
            playing: false,
            speed: 1.0,
            error: None,
        });
        let i = 3;
        let at = screen.events[i].offset_ms.unwrap();
        assert_eq!(screen.event_target(i), Some(at.unsigned_abs()));
        screen.update(Message::WholeVideo);
        screen.seek(30_000);
        screen.key(key!(right));
        assert_eq!(screen.position(), 42_000);
        screen.key(key!(left));
        screen.key(key!(left));
        assert_eq!(screen.position(), 18_000);
        screen.key(key!(k));
        assert_eq!(screen.event_target(i), Some((at - 5000).unsigned_abs()));
    }

    /// Once lined up, the video before the first event (the warm-up) is
    /// left out: going back stops a little before it. "Redo the sync"
    /// shows it, to tie the events again; tying them leaves it out again.
    #[test]
    fn the_video_before_the_first_event_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let mut screen = with_file(&dir, "20150125 000000.mp4");
        screen.status = Some(Status {
            frame: None,
            position_ms: 0,
            duration_ms: u64::MAX / 2,
            playing: false,
            speed: 1.0,
            error: None,
        });
        let first = screen
            .events
            .iter()
            .filter_map(|e| e.offset_ms)
            .min()
            .unwrap();
        let start = (first - LEAD_MS).unsigned_abs();
        assert!(start > 0);
        assert_eq!(screen.start_ms(), start);
        screen.seek(0);
        assert_eq!(screen.position(), start);
        screen.key(key!(left));
        assert_eq!(screen.position(), start);
        // with the clips, their margin before
        screen.key(key!(k));
        assert_eq!(screen.start_ms(), (first - 5000).max(0).unsigned_abs());
        screen.key(key!(k));
        // the whole video, to tie the first event again
        screen.update(Message::WholeVideo);
        screen.seek(0);
        assert_eq!(screen.position(), 0);
        screen.select(0);
        screen.seek(1000);
        screen.update(Message::AnchorHere);
        assert!(!screen.whole);
        assert_eq!(screen.events[0].offset_ms, Some(1000));
        assert_eq!(screen.start_ms(), 0, "1 s in: from the start");
    }

    /// The actions picked made a video: `x` (or its button) asks for it,
    /// only with some picked; a piece of the video an action, from its
    /// margin before to its margin after, after a card telling it.
    #[test]
    fn the_video_of_the_actions_picked() {
        let s = crate::strings::strings(scout4all_core::shapes::enums::LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let mut whole = with_file(&dir, "20150125 000000.mp4");
        assert!(
            matches!(whole.key(key!(x)), Outcome::Stay),
            "no actions picked"
        );
        let serves: Vec<EventRef> = whole
            .events
            .iter()
            .filter(|e| e.event.event.event == scout4all_core::shapes::enums::EventTypeEnum::S)
            .map(event_ref)
            .collect();
        let mut screen = VideoScreen::with_clips(
            whole.core.clone(),
            dir.path().to_path_buf(),
            whole.team_id.clone(),
            whole.match_id.clone(),
            MatchSide::A,
            serves.clone(),
            "Battute".into(),
        )
        .unwrap();
        assert!(matches!(screen.key(key!(x)), Outcome::Montage));
        assert!(matches!(screen.update(Message::Montage), Outcome::Montage));
        let pieces = screen.match_plan(s).pieces;
        let spans = screen.spans();
        assert_eq!(
            pieces
                .iter()
                .map(|p| (p.from_ms, p.to_ms))
                .collect::<Vec<_>>(),
            spans
                .iter()
                .map(|sp| (sp.from_ms, sp.to_ms))
                .collect::<Vec<_>>()
        );
        let first = &pieces[0].card;
        assert!(first.title.starts_with("Battuta"), "{}", first.title);
        // the serves of the file 2 s apart: one piece, the others counted
        assert_eq!(pieces.len(), 1);
        assert_eq!(
            first.lines.last().unwrap(),
            &format!("1 / 1  (+{})", serves.len() - 1)
        );
        // who, the set and the score before it, which of how many
        assert_eq!(first.lines.len(), 3, "{:?}", first.lines);
        assert!(first.lines[1].starts_with("Set "), "{:?}", first.lines);
        // the file isn't there: why, said
        screen.start_montage(s);
        let deadline = Instant::now() + Duration::from_secs(5);
        while screen.montage.is_some() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
            screen.tick();
        }
        assert!(screen.montage.is_none());
        assert!(screen.failure().is_some());
        whole.key(BACK_KEY);
    }

    /// With some actions picked, how the match stands over the video still
    /// from all its events: the sets won before, the score after the last
    /// event passed.
    #[test]
    fn how_the_match_stands_with_the_actions_picked() {
        let dir = tempfile::tempdir().unwrap();
        let whole = with_file(&dir, "20150125 000000.mp4");
        let later: Vec<EventRef> = whole
            .events
            .iter()
            .filter(|e| e.set_number > 1)
            .map(event_ref)
            .collect();
        let mut screen = VideoScreen::with_clips(
            whole.core.clone(),
            dir.path().to_path_buf(),
            whole.team_id.clone(),
            whole.match_id.clone(),
            MatchSide::A,
            later,
            "Set 2–3".into(),
        )
        .unwrap();
        let at = screen.events[0].offset_ms.unwrap().unsigned_abs();
        screen.status = Some(Status {
            frame: None,
            position_ms: at,
            duration_ms: u64::MAX / 2,
            playing: false,
            speed: 1.0,
            error: None,
        });
        let seen = screen.standing().unwrap();
        assert_eq!(Some(seen.clone()), standing(&whole.events, at));
        assert_ne!(
            (seen.sets_us, seen.sets_them),
            (0, 0),
            "the first set counted"
        );
    }

    /// The actions picked its video can't hold are said before making it,
    /// and left out of it; all of them outside, nothing to make.
    #[test]
    fn the_actions_outside_the_video_said() {
        let dir = tempfile::tempdir().unwrap();
        let whole = with_file(&dir, "20150125 000000.mp4");
        let s = crate::strings::strings(scout4all_core::shapes::enums::LanguageEnum::It);
        let all: Vec<EventRef> = whole.events.iter().map(event_ref).collect();
        let count = all.len();
        let mut screen = VideoScreen::with_clips(
            whole.core.clone(),
            dir.path().to_path_buf(),
            whole.team_id.clone(),
            whole.match_id.clone(),
            MatchSide::A,
            all,
            "Tutto".into(),
        )
        .unwrap();
        let lasting = |ms: u64| {
            Some(Status {
                frame: None,
                position_ms: 0,
                duration_ms: ms,
                playing: false,
                speed: 1.0,
                error: None,
            })
        };
        screen.status = lasting(u64::MAX / 2);
        assert_eq!(screen.outside_notice(s), None);
        let half = screen.events[count / 2].offset_ms.unwrap().unsigned_abs();
        screen.status = lasting(half);
        let outside = outside_count(&screen.events, Some(half));
        assert!(outside > 0 && outside < count);
        assert_eq!(
            screen.outside_notice(s),
            Some(Outside::Some(format!(
                "Azioni fuori dal video, non incluse: {outside} su {count}"
            )))
        );
        assert!(screen.match_plan(s).pieces.iter().all(|p| p.from_ms < half));
        // a video ending before the first action
        screen.status = lasting(0);
        screen.events.retain(|e| e.offset_ms > Some(0));
        assert_eq!(
            screen.outside_notice(s),
            Some(Outside::All(s.montage_none.to_string()))
        );
        assert!(screen.match_plan(s).pieces.is_empty());
        screen.start_montage(s);
        assert!(screen.montage.is_none());
    }

    /// The events of the list marked: theirs (their point, their error),
    /// the point each ended won or lost, the direct errors; the score
    /// from 0–0 at each set.
    #[test]
    fn the_events_marked_by_team_point_and_error() {
        use scout4all_core::shapes::enums::EventTypeEnum::{OE, OS};
        let dir = tempfile::tempdir().unwrap();
        let screen = with_file(&dir, "20150125 000000.mp4");
        let mut before = (0, 0);
        let mut set = 0;
        let marks: Vec<(list::Mark, &VideoEvent)> = screen
            .events
            .iter()
            .map(|e| {
                if e.set_number != set {
                    (set, before) = (e.set_number, (0, 0));
                }
                let mark = list::Mark::of(e, before);
                before = (e.event.score_us, e.event.score_them);
                (mark, e)
            })
            .collect();
        assert!(marks.iter().any(|(m, _)| m.point == Some(true)));
        for (mark, e) in &marks {
            let event = e.event.event.event;
            assert_eq!(mark.theirs, matches!(event, OS | OE), "{event:?}");
            // their point is ours lost, their error ours won
            match event {
                OS => assert_eq!(mark.point, Some(false)),
                OE => assert_eq!((mark.point, mark.error), (Some(true), true)),
                _ => {}
            }
            if e.event.event.symbol.as_deref() == Some("=") {
                assert!(mark.error && mark.point == Some(false), "{e:?}");
            }
        }
        // the first of the second set from 0–0
        let second = marks.iter().find(|(_, e)| e.set_number == 2);
        assert!(second.is_some_and(
            |(m, e)| m.point.is_none() == (e.event.score_us + e.event.score_them == 0)
        ));
    }

    /// Over the video, how the match stands at that moment: nothing before
    /// the first event; then after the last event passed: its set, the sets
    /// won before it, the score, the phase and the rotation to come. `i`
    /// hides it and shows it again.
    #[test]
    fn how_the_match_stands_over_the_video() {
        let dir = tempfile::tempdir().unwrap();
        let mut screen = with_file(&dir, "20150125 000000.mp4");
        // the times of the file made up (sets starting at the same second):
        // a second after the other
        let events: Vec<VideoEvent> = screen
            .events
            .iter()
            .enumerate()
            .map(|(i, e)| VideoEvent {
                offset_ms: Some(1000 * (i as i64 + 1)),
                ..e.clone()
            })
            .collect();
        let first: i64 = 1000;
        assert_eq!(standing(&events, (first - 1).unsigned_abs()), None);
        // the last of the first set, then the first of the second
        let last = events.iter().rposition(|e| e.set_number == 1).unwrap();
        let next = &events[last + 1];
        let end = &events[last].event;
        let at = |e: &VideoEvent| e.offset_ms.unwrap().unsigned_abs();
        let seen = standing(&events, at(&events[last])).unwrap();
        assert_eq!(seen.set_number, 1);
        assert_eq!((seen.sets_us, seen.sets_them), (0, 0));
        assert_eq!(
            (seen.score_us, seen.score_them),
            (end.score_us, end.score_them)
        );
        let won = match end.score_us > end.score_them {
            true => (1, 0),
            false => (0, 1),
        };
        let seen = standing(&events, at(next)).unwrap();
        assert_eq!(seen.set_number, 2);
        assert_eq!((seen.sets_us, seen.sets_them), won);
        // a point of ours: we serve, a break to play
        let point = events
            .iter()
            .zip(events.iter().skip(1))
            .find(|(a, b)| {
                a.set_number == b.set_number
                    && b.event.score_us == a.event.score_us + 1
                    && b.offset_ms > a.offset_ms
            })
            .map(|(_, b)| b)
            .unwrap();
        let seen = standing(&events, at(point)).unwrap();
        assert_eq!(seen.phase, PhaseEnum::Break);
        assert!(seen.rotation.starts_with('P') || seen.rotation.starts_with('S'));
        assert!(screen.margins.overlay);
        screen.key(key!(i));
        assert!(!screen.margins.overlay);
        assert!(
            !Margins::read(&screen.dir).overlay,
            "kept for the next time"
        );
        screen.update(Message::Overlay);
        assert!(screen.margins.overlay);
    }

    /// The names of the teams over the video: whole when short, cut when
    /// long.
    #[test]
    fn the_names_over_the_video() {
        assert_eq!(
            overlay_name("POLISPORTIVA SAVINESE"),
            "POLISPORTIVA SAVINESE"
        );
        let long = "ASSOCIAZIONE SPORTIVA DILETTANTISTICA";
        assert_eq!(overlay_name(long), "ASSOCIAZIONE SPORTIVA…");
        assert_eq!(overlay_name(long).chars().count(), 22);
    }

    /// In clip mode the clip starts and ends the seconds chosen before and
    /// after the event: − and +, or written; saved for the next time; Esc
    /// leaves the field, not the screen. Out of clip mode, 2 s before.
    #[test]
    fn the_margins_of_the_clips() {
        let dir = tempfile::tempdir().unwrap();
        let mut screen = with_file(&dir, "20150125 000000.mp4");
        let i = 3;
        let at = screen.events[i].offset_ms.unwrap();
        let target = |screen: &VideoScreen| screen.event_target(i).unwrap();
        assert_eq!(target(&screen), (at - LEAD_MS).unsigned_abs());
        screen.key(key!(k));
        assert_eq!(target(&screen), (at - 5000).unsigned_abs());
        screen.update(Message::MarginStep(Margin::Before, 1));
        screen.update(Message::MarginStep(Margin::After, -1));
        assert_eq!(target(&screen), (at - 6000).unsigned_abs());
        screen.go_to_event(i);
        assert_eq!(screen.clip_end, Some(at.unsigned_abs() + 4000));
        // written: only digits, the field kept while empty
        screen.update(Message::MarginInput(Margin::After, String::new()));
        assert_eq!(screen.margins.after_s, 4);
        screen.update(Message::MarginInput(Margin::After, "1x2".into()));
        assert_eq!(screen.margins.after_s, 12);
        assert!(screen.focus_id().is_some());
        assert!(matches!(screen.key(BACK_KEY), Outcome::Stay));
        assert!(screen.focus_id().is_none());
        // the next time, as chosen
        let again = with_file(&dir, "20150125 000000.mp4");
        assert_eq!((again.margins.before_s, again.margins.after_s), (6, 12));
    }

    /// `w` (or the pill) asks for the own window and back; its window
    /// closed, the video is back in the screen.
    #[test]
    fn the_video_in_its_own_window() {
        let dir = tempfile::tempdir().unwrap();
        let mut screen = with_file(&dir, "20150125 000000.mp4");
        assert!(!screen.detached());
        screen.key(key!(w));
        assert!(screen.detached());
        screen.update(Message::Detach);
        assert!(!screen.detached());
        screen.key(key!(w));
        screen.attach();
        assert!(!screen.detached());
    }

    /// Esc leaves the time being written, then its panel, not the screen.
    #[test]
    fn esc_leaves_the_time_written() {
        let dir = tempfile::tempdir().unwrap();
        let mut screen = with_file(&dir, "20150125 000000.mp4");
        screen.key(key!(t));
        assert_eq!(screen.panel, Some(Panel::Sync), "the field is in its panel");
        assert!(matches!(screen.key(BACK_KEY), Outcome::Stay));
        assert!(screen.editing.is_none());
        assert!(matches!(screen.key(BACK_KEY), Outcome::Stay));
        assert_eq!(screen.panel, None);
        assert!(matches!(screen.key(BACK_KEY), Outcome::Back));
    }

    /// The panels over the video: one open at a time, its button again or
    /// Esc closes it; opening another leaves what was being written.
    /// The sync panel only with the events of the match.
    #[test]
    fn the_panels_over_the_video() {
        let dir = tempfile::tempdir().unwrap();
        let mut screen = with_file(&dir, "20150125 000000.mp4");
        let s = crate::strings::strings(scout4all_core::shapes::enums::LanguageEnum::It);
        let c = theme::colors(false);
        assert!(screen.panel_view(s, c).is_none());
        screen.update(Message::Panel(Panel::Sync));
        assert_eq!(screen.panel, Some(Panel::Sync));
        assert!(screen.panel_view(s, c).is_some());
        screen.update(Message::EditTime);
        screen.update(Message::Panel(Panel::Clip));
        assert_eq!(screen.panel, Some(Panel::Clip));
        assert!(screen.editing.is_none());
        assert!(!screen.clip, "opening the panel doesn't turn clips on");
        screen.update(Message::Clip);
        assert!(screen.clip);
        screen.update(Message::Panel(Panel::Clip));
        assert_eq!(screen.panel, None);
        screen.update(Message::Panel(Panel::Clip));
        assert!(matches!(screen.key(BACK_KEY), Outcome::Stay));
        assert_eq!(screen.panel, None);
        screen.events.clear();
        screen.update(Message::Panel(Panel::Sync));
        assert!(screen.panel_view(s, c).is_none(), "nothing to line up");
    }

    /// The sync found by itself shifted becomes the user's; without any,
    /// nothing to shift.
    #[test]
    fn a_shift_without_a_sync_does_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut screen = with_file(&dir, "match.mp4");
        screen.key(key!(']'));
        assert!(screen.events.iter().all(|e| e.offset_ms.is_none()));
        let other = tempfile::tempdir().unwrap();
        let mut screen = with_file(&other, "20150125 000000.mp4");
        let before = screen.events[0].offset_ms.unwrap();
        screen.key(key!(']'));
        assert_eq!(screen.events[0].offset_ms, Some(before + 500));
        assert!(screen.anchored_by_hand());
    }

    /// A name without the time: the events not lined up.
    #[test]
    fn no_events_lined_up_without_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let screen = with_file(&dir, "match.mp4");
        assert!(!screen.events.is_empty());
        assert!(screen.events.iter().all(|e| e.offset_ms.is_none()));
        assert_eq!(screen.event_target(0), None);
        let s = crate::strings::strings(scout4all_core::shapes::enums::LanguageEnum::It);
        assert_eq!(screen.alignment(s), (s.not_aligned.to_string(), false));
    }

    /// A change of the video not saved is told by the app, not over the
    /// player.
    #[test]
    fn a_failure_of_the_video_is_told_over_the_screen() {
        let dir = tempfile::tempdir().unwrap();
        let core = scout4all_mobile::Scout4All::for_tests(
            dir.path().to_string_lossy().into_owned(),
            "en".into(),
        )
        .unwrap();
        let (team, m) = crate::scouting::tests::both_sides_started(&core);
        let mut screen =
            VideoScreen::new(core, dir.path().join("gone"), team, m, MatchSide::A).unwrap();
        screen.toggle_overlay();
        let why = screen.failed.clone().unwrap_or_default();
        assert!(!why.is_empty());
        assert_eq!(screen.error, None);
        crate::assert_told_over(crate::Screen::Video(Box::new(screen)), &why);
    }
}
