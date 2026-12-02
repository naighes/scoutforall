//! Files of the video copied into the archive (`Scout4All::copy_video`) on
//! a thread, one after the other, the screen told how far it is; and the
//! choice of copying the files added, remembered on this computer
//! (`video_files.json` in the folder of the data).

use {
    crate::live::space,
    scout4all_core::video_copy::{Content, CopyError},
    scout4all_mobile::Scout4All,
    serde::{Deserialize, Serialize},
    std::{
        fs,
        path::{Path, PathBuf},
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
        thread,
    },
};

const FILE: &str = "video_files.json";

#[derive(Debug, Default, Serialize, Deserialize)]
struct Choices {
    /// off until chosen: never asked for
    #[serde(default)]
    copy_into_archive: bool,
}

/// Whether the files added are copied into the archive, as last chosen.
pub fn chosen(data_dir: &Path) -> bool {
    fs::read_to_string(data_dir.join(FILE))
        .ok()
        .and_then(|text| serde_json::from_str::<Choices>(&text).ok())
        .unwrap_or_default()
        .copy_into_archive
}

pub fn choose(data_dir: &Path, copy_into_archive: bool) -> Result<(), String> {
    let text =
        serde_json::to_string_pretty(&Choices { copy_into_archive }).map_err(|e| e.to_string())?;
    fs::write(data_dir.join(FILE), text).map_err(|e| e.to_string())
}

/// A file to copy.
#[derive(Debug, Clone)]
pub struct Wanted {
    pub source: PathBuf,
    pub name: String,
}

#[derive(Default)]
struct State {
    /// the file being copied, from 0
    file: usize,
    percent: u8,
    /// once over: for each file tried, the path to save or why not; the
    /// ones after a cancel left out
    done: Option<Vec<Result<(String, Content), CopyError>>>,
}

/// How far the copy of a file is, from the passes over it (`proceed` of
/// `copy_video` starts again from 0 at each): reading and checking are two
/// of them, a third one at most.
#[derive(Default)]
pub(crate) struct Passes {
    before: u64,
    last: u64,
}

impl Passes {
    pub(crate) fn percent(&mut self, bytes: u64, size: u64) -> u8 {
        if bytes < self.last {
            self.before = self.before.saturating_add(self.last);
        }
        self.last = bytes;
        let done = self.before.saturating_add(bytes).saturating_mul(100);
        let percent = done / size.saturating_mul(2).max(1);
        u8::try_from(percent.min(99)).unwrap_or(99)
    }
}

/// The copies being made; dropped, they stop.
pub struct Job {
    state: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
}

impl Job {
    pub fn start(core: Arc<Scout4All>, files: Vec<Wanted>) -> Job {
        let state = Arc::new(Mutex::new(State::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let (shared, stop) = (state.clone(), cancel.clone());
        let spawned = thread::Builder::new()
            .name("video-copy".into())
            .spawn(move || {
                let done = copy_all(&core, &files, &shared, &stop);
                if let Ok(mut s) = shared.lock() {
                    s.done = Some(done);
                }
            });
        if let (Err(e), Ok(mut s)) = (spawned, state.lock()) {
            s.done = Some(vec![Err(e.into())]);
        }
        Job { state, cancel }
    }

    /// The file being copied (from 0) and how far it is.
    pub fn progress(&self) -> (usize, u8) {
        self.state
            .lock()
            .map(|s| (s.file, s.percent))
            .unwrap_or_default()
    }

    /// What was copied, once over; only once.
    pub fn done(&self) -> Option<Vec<Result<(String, Content), CopyError>>> {
        self.state.lock().ok().and_then(|mut s| s.done.take())
    }

    /// Stopped after what's copied: the one being copied left out.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn copy_all(
    core: &Scout4All,
    files: &[Wanted],
    state: &Mutex<State>,
    cancel: &AtomicBool,
) -> Vec<Result<(String, Content), CopyError>> {
    let mut done = vec![];
    for (file, wanted) in files.iter().enumerate() {
        let size = fs::metadata(&wanted.source).map_or(0, |m| m.len());
        let free = space::free(core.archive_folder()).unwrap_or(u64::MAX);
        let mut passes = Passes::default();
        let copied = core.copy_video(&wanted.source, &wanted.name, free, &mut |bytes| {
            if let Ok(mut s) = state.lock() {
                s.file = file;
                s.percent = passes.percent(bytes, size);
            }
            !cancel.load(Ordering::Relaxed)
        });
        match copied {
            Err(CopyError::Cancelled) => break,
            copied => done.push(copied),
        }
    }
    done
}

/// The bytes the copies of `files` need: the ones that may be in the
/// archive already left out.
pub fn needed(core: &Scout4All, files: &[Wanted]) -> u64 {
    files
        .iter()
        .filter_map(|f| {
            let size = fs::metadata(&f.source).ok()?.len();
            (!core.video_may_reuse(f.name.clone(), size)).then_some(size)
        })
        .fold(0, u64::saturating_add)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_remembered_off_at_first() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!chosen(dir.path()));
        choose(dir.path(), true).unwrap();
        assert!(chosen(dir.path()));
        choose(dir.path(), false).unwrap();
        assert!(!chosen(dir.path()));
    }

    /// The percentage only grows through the passes of a file.
    #[test]
    fn how_far_through_the_passes() {
        let mut passes = Passes::default();
        let seen: Vec<u8> = [0, 50, 100, 0, 50, 100, 0, 100]
            .into_iter()
            .map(|bytes| passes.percent(bytes, 100))
            .collect();
        assert_eq!(seen, [0, 25, 50, 50, 75, 99, 99, 99]);
        assert_eq!(Passes::default().percent(0, 0), 0);
    }
}
