//! The videos of the open archive copied out of it into a folder, from its
//! page (`archive_list`), as to move to another computer: what there is to
//! copy said first, the folder chosen, then the copies on a thread
//! (`Scout4All::copy_videos_out`) and, at the end, what is in the folder and
//! what was left. The archive is only read.

use {
    crate::{
        archive_list::size,
        collect::{banners, dialog, stop_asked, users_said},
        live::space,
        notice::Level,
        strings::Strings,
        theme::{self, Colors, SIZE_BODY},
        ui,
        video::{self, copy::Passes},
    },
    iced::{
        Alignment, Element,
        widget::{Column, column, text},
    },
    scout4all_core::video_copy::CopyError,
    scout4all_keys::{BACK_KEY, KeyCombination, key},
    scout4all_mobile::{Scout4All, collect::VideoToCollect, copy_out::CopiedOut},
    std::{
        collections::HashSet,
        path::PathBuf,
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
    done: Option<Result<CopiedOut, CopyError>>,
}

/// The run on its thread; dropped, it stops.
pub struct Job {
    state: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
    /// the files given, found or not
    files: Vec<VideoToCollect>,
    folder: PathBuf,
    /// asked whether to stop it, the copy going on meanwhile
    asking: bool,
}

impl Job {
    fn start(core: Arc<Scout4All>, files: Vec<VideoToCollect>, folder: PathBuf) -> Job {
        let state = Arc::new(Mutex::new(State::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let (shared, stop) = (state.clone(), cancel.clone());
        let (given, into) = (files.clone(), folder.clone());
        let spawned = thread::Builder::new()
            .name("video-copy-out".into())
            .spawn(move || {
                let done = run(&core, given, into, &shared, &stop);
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
            folder,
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
        // the index is on the files given: only the ones found are counted
        let found = |files: &[VideoToCollect]| files.iter().filter(|f| f.size.is_some()).count();
        let all = found(&self.files);
        let before = found(self.files.get(..file).unwrap_or(&self.files));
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
    folder: PathBuf,
    state: &Mutex<State>,
    cancel: &AtomicBool,
) -> Result<CopiedOut, CopyError> {
    let sizes: Vec<u64> = files.iter().map(|f| f.size.unwrap_or(0)).collect();
    let free = || space::free(&folder).unwrap_or(u64::MAX);
    let mut passes = (0, Passes::default());
    core.copy_videos_out(files, &folder, &free, &mut |progress| {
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

/// What the keys and the buttons ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// the folder to choose
    Folder,
    /// the dialog closed, or the copies asked to stop
    Close,
    /// the copies stopped
    Stop,
    /// the copies go on
    Keep,
}

/// Where the copying out is.
pub enum CopyOut {
    /// to confirm choosing the folder, or only to tell why there's nothing
    /// to copy
    Asked(Vec<VideoToCollect>),
    Running(Job),
    Over {
        files: Vec<VideoToCollect>,
        folder: PathBuf,
        done: Result<CopiedOut, CopyError>,
    },
}

/// What there is to copy, in words, and how serious each part is.
fn asked_said(files: &[VideoToCollect], s: &Strings) -> Vec<(Level, String)> {
    let found: Vec<&VideoToCollect> = files.iter().filter(|f| f.size.is_some()).collect();
    let bytes = found
        .iter()
        .filter_map(|f| f.size)
        .fold(0u64, u64::saturating_add);
    let matches: HashSet<&String> = found.iter().flat_map(|f| &f.match_ids).collect();
    let what = match (found.len(), files.len()) {
        (0, 0) => Some((Level::Info, s.copy_out_nothing.to_string())),
        (0, _) => None,
        (count, _) => Some((
            Level::Info,
            ui::fill(
                s.copy_out_ask,
                &[
                    s.count(s.collect_files, count),
                    s.count(s.collect_matches, matches.len()),
                    size(bytes),
                ],
            ),
        )),
    };
    let missing: Vec<VideoToCollect> = files.iter().filter(|f| f.size.is_none()).cloned().collect();
    [what, missing_said(&missing, s)]
        .into_iter()
        .flatten()
        .collect()
}

fn missing_said(missing: &[VideoToCollect], s: &Strings) -> Option<(Level, String)> {
    let said: Vec<String> = missing
        .iter()
        .map(|file| format!("\n{} — {}", file.name, users_said(&file.users, s)))
        .collect();
    (!said.is_empty()).then(|| {
        (
            Level::Warning,
            ui::fill(s.collect_not_found, &[said.concat()]),
        )
    })
}

/// How it ended, in words: what is in the folder, what has another name
/// there, what was left.
fn over_said(
    files: &[VideoToCollect],
    folder: &std::path::Path,
    done: &Result<CopiedOut, CopyError>,
    s: &Strings,
) -> Vec<(Level, String)> {
    let done = match done {
        Ok(done) => done,
        Err(e) => return vec![(Level::Error, video::why_said(e, s))],
    };
    let cancelled = done
        .cancelled
        .then(|| (Level::Warning, s.collect_cancelled.to_string()));
    let copied = (!done.copied.is_empty()).then(|| {
        (
            Level::Info,
            ui::fill(
                s.copy_out_done,
                &[
                    s.count(s.collect_files, done.copied.len()),
                    folder.display().to_string(),
                ],
            ),
        )
    });
    let renamed: Vec<String> = done
        .copied
        .iter()
        .filter(|(file, name)| file.name != *name)
        .map(|(file, name)| format!("\n{} → {name}", file.name))
        .collect();
    let renamed = (!renamed.is_empty()).then(|| {
        (
            Level::Warning,
            ui::fill(s.copy_out_renamed, &[renamed.concat()]),
        )
    });
    // the ones not found told apart, as before starting
    let failed: Vec<String> = done
        .skipped
        .iter()
        .filter(|(f, _)| f.size.is_some())
        .map(|(f, e)| format!("\n{} ({})", f.name, video::why_said(e, s)))
        .collect();
    let failed =
        (!failed.is_empty()).then(|| (Level::Error, ui::fill(s.not_copied, &[failed.concat()])));
    let missing: Vec<VideoToCollect> = files.iter().filter(|f| f.size.is_none()).cloned().collect();
    [
        cancelled,
        copied,
        renamed,
        failed,
        missing_said(&missing, s),
    ]
    .into_iter()
    .flatten()
    .collect()
}

impl CopyOut {
    /// What there is to copy, to confirm.
    pub fn ask(core: &Scout4All) -> Result<CopyOut, String> {
        let files = core.videos_to_copy_out().map_err(|e| e.to_string())?;
        Ok(CopyOut::Asked(files))
    }

    /// Something to copy.
    pub fn startable(&self) -> bool {
        matches!(self, CopyOut::Asked(files) if files.iter().any(|f| f.size.is_some()))
    }

    pub fn running(&self) -> bool {
        matches!(self, CopyOut::Running(_))
    }

    /// Started into the folder chosen.
    pub fn start(&mut self, core: &Arc<Scout4All>, folder: PathBuf) {
        if !self.startable() {
            return;
        }
        if let CopyOut::Asked(files) = self {
            *self = CopyOut::Running(Job::start(core.clone(), std::mem::take(files), folder));
        }
    }

    /// Stopped after what's copied: the one being copied left out.
    pub fn cancel(&self) {
        if let CopyOut::Running(job) = self {
            job.cancel();
        }
    }

    pub fn asking(&self) -> bool {
        matches!(self, CopyOut::Running(job) if job.asking)
    }

    /// Asked first, before a copy is stopped (or not, `asking` again).
    pub fn ask_stop(&mut self, asking: bool) {
        if let CopyOut::Running(job) = self {
            job.asking = asking;
        }
    }

    /// Taken in once the run is over.
    pub fn finished(&mut self) {
        let CopyOut::Running(job) = self else {
            return;
        };
        let Some(done) = job.state.lock().ok().and_then(|mut s| s.done.take()) else {
            return;
        };
        *self = CopyOut::Over {
            files: std::mem::take(&mut job.files),
            folder: std::mem::take(&mut job.folder),
            done,
        };
    }

    /// What is said, a part each.
    pub fn said(&self, s: &Strings) -> Vec<(Level, String)> {
        match self {
            CopyOut::Asked(files) => asked_said(files, s),
            CopyOut::Running(_) => vec![],
            CopyOut::Over {
                files,
                folder,
                done,
            } => over_said(files, folder, done, s),
        }
    }

    pub fn key(&self, ck: KeyCombination) -> Option<Answer> {
        match ck {
            k if k == key!(enter) && self.asking() => Some(Answer::Stop),
            k if k == BACK_KEY && self.asking() => Some(Answer::Keep),
            k if k == key!(enter) && self.startable() => Some(Answer::Folder),
            k if k == key!(enter) && matches!(self, CopyOut::Over { .. }) => Some(Answer::Close),
            k if k == BACK_KEY => Some(Answer::Close),
            _ => None,
        }
    }

    pub fn hints(&self, s: &Strings) -> Vec<(String, String)> {
        let enter = match self {
            CopyOut::Running(_) if self.asking() => Some(s.stop_copy),
            CopyOut::Asked(_) if self.startable() => Some(s.relink_choose_folder),
            CopyOut::Over { .. } => Some(s.close),
            _ => None,
        };
        let back = match self {
            CopyOut::Over { .. } => s.close,
            CopyOut::Running(_) if self.asking() => s.keep_copying,
            _ => s.cancel,
        };
        enter
            .map(|what| ("Enter", what))
            .into_iter()
            .chain([("Esc", back)])
            .map(|(key, what)| (key.to_string(), what.to_string()))
            .collect()
    }

    pub fn view<'a>(&self, s: &'static Strings, c: Colors) -> Element<'a, Answer> {
        let content: Column<'a, Answer> = match self {
            CopyOut::Asked(_) => {
                let answers = match self.startable() {
                    true => ui::answers(
                        Some((theme::icons::CLOSE, s.cancel, Answer::Close)),
                        theme::icons::VIDEO,
                        s.relink_choose_folder,
                        Some(Answer::Folder),
                        c,
                    ),
                    false => ui::pill(s.close, false, Some(Answer::Close), c),
                };
                column![banners(self.said(s), c), answers]
            }
            CopyOut::Running(job) if job.asking => stop_asked(s, c, Answer::Stop, Answer::Keep),
            CopyOut::Running(job) => {
                let (file, count, percent) = job.progress();
                column![
                    text(ui::fill(
                        s.copying_out,
                        &[percent.to_string(), file.to_string(), count.to_string()]
                    ))
                    .size(SIZE_BODY),
                    ui::pill(s.cancel, false, Some(Answer::Close), c),
                ]
                .align_x(Alignment::Center)
            }
            CopyOut::Over { .. } => column![
                banners(self.said(s), c),
                ui::pill(s.close, false, Some(Answer::Close), c),
            ],
        };
        dialog(s.copy_videos_out, content, c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(size: Option<u64>) -> VideoToCollect {
        VideoToCollect {
            path: String::new(),
            source: String::new(),
            name: String::new(),
            document: false,
            size,
            match_ids: vec![],
            users: vec![],
        }
    }

    fn job(files: Vec<VideoToCollect>, at: usize) -> Job {
        Job {
            state: Arc::new(Mutex::new(State {
                file: at,
                percent: 40,
                done: None,
            })),
            cancel: Arc::new(AtomicBool::new(false)),
            files,
            folder: PathBuf::new(),
            asking: false,
        }
    }

    /// The ones not found are not counted: 3 given, 2 found.
    #[test]
    fn the_progress_counts_only_the_files_found() {
        let files = || vec![file(Some(1)), file(None), file(Some(1))];
        assert_eq!(job(files(), 0).progress(), (1, 2, 40));
        assert_eq!(job(files(), 1).progress(), (2, 2, 40));
        assert_eq!(job(files(), 2).progress(), (2, 2, 40));
    }
}
