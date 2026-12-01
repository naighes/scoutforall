//! The videos of the open archive collected into it, from its page
//! (`archive_list`): what there is to copy said first, then the copies on
//! a thread (`Scout4All::collect_videos`) and, at the end, where the
//! originals are and what was left.

use {
    crate::{
        archive_list::size,
        general,
        live::space,
        notice::{self, Level},
        strings::Strings,
        theme::{self, Colors, SIZE_BODY},
        ui,
        video::{self, copy::Passes},
    },
    iced::{
        Alignment, Element, Length,
        widget::{Column, column, container, scrollable, text},
    },
    scout4all_core::video_copy::CopyError,
    scout4all_mobile::{
        Scout4All,
        collect::{CollectSummary, Collected, VideoToCollect},
        video::VideoUser,
    },
    std::{
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
        thread,
    },
};

#[derive(Default)]
struct State {
    /// the file being copied, from 0
    file: usize,
    percent: u8,
    done: Option<Result<Collected, CopyError>>,
}

/// The run on its thread; dropped, it stops.
pub struct Job {
    state: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
    /// the files given, found or not
    files: Vec<VideoToCollect>,
    /// asked whether to stop it, the copy going on meanwhile
    asking: bool,
}

impl Job {
    fn start(core: Arc<Scout4All>, files: Vec<VideoToCollect>) -> Job {
        let state = Arc::new(Mutex::new(State::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let (shared, stop, given) = (state.clone(), cancel.clone(), files.clone());
        let spawned = thread::Builder::new()
            .name("video-collect".into())
            .spawn(move || {
                let done = run(&core, given, &shared, &stop);
                if let Ok(mut s) = shared.lock() {
                    s.done = Some(done);
                }
            });
        if let (Err(e), Ok(mut s)) = (spawned, state.lock()) {
            s.done = Some(Err(e.into()));
        }
        Job {
            state,
            cancel,
            files,
            asking: false,
        }
    }

    /// Which of the files found is being copied (from 1), of how many, and
    /// how far it is.
    fn progress(&self) -> (usize, usize, u8) {
        let (file, percent) = self
            .state
            .lock()
            .map(|s| (s.file, s.percent))
            .unwrap_or_default();
        let found = |files: &[VideoToCollect]| files.iter().filter(|f| f.size.is_some()).count();
        let before = found(self.files.get(..file).unwrap_or_default());
        let all = found(&self.files);
        (before.saturating_add(1).min(all), all, percent)
    }

    fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn run(
    core: &Scout4All,
    files: Vec<VideoToCollect>,
    state: &Mutex<State>,
    cancel: &AtomicBool,
) -> Result<Collected, CopyError> {
    let sizes: Vec<u64> = files.iter().map(|f| f.size.unwrap_or(0)).collect();
    let mut passes = (0, Passes::default());
    core.collect_videos(files, &|| free(core), &mut |progress| {
        if passes.0 != progress.file {
            passes = (progress.file, Passes::default());
        }
        let size = sizes.get(progress.file).copied().unwrap_or(0);
        if let Ok(mut s) = state.lock() {
            s.file = progress.file;
            s.percent = passes.1.percent(progress.bytes, size);
        }
        !cancel.load(Ordering::Relaxed)
    })
}

fn free(core: &Scout4All) -> u64 {
    space::free(core.archive_folder()).unwrap_or(u64::MAX)
}

/// Where the collecting is.
pub enum Collect {
    /// to confirm, or only to tell why there's nothing to start
    Asked {
        files: Vec<VideoToCollect>,
        summary: CollectSummary,
        free: u64,
    },
    Running(Job),
    Over {
        files: Vec<VideoToCollect>,
        done: Result<Collected, CopyError>,
    },
}

/// The matches of a file, in words.
pub(crate) fn users_said(users: &[VideoUser], s: &Strings) -> String {
    let users: Vec<String> = users
        .iter()
        .map(|u| format!("{} – {} ({})", u.team, u.opponent, s.day(&u.day)))
        .collect();
    users.join(", ")
}

/// What's told in a dialog about the videos of the archive, scrolled when
/// long.
pub(crate) fn banners<'a, M: 'a>(lines: Vec<(Level, String)>, c: Colors) -> Element<'a, M> {
    let lines = lines
        .into_iter()
        .map(|(level, line)| notice::banner(level, &line, c));
    container(
        scrollable(
            Column::with_children(lines)
                .spacing(10)
                .padding(iced::Padding {
                    right: 14.0,
                    ..iced::Padding::ZERO
                }),
        )
        .id(general::reading_id()),
    )
    .max_height(360)
    .into()
}

/// A dialog about the videos of the archive, in the middle of the page.
pub(crate) fn dialog<'a, M: 'a>(title: &str, content: Column<'a, M>, c: Colors) -> Element<'a, M> {
    container(container(ui::panel_with(title, vec![], content.spacing(18), c)).max_width(720))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
}

/// The files not found, each with the matches it is of.
fn missing_said(missing: &[VideoToCollect], s: &Strings) -> Option<String> {
    let said: Vec<String> = missing
        .iter()
        .map(|file| format!("\n{} — {}", file.name, users_said(&file.users, s)))
        .collect();
    (!said.is_empty()).then(|| ui::fill(s.collect_not_found, &[said.concat()]))
}

/// What there is to do, in words, and how serious each part is.
fn asked_said(summary: &CollectSummary, free: u64, s: &Strings) -> Vec<(Level, String)> {
    let count = |forms, n: u32| s.count(forms, usize::try_from(n).unwrap_or(usize::MAX));
    let what = match summary.files {
        0 if summary.missing.is_empty() => Some((Level::Info, s.collect_nothing.to_string())),
        0 => None,
        _ => Some((
            Level::Info,
            ui::fill(
                s.collect_ask,
                &[
                    count(s.collect_files, summary.files),
                    count(s.collect_matches, summary.matches),
                    size(summary.bytes),
                    size(free),
                ],
            ),
        )),
    };
    let no_space = (summary.needed > free)
        .then(|| (Level::Error, video::no_space_said(summary.needed, free, s)));
    let missing = missing_said(&summary.missing, s).map(|said| (Level::Warning, said));
    [what, no_space, missing].into_iter().flatten().collect()
}

/// How it ended, in words: where the originals are, what was left.
fn over_said(
    files: &[VideoToCollect],
    done: &Result<Collected, CopyError>,
    s: &Strings,
) -> Vec<(Level, String)> {
    let done = match done {
        Ok(done) => done,
        Err(e) => return vec![(Level::Error, video::why_said(e, s))],
    };
    let originals: Vec<String> = done
        .copied
        .iter()
        .map(|f| format!("\n{}", f.source))
        .collect();
    let originals = (!originals.is_empty()).then(|| {
        (
            Level::Info,
            ui::fill(s.copied_originals, &[originals.concat()]),
        )
    });
    let cancelled = done
        .cancelled
        .then(|| (Level::Warning, s.collect_cancelled.to_string()));
    // the ones not found told apart, as before starting
    let not_found: Vec<VideoToCollect> =
        files.iter().filter(|f| f.size.is_none()).cloned().collect();
    let failed: Vec<String> = done
        .skipped
        .iter()
        .filter(|(f, _)| f.size.is_some())
        .map(|(f, e)| format!("\n{} ({})", f.name, video::why_said(e, s)))
        .collect();
    let failed =
        (!failed.is_empty()).then(|| (Level::Error, ui::fill(s.not_copied, &[failed.concat()])));
    let missing = missing_said(&not_found, s).map(|said| (Level::Warning, said));
    [cancelled, originals, failed, missing]
        .into_iter()
        .flatten()
        .collect()
}

impl Collect {
    /// What there is to collect, to confirm.
    pub fn ask(core: &Scout4All) -> Result<Collect, String> {
        let files = core.videos_to_collect().map_err(|e| e.to_string())?;
        Ok(Collect::Asked {
            summary: core.collect_summary(files.clone()),
            free: free(core),
            files,
        })
    }

    /// Something to copy, and the room for it.
    pub fn startable(&self) -> bool {
        matches!(self, Collect::Asked { summary, free, .. }
            if summary.files > 0 && summary.needed <= *free)
    }

    pub fn running(&self) -> bool {
        matches!(self, Collect::Running(_))
    }

    /// Started, when there is what and room for it.
    pub fn start(&mut self, core: &Arc<Scout4All>) {
        if !self.startable() {
            return;
        }
        if let Collect::Asked { files, .. } = self {
            *self = Collect::Running(Job::start(core.clone(), std::mem::take(files)));
        }
    }

    /// Stopped after what's copied: the one being copied left out.
    pub fn cancel(&self) {
        if let Collect::Running(job) = self {
            job.cancel();
        }
    }

    /// Whether it is asked to stop the copy, still going on.
    pub fn asking(&self) -> bool {
        matches!(self, Collect::Running(job) if job.asking)
    }

    /// Asked first, before a copy is stopped (or not, `asking` again).
    pub fn ask_stop(&mut self, asking: bool) {
        if let Collect::Running(job) = self {
            job.asking = asking;
        }
    }

    /// Whether any match points to a copy since the run ended just now.
    pub fn finished(&mut self) -> bool {
        let Collect::Running(job) = self else {
            return false;
        };
        let Some(done) = job.state.lock().ok().and_then(|mut s| s.done.take()) else {
            return false;
        };
        let copied = done.as_ref().is_ok_and(|d| !d.copied.is_empty());
        let files = std::mem::take(&mut job.files);
        *self = Collect::Over { files, done };
        copied
    }

    pub fn view<'a, M: Clone + 'a>(
        &self,
        s: &'static Strings,
        c: Colors,
        start: M,
        close: M,
        stop: M,
        keep: M,
    ) -> Element<'a, M> {
        let content: Column<'a, M> = match self {
            Collect::Asked { summary, free, .. } => {
                let answers = match self.startable() {
                    true => ui::answers(
                        Some((theme::icons::CLOSE, s.cancel, close)),
                        theme::icons::VIDEO,
                        s.collect_yes,
                        Some(start),
                        c,
                    ),
                    false => ui::pill(s.close, false, Some(close), c),
                };
                column![banners(asked_said(summary, *free, s), c), answers]
            }
            Collect::Running(job) if job.asking => stop_asked(s, c, stop, keep),
            Collect::Running(job) => {
                let (file, count, percent) = job.progress();
                column![
                    text(ui::fill(
                        s.copying_video,
                        &[percent.to_string(), file.to_string(), count.to_string()]
                    ))
                    .size(SIZE_BODY),
                    ui::pill(s.cancel, false, Some(close), c),
                ]
                .align_x(Alignment::Center)
            }
            Collect::Over { files, done } => column![
                banners(over_said(files, done, s), c),
                ui::pill(s.close, false, Some(close), c),
            ],
        };
        dialog(s.collect_videos, content, c)
    }
}

/// What's asked before a copy is stopped: Enter stops it, Esc goes on.
pub(crate) fn stop_asked<'a, M: Clone + 'a>(
    s: &'static Strings,
    c: Colors,
    stop: M,
    keep: M,
) -> Column<'a, M> {
    column![
        text(s.stop_copy_ask).size(SIZE_BODY),
        ui::answers(
            Some((theme::icons::CLOSE, s.keep_copying, keep)),
            theme::icons::VIDEO,
            s.stop_copy,
            Some(stop),
            c,
        ),
    ]
    .spacing(14)
    .align_x(Alignment::Center)
}
