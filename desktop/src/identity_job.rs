//! The job in the background that reads the files of the videos and saves
//! their identity (size and SHA-256), TODO/000 `identita_dei_video.md`.
//!
//! The work to do is a query (`pending_identities`): nothing is kept of a
//! read cut short, which starts again from the first byte. One thread, one
//! file at a time. It waits (`pause`) while something else needs the disk
//! (a recording, a copy, a video playing) and ends with the job: dropping
//! it stops the read at the next block and waits for the thread, so that
//! nothing is written in the archive that follows.

use scout4all_core::video_copy::CopyError;
use scout4all_mobile::Scout4All;
use std::{
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

/// How often a paused job looks whether it may go on.
const WAIT: Duration = Duration::from_millis(100);

#[derive(Default)]
struct Flags {
    stop: AtomicBool,
    paused: AtomicBool,
}

impl Flags {
    /// Waits while paused; `false` when the job has to end.
    fn go_on(&self) -> bool {
        while self.paused.load(Ordering::Relaxed) && !self.stop.load(Ordering::Relaxed) {
            thread::sleep(WAIT);
        }
        !self.stop.load(Ordering::Relaxed)
    }
}

pub struct IdentityJob {
    flags: Arc<Flags>,
    kick: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl IdentityJob {
    /// The job on the archive of `core`, the first pass asked for.
    pub fn start(core: Arc<Scout4All>) -> Self {
        Self::start_as(core, false)
    }

    /// As `start`, waiting from the start when `paused` (for the tests).
    pub(crate) fn start_as(core: Arc<Scout4All>, paused: bool) -> Self {
        let flags = Arc::new(Flags {
            paused: AtomicBool::new(paused),
            ..Flags::default()
        });
        let (kick, asked) = channel();
        let thread = {
            let flags = flags.clone();
            thread::Builder::new()
                .name("identity".into())
                .spawn(move || run(&core, &flags, &asked))
                .ok()
        };
        let job = IdentityJob {
            flags,
            kick: Some(kick),
            thread,
        };
        job.kick();
        job
    }

    /// Looks again for the files to read (something was added, relinked,
    /// collected, imported).
    pub fn kick(&self) {
        if let Some(kick) = &self.kick {
            let _ = kick.send(());
        }
    }

    /// Whether the disk is needed by something else: the job waits, the
    /// file in the middle of a read kept open.
    pub fn pause(&self, paused: bool) {
        self.flags.paused.store(paused, Ordering::Relaxed);
    }

    /// Whether it waits (for the tests).
    #[cfg(test)]
    pub(crate) fn paused(&self) -> bool {
        self.flags.paused.load(Ordering::Relaxed)
    }
}

impl Drop for IdentityJob {
    fn drop(&mut self) {
        self.flags.stop.store(true, Ordering::Relaxed);
        // the channel closed: a job waiting for a kick ends
        self.kick = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(core: &Scout4All, flags: &Flags, asked: &Receiver<()>) {
    while asked.recv().is_ok() {
        while asked.try_recv().is_ok() {}
        if !pass(core, flags) {
            return;
        }
    }
}

/// Reads the files still without identity, one by one; `false` when the
/// job has to end. The pending files are asked again after each one (the
/// archive may have changed); one that failed isn't tried again in a pass.
fn pass(core: &Scout4All, flags: &Flags) -> bool {
    let mut left_out: HashSet<String> = HashSet::new();
    loop {
        if !flags.go_on() {
            return false;
        }
        let pending = match core.pending_identities() {
            Ok(pending) => pending,
            Err(e) => {
                eprintln!("identity of the videos: {e}");
                return true;
            }
        };
        let Some(next) = pending
            .into_iter()
            .find(|p| !p.document && !left_out.contains(&p.path))
        else {
            return true;
        };
        let read = core.identify_file(&next.path, &mut |_| flags.go_on());
        match read {
            Ok(true) => {}
            // a file that changed meanwhile
            Ok(false) => {
                left_out.insert(next.path);
            }
            // the read cut short: the job ends
            Err(CopyError::Cancelled) => return false,
            Err(e) => {
                eprintln!("identity of {}: {e}", next.path);
                left_out.insert(next.path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::screen_tests::imported;
    use scout4all_mobile::{MatchSide, video::NewVideoFile};
    use std::{fs, path::Path, time::Instant};

    fn added(dir: &Path, name: &str, bytes: &[u8]) -> NewVideoFile {
        let path = dir.join(name);
        fs::write(&path, bytes).unwrap();
        NewVideoFile {
            path: path.to_string_lossy().into_owned(),
            name: name.to_string(),
            size: None,
            sha256: None,
        }
    }

    fn left(core: &Scout4All) -> usize {
        core.pending_identities().unwrap().len()
    }

    /// Waits (the test's own limit) for `done`.
    fn until(mut done: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(20) {
            if done() {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        false
    }

    fn with_files(
        dir: &tempfile::TempDir,
        files: &[(&str, &[u8])],
    ) -> (Arc<Scout4All>, tempfile::TempDir) {
        let (core, team, m) = imported(dir);
        let folder = tempfile::tempdir().unwrap();
        let new = files
            .iter()
            .map(|(name, bytes)| added(folder.path(), name, bytes))
            .collect();
        core.clone()
            .video_review(team, m, MatchSide::A, None)
            .unwrap()
            .add_files(new, 0)
            .unwrap();
        (core, folder)
    }

    #[test]
    fn the_job_reads_every_file_without_identity() {
        let dir = tempfile::tempdir().unwrap();
        let (core, _folder) = with_files(&dir, &[("a.mp4", b"abc"), ("b.mp4", b"def")]);
        assert_eq!(left(&core), 2);
        let job = IdentityJob::start(core.clone());
        assert!(until(|| left(&core) == 0));
        drop(job);
    }

    /// A file of another size than the one saved is another file: left
    /// without identity, not read again and again, and the next one is read.
    #[test]
    fn a_file_of_another_size_does_not_hold_the_job() {
        let dir = tempfile::tempdir().unwrap();
        let (core, team, m) = imported(&dir);
        let folder = tempfile::tempdir().unwrap();
        let other = NewVideoFile {
            size: Some(99),
            ..added(folder.path(), "a.mp4", b"abc")
        };
        let next = added(folder.path(), "b.mp4", b"def");
        core.clone()
            .video_review(team, m, MatchSide::A, None)
            .unwrap()
            .add_files(vec![other.clone(), next.clone()], 0)
            .unwrap();
        let job = IdentityJob::start(core.clone());
        let pending = |path: &str| {
            core.pending_identities()
                .unwrap()
                .iter()
                .any(|p| p.path == path)
        };
        assert!(until(|| !pending(&next.path)), "b.mp4 never read");
        drop(job);
    }

    #[test]
    fn a_job_started_paused_reads_nothing_until_it_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        let (core, _folder) = with_files(&dir, &[("a.mp4", b"abc")]);
        let job = IdentityJob::start_as(core.clone(), true);
        thread::sleep(Duration::from_millis(400));
        assert_eq!(left(&core), 1, "read while paused");
        job.pause(false);
        assert!(until(|| left(&core) == 0));
    }

    #[test]
    fn a_job_dropped_while_paused_ends_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (core, _folder) = with_files(&dir, &[("a.mp4", b"abc")]);
        let job = IdentityJob::start_as(core.clone(), true);
        drop(job);
        assert_eq!(left(&core), 1);
    }
}
