//! The videos of the matches of the archive collected into it: what there
//! is to copy, said before starting, then one file at a time. Every match
//! using a file points to its copy as soon as it is made, so that a run cut
//! short goes on from the ones left; the originals are only read.
//!
//! The desktop runs it here (`collect_videos`); Android, the only one to
//! read its documents, tells their sizes and copies them itself
//! (`video::start_video_copy`), then `repoint_video`. A review of a video
//! open meanwhile has the paths of before: to read again.

use crate::{
    MobileError, Scout4All,
    video::{VideoUser, video_user},
};
use scout4all_core::{
    video::{self, Repoint, VideoProfiles, VideoUse, file_name},
    video_copy::{Content, CopyError},
};
use std::{collections::HashSet, io, path::Path};

/// A file of the videos of the archive that is outside it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct VideoToCollect {
    /// as saved
    pub path: String,
    /// where it is: a path, or the `content://`
    pub source: String,
    /// as the user named it, when told; the end of the path otherwise
    pub name: String,
    /// a document of Android: the app tells its size, and a name if there
    /// is one better
    pub document: bool,
    /// none: not found
    pub size: Option<u64>,
    /// the matches using it
    pub match_ids: Vec<String>,
    /// the same ones, to name them
    pub users: Vec<VideoUser>,
}

/// What collecting the files would do, to confirm it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CollectSummary {
    /// the files found
    pub files: u32,
    /// the matches using them
    pub matches: u32,
    /// what they weigh
    pub bytes: u64,
    /// the room to have: the ones that may be in the archive already left
    /// out
    pub needed: u64,
    /// not found: left as they are
    pub missing: Vec<VideoToCollect>,
}

/// How far a run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CollectProgress {
    /// the file being copied, from 0, among the ones given
    pub file: usize,
    /// the bytes done of the current pass (reading, copying, verifying)
    pub bytes: u64,
}

/// How a run ended.
#[derive(Debug, Default)]
pub struct Collected {
    /// copied, as they were: their originals are still there
    pub copied: Vec<VideoToCollect>,
    /// left as they were, and why (`NotFound` when not there)
    pub skipped: Vec<(VideoToCollect, CopyError)>,
    /// stopped by the user: the files after the last one are left
    pub cancelled: bool,
}

#[uniffi::export]
impl Scout4All {
    /// The files of the videos outside the archive, the ones of the oldest
    /// matches first: only the matches of this archive.
    pub fn videos_to_collect(&self) -> Result<Vec<VideoToCollect>, MobileError> {
        let folder = self.archive_folder();
        let uses = self.video_uses()?;
        Ok(video::outside(folder, &uses)
            .into_iter()
            .map(|first| {
                let users = video::users_of(folder, &uses, &first.path, None);
                let source = video::resolved_path(folder, &first.path);
                let document = video::is_document(&first.path);
                VideoToCollect {
                    size: (!document)
                        .then(|| std::fs::metadata(&source).ok())
                        .flatten()
                        .filter(|m| m.is_file())
                        .map(|m| m.len()),
                    source: source.to_string_lossy().into_owned(),
                    name: users
                        .iter()
                        .find_map(|u| u.name.clone())
                        .unwrap_or_else(|| file_name(&first.path)),
                    path: first.path.clone(),
                    document,
                    match_ids: users.iter().map(|u| u.match_id.to_string()).collect(),
                    users: users.into_iter().map(video_user).collect(),
                }
            })
            .collect())
    }

    /// What collecting `files` would do (`videos_to_collect`, the sizes of
    /// the documents told by the app).
    pub fn collect_summary(&self, files: Vec<VideoToCollect>) -> CollectSummary {
        let found: Vec<(&VideoToCollect, u64)> = files
            .iter()
            .filter_map(|f| f.size.map(|size| (f, size)))
            .collect();
        let total = |sizes: &mut dyn Iterator<Item = u64>| sizes.fold(0, u64::saturating_add);
        CollectSummary {
            files: crate::count_of(found.len()),
            matches: crate::count_of(
                found
                    .iter()
                    .flat_map(|(f, _)| &f.match_ids)
                    .collect::<HashSet<_>>()
                    .len(),
            ),
            bytes: total(&mut found.iter().map(|(_, size)| *size)),
            needed: total(
                &mut found
                    .iter()
                    .filter(|(f, size)| !self.video_may_reuse(f.name.clone(), *size))
                    .map(|(_, size)| *size),
            ),
            missing: files.into_iter().filter(|f| f.size.is_none()).collect(),
        }
    }

    /// Every match using the file saved as `path` points to `copy` from
    /// now on, `name` kept where there is none; `size` and `sha256`, what
    /// the copy read of the original, kept by the files that don't know
    /// them yet.
    pub fn repoint_video(
        &self,
        path: String,
        copy: String,
        name: String,
        size: Option<u64>,
        sha256: Option<String>,
    ) -> Result<(), MobileError> {
        let uses = self.video_uses()?;
        let content = size
            .zip(sha256)
            .map(|(size, digest)| Content { size, digest });
        self.repoint_all(&[self.repoint_of(&uses, path, copy, name, content)])
    }

    /// What the file saved as `path` is, read by the app while it copied it
    /// out: kept by the files using it that don't know it yet.
    pub fn save_video_identity(
        &self,
        path: String,
        size: u64,
        sha256: String,
    ) -> Result<(), MobileError> {
        let uses = self.video_uses()?;
        self.identify_paths_of(
            &uses,
            &path,
            &Content {
                size,
                digest: sha256,
            },
        )
        .map(drop)
    }
}

impl Scout4All {
    /// What `path` becoming `copy` means: every way the uses save it.
    pub(crate) fn repoint_of(
        &self,
        uses: &[VideoUse],
        path: String,
        copy: String,
        name: String,
        content: Option<Content>,
    ) -> Repoint {
        let folder = self.archive_folder();
        let file = video::resolved_path(folder, &path);
        Repoint {
            from: uses
                .iter()
                .map(|u| u.path.clone())
                .filter(|p| video::resolved_path(folder, p) == file)
                .collect::<HashSet<_>>()
                .into_iter()
                .collect(),
            to: copy,
            name,
            size: None,
            content,
        }
    }

    /// `content` kept by every way the uses save the file at `path`.
    /// How many files learned something.
    pub(crate) fn identify_paths_of(
        &self,
        uses: &[VideoUse],
        path: &str,
        content: &Content,
    ) -> Result<usize, MobileError> {
        let folder = self.archive_folder();
        let file = video::resolved_path(folder, path);
        let paths: Vec<String> = uses
            .iter()
            .map(|u| u.path.clone())
            .filter(|p| video::resolved_path(folder, p) == file)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        self.runtime
            .block_on(self.videos.identify(&paths, content))
            .map_err(|e| MobileError::Failed {
                reason: e.to_string(),
            })
    }

    /// Collects `files` (`videos_to_collect`) into the archive, for the
    /// apps written in Rust: not started without room for all of them.
    /// `free` tells the bytes left on the disk; `proceed` how far it is,
    /// and cancels answering false. A file that fails is skipped.
    pub fn collect_videos(
        &self,
        files: Vec<VideoToCollect>,
        free: &dyn Fn() -> u64,
        proceed: &mut dyn FnMut(CollectProgress) -> bool,
    ) -> Result<Collected, CopyError> {
        let needed = self.collect_summary(files.clone()).needed;
        let left = free();
        if needed > left {
            return Err(CopyError::NoSpace { needed, free: left });
        }
        let mut done = Collected::default();
        for (file, one) in files.into_iter().enumerate() {
            match self.collect_one(&one, free(), &mut |bytes| {
                proceed(CollectProgress { file, bytes })
            }) {
                Ok(()) => done.copied.push(one),
                Err(CopyError::Cancelled) => {
                    done.cancelled = true;
                    break;
                }
                Err(e) => done.skipped.push((one, e)),
            }
        }
        Ok(done)
    }

    fn collect_one(
        &self,
        one: &VideoToCollect,
        free: u64,
        proceed: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), CopyError> {
        let (copy, content) = self.copy_video(Path::new(&one.source), &one.name, free, proceed)?;
        self.repoint_video(
            one.path.clone(),
            copy,
            one.name.clone(),
            Some(content.size),
            Some(content.digest),
        )
        .map_err(|e| io::Error::other(e.to_string()).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MatchSide,
        video::NewVideoFile,
        video::tests::{identities, imported},
    };
    use std::sync::Arc;

    fn go(_: CollectProgress) -> bool {
        true
    }

    fn add(app: &Arc<Scout4All>, team: &str, m: &str, paths: &[&str]) {
        let files = paths
            .iter()
            .map(|p| NewVideoFile {
                sha256: None,
                size: None,
                path: p.to_string(),
                name: file_name(p),
            })
            .collect();
        app.clone()
            .video_review(team.into(), m.into(), MatchSide::A, None)
            .unwrap()
            .add_files(files, 0)
            .unwrap();
    }

    fn saved(app: &Arc<Scout4All>, team: &str, m: &str) -> Vec<String> {
        app.clone()
            .video_review(team.into(), m.into(), MatchSide::A, None)
            .unwrap()
            .files()
            .into_iter()
            .map(|f| f.path)
            .collect()
    }

    /// Said first what there is, then copied: once for the two matches
    /// using it, which both point to the copy; the originals left, the
    /// missing ones skipped; run again, only what is left.
    #[test]
    fn the_videos_of_the_archive_collected() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, one) = imported(&dir);
        let (_, other_team, two) = imported(&dir);
        let outside = tempfile::tempdir().unwrap();
        let path = |name: &str| outside.path().join(name).display().to_string();
        let (shared, alone, gone) = (path("a.mp4"), path("b.mp4"), path("c.mp4"));
        std::fs::write(&shared, b"first").unwrap();
        std::fs::write(&alone, b"other!").unwrap();
        add(&app, &team, &one, &[&shared, &gone]);
        add(&app, &other_team, &two, &[&shared, &alone]);

        let files = app.videos_to_collect().unwrap();
        let summary = app.collect_summary(files.clone());
        assert_eq!(
            (
                summary.files,
                summary.matches,
                summary.bytes,
                summary.needed
            ),
            (2, 2, 11, 11)
        );
        let missing: Vec<&str> = summary.missing.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(missing, [gone.as_str()]);

        // without room for all of them, none
        assert!(matches!(
            app.collect_videos(files.clone(), &|| 10, &mut go),
            Err(CopyError::NoSpace {
                needed: 11,
                free: 10
            })
        ));
        assert_eq!(app.videos_to_collect().unwrap(), files);

        // cancelled on the second file: the first one stays collected
        let second = files.iter().position(|f| f.size.is_some()).unwrap() + 1;
        let cut = app
            .collect_videos(files, &|| 11, &mut |p| p.file < second)
            .unwrap();
        assert!(cut.cancelled);
        assert_eq!(cut.copied.len(), 1);
        let left = app.videos_to_collect().unwrap();
        assert_eq!(left.len(), 2);

        let done = app.collect_videos(left, &|| 11, &mut go).unwrap();
        assert!(!done.cancelled);
        assert_eq!(done.copied.len(), 1);
        assert!(matches!(
            done.skipped.as_slice(),
            [(file, CopyError::Io(e))] if file.path == gone && e.kind() == io::ErrorKind::NotFound
        ));
        let sorted = |mut paths: Vec<String>| {
            paths.sort();
            paths
        };
        assert_eq!(
            sorted(saved(&app, &team, &one)),
            sorted(vec![".videos/a.mp4".into(), gone])
        );
        assert_eq!(
            sorted(saved(&app, &other_team, &two)),
            [".videos/a.mp4", ".videos/b.mp4"]
        );
        // the copies told what the originals are, to every match using them
        let first = "a7937b64b8caa58f03721bb6bacf5c78cb235febe0e70b1b84cd99541461a08e";
        let second = "c1d225e82e0fe4b27ab797ceb1bd37f0250a3b73664fbf719f0fab709b360ccb";
        let known = |identities: Vec<(String, Option<u64>, Option<String>)>| {
            let mut known: Vec<_> = identities
                .into_iter()
                .filter(|(p, ..)| p.starts_with(".videos/"))
                .collect();
            known.sort();
            known
        };
        let at =
            |p: &str, size, digest: &str| (p.to_string(), Some(size), Some(digest.to_string()));
        assert_eq!(
            known(identities(&app, &team, &one)),
            [at(".videos/a.mp4", 5, first)]
        );
        assert_eq!(
            known(identities(&app, &other_team, &two)),
            [
                at(".videos/a.mp4", 5, first),
                at(".videos/b.mp4", 6, second)
            ]
        );
        assert!(Path::new(&shared).exists() && Path::new(&alone).exists());
    }
}
