//! A whole archive with all it can hold, exported, imported and compared
//! (`providers::sqlite::whole_archive`): what an app produces must come
//! back as it was.

#[cfg(test)]
mod tests {
    use crate::{
        assets::{self, AssetKind},
        constants::DEFAULT_MAX_SUBSTITUTIONS,
        domain::{ScoutingMode, Side},
        legacy::migrate::unzip,
        local_archives::{self, LocalArchive},
        localization::Language,
        match_form::{MatchInput, Opponent},
        providers::{
            match_writer::MatchWriter,
            set_writer::SetWriter,
            sqlite::{
                Database,
                archive::{Contacts, MANIFEST, zip_files},
                sets::SqliteSetReader,
                whole_archive::{check, contents, export, import},
            },
            team_writer::{TeamInput, TeamWriter},
        },
        rally::project,
        shapes::{
            enums::{EventTypeEnum, LanguageEnum, RoleEnum, TeamSideEnum},
            r#match::MatchEntry,
            player::PlayerEntry,
            set::SetEntry,
            snapshot::EventEntry,
            team::TeamEntry,
            technique::{ServeTypeEnum, TechniqueEnum},
        },
        storage::{fs::FsStore, layout},
        tests::{
            Sqlite,
            clock::now,
            rally_fuzz_tests::tests::{Match, Team, play_set},
        },
    };
    use rusqlite::types::Value;
    use serde_json::{Map, Value as Json, json};
    use std::{
        collections::BTreeMap,
        fs,
        path::{Path, PathBuf},
    };
    use zip::CompressionMethod::Stored;

    /// The matches scouted on both sides; one more is scouted on A only.
    const SEEDS: [u64; 3] = [1, 2, 3];
    const ONE_SIDE: u64 = 4;

    /// Not in the file: the cache of the lists and the upload queue of
    /// this device.
    const LEFT: [&str; 2] = ["match_summary", "upload_queue"];

    fn english() -> Language {
        Language::new(LanguageEnum::En)
    }

    /// The players with the ids of the fuzzed team, in the order on court,
    /// the two libero, the bench.
    async fn saved(p: &Sqlite, team: &Team, name: &str) -> TeamEntry {
        let players = team
            .everyone()
            .into_iter()
            .zip(1u8..)
            .map(|(id, number)| PlayerEntry {
                id,
                name: format!("{name} {number}"),
                number,
                role: Some(match number {
                    1 => RoleEnum::Setter,
                    7 | 8 => RoleEnum::Libero,
                    _ => RoleEnum::OutsideHitter,
                }),
                ..PlayerEntry::default()
            })
            .collect();
        p.team_writer
            .save(TeamInput::New {
                id: None,
                name: name.into(),
                year: 2026,
                classification: None,
                gender: None,
                country: None,
                players,
            })
            .await
            .unwrap()
    }

    fn start(team: &Team, serving: TeamSideEnum) -> SetEntry {
        SetEntry::new(
            1,
            serving,
            team.positions,
            team.libero,
            Some(team.fallback_libero),
            team.positions[0],
        )
        .unwrap()
    }

    /// The touches of the fuzz, the serves with their type.
    fn typed(touches: Vec<(Side, EventEntry)>) -> Vec<(Side, EventEntry)> {
        touches
            .into_iter()
            .map(|(side, mut e)| {
                if e.event_type == EventTypeEnum::S {
                    e.technique = Some(TechniqueEnum::Serve(ServeTypeEnum::ALL[0]));
                }
                (side, e)
            })
            .collect()
    }

    /// The set of the fuzz of `seed` saved as the app saves it.
    async fn played(p: &Sqlite, seed: u64, mode: ScoutingMode) -> MatchEntry {
        let (game, touches): (Match, _) = play_set(seed);
        let touches = typed(touches);
        let a = saved(p, &game.a, &format!("A{seed}")).await;
        let b = saved(p, &game.b, &format!("B{seed}")).await;
        let m = p
            .match_writer
            .create(
                &a,
                MatchInput {
                    opponent: Opponent::Team(b.id),
                    ..MatchInput::against(
                        "",
                        now().fixed_offset(),
                        true,
                        DEFAULT_MAX_SUBSTITUTIONS,
                        "notes",
                        game.a.everyone(),
                    )
                },
            )
            .await
            .unwrap();
        let (serves_a, serves_b) = match game.a_serves {
            true => (TeamSideEnum::Us, TeamSideEnum::Them),
            false => (TeamSideEnum::Them, TeamSideEnum::Us),
        };
        match mode {
            ScoutingMode::Both => {
                p.match_writer.save_scouting(&m, mode).await.unwrap();
                p.set_writer
                    .create_both(&m, &start(&game.a, serves_a), &start(&game.b, serves_b))
                    .await
                    .unwrap();
                for (side, event) in &touches {
                    p.set_writer
                        .append_touch(&m, 1, *side, event)
                        .await
                        .unwrap();
                }
            }
            _ => {
                let set = start(&game.a, serves_a);
                p.set_writer
                    .create(
                        &m,
                        1,
                        serves_a,
                        set.initial_positions,
                        set.libero,
                        set.fallback_libero,
                        set.setter,
                        project(&touches).entries(Side::A),
                    )
                    .await
                    .unwrap();
            }
        }
        m
    }

    fn execute(db: &Database, sql: &str) {
        db.write(|tx| {
            tx.execute_batch(sql).unwrap();
            Ok(())
        })
        .unwrap();
    }

    fn texts(db: &Database, sql: &str) -> Vec<String> {
        db.read(|tx| {
            Ok(tx
                .prepare(sql)
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect())
        })
        .unwrap()
    }

    /// An archive with all it can hold and nothing removed, its folder
    /// with the files of the videos it holds.
    struct Full {
        p: Sqlite,
        data: tempfile::TempDir,
        settings: Map<String, Json>,
        matches: Vec<MatchEntry>,
    }

    impl Full {
        fn folder(&self) -> PathBuf {
            self.data.path().join("source")
        }

        fn export(&self, contacts: Contacts) -> Vec<u8> {
            export(&self.p.db, &self.folder(), &self.settings, contacts, now()).unwrap()
        }
    }

    async fn full() -> Full {
        let p = Sqlite::new();
        let data = tempfile::tempdir().unwrap();
        let folder = data.path().join("source");
        fs::create_dir_all(folder.join(".videos")).unwrap();
        fs::write(folder.join(".videos/in.mp4"), "video").unwrap();
        fs::write(folder.join(".videos/rec.mp4"), "video").unwrap();
        // two cameras, two files of the same name outside the archive
        for (camera, content) in [("cam1", "seven.."), ("cam2", "eight...")] {
            fs::create_dir_all(data.path().join(camera)).unwrap();
            fs::write(data.path().join(camera).join("GOPR0001.mp4"), content).unwrap();
        }
        let (cam1, cam2) = (
            data.path().join("cam1/GOPR0001.mp4").display().to_string(),
            data.path().join("cam2/GOPR0001.mp4").display().to_string(),
        );
        let mut matches = vec![];
        for seed in SEEDS {
            matches.push(played(&p, seed, ScoutingMode::Both).await);
        }
        matches.push(played(&p, ONE_SIDE, ScoutingMode::A).await);
        let team = matches[0].team.id;
        let id = |n: usize| matches[n].id.clone();
        let (m1, m2, m4) = (id(0), id(1), id(3));
        let player = texts(
            &p.db,
            &format!("SELECT person_id FROM team_members WHERE team_id = '{team}' ORDER BY number"),
        )[0]
        .clone();
        let events = texts(
            &p.db,
            &format!("SELECT id FROM events WHERE match_id = '{m1}' ORDER BY seq"),
        );
        let (first, second) = (&events[0], &events[1]);
        let inside = folder.join(".videos/rec.mp4").display().to_string();
        let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let u = |n: u8| format!("00000000-0000-0000-0000-0000000000{n:02}");
        let (guest, alone, venue, competition) = (u(1), u(2), u(3), u(4));
        let (program, meso, micro, session, activity, series) =
            (u(5), u(6), u(7), u(8), u(9), u(10));
        execute(
            &p.db,
            &format!(
                "UPDATE persons SET birth_date = '2001-02-03', height_cm = 190, notes = 'n',
                     nationality = 'IT', dominant_hand = 'left', federation_id = 'F1',
                     email = 'a@b.c', phone = '123', birth_place = 'Cortona'
                 WHERE id = '{player}';
                 INSERT INTO persons (id, name) VALUES ('{guest}', 'Guest'), ('{alone}', 'Alone');
                 UPDATE teams SET classification = 'regional', gender = 'men', country = 'IT'
                 WHERE id = '{team}';
                 INSERT INTO venues (id, name, address, map_url, latitude, longitude, notes, pinned)
                     VALUES ('{venue}', 'gym', 'Via Roma 1', 'https://map', 43.2, 11.9, 'n', 1);
                 INSERT INTO competitions (id, name, format, season, gender, country, friendly)
                     VALUES ('{competition}', 'Cup', 'cup', '2026/27', 'men', 'IT', 1);
                 UPDATE matches SET competition_id = '{competition}', stage = 'playoff',
                     round = '2', duration_min = 90, venue_id = '{venue}', video_clock = 1,
                     source = 'dvw', legacy_id = 'old', legacy_team = '{team}'
                 WHERE id = '{m1}';
                 UPDATE matches SET team_b = NULL, team_b_name = 'Guests' WHERE id = '{m4}';
                 INSERT INTO match_videos (match_id, anchor_at, anchor_offset_ms, anchor_event)
                     VALUES ('{m1}', '2026-11-26T12:00:00Z', 1500, '{first}'),
                            ('{m2}', NULL, NULL, NULL);
                 INSERT INTO match_video_files (match_id, position, path, start, name, size, sha256) VALUES
                     ('{m1}', 0, '.videos/in.mp4', '2026-11-26T11:59:00Z', 'in.mp4', 1234, '{digest}'),
                     ('{m1}', 1, '{inside}', NULL, 'rec.mp4', NULL, NULL),
                     ('{m1}', 2, '/elsewhere/out.mp4', NULL, NULL, 99, NULL),
                     ('{m1}', 3, '{cam1}', NULL, 'GOPR0001.mp4', NULL, NULL),
                     ('{m1}', 4, '{cam2}', NULL, 'GOPR0001.mp4', NULL, NULL),
                     ('{m2}', 0, 'content://films/42', NULL, 'phone.mp4', NULL, NULL),
                     ('{m2}', 1, '.videos/in.mp4', NULL, 'in.mp4', 1234, '{digest}');
                 INSERT INTO match_video_corrections VALUES
                     ('{m1}', '{first}', -300), ('{m1}', '{second}', 200);
                 INSERT INTO training_programs (id, team_id, title, start_date, end_date, notes)
                     VALUES ('{program}', '{team}', 'season', '2026-09-01', '2026-12-31', 'n');
                 INSERT INTO mesocycles
                     VALUES ('{meso}', '{team}', '{program}', 'block', '2026-11-02', 4, 'o', 'n', 0);
                 INSERT INTO microcycles
                     VALUES ('{micro}', '{team}', '{meso}', 'week', '2026-11-09', 1, 'o', 'n', 0);
                 INSERT INTO training_sessions (id, team_id, microcycle_id, series_id, start_local,
                         duration_min, actual_duration_min, venue_id, title, objectives, notes,
                         final_remarks, status)
                     VALUES ('{session}', '{team}', '{micro}', '{series}', '2026-11-10T18:00', 90,
                             95, '{venue}', 't', 'o', 'n', 'f', 'completed');
                 INSERT INTO training_activities (id, session_id, position, name, description,
                         planned_min, actual_min, notes, status)
                     VALUES ('{activity}', '{session}', 0, 'serve', 'd', 20, 25, 'n', 'completed');
                 INSERT INTO training_attendance
                         (session_id, person_id, status, note, number, guest, makeup)
                     VALUES ('{session}', '{player}', 'late', 'bus', 1, 0, 1),
                            ('{session}', '{guest}', 'present', '', 99, 1, 0);"
            ),
        );
        p.db.write(|tx| {
            let mut drawn = std::io::Cursor::new(Vec::new());
            image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 0, 0, 255]))
                .write_to(&mut drawn, image::ImageFormat::Png)
                .unwrap();
            let png = assets::normalize_logo(drawn.get_ref()).unwrap();
            let crest = assets::insert(tx, AssetKind::TeamLogo, &png)?;
            let photo = assets::insert(tx, AssetKind::PersonPhoto, &png)?;
            tx.execute(
                "UPDATE teams SET logo_asset_id = ?1 WHERE id = ?2",
                [crest, team.to_string()],
            )
            .unwrap();
            tx.execute(
                "UPDATE persons SET photo_asset_id = ?1 WHERE id = ?2",
                [photo, player.clone()],
            )
            .unwrap();
            Ok(())
        })
        .unwrap();
        let settings = json!({
            "country": "IT", "pinned_teams": [team], "hidden_teams": [matches[1].team.id],
            "example_team": team
        });
        Full {
            p,
            data,
            settings: settings.as_object().unwrap().clone(),
            matches,
        }
    }

    /// A table: the names of its columns and its rows, sorted.
    #[derive(Debug, Clone, PartialEq)]
    struct Table {
        columns: Vec<String>,
        rows: Vec<Vec<Value>>,
    }

    impl Table {
        fn without(mut self, column: &str) -> Table {
            if let Some(at) = self.columns.iter().position(|c| c == column) {
                self.columns.remove(at);
                self.rows.iter_mut().for_each(|row| {
                    row.remove(at);
                });
            }
            self
        }

        fn column(&self, column: &str) -> Vec<Value> {
            let at = self.columns.iter().position(|c| c == column).unwrap();
            self.rows.iter().map(|row| row[at].clone()).collect()
        }
    }

    /// Every table of the database.
    fn dump(db: &Database) -> BTreeMap<String, Table> {
        texts(db, "SELECT name FROM sqlite_schema WHERE type = 'table'")
            .into_iter()
            .map(|name| {
                let table = db
                    .read(|tx| {
                        let mut statement = tx.prepare(&format!("SELECT * FROM {name}")).unwrap();
                        let columns: Vec<String> =
                            statement.column_names().map(ToString::to_string).collect();
                        let mut rows: Vec<Vec<Value>> = statement
                            .query_map([], |row| (0..columns.len()).map(|i| row.get(i)).collect())
                            .unwrap()
                            .map(Result::unwrap)
                            .collect();
                        rows.sort_by_cached_key(|row| format!("{row:?}"));
                        Ok(Table { columns, rows })
                    })
                    .unwrap();
                (name, table)
            })
            .collect()
    }

    /// The points of each side of each match, as the app reads them.
    fn scores(db: &Database, matches: &[MatchEntry]) -> Vec<(u8, u8, Option<(u8, u8)>)> {
        let reader = SqliteSetReader::new(db.clone(), english());
        matches
            .iter()
            .flat_map(|m| reader.read_sides(m).unwrap())
            .map(|s| {
                (
                    s.a.score_us,
                    s.a.score_them,
                    s.b.map(|b| (b.score_us, b.score_them)),
                )
            })
            .collect()
    }

    /// The archive imported in a new data folder.
    async fn imported(archive: &[u8]) -> (tempfile::TempDir, LocalArchive, Database) {
        let data = tempfile::tempdir().unwrap();
        let store = FsStore::new(data.path());
        let made = import(&store, data.path(), archive, "Season", &english())
            .await
            .unwrap();
        let db = Database::new(
            crate::db::open(&folder(data.path(), &made).join(layout::DATABASE)).unwrap(),
        );
        (data, made, db)
    }

    /// The archive with the column of the first file of video set to `value`.
    fn with_identity(archive: &[u8], column: &str, value: Json) -> Vec<u8> {
        let mut files: BTreeMap<String, Vec<u8>> = unzip(archive).unwrap().into_iter().collect();
        let name = "match_video_files.json";
        let mut rows: Vec<Map<String, Json>> = serde_json::from_slice(&files[name]).unwrap();
        rows[0].insert(column.into(), value);
        files.insert(name.into(), serde_json::to_vec(&rows).unwrap());
        zip_files(&files.into_iter().collect::<Vec<_>>(), Stored).unwrap()
    }

    #[tokio::test]
    async fn a_size_or_a_digest_that_cannot_be_is_refused() {
        let archive = full().await.export(Contacts::Included);
        assert!(check(&archive, &english()).is_ok());
        let upper = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD";
        for (column, value) in [
            ("size", json!(-1)),
            ("size", json!("abc")),
            ("size", json!(1.5)),
            ("sha256", json!("abc")),
            ("sha256", json!(upper)),
            ("sha256", json!("g".repeat(64))),
            ("sha256", json!(5)),
        ] {
            let bad = with_identity(&archive, column, value.clone());
            assert!(check(&bad, &english()).is_err(), "{column} {value}");
        }
    }

    /// A file of video with a path the app never writes is refused; the ones
    /// it writes (also with the folder of the homonyms) are not.
    #[tokio::test]
    async fn a_path_of_a_video_that_cannot_be_is_refused() {
        let archive = full().await.export(Contacts::Included);
        for path in ["a/b.mp4", "1/GOPR0001.mp4", "in.mp4"] {
            let good = with_identity(&archive, "path", json!(path));
            assert!(check(&good, &english()).is_ok(), "{path}");
        }
        for path in [
            "/etc/passwd",
            "content://media/external/video/1",
            "../secret.mp4",
            "a/../../b.mp4",
            "C:\\Users\\x.mp4",
            // a drive of Windows, refused on every system as it is there
            "C:x.mp4",
            "a/b:c.mp4",
            "./a.mp4",
            "a//b.mp4",
            "",
        ] {
            let bad = with_identity(&archive, "path", json!(path));
            assert!(check(&bad, &english()).is_err(), "{path}");
        }
    }

    fn folder(data: &Path, archive: &LocalArchive) -> PathBuf {
        data.join(layout::archive_folder(&archive.id))
    }

    /// The example stays complete: a new table or column of the schema must
    /// be filled in it, or it isn't compared.
    #[tokio::test]
    async fn the_example_fills_every_column_of_the_archive() {
        let full = full().await;
        let empty: Vec<String> = dump(&full.p.db)
            .into_iter()
            .filter(|(name, _)| !LEFT.contains(&name.as_str()))
            .flat_map(|(name, table)| {
                table
                    .columns
                    .clone()
                    .into_iter()
                    .filter(|column| table.column(column).iter().all(|v| *v == Value::Null))
                    .map(|column| format!("{name}.{column}"))
                    .chain(table.rows.is_empty().then(|| name.clone()))
                    .collect::<Vec<_>>()
            })
            .collect();
        assert_eq!(empty, Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_whole_archive_comes_back_as_it_was() {
        let full = full().await;
        let at = now();
        let again_at = |db: &Database, folder: &Path| {
            export(db, folder, &full.settings, Contacts::Included, at).unwrap()
        };
        let archive = again_at(&full.p.db, &full.folder());
        let (data, made, db) = imported(&archive).await;
        let there = folder(data.path(), &made);
        let (before, after) = (dump(&full.p.db), dump(&db));
        assert_eq!(
            before.keys().collect::<Vec<_>>(),
            after.keys().collect::<Vec<_>>()
        );
        before
            .iter()
            .filter(|(name, _)| !LEFT.contains(&name.as_str()))
            .for_each(|(name, table)| {
                // the paths of the videos are told apart below
                let comparable = |t: &Table| match name.as_str() {
                    "match_video_files" => t.clone().without("path").without("size"),
                    _ => t.clone(),
                };
                assert_eq!(comparable(&after[name]), comparable(table), "{name}");
            });
        let paths = texts(
            &db,
            "SELECT path FROM match_video_files f JOIN matches m ON m.id = f.match_id
             ORDER BY f.match_id = (SELECT match_id FROM match_videos WHERE anchor_at IS NULL),
                 f.position",
        );
        assert_eq!(
            paths,
            [
                ".videos/in.mp4",
                ".videos/rec.mp4",
                "out.mp4",
                "1/GOPR0001.mp4",
                "2/GOPR0001.mp4",
                "phone.mp4",
                ".videos/in.mp4",
            ]
        );
        // the size not known is read from the disk, when the file is there
        let sizes = texts(
            &db,
            "SELECT CAST(coalesce(size, '-') AS TEXT) FROM match_video_files f
             JOIN matches m ON m.id = f.match_id
             ORDER BY f.match_id = (SELECT match_id FROM match_videos WHERE anchor_at IS NULL),
                 f.position",
        );
        assert_eq!(sizes, ["1234", "5", "99", "7", "8", "-", "1234"]);
        let config = fs::read(there.join(layout::CONFIG)).unwrap();
        assert_eq!(
            serde_json::from_slice::<Map<String, Json>>(&config).unwrap(),
            full.settings
        );
        let played = scores(&full.p.db, &full.matches);
        assert!(played.iter().all(|(a, b, _)| a.max(b) >= &25), "{played:?}");
        assert_eq!(scores(&db, &full.matches), played);
        // the files of the videos stay out, the rest is counted the same
        assert!(!there.join(".videos").exists());
        let (here, back) = (
            contents(&full.p.db, &full.folder()).unwrap(),
            contents(&db, &there).unwrap(),
        );
        assert_eq!(
            (back.teams, back.persons, back.matches, back.sessions),
            (here.teams, here.persons, here.matches, here.sessions)
        );
        // exported again, it's the same file for file
        let again = again_at(&db, &there);
        let (again, first) = (files(&again), files(&archive));
        assert_eq!(
            again.keys().collect::<Vec<_>>(),
            first.keys().collect::<Vec<_>>()
        );
        for (name, data) in &first {
            let text = |d: &[u8]| String::from_utf8_lossy(d).into_owned();
            assert_eq!(text(&again[name]), text(data), "{name}");
        }
        assert!(!first.keys().any(|name| name.ends_with(".mp4")));
    }

    #[tokio::test]
    async fn without_the_contacts_only_they_are_missing() {
        let full = full().await;
        let (_data, _, db) = imported(&full.export(Contacts::Left)).await;
        let contacts = ["email", "phone", "birth_place"];
        let (before, after) = (dump(&full.p.db), dump(&db));
        let others = |t: &Table| {
            let mut t = contacts.iter().fold(t.clone(), |t, c| t.without(c));
            t.rows.sort_by_cached_key(|row| format!("{row:?}"));
            t
        };
        assert_eq!(others(&after["persons"]), others(&before["persons"]));
        for column in contacts {
            assert!(
                after["persons"]
                    .column(column)
                    .iter()
                    .all(|v| *v == Value::Text(String::new())),
                "{column}"
            );
        }
    }

    fn files(archive: &[u8]) -> BTreeMap<String, Vec<u8>> {
        unzip(archive).unwrap().into_iter().collect()
    }

    fn zipped(files: BTreeMap<String, Vec<u8>>) -> Vec<u8> {
        zip_files(&files.into_iter().collect::<Vec<_>>(), Stored).unwrap()
    }

    /// xorshift64*: the same choices on every run.
    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) % n.max(1) as u64) as usize
        }

        fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
            items.get(self.below(items.len()))
        }
    }

    /// A row of a table of the archive changed: a value, a column, the row
    /// dropped or doubled.
    fn damage(rng: &mut Rng, data: &[u8]) -> Option<Vec<u8>> {
        let mut rows: Vec<Map<String, Json>> = serde_json::from_slice(data).ok()?;
        let at = rng.below(rows.len());
        let keys: Vec<String> = rows.get(at)?.keys().cloned().collect();
        let key = rng.pick(&keys)?.clone();
        match rng.below(5) {
            0 => {
                rows.remove(at);
            }
            1 => rows.push(rows[at].clone()),
            2 => {
                rows[at].remove(&key);
            }
            _ => {
                let values = [
                    Json::Null,
                    json!(0),
                    json!(-1),
                    json!(1_000_000),
                    json!(""),
                    json!("x"),
                    json!("2026-11-12"),
                    json!("00000000-0000-0000-0000-000000000001"),
                    json!(true),
                    json!([1]),
                ];
                rows[at].insert(key, rng.pick(&values)?.clone());
            }
        }
        serde_json::to_vec(&rows).ok()
    }

    /// A damaged file is imported whole, and reads, or leaves nothing.
    #[tokio::test]
    async fn a_damaged_archive_is_imported_whole_or_not_at_all() {
        let archive = full().await.export(Contacts::Included);
        let base = files(&archive);
        let names: Vec<&String> = base.keys().filter(|n| *n != MANIFEST).collect();
        let mut rng = Rng(0x5eed);
        let rows = (0..200).filter_map(|_| {
            let name = (*rng.pick(&names)?).clone();
            let changed = damage(&mut rng, &base[&name])?;
            let mut files = base.clone();
            files.insert(name, changed);
            Some(zipped(files))
        });
        let mut damaged: Vec<Vec<u8>> = rows.collect();
        let mut rng = Rng(0xb17e);
        // the zip itself: cut, or a byte of it flipped
        damaged.extend((0..20).map(|_| archive[..rng.below(archive.len())].to_vec()));
        damaged.extend((0..60).map(|_| {
            let mut bytes = archive.clone();
            let at = rng.below(bytes.len());
            bytes[at] ^= 1 << rng.below(8);
            bytes
        }));
        let (mut taken, mut refused) = (0, 0);
        for bad in damaged {
            let data = tempfile::tempdir().unwrap();
            let store = FsStore::new(data.path());
            let made = import(&store, data.path(), &bad, "A", &english()).await;
            let listed = local_archives::list(&store).await.unwrap();
            let left = fs::read_dir(data.path().join(layout::ARCHIVES))
                .map_or(0, |entries| entries.count());
            match made {
                Ok(made) => {
                    taken += 1;
                    assert_eq!(listed, std::slice::from_ref(&made));
                    assert_eq!(left, 1);
                    let there = folder(data.path(), &made);
                    let db = Database::new(crate::db::open(&there.join(layout::DATABASE)).unwrap());
                    contents(&db, &there).unwrap();
                    let broken = texts(&db, "SELECT \"table\" FROM pragma_foreign_key_check");
                    assert_eq!(broken, Vec::<String>::new());
                }
                Err(_) => {
                    refused += 1;
                    assert!(listed.is_empty());
                    assert_eq!(left, 0);
                    assert!(check(&bad, &english()).is_err());
                }
            }
        }
        // both happen
        assert!(
            taken > 20 && refused > 20,
            "{taken} taken, {refused} refused"
        );
    }

    /// The disk failing while the archive is built (here: the folder of the
    /// database isn't there) leaves nothing.
    #[tokio::test]
    async fn an_import_failing_while_writing_leaves_nothing() {
        let archive = full().await.export(Contacts::Included);
        let data = tempfile::tempdir().unwrap();
        let store = FsStore::new(data.path());
        let elsewhere = data.path().join("elsewhere");
        let failed = import(&store, &elsewhere, &archive, "A", &english()).await;
        assert!(failed.is_err());
        assert!(local_archives::list(&store).await.unwrap().is_empty());
        let left =
            fs::read_dir(data.path().join(layout::ARCHIVES)).map_or(0, |entries| entries.count());
        assert_eq!(left, 0);
    }
}
