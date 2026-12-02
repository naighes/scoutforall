//! The missing videos of the whole archive found again by name in a folder,
//! as after importing it (those of one match: `video::VideoReview::relink`).
//! Two different recordings of the same name can't be told apart, so what
//! would be done is told first, the matches of each file, and applied only
//! once confirmed.
//!
//! The desktop looks in the folder here (`Scout4All::video_candidates`);
//! Android, the only one to read its documents, tells which of them it
//! can't read and what the folder chosen holds.

use crate::{
    MobileError, Scout4All,
    video::{NewVideoFile, Sought, VideoUser, found_by_name, video_user},
};
use scout4all_core::video::{self, Repoint, file_name};
use std::collections::HashSet;

/// A file of the videos of the archive to find again.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MissingVideo {
    /// as saved
    pub path: String,
    /// where it was: a path, or the `content://`
    pub source: String,
    /// as the user named it, when told; the end of the path otherwise
    pub name: String,
    /// a document of Android: only the app knows whether it's there, and
    /// drops it when it can read it
    pub document: bool,
    /// the matches using it
    pub users: Vec<VideoUser>,
}

/// A missing file and the one it would point to.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RelinkFound {
    pub missing: MissingVideo,
    pub file: NewVideoFile,
}

/// What finding the files again would do, to confirm it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RelinkPlan {
    pub found: Vec<RelinkFound>,
    /// without a file of their name, or not clear which one is theirs
    pub left: Vec<MissingVideo>,
}

#[uniffi::export]
impl Scout4All {
    /// The files of the videos not found where they are saved, the ones of
    /// the oldest matches first, and the documents of Android: only the
    /// matches of this archive.
    pub fn missing_videos(&self) -> Result<Vec<MissingVideo>, MobileError> {
        let folder = self.archive_folder();
        let uses = self.video_uses()?;
        let mut seen = HashSet::new();
        Ok(uses
            .iter()
            .filter(|u| seen.insert(video::resolved_path(folder, &u.path)))
            .filter_map(|first| {
                let source = video::resolved_path(folder, &first.path);
                let document = video::is_document(&first.path);
                (document || !source.is_file()).then(|| {
                    let users = video::users_of(folder, &uses, &first.path, None);
                    MissingVideo {
                        path: first.path.clone(),
                        source: source.to_string_lossy().into_owned(),
                        name: users
                            .iter()
                            .find_map(|u| u.name.clone())
                            .unwrap_or_else(|| file_name(&first.path)),
                        document,
                        users: users.into_iter().map(video_user).collect(),
                    }
                })
            })
            .collect())
    }

    /// What would find `missing` (`missing_videos`) again among
    /// `candidates`, the files of the folder chosen. Nothing is changed.
    pub fn relink_plan(
        &self,
        missing: Vec<MissingVideo>,
        candidates: Vec<NewVideoFile>,
    ) -> Result<RelinkPlan, MobileError> {
        let folder = self.archive_folder();
        let uses = self.video_uses()?;
        let sought: Vec<Option<Sought>> = missing
            .iter()
            .map(|one| {
                let users = video::users_of(folder, &uses, &one.path, None);
                let matches: HashSet<_> = users.iter().map(|u| u.match_id).collect();
                Some(Sought {
                    path: &one.path,
                    names: std::iter::once(one.name.as_str())
                        .chain(users.iter().filter_map(|u| u.name.as_deref()))
                        .collect(),
                    taken: uses
                        .iter()
                        .filter(|u| matches.contains(&u.match_id))
                        .map(|u| u.path.as_str())
                        .collect(),
                    size: users.iter().find_map(|u| u.size),
                })
            })
            .collect();
        let files: Vec<Option<NewVideoFile>> = found_by_name(&sought, &candidates)
            .into_iter()
            .map(|file| file.cloned())
            .collect();
        let (found, left): (Vec<_>, Vec<_>) = missing
            .into_iter()
            .zip(files)
            .partition(|(_, file)| file.is_some());
        Ok(RelinkPlan {
            found: found
                .into_iter()
                .filter_map(|(missing, file)| file.map(|file| RelinkFound { missing, file }))
                .collect(),
            left: left.into_iter().map(|(missing, _)| missing).collect(),
        })
    }

    /// Does what was confirmed (`relink_plan`): every match using a file
    /// points to the one found, only where it is changes. A review of a
    /// video open meanwhile has the paths of before: to read again.
    pub fn relink_videos(&self, found: Vec<RelinkFound>) -> Result<(), MobileError> {
        let uses = self.video_uses()?;
        let all: Vec<Repoint> = found
            .into_iter()
            .map(|one| Repoint {
                size: one.file.size,
                ..self.repoint_of(&uses, one.missing.path, one.file.path, one.file.name, None)
            })
            .collect();
        self.repoint_all(&all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MatchSide, video::tests::imported};
    use std::sync::Arc;

    fn named(path: &std::path::Path) -> NewVideoFile {
        NewVideoFile {
            sha256: None,
            size: None,
            path: path.display().to_string(),
            name: file_name(&path.display().to_string()),
        }
    }

    fn add(app: &Arc<Scout4All>, team: &str, m: &str, files: &[NewVideoFile]) {
        app.clone()
            .video_review(team.into(), m.into(), MatchSide::A, None)
            .unwrap()
            .add_files(files.to_vec(), 0)
            .unwrap();
    }

    fn saved(app: &Arc<Scout4All>, team: &str, m: &str) -> Vec<String> {
        let mut paths: Vec<String> = app
            .clone()
            .video_review(team.into(), m.into(), MatchSide::A, None)
            .unwrap()
            .files()
            .into_iter()
            .map(|f| f.path)
            .collect();
        paths.sort();
        paths
    }

    /// Told first what each file would become and for which matches, then
    /// done once for all of them; the files there already aren't asked
    /// for, one wanted by two stays missing.
    #[test]
    fn the_missing_videos_of_the_archive_found_again() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, one) = imported(&dir);
        let (_, other_team, two) = imported(&dir);
        let old = tempfile::tempdir().unwrap();
        let new = tempfile::tempdir().unwrap();
        let at = |folder: &str, name: &str| named(&old.path().join(folder).join(name));
        let here = new.path().join("here.mp4");
        std::fs::write(&here, b"v").unwrap();
        let (shared, alone) = (at("x", "a.mp4"), at("x", "b.mp4"));
        let (first, second) = (at("x", "c.mp4"), at("y", "c.mp4"));
        add(
            &app,
            &team,
            &one,
            &[shared.clone(), first.clone(), named(&here)],
        );
        add(
            &app,
            &other_team,
            &two,
            &[shared.clone(), alone.clone(), second.clone()],
        );
        for name in ["a.mp4", "c.mp4"] {
            std::fs::write(new.path().join(name), b"v").unwrap();
        }

        let missing = app.missing_videos().unwrap();
        let mut paths: Vec<&str> = missing.iter().map(|f| f.path.as_str()).collect();
        paths.sort_unstable();
        assert_eq!(
            paths,
            [&shared.path, &alone.path, &first.path, &second.path]
        );

        let candidates = app.video_candidates(new.path()).unwrap();
        let plan = app.relink_plan(missing, candidates).unwrap();
        let [found] = plan.found.as_slice() else {
            panic!("one found: {:?}", plan.found);
        };
        let to = new.path().join("a.mp4").display().to_string();
        assert_eq!(
            (found.missing.path.as_str(), found.file.path.as_str()),
            (shared.path.as_str(), to.as_str())
        );
        assert_eq!(found.missing.users.len(), 2);
        assert_eq!(plan.left.len(), 3);
        // nothing changed yet
        assert_eq!(app.missing_videos().unwrap().len(), 4);

        app.relink_videos(plan.found).unwrap();
        assert_eq!(app.missing_videos().unwrap().len(), 3);
        assert!(saved(&app, &team, &one).contains(&to));
        assert!(saved(&app, &other_team, &two).contains(&to));
    }

    /// Two files of the same name told apart by the size: each folder finds
    /// its own, a cut one is not found, the size missing is filled in.
    #[test]
    fn the_size_tells_the_files_of_the_same_name() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let old = tempfile::tempdir().unwrap();
        let new = tempfile::tempdir().unwrap();
        let sized = |folder: &str, size| NewVideoFile {
            size: Some(size),
            ..named(&old.path().join(folder).join("g.mp4"))
        };
        add(&app, &team, &m, &[sized("1", 1), sized("2", 2)]);
        let cut = new.path().join("g.mp4");
        std::fs::write(&cut, b"xyz").unwrap();
        let candidates = app.video_candidates(new.path()).unwrap();
        assert_eq!(candidates[0].size, Some(3));
        let plan = app
            .relink_plan(app.missing_videos().unwrap(), candidates)
            .unwrap();
        assert!(plan.found.is_empty());

        std::fs::write(&cut, b"y").unwrap();
        let candidates = app.video_candidates(new.path()).unwrap();
        let plan = app
            .relink_plan(app.missing_videos().unwrap(), candidates)
            .unwrap();
        let [found] = plan.found.as_slice() else {
            panic!("one found: {:?}", plan.found);
        };
        assert_eq!(found.missing.path, sized("1", 1).path);
        assert_eq!(plan.left.len(), 1);
    }

    /// A document of Android is told with the others: the app drops the
    /// ones it reads. A candidate a match has already is not one.
    #[test]
    fn the_documents_told_and_the_files_of_the_match_left() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let document = |name: &str| NewVideoFile {
            sha256: None,
            size: None,
            path: format!("content://docs/document/{name}"),
            name: "a.mp4".into(),
        };
        add(&app, &team, &m, &[document("1"), document("2")]);
        let missing = app.missing_videos().unwrap();
        assert!(missing.iter().all(|f| f.document));
        let lost: Vec<MissingVideo> = missing
            .into_iter()
            .filter(|f| f.path.ends_with('1'))
            .collect();
        let plan = app.relink_plan(lost.clone(), vec![document("2")]).unwrap();
        assert_eq!((plan.found, plan.left), (vec![], lost.clone()));
        let plan = app
            .relink_plan(lost, vec![document("2"), document("3")])
            .unwrap();
        assert_eq!(plan.found.len(), 1);
    }
}
