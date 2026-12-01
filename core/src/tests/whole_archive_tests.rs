//! The export of a whole archive (`providers::sqlite::whole_archive`).

#[cfg(test)]
mod tests {
    use crate::{
        errors::{AppError, IOError},
        legacy::migrate::unzip,
        localization::Language,
        providers::sqlite::{
            Database,
            archive::{self, Contacts, Kind, MANIFEST, Scope, WHOLE_FORMAT, manifest},
            archive_assets,
            whole_archive::{Contents, PREFERENCES, contents, export},
        },
        shapes::enums::LanguageEnum,
        tests::clock::now,
    };
    use chrono::{DateTime, Utc};
    use serde::Deserialize;
    use serde_json::{Map, Value as Json, json};
    use std::{collections::BTreeMap, path::Path};
    use uuid::Uuid;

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
        assert_eq!(
            contents(&archive(), Path::new("/data")).unwrap(),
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
}
