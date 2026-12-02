//! The export of a whole archive (`providers::sqlite::whole_archive`).

#[cfg(test)]
mod tests {
    use crate::{
        errors::{AppError, IOError},
        legacy::migrate::unzip,
        local_archives::{self, LocalArchiveError},
        localization::Language,
        providers::sqlite::{
            Database,
            archive::{self, Contacts, Kind, MANIFEST, Scope, WHOLE_FORMAT, manifest, zip_files},
            archive_assets, legacy_archive,
            whole_archive::{Contents, PREFERENCES, check, contents, export, import},
        },
        shapes::enums::LanguageEnum,
        storage::{fs::FsStore, layout},
        tests::clock::now,
    };
    use chrono::{DateTime, Utc};
    use serde::Deserialize;
    use serde_json::{Map, Value as Json, json};
    use std::{collections::BTreeMap, path::Path};
    use uuid::Uuid;
    use zip::CompressionMethod::Stored;

    fn id(n: u8) -> String {
        format!("00000000-0000-0000-0000-0000000000{n:02}")
    }

    /// Two teams and a removed one, a person in no team and a removed one,
    /// matches and sessions removed or not, a video shared by two matches.
    fn archive() -> Database {
        let db = Database::new(crate::db::open_in_memory().unwrap());
        let (team, other, gone) = (id(1), id(2), id(3));
        let (m1, m2, m3) = (id(11), id(12), id(13));
        let sql = format!(
            "INSERT INTO teams (id, name, year, deleted) VALUES
                 ('{team}', 'A', 2026, 0), ('{other}', 'B', 2026, 0), ('{gone}', 'C', 2026, 1);
             INSERT INTO persons (id, name, deleted) VALUES
                 ('{}', 'In no team', 0), ('{}', '', 1);
             INSERT INTO matches (id, team_a, team_b_name, start, max_substitutions, deleted)
             VALUES ('{m1}', '{team}', 'X', '2026-11-26T12:00:00Z', 6, 0),
                    ('{m2}', '{team}', 'Y', '2026-11-27T12:00:00Z', 6, 0),
                    ('{m3}', '{team}', 'Z', '2026-11-28T12:00:00Z', 6, 1);
             INSERT INTO match_videos (match_id) VALUES ('{m1}'), ('{m2}'), ('{m3}');
             INSERT INTO match_video_files (match_id, position, path) VALUES
                 ('{m1}', 0, '.videos/a.mp4'), ('{m1}', 1, '/elsewhere/b.mp4'),
                 ('{m2}', 0, '.videos/a.mp4'), ('{m2}', 1, 'content://films/c'),
                 ('{m3}', 0, '/elsewhere/removed.mp4');
             INSERT INTO training_sessions (id, team_id, start_local, duration_min, deleted)
             VALUES ('{}', '{team}', '2026-11-26T18:00', 90, 0),
                    ('{}', '{team}', '2026-11-27T18:00', 90, 1),
                    ('{}', '{gone}', '2026-11-28T18:00', 90, 0);",
            id(21),
            id(22),
            id(31),
            id(32),
            id(33),
        );
        db.write(|tx| {
            tx.execute_batch(&sql).unwrap();
            Ok(())
        })
        .unwrap();
        db
    }

    #[test]
    fn what_an_archive_holds_leaves_out_what_was_removed() {
        let folder = tempfile::tempdir().unwrap();
        // the one in the folder of the archive counts there only if there
        let missing = contents(&archive(), folder.path()).unwrap();
        assert_eq!((missing.videos, missing.videos_inside), (3, 0));
        std::fs::create_dir(folder.path().join(".videos")).unwrap();
        std::fs::write(folder.path().join(".videos/a.mp4"), b"mp4").unwrap();
        assert_eq!(
            contents(&archive(), folder.path()).unwrap(),
            Contents {
                teams: 2,
                persons: 1,
                matches: 2,
                sessions: 1,
                videos: 3,
                videos_inside: 1,
            }
        );
    }

    #[test]
    fn an_empty_archive_holds_nothing() {
        let db = Database::new(crate::db::open_in_memory().unwrap());
        assert_eq!(
            contents(&db, Path::new("/data")).unwrap(),
            Contents::default()
        );
    }

    /// `archive()` with a team removed but told of by nothing, gyms and
    /// competitions removed or not, the contacts of the person in no team,
    /// a removed player of a match, the training with who attended.
    fn fuller() -> Database {
        let db = archive();
        let (team, m1) = (id(1), id(11));
        let sql = format!(
            "UPDATE persons SET email = 'a@b.c', height_cm = 180 WHERE id = '{nobody}';
             INSERT INTO persons (id, name) VALUES ('{player}', 'Played'), ('{guest}', 'Guest');
             INSERT INTO team_members (team_id, person_id, position, number, deleted)
                 VALUES ('{team}', '{player}', 0, 7, 1);
             INSERT INTO match_roster (match_id, team_id, person_id, number)
                 VALUES ('{m1}', '{team}', '{player}', 7);
             INSERT INTO venues (id, name, deleted) VALUES
                 ('{}', 'Unused', 0), ('{played}', 'Of a match', 1), ('{}', 'Gone', 1);
             UPDATE matches SET venue_id = '{played}' WHERE id = '{m1}';
             INSERT INTO competitions (id, name, format, deleted) VALUES
                 ('{}', 'Unplayed', 'cup', 0), ('{}', 'Gone', 'cup', 1);
             INSERT INTO training_attendance (session_id, person_id, status, guest) VALUES
                 ('{session}', '{guest}', 'present', 1),
                 ('{removed_session}', '{player}', 'present', 0);",
            id(41),
            id(43),
            id(51),
            id(52),
            nobody = id(21),
            player = id(23),
            guest = id(24),
            played = id(42),
            session = id(31),
            removed_session = id(32),
        );
        db.write(|tx| {
            tx.execute_batch(&sql).unwrap();
            Ok(())
        })
        .unwrap();
        db
    }

    /// `archive()` with files of video named or not, in the archive or out
    /// of it, and the first match tied to an event, undone or not, with a
    /// correction on each.
    fn filmed() -> Database {
        let db = archive();
        let (m1, m2, kept, undone) = (id(11), id(12), id(71), id(72));
        let sql = format!(
            "INSERT INTO match_video_files (match_id, position, path, name) VALUES
                 ('{m1}', 2, '/data/.videos/d.mp4', 'd.mp4'),
                 ('{m1}', 3, 'content://films/document/primary%3AMovies%2Fe%201.mp4', NULL),
                 ('{m1}', 4, 'content://films/42', 'f.mp4'),
                 ('{m1}', 5, '/data/.archives/{m2}/.videos/g.mp4', NULL);
             INSERT INTO sets (match_id, number, serving) VALUES ('{m1}', 1, 'a');
             INSERT INTO events (id, match_id, set_number, seq, side, timestamp, event_type, deleted)
             VALUES ('{kept}', '{m1}', 1, 0, 'a', '2026-11-26T12:01:00Z', 'S', 0),
                    ('{undone}', '{m1}', 1, 1, 'a', '2026-11-26T12:02:00Z', 'S', 1);
             INSERT INTO match_video_corrections VALUES
                 ('{m1}', '{kept}', 100), ('{m1}', '{undone}', 200);
             UPDATE match_videos SET anchor_at = '2026-11-26T12:01:00Z',
                 anchor_offset_ms = 5,
                 anchor_event = CASE match_id WHEN '{m1}' THEN '{kept}' END
             WHERE match_id = '{m1}';"
        );
        db.write(|tx| {
            tx.execute_batch(&sql).unwrap();
            Ok(())
        })
        .unwrap();
        db
    }

    fn files(archive: &[u8]) -> BTreeMap<String, Vec<u8>> {
        unzip(archive).unwrap().into_iter().collect()
    }

    /// The values of a column of a table of the archive.
    fn column(files: &BTreeMap<String, Vec<u8>>, table: &str, column: &str) -> Vec<Json> {
        let rows: Vec<Map<String, Json>> =
            serde_json::from_slice(&files[&format!("{table}.json")]).unwrap();
        rows.into_iter().map(|row| row[column].clone()).collect()
    }

    fn ids_of(ns: &[u8]) -> Vec<Json> {
        ns.iter().map(|n| Json::from(id(*n))).collect()
    }

    fn exported(db: &Database, contacts: Contacts) -> Vec<u8> {
        export(db, Path::new("/data"), &Map::new(), contacts, now()).unwrap()
    }

    #[test]
    fn the_export_holds_what_was_not_removed_and_what_it_tells_of() {
        let files = files(&exported(&fuller(), Contacts::Left));
        let of = |table: &str, name: &str| column(&files, table, name);
        assert_eq!(of("teams", "id"), ids_of(&[1, 2]));
        // the removed person told of by nothing is left
        assert_eq!(of("persons", "id"), ids_of(&[21, 23, 24]));
        assert_eq!(of("persons", "height_cm")[0], json!(180));
        assert_eq!(of("team_members", "person_id"), ids_of(&[23]));
        assert_eq!(of("venues", "id"), ids_of(&[41, 42]));
        assert_eq!(of("competitions", "id"), ids_of(&[51]));
        assert_eq!(of("matches", "id"), ids_of(&[11, 12]));
        assert_eq!(of("match_roster", "person_id"), ids_of(&[23]));
        assert_eq!(of("training_sessions", "id"), ids_of(&[31]));
        assert_eq!(of("training_attendance", "person_id"), ids_of(&[24]));
    }

    #[test]
    fn every_table_of_the_schema_is_exported_or_left_on_purpose() {
        let db = Database::new(crate::db::open_in_memory().unwrap());
        let tables: Vec<String> = db
            .read(|tx| {
                Ok(tx
                    .prepare("SELECT name FROM sqlite_schema WHERE type = 'table'")
                    .unwrap()
                    .query_map([], |row| row.get(0))
                    .unwrap()
                    .map(Result::unwrap)
                    .collect())
            })
            .unwrap();
        let files = files(&exported(&db, Contacts::Left));
        let left: Vec<&str> = tables
            .iter()
            .map(String::as_str)
            .filter(|table| !files.contains_key(&format!("{table}.json")))
            .collect();
        // the images are apart
        let mut expected = vec!["assets", "match_summary", "upload_queue"];
        let mut left = left;
        left.sort_unstable();
        expected.sort_unstable();
        assert_eq!(left, expected);
    }

    #[test]
    fn the_videos_go_by_their_place_in_the_archive_or_by_name() {
        let files = files(&exported(&filmed(), Contacts::Left));
        let of = |table: &str, name: &str| column(&files, table, name);
        assert_eq!(of("match_videos", "match_id"), ids_of(&[11, 12]));
        assert_eq!(
            of("match_video_files", "path"),
            [
                // of the first match
                ".videos/a.mp4",
                "b.mp4",
                ".videos/d.mp4",
                "e 1.mp4",
                "f.mp4",
                "g.mp4",
                // of the second
                ".videos/a.mp4",
                "c",
            ]
        );
        assert_eq!(of("match_video_files", "name")[2], json!("d.mp4"));
        assert_eq!(of("match_video_corrections", "event_id"), ids_of(&[71]));
        assert_eq!(of("match_videos", "anchor_event")[0], json!(id(71)));
    }

    /// On Windows the files of the archive go with `/`, whatever the case
    /// of the letters of their path (the CI runs it on Windows).
    #[cfg(windows)]
    #[test]
    fn windows_paths_are_exported_with_slashes() {
        let db = archive();
        let m1 = id(11);
        let sql = format!(
            r"DELETE FROM match_video_files;
             INSERT INTO match_video_files (match_id, position, path) VALUES
                 ('{m1}', 0, '.videos\a.mp4'),
                 ('{m1}', 1, 'c:\data\.videos\b.mp4'),
                 ('{m1}', 2, 'D:\Cam\GOPR0001.mp4'),
                 ('{m1}', 3, '\\nas\share\c.mp4');"
        );
        db.write(|tx| {
            tx.execute_batch(&sql).unwrap();
            Ok(())
        })
        .unwrap();
        let archive = export(
            &db,
            Path::new(r"C:\Data"),
            &Map::new(),
            Contacts::Left,
            now(),
        );
        let files = files(&archive.unwrap());
        assert_eq!(
            column(&files, "match_video_files", "path"),
            [".videos/a.mp4", ".videos/b.mp4", "GOPR0001.mp4", "c.mp4"]
        );
    }

    #[test]
    fn a_video_tied_to_an_event_not_exported_keeps_its_time() {
        let db = filmed();
        let sql = format!(
            "UPDATE match_videos SET anchor_event = '{}' WHERE match_id = '{}'",
            id(72),
            id(11)
        );
        db.write(|tx| {
            tx.execute_batch(&sql).unwrap();
            Ok(())
        })
        .unwrap();
        let files = files(&exported(&db, Contacts::Left));
        let anchor = |name| column(&files, "match_videos", name)[0].clone();
        assert_eq!(anchor("anchor_event"), Json::Null);
        assert_eq!(anchor("anchor_offset_ms"), json!(5));
    }

    #[test]
    fn the_contacts_go_only_when_asked_for() {
        let db = fuller();
        let email =
            |contacts| column(&files(&exported(&db, contacts)), "persons", "email")[0].clone();
        assert_eq!(email(Contacts::Left), json!(""));
        assert_eq!(email(Contacts::Included), json!("a@b.c"));
    }

    #[test]
    fn only_the_preferences_of_the_archive_go() {
        let settings = json!({
            "country": "IT", "pinned_teams": [id(1)], "hidden_teams": [id(2)],
            "example_team": id(1), "terms_version": 5, "analytics_enabled": false,
            "language": "it"
        });
        let archive = export(
            &archive(),
            Path::new("/data"),
            settings.as_object().unwrap(),
            Contacts::Left,
            now(),
        )
        .unwrap();
        assert_eq!(
            serde_json::from_slice::<Json>(&files(&archive)[PREFERENCES]).unwrap(),
            json!({
                "country": "IT", "pinned_teams": [id(1)], "hidden_teams": [id(2)],
                "example_team": id(1)
            })
        );
    }

    #[test]
    fn the_images_of_the_teams_and_persons_go() {
        let db = fuller();
        let sql = format!(
            "INSERT INTO assets (id, kind, mime, width, height, data) VALUES
                 ('{logo}', 'team_logo', 'image/png', 1, 1, x'01'),
                 ('{photo}', 'person_photo', 'image/jpeg', 1, 1, x'02');
             UPDATE teams SET logo_asset_id = '{logo}' WHERE id = '{}';
             UPDATE persons SET photo_asset_id = '{photo}' WHERE id = '{}';",
            id(1),
            id(21),
            logo = id(61),
            photo = id(62),
        );
        db.write(|tx| {
            tx.execute_batch(&sql).unwrap();
            Ok(())
        })
        .unwrap();
        let files = files(&exported(&db, Contacts::Left));
        assert!(files.contains_key(archive_assets::INDEX));
        assert_eq!(files[&format!("assets/{}.png", id(61))], [1]);
        assert_eq!(files[&format!("assets/{}.jpg", id(62))], [2]);
    }

    /// The manifest as v1.5.0 reads it: it must read, to find the format
    /// newer and ask to update.
    #[derive(Deserialize)]
    #[allow(dead_code)]
    struct ManifestV150 {
        format: u32,
        schema: i64,
        kind: Kind,
        id: Uuid,
        app_version: String,
        exported_at: DateTime<Utc>,
    }

    #[test]
    fn the_versions_before_read_the_manifest_and_ask_to_update() {
        let at = now();
        let archive = export(
            &archive(),
            Path::new("/data"),
            &Map::new(),
            Contacts::Left,
            at,
        )
        .unwrap();
        let old: ManifestV150 = serde_json::from_slice(&files(&archive)[MANIFEST]).unwrap();
        assert_eq!((old.format, old.kind, old.id), (2, Kind::Team, Uuid::nil()));
        assert_eq!(old.format, WHOLE_FORMAT);
        assert!(old.format > archive::FORMAT);
        let m = manifest(&archive).unwrap();
        assert_eq!((m.scope, m.exported_at), (Some(Scope::Archive), at));
        // the import of a team or a match refuses it the same way
        let here = Database::new(crate::db::open_in_memory().unwrap());
        assert!(matches!(
            archive::import(&here, &archive, &Language::new(LanguageEnum::En)),
            Err(AppError::IO(IOError::DatabaseNewer { .. }))
        ));
    }

    fn english() -> Language {
        Language::new(LanguageEnum::En)
    }

    /// The export of `archive()`, whose matches replay (no set yet).
    fn exportable(settings: Json) -> Vec<u8> {
        export(
            &archive(),
            Path::new("/data"),
            settings.as_object().unwrap(),
            Contacts::Left,
            now(),
        )
        .unwrap()
    }

    /// The archive with a file changed.
    fn changed(archive: &[u8], name: &str, data: Vec<u8>) -> Vec<u8> {
        let mut files = files(archive);
        files.insert(name.to_string(), data);
        let files: Vec<(String, Vec<u8>)> = files.into_iter().collect();
        zip_files(&files, Stored).unwrap()
    }

    /// The names in `.archives` of the data folder.
    fn folders(data: &Path) -> Vec<String> {
        std::fs::read_dir(data.join(layout::ARCHIVES)).map_or_else(
            |_| vec![],
            |entries| {
                entries
                    .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                    .collect()
            },
        )
    }

    #[tokio::test]
    async fn importing_makes_a_new_archive_with_what_the_file_holds() {
        let data = tempfile::tempdir().unwrap();
        let store = FsStore::new(data.path());
        let archive = exportable(json!({"country": "IT"}));
        let made = import(&store, data.path(), &archive, " Season ", &english())
            .await
            .unwrap();
        assert_eq!(made.name.as_deref(), Some("Season"));
        assert_eq!(
            local_archives::list(&store).await.unwrap(),
            std::slice::from_ref(&made)
        );
        let folder = data.path().join(layout::archive_folder(&made.id));
        let db = Database::new(crate::db::open(&folder.join(layout::DATABASE)).unwrap());
        // the files of the videos aren't there
        assert_eq!(contents(&db, &folder).unwrap(), contents_of_the_example());
        let config = std::fs::read(folder.join(layout::CONFIG)).unwrap();
        assert_eq!(
            serde_json::from_slice::<Json>(&config).unwrap(),
            json!({"country": "IT"})
        );
        assert_eq!(folders(data.path()), [made.id.to_string()]);
    }

    fn contents_of_the_example() -> Contents {
        contents(&archive(), Path::new("/data")).unwrap()
    }

    #[tokio::test]
    async fn only_the_preferences_of_an_archive_are_taken_from_the_file() {
        let data = tempfile::tempdir().unwrap();
        let store = FsStore::new(data.path());
        let preferences = serde_json::to_vec(&json!({"terms_version": 9})).unwrap();
        let archive = changed(&exportable(json!({})), PREFERENCES, preferences);
        let made = import(&store, data.path(), &archive, "A", &english())
            .await
            .unwrap();
        let folder = data.path().join(layout::archive_folder(&made.id));
        assert!(!folder.join(layout::CONFIG).exists());
    }

    #[tokio::test]
    async fn a_name_taken_or_empty_imports_nothing() {
        let data = tempfile::tempdir().unwrap();
        let store = FsStore::new(data.path());
        let archive = exportable(json!({}));
        local_archives::create(&store, "Season").await.unwrap();
        let taken = import(&store, data.path(), &archive, "season", &english()).await;
        assert!(matches!(taken, Err(LocalArchiveError::NameTaken)));
        let empty = import(&store, data.path(), &archive, "  ", &english()).await;
        assert!(matches!(empty, Err(LocalArchiveError::EmptyName)));
        assert_eq!(folders(data.path()).len(), 1);
    }

    #[tokio::test]
    async fn a_file_that_cannot_be_imported_leaves_nothing() {
        let data = tempfile::tempdir().unwrap();
        let store = FsStore::new(data.path());
        let good = exportable(json!({}));
        let mut newer: Json = serde_json::from_slice(&files(&good)[MANIFEST]).unwrap();
        newer["format"] = json!(WHOLE_FORMAT + 1);
        let newer = changed(&good, MANIFEST, serde_json::to_vec(&newer).unwrap());
        // a match against a team that isn't there
        let broken = changed(&good, "teams.json", b"[]".to_vec());
        let team = archive::export(
            &archive(),
            archive::Subject::Team(Uuid::parse_str(&id(1)).unwrap()),
            now(),
        )
        .unwrap();
        for bad in [broken, team, b"not a zip".to_vec()] {
            assert!(check(&bad, &english()).is_err());
            assert!(
                import(&store, data.path(), &bad, "A", &english())
                    .await
                    .is_err()
            );
        }
        assert!(matches!(
            check(&newer, &english()),
            Err(AppError::IO(IOError::DatabaseNewer { .. }))
        ));
        assert!(folders(data.path()).is_empty());
    }

    #[test]
    fn the_file_of_another_export_is_told_apart() {
        let team = archive::export(
            &archive(),
            archive::Subject::Team(Uuid::parse_str(&id(1)).unwrap()),
            now(),
        )
        .unwrap();
        let said = |result: Result<(), AppError>| match result {
            Err(AppError::IO(IOError::Msg(why))) => why,
            other => panic!("not refused: {other:?}"),
        };
        let labels = english().labels();
        assert_eq!(
            said(check(&team, &english()).map(drop)),
            labels.partial_archive_file
        );
        // one of a version before the database
        let old = include_bytes!("fixtures/45a589d5-004a-4a50-99f5-6d78fd052a3c.zip");
        assert_eq!(
            said(check(old, &english()).map(drop)),
            labels.partial_archive_file
        );
        let here = Database::new(crate::db::open_in_memory().unwrap());
        assert_eq!(
            said(legacy_archive::open(&here, &exportable(json!({})), labels).map(drop)),
            labels.whole_archive_file
        );
    }

    #[test]
    fn a_match_that_does_not_replay_refuses_the_whole_file() {
        // a set with events and no lineup
        let archive = exported(&filmed(), Contacts::Left);
        let refused = check(&archive, &english()).map(drop);
        assert!(refused.is_err());
    }

    #[tokio::test]
    async fn what_a_stopped_import_left_is_removed_by_the_next() {
        let data = tempfile::tempdir().unwrap();
        let store = FsStore::new(data.path());
        let stopped = data
            .path()
            .join(layout::ARCHIVES)
            .join(format!("{}.part", id(1)));
        std::fs::create_dir_all(&stopped).unwrap();
        std::fs::write(stopped.join(layout::DATABASE), "half").unwrap();
        let other = data.path().join(layout::ARCHIVES).join("of others.part");
        std::fs::create_dir_all(&other).unwrap();
        assert!(local_archives::list(&store).await.unwrap().is_empty());
        import(&store, data.path(), &exportable(json!({})), "A", &english())
            .await
            .unwrap();
        assert!(!stopped.exists());
        assert!(other.exists());
    }
}
