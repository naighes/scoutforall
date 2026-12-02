//! The whole archive open exported, and one exported imported as a new
//! archive (`whole_archive` in the core). The video files stay out; after
//! importing they're found again with `relink`.

use crate::{ExportedArchive, MobileError, Scout4All, clock::ClockExt, count_of};
use scout4all_core::local_archives::LocalArchiveError;
use scout4all_core::localization::Language;
use scout4all_core::logging::logger::log_error;
use scout4all_core::providers::sqlite::{archive::Contacts, whole_archive};
use scout4all_core::storage::Store;
use serde_json::Map;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};
use tokio::runtime::Runtime;

/// What the archive open holds, to tell before exporting it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct LocalArchiveContents {
    pub teams: u32,
    /// in a team or not
    pub persons: u32,
    pub matches: u32,
    /// the sessions of the training
    pub sessions: u32,
    /// the files of video the matches are linked to, each counted once:
    /// the files themselves stay out of the export
    pub videos: u32,
    /// those of them held by the archive, to be kept apart
    pub videos_inside: u32,
}

#[uniffi::export]
impl Scout4All {
    pub fn local_archive_contents(&self) -> Result<LocalArchiveContents, MobileError> {
        let held = whole_archive::contents(&self.db, self.archive_folder())?;
        Ok(LocalArchiveContents {
            teams: count_of(held.teams),
            persons: count_of(held.persons),
            matches: count_of(held.matches),
            sessions: count_of(held.sessions),
            videos: count_of(held.videos),
            videos_inside: count_of(held.videos_inside),
        })
    }

    /// The whole archive open, with the contacts if chosen
    /// (`archive_contacts`). Refused when the file couldn't be imported
    /// again, as with data changed by hand.
    pub fn export_local_archive(&self) -> Result<ExportedArchive, MobileError> {
        let name = self
            .local_archives()?
            .into_iter()
            .find(|archive| archive.open)
            .map(|archive| archive.name)
            .unwrap_or_default();
        let contacts = match self.archive_contacts() {
            true => Contacts::Included,
            false => Contacts::Left,
        };
        // unreadable, only the preferences are lost
        let settings = self.archive_settings().unwrap_or_else(|e| {
            log_error(&format!("could not read the settings of the archive: {e}"));
            Map::new()
        });
        let bytes = whole_archive::export(
            &self.db,
            self.archive_folder(),
            &settings,
            contacts,
            self.clock.utc(),
        )?;
        // checked as the import will
        whole_archive::check(&bytes, &self.language).map_err(|e| {
            log_error(&format!("the archive exported could not be imported: {e}"));
            MobileError::Failed {
                reason: self.language.labels().archive_not_exportable.to_string(),
            }
        })?;
        Ok(ExportedArchive {
            file_name: file_name(&name, &self.clock.today().format("%Y-%m-%d").to_string()),
            bytes,
        })
    }

    /// An error when the file isn't a whole archive that can be imported,
    /// told before asking for the name: nothing is written. The file is
    /// read and checked once: what comes back imports it.
    pub fn check_local_archive(&self, bytes: Vec<u8>) -> Result<Arc<CheckedArchive>, MobileError> {
        Ok(Arc::new(CheckedArchive {
            runtime: self.runtime.clone(),
            store: self.store.clone(),
            data_dir: self.data_dir.clone(),
            language: self.language.clone(),
            staged: Mutex::new(whole_archive::check(&bytes, &self.language)?),
        }))
    }
}

/// A whole archive read and checked, to import as a new archive.
#[derive(uniffi::Object)]
pub struct CheckedArchive {
    runtime: Arc<Runtime>,
    store: Arc<dyn Store>,
    data_dir: PathBuf,
    language: Language,
    staged: Mutex<whole_archive::Staged>,
}

#[uniffi::export]
impl CheckedArchive {
    /// A new archive named `name`, as `create_local_archive`, with what
    /// the file holds: its id, not yet chosen. A name refused can be
    /// written again: the file isn't read again.
    pub fn import(&self, name: String) -> Result<String, MobileError> {
        let staged = self.staged.lock().unwrap_or_else(PoisonError::into_inner);
        self.runtime
            .block_on(whole_archive::import_staged(
                &*self.store,
                &self.data_dir,
                &staged,
                &name,
            ))
            .map(|archive| archive.id.to_string())
            .map_err(|e| {
                let reason = e.message(self.language.labels());
                match e {
                    LocalArchiveError::EmptyName | LocalArchiveError::NameTaken => {
                        MobileError::InvalidArchiveName { reason }
                    }
                    _ => MobileError::Failed { reason },
                }
            })
    }
}

/// The name of the file of the archive `name` exported on `day`, without
/// what a file system wouldn't take.
fn file_name(name: &str, day: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .collect();
    format!("scout4all-{name}-{day}.zip")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MatchSide,
        video::{NewVideoFile, tests::imported},
    };
    use scout4all_core::video::StoredProfile;

    /// Exported, checked and imported as a new archive; a file of a match
    /// is told apart, on both sides.
    #[test]
    fn an_archive_exported_and_imported() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let held = app.local_archive_contents().unwrap();
        assert_eq!((held.matches, held.videos), (1, 0));

        let exported = app.export_local_archive().unwrap();
        assert_eq!(exported.file_name, "scout4all-Main archive-2026-11-26.zip");
        // read once: the handle holds what was checked, the name refused
        // is written again on it, without the file
        let checked = app.check_local_archive(exported.bytes.clone()).unwrap();
        let taken = checked.import("main archive".into());
        assert!(matches!(taken, Err(MobileError::InvalidArchiveName { .. })));
        let id = checked.import("Season".into()).unwrap();
        let listed = app.local_archives().unwrap();
        assert!(listed.iter().any(|a| a.id.as_ref() == Some(&id) && !a.open));

        let labels = app.language.labels();
        let reason = |e: Result<(), MobileError>| e.unwrap_err().to_string();
        let one = app.export_match(team.clone(), m).unwrap().bytes;
        assert_eq!(
            reason(app.check_local_archive(one.clone()).map(drop)),
            labels.partial_archive_file
        );
        assert_eq!(
            reason(app.check_local_archive(one).map(drop)),
            labels.partial_archive_file
        );
        assert_eq!(
            reason(
                app.preview_archive(exported.bytes.clone(), None, None)
                    .map(drop)
            ),
            labels.whole_archive_file
        );
        assert_eq!(
            reason(app.import_team(exported.bytes.clone(), None).map(drop)),
            labels.whole_archive_file
        );
        assert_eq!(
            reason(app.import_match(exported.bytes, team).map(drop)),
            labels.whole_archive_file
        );
    }

    /// A match left to a removed team, which only a change by hand can do:
    /// no file that couldn't be imported is made.
    #[test]
    fn an_archive_that_could_not_be_imported_is_not_exported() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _, _) = imported(&dir);
        rusqlite::Connection::open(dir.path().join("scout4all.db"))
            .unwrap()
            .execute("UPDATE teams SET deleted = 1", [])
            .unwrap();

        let refused = app.export_local_archive().map(|e| e.file_name);

        let why = refused.unwrap_err().to_string();
        let said = app.language.labels().archive_not_exportable;
        assert_eq!(why, said);
    }

    /// Two files of two cards with the same name (the cameras number again
    /// on every card), of one match: exported, they stay two files, and
    /// each is found again from the folder of its card by its size (S1).
    #[test]
    fn two_files_of_the_same_name_stay_two_and_are_found_again() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let cards = tempfile::tempdir().unwrap();
        let card = |n: &str, bytes: &[u8]| {
            let folder = cards.path().join(n);
            std::fs::create_dir_all(&folder).unwrap();
            let path = folder.join("GOPR0001.mp4");
            std::fs::write(&path, bytes).unwrap();
            (folder, path.to_string_lossy().into_owned())
        };
        let (first, first_path) = card("sd1", b"12345");
        let (second, second_path) = card("sd2", b"123456");
        let new = |path: &str| NewVideoFile {
            path: path.to_string(),
            name: "GOPR0001.mp4".into(),
            size: None,
            sha256: None,
        };
        app.clone()
            .video_review(team.clone(), m.clone(), MatchSide::A, None)
            .unwrap()
            .add_files(vec![new(&first_path), new(&second_path)], 0)
            .unwrap();

        let exported = app.export_local_archive().unwrap();
        let id = app
            .check_local_archive(exported.bytes)
            .unwrap()
            .import("Season".into())
            .unwrap();
        app.choose_archive(Some(id)).unwrap();
        let season =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "en".into()).unwrap();

        // two files, both missing, of the same name
        let missing = season.missing_videos().unwrap();
        assert_eq!(
            missing
                .iter()
                .map(|f| (f.path.as_str(), f.name.as_str()))
                .collect::<Vec<_>>(),
            [
                ("1/GOPR0001.mp4", "GOPR0001.mp4"),
                ("2/GOPR0001.mp4", "GOPR0001.mp4")
            ]
        );
        // each card finds its own, by its size
        let relink = |folder: &std::path::Path| {
            let candidates = season.video_candidates(folder).unwrap();
            let plan = season
                .relink_plan(season.missing_videos().unwrap(), candidates)
                .unwrap();
            let found: Vec<(String, String)> = plan
                .found
                .iter()
                .map(|f| (f.missing.path.clone(), f.file.path.clone()))
                .collect();
            season.relink_videos(plan.found).unwrap();
            found
        };
        assert_eq!(
            relink(&second),
            [("2/GOPR0001.mp4".to_string(), second_path.clone())]
        );
        assert_eq!(
            relink(&first),
            [("1/GOPR0001.mp4".to_string(), first_path.clone())]
        );
        assert!(season.missing_videos().unwrap().is_empty());
        let (_, stored) = season.video(&team, &m).unwrap();
        let StoredProfile::Profile(profile) = stored else {
            panic!("a profile");
        };
        assert_eq!(
            profile
                .files
                .iter()
                .map(|f| (f.path.as_str(), f.size))
                .collect::<Vec<_>>(),
            [
                (first_path.as_str(), Some(5)),
                (second_path.as_str(), Some(6))
            ]
        );
    }

    /// A file of an archive imported, still missing (its path is in the
    /// archive, its name only), and a new one of the same name outside it
    /// (a card formatted again): exported, they stay two files.
    #[test]
    fn a_missing_file_and_a_new_one_of_the_same_name_stay_two() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let cards = tempfile::tempdir().unwrap();
        let card = |n: &str, bytes: &[u8]| {
            let folder = cards.path().join(n);
            std::fs::create_dir_all(&folder).unwrap();
            let path = folder.join("GOPR0001.mp4");
            std::fs::write(&path, bytes).unwrap();
            path.to_string_lossy().into_owned()
        };
        let add = |app: &Arc<Scout4All>, path: &str| {
            app.clone()
                .video_review(team.clone(), m.clone(), MatchSide::A, None)
                .unwrap()
                .add_files(
                    vec![NewVideoFile {
                        path: path.to_string(),
                        name: "GOPR0001.mp4".into(),
                        size: None,
                        sha256: None,
                    }],
                    0,
                )
                .unwrap();
        };
        let moved = |from: &Arc<Scout4All>, name: &str| {
            let exported = from.export_local_archive().unwrap();
            let id = from
                .check_local_archive(exported.bytes)
                .unwrap()
                .import(name.into())
                .unwrap();
            from.choose_archive(Some(id)).unwrap();
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "en".into()).unwrap()
        };
        add(&app, &card("sd1", b"12345"));
        let season = moved(&app, "Season");
        assert_eq!(season.missing_videos().unwrap().len(), 1);
        add(&season, &card("sd2", b"123456"));

        let again = moved(&season, "Again");

        let missing = |app: &Scout4All| {
            let mut paths: Vec<String> = app
                .missing_videos()
                .unwrap()
                .into_iter()
                .map(|f| f.path)
                .collect();
            paths.sort();
            paths
        };
        assert_eq!(missing(&again), ["1/GOPR0001.mp4", "GOPR0001.mp4"]);
        // once more: the number the archive holds is skipped
        add(&again, &card("sd3", b"1234567"));
        let third = moved(&again, "Third");
        assert_eq!(
            missing(&third),
            ["1/GOPR0001.mp4", "2/GOPR0001.mp4", "GOPR0001.mp4"]
        );
    }

    /// A document named as no path can be (a provider of Android allows
    /// it): the archive is exported all the same, and the file found again
    /// by the name it was given.
    #[test]
    fn a_document_of_any_name_does_not_stop_the_export() {
        let dir = tempfile::tempdir().unwrap();
        let (app, team, m) = imported(&dir);
        let documents = ["a\\b.mp4", "", "..", "c/d.mp4", "C:clip.mp4"]
            .iter()
            .enumerate()
            .map(|(i, name)| NewVideoFile {
                path: format!("content://provider/document/{i}"),
                name: name.to_string(),
                size: None,
                sha256: None,
            })
            .collect();
        app.clone()
            .video_review(team, m, MatchSide::A, None)
            .unwrap()
            .add_files(documents, 0)
            .unwrap();

        let exported = app.export_local_archive().unwrap();
        let id = app
            .check_local_archive(exported.bytes)
            .unwrap()
            .import("Season".into())
            .unwrap();
        app.choose_archive(Some(id)).unwrap();
        let season =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "en".into()).unwrap();

        let mut missing: Vec<(String, String)> = season
            .missing_videos()
            .unwrap()
            .into_iter()
            .map(|f| (f.path, f.name))
            .collect();
        missing.sort();
        assert_eq!(
            missing,
            [
                ("1/video.mp4".to_string(), "".to_string()),
                ("2/video.mp4".to_string(), "..".to_string()),
                // a drive of Windows, read on any system
                ("C_clip.mp4".to_string(), "C:clip.mp4".to_string()),
                ("a_b.mp4".to_string(), "a\\b.mp4".to_string()),
                ("c_d.mp4".to_string(), "c/d.mp4".to_string()),
            ]
        );
    }

    #[test]
    fn the_name_of_the_file_fits_a_file_system() {
        assert_eq!(
            file_name("U16 / B: \"x\"", "2026-11-26"),
            "scout4all-U16 - B- -x--2026-11-26.zip"
        );
    }
}
