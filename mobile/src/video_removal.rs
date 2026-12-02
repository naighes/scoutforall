//! What of videos can be deleted removing a match, a team, or a file of a
//! match, to tell before: only said here, nothing is deleted. The choice is
//! off every time, and the app asked to delete shows each file, where it is,
//! what it weighs and the matches left without it.
//!
//! Only files found are told. The documents of Android are told without a
//! size: only the app knows whether they are there and can be deleted. The
//! files are asked before removing (the match gone, they aren't known any
//! more) and deleted after, so that none goes if the removal fails.

use crate::{
    LocalArchiveVideos, MobileError, Scout4All, parse_id,
    video::{VideoReview, VideoUser, video_user},
};
use scout4all_core::video::{self, VideoUse, file_name};
use std::collections::HashSet;

/// A file of a video that can be deleted.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RemovableVideo {
    /// as saved
    pub path: String,
    /// where it is: a path, or the `content://`
    pub source: String,
    /// as the user named it, when told; the end of the path otherwise
    pub name: String,
    /// a document of Android: the app tells its size, and drops it when it
    /// can't be deleted
    pub document: bool,
    /// whether the archive holds it
    pub in_archive: bool,
    /// none for a document
    pub size: Option<u64>,
    /// the matches of the archive that stay and would be left without it:
    /// never of the other archives
    pub left_without: Vec<VideoUser>,
}

#[uniffi::export]
impl Scout4All {
    /// The files of the video of the match, to ask whether to delete them
    /// with it: those outside the archive too, and those other matches use.
    pub fn videos_of_removed_match(
        &self,
        match_id: String,
    ) -> Result<Vec<RemovableVideo>, MobileError> {
        // the folder of a match that can't be read may be given: no video
        let Ok(id) = parse_id(&match_id) else {
            return Ok(vec![]);
        };
        let uses = self.video_uses()?;
        Ok(self.removable(&uses, &HashSet::from([id])))
    }

    /// The files to ask about removing the team: only those in the archive
    /// of the matches going with it, none used by a match that stays.
    pub fn videos_of_removed_team(
        &self,
        team_id: String,
    ) -> Result<Vec<RemovableVideo>, MobileError> {
        let removed = self
            .team_reader
            .removed_matches(&parse_id(&team_id)?)?
            .into_iter()
            .collect();
        let uses = self.video_uses()?;
        Ok(self
            .removable(&uses, &removed)
            .into_iter()
            .filter(|f| f.in_archive && f.left_without.is_empty())
            .collect())
    }

    /// How many the files are and what they weigh, to tell.
    pub fn removable_weight(&self, files: Vec<RemovableVideo>) -> LocalArchiveVideos {
        LocalArchiveVideos {
            count: crate::count_of(files.len()),
            bytes: files
                .iter()
                .filter_map(|f| f.size)
                .fold(0, u64::saturating_add),
        }
    }
}

#[uniffi::export]
impl VideoReview {
    /// What to ask about taking the file at `index` off the match, asked
    /// before `remove_file`: a file in the archive, which would stay there
    /// unseen. None for one outside it (only the link goes), or one the
    /// match still has another time.
    pub fn removable_file(&self, index: u32) -> Result<Option<RemovableVideo>, MobileError> {
        let (core, match_id) = self.core_and_match();
        let folder = core.archive_folder();
        let files = self.files();
        let Some(file) = files.get(index as usize).filter(|f| f.in_archive) else {
            return Ok(None);
        };
        let resolved = video::resolved_path(folder, &file.path);
        let times = files
            .iter()
            .filter(|f| video::resolved_path(folder, &f.path) == resolved)
            .count();
        if times > 1 {
            return Ok(None);
        }
        let own = parse_id(&match_id)?;
        let uses = core.video_uses()?;
        let users = video::users_of(folder, &uses, &file.path, Some(own));
        Ok(core.removable_at(&file.path, file.name.clone(), users))
    }
}

impl Scout4All {
    fn removable(&self, uses: &[VideoUse], removed: &HashSet<uuid::Uuid>) -> Vec<RemovableVideo> {
        video::of_matches(self.archive_folder(), uses, removed)
            .into_iter()
            .filter_map(|(first, staying)| {
                let name = first.name.clone().unwrap_or_else(|| file_name(&first.path));
                self.removable_at(&first.path, name, staying)
            })
            .collect()
    }

    /// The file saved as `path`, if it can be told: found, or a document.
    fn removable_at(
        &self,
        path: &str,
        name: String,
        users: Vec<&VideoUse>,
    ) -> Option<RemovableVideo> {
        let folder = self.archive_folder();
        let source = video::resolved_path(folder, path);
        let document = video::is_document(path);
        let size = (!document)
            .then(|| std::fs::metadata(&source).ok())
            .flatten()
            .filter(|m| m.is_file())
            .map(|m| m.len());
        (document || size.is_some()).then(|| RemovableVideo {
            path: path.to_string(),
            source: source.to_string_lossy().into_owned(),
            name,
            document,
            in_archive: video::in_archive(folder, path),
            size,
            left_without: users.into_iter().map(video_user).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MatchSide, video::NewVideoFile, video::tests::imported};
    use std::sync::Arc;

    fn review(app: &Arc<Scout4All>, team: &str, m: &str) -> Arc<VideoReview> {
        app.clone()
            .video_review(team.into(), m.into(), MatchSide::A, None)
            .unwrap()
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
        review(app, team, m).add_files(files, 0).unwrap();
    }

    fn write(dir: &std::path::Path, name: &str, content: &[u8]) -> String {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        path.display().to_string()
    }

    fn told(files: &[RemovableVideo]) -> Vec<(&str, bool, Option<u64>, usize)> {
        let mut told: Vec<_> = files
            .iter()
            .map(|f| (f.name.as_str(), f.in_archive, f.size, f.left_without.len()))
            .collect();
        told.sort();
        told
    }

    /// Removing a match: its files, in the archive or not, with the other
    /// matches that would be left without; the missing ones not told, the
    /// documents without a size.
    #[test]
    fn the_videos_told_removing_a_match() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, one) = imported(&dir);
        let (_, other_team, two) = imported(&dir);
        let outside = tempfile::tempdir().unwrap();
        let shared = write(app.archive_folder(), ".videos/a.mp4", b"first");
        let alone = write(outside.path(), "b.mp4", b"other!");
        let gone = outside.path().join("c.mp4").display().to_string();
        let document = "content://docs/document/d.mp4";
        add(&app, &team, &one, &[&shared, &alone, &gone, document]);
        add(&app, &other_team, &two, &[&shared]);

        let files = app.videos_of_removed_match(one).unwrap();
        assert_eq!(
            told(&files),
            [
                ("a.mp4", true, Some(5), 1),
                ("b.mp4", false, Some(6), 0),
                ("d.mp4", false, None, 0),
            ]
        );
        assert_eq!(
            app.removable_weight(files),
            LocalArchiveVideos {
                count: 3,
                bytes: 11
            }
        );
        assert_eq!(app.videos_of_removed_match("folder".into()).unwrap(), []);
    }

    /// Removing a team: only the files in the archive of the matches going
    /// with it, none of those a match that stays uses.
    #[test]
    fn the_videos_told_removing_a_team() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, one) = imported(&dir);
        let (_, other_team, two) = imported(&dir);
        let outside = tempfile::tempdir().unwrap();
        let shared = write(app.archive_folder(), ".videos/a.mp4", b"first");
        let own = write(app.archive_folder(), ".videos/b.mp4", b"other!");
        let external = write(outside.path(), "c.mp4", b"outside");
        add(&app, &team, &one, &[&shared, &own, &external]);
        add(&app, &other_team, &two, &[&shared]);

        let files = app.videos_of_removed_team(team).unwrap();
        assert_eq!(told(&files), [("b.mp4", true, Some(6), 0)]);
    }

    /// Taking a file off a match: asked only for one in the archive, once
    /// in the match.
    #[test]
    fn the_video_told_taking_it_off_a_match() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, one) = imported(&dir);
        let (_, other_team, two) = imported(&dir);
        let outside = tempfile::tempdir().unwrap();
        let shared = write(app.archive_folder(), ".videos/a.mp4", b"first");
        let external = write(outside.path(), "b.mp4", b"other!");
        add(&app, &team, &one, &[&shared, &external]);
        add(&app, &other_team, &two, &[&shared]);

        let review = review(&app, &team, &one);
        let told_at: Vec<_> = (0..3)
            .map(|i| {
                review
                    .removable_file(i)
                    .unwrap()
                    .map(|f| (f.name, f.left_without.len()))
            })
            .collect();
        let at = |name: &str| review.files().iter().position(|f| f.name == name).unwrap();
        assert_eq!(told_at[at("a.mp4")], Some(("a.mp4".to_string(), 1)));
        assert_eq!(told_at[at("b.mp4")], None);
        assert_eq!(told_at[2], None);

        // the same file twice, as two copies of the same video: one of
        // them goes, the file stays to the match
        review
            .use_copy(external, ".videos/a.mp4".into(), None, None)
            .unwrap();
        assert_eq!(review.removable_file(0).unwrap(), None);
        assert_eq!(review.removable_file(1).unwrap(), None);
    }
}
