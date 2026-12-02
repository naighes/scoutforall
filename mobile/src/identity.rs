//! The identity of the files of the videos (size and SHA-256) found by a
//! job in the background (TODO/000, `identita_dei_video.md`). The work to
//! do is a query (`pending_identities`): nothing is kept of a read cut
//! short, which starts again from the first byte.
//!
//! The files of the archive and of the desktop are read here
//! (`identify_file`); the documents of Android (`content://`) only the app
//! opens, so it reads them and tells what it saw (`save_identity`), with
//! the file as it was before and after the read: a file that changed while
//! it was read is not saved.

use crate::{MobileError, Scout4All};
use scout4all_core::{
    video::{self, PendingIdentity, VideoProfiles},
    video_copy::{self, Content, CopyError},
};
use std::{collections::HashMap, fs, path::Path, sync::Arc, time::UNIX_EPOCH};

/// A file of the videos still without its SHA-256, the ones to read.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PendingFile {
    /// as saved, the one to give back (`save_identity`)
    pub path: String,
    /// a document of Android (`content://`): only the app can read it
    pub document: bool,
    /// in bytes, when known
    pub size: Option<u64>,
}

/// A file as seen at a moment: what tells it changed while it was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct FileSeen {
    pub size: u64,
    /// last modification, when the system tells it
    pub modified_ms: Option<i64>,
}

/// Whether the job has to stop (the archive changed, the app is closing,
/// something that needs the disk started).
#[uniffi::export(with_foreign)]
pub trait IdentityStop: Send + Sync {
    fn stopped(&self) -> bool;
}

/// `path` as seen now, if it is a file.
fn seen(path: &Path) -> Option<FileSeen> {
    let meta = fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some(FileSeen {
        size: meta.len(),
        modified_ms: meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .and_then(|d| i64::try_from(d.as_millis()).ok()),
    })
}

/// What a SHA-256 written by the core looks like.
fn is_digest(text: &str) -> bool {
    text.len() == 64 && text.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))
}

#[uniffi::export]
impl Scout4All {
    /// The files to identify, each once (the same file saved in different
    /// ways, or in several matches, counts once), the oldest match first.
    /// The files of the disk that are not there are left out (found again
    /// by a relink, they come back), and so are those of another size than
    /// the one saved: another file at the same path, never to be read (the
    /// app checks the documents, it alone can tell their size).
    pub fn pending_identities(&self) -> Result<Vec<PendingFile>, MobileError> {
        let folder = self.archive_folder();
        let pending: Vec<PendingIdentity> = self
            .runtime
            .block_on(self.videos.pending_identities())
            .map_err(|e| MobileError::Failed {
                reason: e.to_string(),
            })?;
        let mut at: HashMap<std::path::PathBuf, usize> = HashMap::new();
        let mut files: Vec<PendingFile> = vec![];
        for one in pending {
            let document = video::is_document(&one.path);
            let resolved = video::resolved_path(folder, &one.path);
            let on_disk = (!document).then(|| seen(&resolved).map(|s| s.size));
            match (on_disk, one.size) {
                // not there
                (Some(None), _) => continue,
                // another file
                (Some(Some(there)), Some(saved)) if there != saved => continue,
                _ => {}
            }
            match at.get(&resolved).copied().and_then(|i| files.get_mut(i)) {
                Some(there) => there.size = there.size.or(one.size),
                None => {
                    at.insert(resolved, files.len());
                    files.push(PendingFile {
                        path: one.path,
                        document,
                        size: one.size,
                    });
                }
            }
        }
        Ok(files)
    }

    /// What the app read of the file saved as `path`: `size` and `sha256`
    /// are kept by the files using it that don't know them; `true` when
    /// one did. Not saved (`false`) when the file was not the same before
    /// and after the read, or the bytes read are not all it has; nor when
    /// no file learned anything: of another size (another file), relinked
    /// elsewhere meanwhile, or known already. A digest that is not one is
    /// refused. The job leaves a `false` out, so that it isn't read again.
    pub fn save_identity(
        &self,
        path: String,
        before: FileSeen,
        after: FileSeen,
        size: u64,
        sha256: String,
    ) -> Result<bool, MobileError> {
        if !is_digest(&sha256) {
            return Err(MobileError::Failed {
                reason: format!("not a SHA-256: {sha256}"),
            });
        }
        if before != after || after.size != size {
            return Ok(false);
        }
        let uses = self.video_uses()?;
        let written = self.identify_paths_of(
            &uses,
            &path,
            &Content {
                size,
                digest: sha256,
            },
        )?;
        Ok(written > 0)
    }

    /// Reads the file saved as `path`, a normal one, and saves its
    /// identity as `save_identity` does; `true` when it was saved. Stopped
    /// as soon as `stop` says so (`CopyError::Cancelled` for the apps:
    /// nothing is written).
    pub fn identify_file_until(
        &self,
        path: String,
        stop: Arc<dyn IdentityStop>,
    ) -> Result<bool, MobileError> {
        self.identify_file(&path, &mut |_| !stop.stopped())
            .map_err(|e| match e {
                CopyError::Cancelled => MobileError::CopyCancelled,
                e => MobileError::Failed {
                    reason: e.to_string(),
                },
            })
    }
}

impl Scout4All {
    /// Reads the file saved as `path` (not a document) and saves its
    /// identity (`save_identity`, and so its answer). `proceed` is told how
    /// many bytes were read, and cancels answering false.
    pub fn identify_file(
        &self,
        path: &str,
        proceed: &mut dyn FnMut(u64) -> bool,
    ) -> Result<bool, CopyError> {
        let resolved = video::resolved_path(self.archive_folder(), path);
        let unreadable = || {
            CopyError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                path.to_string(),
            ))
        };
        if video::is_document(path) {
            return Err(unreadable());
        }
        let before = seen(&resolved).ok_or_else(unreadable)?;
        let content = video_copy::content_of(&resolved, proceed)?;
        let after = seen(&resolved).ok_or_else(unreadable)?;
        self.save_identity(
            path.to_string(),
            before,
            after,
            content.size,
            content.digest,
        )
        .map_err(|e| CopyError::Io(std::io::Error::other(e.to_string())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MatchSide,
        video::{
            NewVideoFile,
            tests::{identities, imported},
        },
    };

    fn digest_of(bytes: &[u8]) -> String {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x");
        fs::write(&path, bytes).unwrap();
        video_copy::content_of(&path, &mut |_| true).unwrap().digest
    }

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

    #[test]
    fn the_files_without_identity_are_read_and_saved() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let files = tempfile::tempdir().unwrap();
        let review = app
            .clone()
            .video_review(team.clone(), m.clone(), MatchSide::A, None)
            .unwrap();
        let one = added(files.path(), "a.mp4", b"12345");
        let gone = NewVideoFile {
            path: files.path().join("gone.mp4").to_string_lossy().into_owned(),
            name: "gone.mp4".into(),
            size: None,
            sha256: None,
        };
        let document = NewVideoFile {
            path: "content://docs/document/d.mp4".into(),
            name: "d.mp4".into(),
            size: Some(9),
            sha256: None,
        };
        review
            .add_files(vec![one.clone(), gone, document], 0)
            .unwrap();

        // the one missing from the disk is left out, the document is told
        let pending = app.pending_identities().unwrap();
        assert_eq!(
            pending
                .iter()
                .map(|p| (p.path.as_str(), p.document, p.size))
                .collect::<Vec<_>>(),
            [
                (one.path.as_str(), false, None),
                ("content://docs/document/d.mp4", true, Some(9)),
            ]
        );

        assert!(app.identify_file(&one.path, &mut |_| true).unwrap());
        let known = identities(&app, &team, &m);
        let there = known.iter().find(|f| f.0 == one.path).unwrap();
        assert_eq!(
            (there.1, there.2.clone()),
            (Some(5), Some(digest_of(b"12345")))
        );
        // nothing more to read on the disk
        assert_eq!(app.pending_identities().unwrap().len(), 1);
    }

    #[test]
    fn a_read_stopped_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let files = tempfile::tempdir().unwrap();
        let one = added(files.path(), "a.mp4", &[7u8; 3 << 20]);
        app.clone()
            .video_review(team.clone(), m.clone(), MatchSide::A, None)
            .unwrap()
            .add_files(vec![one.clone()], 0)
            .unwrap();

        // stopped after the first megabyte: the process "dead" half way
        let stopped = app.identify_file(&one.path, &mut |read| read < 1 << 20);
        assert!(matches!(stopped, Err(CopyError::Cancelled)));
        assert_eq!(identities(&app, &team, &m)[0].2, None);
        assert_eq!(app.pending_identities().unwrap().len(), 1);

        // started again, from the start
        assert!(app.identify_file(&one.path, &mut |_| true).unwrap());
        assert!(identities(&app, &team, &m)[0].2.is_some());
    }

    #[test]
    fn a_file_changed_while_read_or_of_another_size_is_not_saved() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let files = tempfile::tempdir().unwrap();
        let one = added(files.path(), "a.mp4", b"12345");
        app.clone()
            .video_review(team.clone(), m.clone(), MatchSide::A, None)
            .unwrap()
            .add_files(
                vec![NewVideoFile {
                    size: Some(5),
                    ..one.clone()
                }],
                0,
            )
            .unwrap();
        let digest = digest_of(b"12345");
        let at = |size, modified_ms| FileSeen { size, modified_ms };

        // changed while read (the date differs, or the size)
        assert!(
            !app.save_identity(
                one.path.clone(),
                at(5, Some(1)),
                at(5, Some(2)),
                5,
                digest.clone()
            )
            .unwrap()
        );
        assert!(
            !app.save_identity(
                one.path.clone(),
                at(5, None),
                at(6, None),
                6,
                digest.clone()
            )
            .unwrap()
        );
        // the bytes read are not all the file has
        assert!(
            !app.save_identity(
                one.path.clone(),
                at(5, None),
                at(5, None),
                4,
                digest.clone()
            )
            .unwrap()
        );
        // the row knows another size: another file, nothing saved
        assert!(
            !app.save_identity(
                one.path.clone(),
                at(6, None),
                at(6, None),
                6,
                digest.clone()
            )
            .unwrap()
        );
        assert_eq!(identities(&app, &team, &m)[0].2, None);
        // a path no longer used (relinked meanwhile) gets nothing
        assert!(
            !app.save_identity(
                "/else/where.mp4".into(),
                at(5, None),
                at(5, None),
                5,
                digest.clone()
            )
            .unwrap()
        );
        assert_eq!(identities(&app, &team, &m)[0].2, None);
        // not a digest: refused
        assert!(
            app.save_identity(one.path.clone(), at(5, None), at(5, None), 5, "ABC".into())
                .is_err()
        );
        // as it should be
        assert!(
            app.save_identity(
                one.path.clone(),
                at(5, Some(3)),
                at(5, Some(3)),
                5,
                digest.clone()
            )
            .unwrap()
        );
        assert_eq!(identities(&app, &team, &m)[0].2, Some(digest.clone()));
        // known already: nothing more learned
        assert!(
            !app.save_identity(one.path, at(5, None), at(5, None), 5, digest)
                .unwrap()
        );
    }

    /// A file of another size than the one saved is another file: not
    /// listed, so that the job doesn't read it.
    #[test]
    fn a_file_of_another_size_is_not_to_read() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let files = tempfile::tempdir().unwrap();
        let other = NewVideoFile {
            size: Some(99),
            ..added(files.path(), "a.mp4", b"abc")
        };
        let same = NewVideoFile {
            size: Some(3),
            ..added(files.path(), "b.mp4", b"def")
        };
        app.clone()
            .video_review(team.clone(), m.clone(), MatchSide::A, None)
            .unwrap()
            .add_files(vec![other.clone(), same.clone()], 0)
            .unwrap();
        let pending = app.pending_identities().unwrap();
        assert_eq!(
            pending.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(),
            [same.path.as_str()]
        );
        // read anyway, it saves nothing and says so
        assert!(!app.identify_file(&other.path, &mut |_| true).unwrap());
        assert_eq!(identities(&app, &team, &m)[0].2, None);
    }

    #[test]
    fn a_document_is_not_read_here() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _, _) = imported(&dir);
        assert!(
            app.identify_file("content://docs/document/d.mp4", &mut |_| true)
                .is_err()
        );
    }
}
