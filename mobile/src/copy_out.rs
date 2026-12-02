//! The videos of the archive copied out of it into a folder, as to move to
//! another device: only the files the matches use, under the names they have
//! in the archive, the first the finding of them again looks for
//! (`relink`). The archive is only read.
//!
//! The desktop runs it here (`copy_videos_out`); Android, the only one to
//! write in the folder chosen, copies them itself, asking the names to the
//! core (`video_copy_name`).

use crate::{
    MobileError, Scout4All,
    collect::{CollectProgress, VideoToCollect},
    video::video_user,
};
use scout4all_core::{
    video::{self, file_name},
    video_copy::{self, CopyError},
};
use std::path::Path;

/// The name a copy of `name` takes in a folder with the files `taken`.
#[uniffi::export]
pub fn video_copy_name(name: String, taken: Vec<String>) -> String {
    video_copy::free_name(&name, |n| taken.iter().any(|t| t == n))
}

/// How a run ended.
#[derive(Debug, Default)]
pub struct CopiedOut {
    /// each with the name it has in the folder
    pub copied: Vec<(VideoToCollect, String)>,
    /// left out, and why (`NotFound` when not there)
    pub skipped: Vec<(VideoToCollect, CopyError)>,
    /// stopped by the user: the files after the last one are left
    pub cancelled: bool,
}

#[uniffi::export]
impl Scout4All {
    /// The files of the videos in the archive, the ones of the oldest
    /// matches first, each named as it is there; no size: not found.
    pub fn videos_to_copy_out(&self) -> Result<Vec<VideoToCollect>, MobileError> {
        let folder = self.archive_folder();
        let uses = self.video_uses()?;
        Ok(video::inside(folder, &uses)
            .into_iter()
            .map(|first| {
                let users = video::users_of(folder, &uses, &first.path, None);
                let source = video::resolved_path(folder, &first.path);
                VideoToCollect {
                    size: std::fs::metadata(&source)
                        .ok()
                        .filter(|m| m.is_file())
                        .map(|m| m.len()),
                    source: source.to_string_lossy().into_owned(),
                    name: file_name(&first.path),
                    path: first.path.clone(),
                    document: false,
                    match_ids: users.iter().map(|u| u.match_id.to_string()).collect(),
                    users: users.into_iter().map(video_user).collect(),
                }
            })
            .collect())
    }
}

impl Scout4All {
    /// Copies `files` (`videos_to_copy_out`) into `folder`, for the apps
    /// written in Rust: not started without room for all of them. `free`
    /// tells the bytes left on its disk; `proceed` how far it is, and
    /// cancels answering false. A file that fails is skipped.
    pub fn copy_videos_out(
        &self,
        files: Vec<VideoToCollect>,
        folder: &Path,
        free: &dyn Fn() -> u64,
        proceed: &mut dyn FnMut(CollectProgress) -> bool,
    ) -> Result<CopiedOut, CopyError> {
        let needed = files
            .iter()
            .filter_map(|f| f.size.map(|size| (f, size)))
            .filter(|(f, size)| !video_copy::any_of_size(folder, &f.name, *size))
            .fold(0u64, |all, (_, size)| all.saturating_add(size));
        let left = free();
        if needed > left {
            return Err(CopyError::NoSpace { needed, free: left });
        }
        let uses = self.video_uses();
        let mut done = CopiedOut::default();
        for (file, one) in files.into_iter().enumerate() {
            let source = Path::new(&one.source);
            match video_copy::copy_to(folder, source, &one.name, free(), &mut |bytes| {
                proceed(CollectProgress { file, bytes })
            }) {
                Ok((name, content)) => {
                    // what the file in the archive is, read to copy it: only a help to find
                    // it again, so a failure to keep it doesn't undo the copy
                    let _ = uses
                        .as_ref()
                        .map(|uses| self.identify_paths_of(uses, &one.path, &content));
                    done.copied.push((one, name));
                }
                Err(CopyError::Cancelled) => {
                    done.cancelled = true;
                    break;
                }
                Err(e) => done.skipped.push((one, e)),
            }
        }
        Ok(done)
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

    /// Only the files in the archive, copied under their names: found again
    /// in the folder by an archive that has lost them.
    #[test]
    fn the_videos_of_the_archive_copied_out_and_found_again() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let (team_id, match_id) = (team.clone(), m.clone());
        let held = app.archive_folder().join(".videos");
        std::fs::create_dir_all(&held).unwrap();
        std::fs::write(held.join("in.mp4"), b"inside").unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        std::fs::write(elsewhere.path().join("out.mp4"), b"outside").unwrap();
        let files = [held.join("in.mp4"), elsewhere.path().join("out.mp4")].map(|p| NewVideoFile {
            sha256: None,
            size: None,
            path: p.display().to_string(),
            name: "named by the user.mp4".into(),
        });
        app.clone()
            .video_review(team, m, MatchSide::A, None)
            .unwrap()
            .add_files(files.to_vec(), 0)
            .unwrap();

        let wanted = app.videos_to_copy_out().unwrap();
        let [one] = wanted.as_slice() else {
            panic!("only the one inside: {wanted:?}");
        };
        assert_eq!((one.name.as_str(), one.size), ("in.mp4", Some(6)));

        let to = tempfile::tempdir().unwrap();
        let short = app.copy_videos_out(wanted.clone(), to.path(), &|| 5, &mut |_| true);
        assert!(matches!(
            short,
            Err(CopyError::NoSpace { needed: 6, free: 5 })
        ));
        let done = app
            .copy_videos_out(wanted, to.path(), &|| 6, &mut |_| true)
            .unwrap();
        let names: Vec<&str> = done.copied.iter().map(|(_, n)| n.as_str()).collect();
        assert_eq!(names, ["in.mp4"]);
        assert!(held.join("in.mp4").is_file());
        // read to copy it: what the file in the archive is, kept
        let size_of = |path: &str| {
            identities(&app, &team_id, &match_id)
                .into_iter()
                .find(|(p, ..)| p.ends_with(path))
                .map(|(_, size, digest)| (size, digest))
        };
        assert_eq!(
            size_of("in.mp4"),
            Some((
                Some(6),
                Some("106b086224a4d945eae25f7be3805a931a873270326dd868b0e41f71ee9fff72".into())
            ))
        );
        assert_eq!(size_of("out.mp4"), Some((None, None)));

        std::fs::remove_file(held.join("in.mp4")).unwrap();
        let missing = app.missing_videos().unwrap();
        let candidates = app.video_candidates(to.path()).unwrap();
        let plan = app.relink_plan(missing, candidates).unwrap();
        assert_eq!((plan.found.len(), plan.left.len()), (1, 0));
    }

    #[test]
    fn a_taken_name_is_numbered() {
        let taken = vec!["a.mp4".to_string(), "a (2).mp4".to_string()];
        assert_eq!(video_copy_name("a.mp4".into(), taken.clone()), "a (3).mp4");
        assert_eq!(video_copy_name("b.mp4".into(), taken), "b.mp4");
    }
}
