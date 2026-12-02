//! The profile of the video of a match in the database (TODO/001, step
//! 15, `providers::sqlite::video`): saved and read back, and what only
//! the database does (events referred to by their
//! ids, a profile with an event that isn't there refused, replaced as a
//! whole, only for a match of its team A, never exported).

#[cfg(test)]
mod tests {
    use crate::{
        constants::DEFAULT_MAX_SUBSTITUTIONS,
        domain::adapters::{EventRefs, SetRows, VideoRows},
        legacy::migrate::unzip,
        localization::Language,
        providers::{
            match_reader::MatchReader,
            match_writer::MatchWriter,
            set_writer::SetWriter,
            sqlite::{
                Database,
                archive::{Subject, export},
                matches::{SqliteMatchReader, SqliteMatchWriter},
                sets::SqliteSetWriter,
                teams::SqliteTeamWriter,
                video::SqliteVideoProfiles,
            },
            team_writer::{TeamInput, TeamWriter},
        },
        shapes::{
            enums::{EvalEnum, EventTypeEnum, RoleEnum, TeamSideEnum},
            r#match::MatchEntry,
            player::PlayerEntry,
            snapshot::EventEntry,
            team::TeamEntry,
            technique::{ServeTypeEnum, TechniqueEnum},
        },
        video::{
            Anchor, Correction, EventRef, Repoint, StoredProfile, VideoFile, VideoProfile,
            VideoProfiles, anchor_on,
        },
        video_copy::Content,
    };
    use chrono::{DateTime, Duration, FixedOffset, Utc};
    use uuid::Uuid;

    struct Providers {
        team_writer: Box<dyn TeamWriter + Send + Sync>,
        match_writer: Box<dyn MatchWriter + Send + Sync>,
        match_reader: Box<dyn MatchReader + Send + Sync>,
        set_writer: Box<dyn SetWriter + Send + Sync>,
        videos: Box<dyn VideoProfiles>,
    }

    fn database() -> Database {
        Database::new(crate::db::open_in_memory().unwrap())
    }

    fn sqlite(db: &Database) -> Providers {
        let language = Language::default();
        Providers {
            team_writer: Box::new(SqliteTeamWriter::new(db.clone())),
            match_writer: Box::new(SqliteMatchWriter::new(db.clone())),
            match_reader: Box::new(SqliteMatchReader::new(db.clone(), language.clone())),
            set_writer: Box::new(SqliteSetWriter::new(db.clone(), language)),
            videos: Box::new(SqliteVideoProfiles(db.clone())),
        }
    }

    fn time(text: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(text).unwrap()
    }

    fn start() -> DateTime<Utc> {
        time("2025-11-08T18:30:00+01:00").to_utc()
    }

    /// Our serve and their error, again and again: we keep serving.
    fn rally(player: Uuid, i: i64) -> [EventEntry; 2] {
        let at = |s: i64| start() + Duration::seconds(s);
        [
            EventEntry {
                timestamp: at(20 * i),
                event_type: EventTypeEnum::S,
                player: Some(player),
                eval: Some(EvalEnum::Positive),
                target_player: None,
                technique: Some(TechniqueEnum::Serve(ServeTypeEnum::Float)),
                flags: Default::default(),
            },
            EventEntry {
                timestamp: at(20 * i + 8),
                event_type: EventTypeEnum::OE,
                player: None,
                eval: None,
                target_player: None,
                technique: None,
                flags: Default::default(),
            },
        ]
    }

    /// A team and a match with a set of 8 events (`rally` 4 times).
    async fn scouted_match(p: &Providers) -> (TeamEntry, MatchEntry) {
        use RoleEnum::*;
        let players: Vec<PlayerEntry> = [
            Setter,
            OutsideHitter,
            MiddleBlocker,
            OppositeHitter,
            OutsideHitter,
            MiddleBlocker,
            Libero,
        ]
        .into_iter()
        .zip(1..)
        .map(|(role, n)| PlayerEntry {
            id: Uuid::new_v4(),
            name: format!("player {n}"),
            role: Some(role),
            number: n,
            deleted: false,
            birth_date: None,
            height_cm: None,
            notes: String::new(),
            nationality: None,
            dominant_hand: None,
            federation_id: String::new(),
            email: String::new(),
            phone: String::new(),
            birth_place: String::new(),
        })
        .collect();
        let team = p
            .team_writer
            .save(TeamInput::New {
                id: None,
                name: "Volley Club".into(),
                year: 2025,
                classification: None,
                gender: None,
                country: None,
                players,
            })
            .await
            .unwrap();
        let ids: Vec<Uuid> = team.players.iter().map(|p| p.id).collect();
        let m = p
            .match_writer
            .create(
                &team,
                crate::match_form::MatchInput::against(
                    "Cortona Volley",
                    start().fixed_offset(),
                    true,
                    DEFAULT_MAX_SUBSTITUTIONS,
                    "",
                    vec![],
                ),
            )
            .await
            .unwrap();
        p.set_writer
            .create(
                &m,
                1,
                TeamSideEnum::Us,
                ids[..6].try_into().unwrap(),
                ids[6],
                None,
                ids[0],
                (0..4).flat_map(|i| rally(ids[0], i)).collect(),
            )
            .await
            .unwrap();
        let m = p.match_reader.read_single(&team, &m.id).await.unwrap();
        (team, m)
    }

    const DIGEST: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn event(index: usize) -> EventRef {
        EventRef::of_a(1, index)
    }

    /// Two files (one in the data folder, from its name; one elsewhere),
    /// tied to the first event, two events put at their own time.
    fn profile() -> VideoProfile {
        VideoProfile {
            files: vec![
                VideoFile {
                    name: None,
                    path: "videos/20251108 182500.mp4".into(),
                    start: Some(time("2025-11-08T18:25:00.123456789+01:00")),
                    size: Some(1_234_567_890_123),
                    sha256: Some(DIGEST.into()),
                },
                VideoFile {
                    name: Some("parte 2 del pomeriggio.mp4".into()),
                    path: "/Volumes/camera/parte 2.mp4".into(),
                    start: None,
                    size: Some(42),
                    sha256: None,
                },
            ],
            anchor: Some(anchor_on(event(0), start(), 312_000)),
            ..Default::default()
        }
        .corrected(event(3), -1500)
        .corrected(event(5), 800)
    }

    async fn read(p: &Providers, team: &TeamEntry, m: &MatchEntry) -> StoredProfile {
        p.videos.read(&team.id, &m.id).await.unwrap()
    }

    fn count(db: &Database, sql: &str) -> i64 {
        db.read(|tx| Ok(tx.query_row(sql, [], |r| r.get(0)).unwrap()))
            .unwrap()
    }

    /// Rows of the three tables of the video.
    fn video_rows(db: &Database) -> (i64, i64, i64) {
        (
            count(db, "SELECT count(*) FROM match_videos"),
            count(db, "SELECT count(*) FROM match_video_files"),
            count(db, "SELECT count(*) FROM match_video_corrections"),
        )
    }

    #[tokio::test]
    async fn the_same_on_files_and_database() {
        let p = sqlite(&database());
        let (team, m) = scouted_match(&p).await;
        assert_eq!(read(&p, &team, &m).await, StoredProfile::Missing);

        let saved = profile();
        p.videos.write(&team.id, &m.id, &saved).await.unwrap();
        assert_eq!(
            read(&p, &team, &m).await,
            StoredProfile::Profile(saved.clone()),
        );

        // tied to another event: the files in another order, the
        // corrections gone
        let changed = VideoProfile {
            files: saved.files.iter().rev().cloned().collect(),
            ..saved.tied_to(event(7), start() + Duration::seconds(68), 900)
        }
        .automatic()
        .corrected(event(1), 250);
        p.videos.write(&team.id, &m.id, &changed).await.unwrap();
        assert_eq!(
            read(&p, &team, &m).await,
            StoredProfile::Profile(changed.clone()),
        );

        // the anchor of the user without an event, no files
        let bare = VideoProfile {
            anchor: Some(Anchor {
                at: start(),
                offset_ms: -40,
                event: None,
            }),
            ..Default::default()
        };
        p.videos.write(&team.id, &m.id, &bare).await.unwrap();
        assert_eq!(read(&p, &team, &m).await, StoredProfile::Profile(bare),);
    }

    /// The files of all the matches, with what tells them; none of a
    /// removed match.
    #[tokio::test]
    async fn the_files_used_by_the_matches() {
        let db = database();
        let p = sqlite(&db);
        let (team, m) = scouted_match(&p).await;
        assert_eq!(p.videos.uses().await.unwrap(), vec![]);
        p.videos.write(&team.id, &m.id, &profile()).await.unwrap();
        let uses = p.videos.uses().await.unwrap();
        let paths: Vec<&str> = uses.iter().map(|u| u.path.as_str()).collect();
        assert_eq!(
            paths,
            ["videos/20251108 182500.mp4", "/Volumes/camera/parte 2.mp4"]
        );
        assert_eq!(uses[0].match_id.to_string(), m.id);
        assert_eq!(uses[0].team, team.name);
        assert_eq!(uses[0].opponent, m.opponent);
        assert_eq!(uses[0].start, m.date);
        p.match_writer.remove(&team.id, &m.id).await.unwrap();
        assert_eq!(p.videos.uses().await.unwrap(), vec![]);
    }

    #[tokio::test]
    async fn the_profile_is_replaced_as_a_whole() {
        let db = database();
        let p = sqlite(&db);
        let (team, m) = scouted_match(&p).await;
        let three = VideoProfile {
            files: [profile().files, vec![profile().files[0].clone()]].concat(),
            ..profile()
        };
        p.videos.write(&team.id, &m.id, &three).await.unwrap();
        assert_eq!(video_rows(&db), (1, 3, 2));

        let one = VideoProfile {
            files: vec![profile().files[1].clone()],
            ..VideoProfile::default()
        };
        p.videos.write(&team.id, &m.id, &one).await.unwrap();
        assert_eq!(video_rows(&db), (1, 1, 0));
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM match_videos WHERE anchor_at IS NULL
                 AND anchor_offset_ms IS NULL AND anchor_event IS NULL"
            ),
            1
        );
        assert_eq!(read(&p, &team, &m).await, StoredProfile::Profile(one));

        // as written: the offset of the start and every digit of it
        p.videos.write(&team.id, &m.id, &profile()).await.unwrap();
        let start: String = db
            .read(|tx| {
                Ok(tx
                    .query_row(
                        "SELECT start FROM match_video_files WHERE position = 0",
                        [],
                        |r| r.get(0),
                    )
                    .unwrap())
            })
            .unwrap();
        assert_eq!(start, "2025-11-08T18:25:00.123456789+01:00");
    }

    fn identity(db: &Database, path: &str) -> (Option<i64>, Option<String>) {
        db.read(|tx| {
            Ok(tx
                .query_row(
                    "SELECT size, sha256 FROM match_video_files WHERE path = ?1 LIMIT 1",
                    [path],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap())
        })
        .unwrap()
    }

    /// The size and the SHA-256 of a file are in its row, and back.
    #[tokio::test]
    async fn the_identity_of_a_file_is_written_and_read() {
        let db = database();
        let p = sqlite(&db);
        let (team, m) = scouted_match(&p).await;
        p.videos.write(&team.id, &m.id, &profile()).await.unwrap();
        assert_eq!(
            identity(&db, "videos/20251108 182500.mp4"),
            (Some(1_234_567_890_123), Some(DIGEST.into()))
        );
        assert_eq!(
            identity(&db, "/Volumes/camera/parte 2.mp4"),
            (Some(42), None)
        );
    }

    /// A screen open keeps the profile it read: saved after the identity
    /// of a file was found, it doesn't wipe it, and it doesn't take the
    /// one of a file of another path.
    #[tokio::test]
    async fn an_old_profile_keeps_the_identity_found_since() {
        let db = database();
        let p = sqlite(&db);
        let (team, m) = scouted_match(&p).await;
        let bare = |path: &str| VideoFile {
            path: path.into(),
            ..Default::default()
        };
        let old = VideoProfile {
            files: vec![bare("a.mp4"), bare("b.mp4")],
            ..Default::default()
        };
        p.videos.write(&team.id, &m.id, &old).await.unwrap();
        db.write(|tx| {
            tx.execute(
                "UPDATE match_video_files SET size = 7, sha256 = ?1 WHERE path = 'a.mp4'",
                [DIGEST],
            )
            .unwrap();
            Ok(())
        })
        .unwrap();
        p.videos.write(&team.id, &m.id, &old).await.unwrap();
        assert_eq!(identity(&db, "a.mp4"), (Some(7), Some(DIGEST.into())));
        assert_eq!(identity(&db, "b.mp4"), (None, None));
        // what the profile says counts; a digest isn't of another size

        let newer = VideoProfile {
            files: vec![VideoFile {
                size: Some(8),
                ..bare("a.mp4")
            }],
            ..Default::default()
        };
        p.videos.write(&team.id, &m.id, &newer).await.unwrap();
        assert_eq!(identity(&db, "a.mp4"), (Some(8), None));
    }

    /// The events by their ids: the anchor and the corrections are of the
    /// event, wherever it goes; an event undone, or of a removed set, has
    /// none, and the one scouted in its place doesn't get them.
    #[tokio::test]
    async fn the_video_follows_its_events() {
        let db = database();
        let p = sqlite(&db);
        let (team, m) = scouted_match(&p).await;
        let saved = VideoProfile {
            files: profile().files,
            ..VideoProfile::default()
        }
        .tied_to(event(7), start() + Duration::seconds(68), 1000)
        .corrected(event(2), 300)
        .corrected(event(6), 500);
        p.videos.write(&team.id, &m.id, &saved).await.unwrap();
        let reading = |m: MatchEntry| {
            let p = &p;
            let team = &team;
            async move { read(p, team, &m).await }
        };

        // an event changed in its row keeps its correction
        let mut set = m.sets[0].clone();
        set.events[2].timestamp += Duration::seconds(1);
        p.set_writer.update(&m, &set).await.unwrap();
        assert_eq!(
            reading(m.clone()).await,
            StoredProfile::Profile(saved.clone())
        );

        // an event after them: the same
        let player = team.players[0].id;
        p.set_writer
            .append_event(&m, 1, &rally(player, 4)[0])
            .await
            .unwrap();
        assert_eq!(
            reading(m.clone()).await,
            StoredProfile::Profile(saved.clone())
        );
        p.set_writer.remove_last_event(&m, 1).await.unwrap();

        // the event of the anchor undone: the anchor keeps its time
        p.set_writer.remove_last_event(&m, 1).await.unwrap();
        let untied = VideoProfile {
            anchor: saved.anchor.clone().map(|a| Anchor { event: None, ..a }),
            ..saved.clone()
        };
        assert_eq!(
            reading(m.clone()).await,
            StoredProfile::Profile(untied.clone())
        );

        // a corrected event undone, then another in its place: not
        // corrected (with the files, the same index was)
        p.set_writer.remove_last_event(&m, 1).await.unwrap();
        p.set_writer
            .append_event(&m, 1, &rally(player, 3)[0])
            .await
            .unwrap();
        let without = VideoProfile {
            corrections: vec![Correction {
                event: event(2),
                by_ms: 300,
            }],
            ..untied.clone()
        };
        assert_eq!(
            reading(m.clone()).await,
            StoredProfile::Profile(without.clone())
        );
        // still in the database, of the event undone
        assert_eq!(video_rows(&db), (1, 2, 2));

        // the set removed: nothing of it
        p.set_writer.remove(&m, 1).await.unwrap();
        assert_eq!(
            reading(m.clone()).await,
            StoredProfile::Profile(VideoProfile {
                corrections: vec![],
                ..without
            })
        );
    }

    #[tokio::test]
    async fn a_profile_with_an_event_not_there_isnt_written() {
        let db = database();
        let p = sqlite(&db);
        let (team, m) = scouted_match(&p).await;
        p.videos.write(&team.id, &m.id, &profile()).await.unwrap();
        let rows = video_rows(&db);
        for wrong in [
            profile().corrected(event(8), 100),
            profile().corrected(EventRef::of_a(2, 0), 100),
            VideoProfile {
                anchor: Some(anchor_on(event(8), start(), 0)),
                ..VideoProfile::default()
            },
            VideoProfile {
                anchor: Some(anchor_on(EventRef::of_a(0, 0), start(), 0)),
                ..VideoProfile::default()
            },
        ] {
            let e = p.videos.write(&team.id, &m.id, &wrong).await.unwrap_err();
            assert!(e.to_string().contains("no event"), "{e}");
            assert_eq!(video_rows(&db), rows);
            assert_eq!(read(&p, &team, &m).await, StoredProfile::Profile(profile()));
        }
    }

    /// A correction of 0 isn't one; of two for an event the first counts,
    /// as `VideoProfile::correction` reads them; their order doesn't count.
    #[tokio::test]
    async fn corrections_are_one_per_event() {
        let db = database();
        let p = sqlite(&db);
        let (team, m) = scouted_match(&p).await;
        let c = |index: usize, by_ms: i64| Correction {
            event: event(index),
            by_ms,
        };
        let written = VideoProfile {
            corrections: vec![
                c(6, 40),
                c(4, 0),
                c(7, 10),
                c(1, -70),
                c(6, 90),
                c(3, 20),
                c(0, -30),
                c(5, 50),
                c(2, 60),
            ],
            ..VideoProfile::default()
        };
        assert_eq!(written.correction(event(6)), Some(40));
        p.videos.write(&team.id, &m.id, &written).await.unwrap();
        assert_eq!(video_rows(&db), (1, 0, 7));
        let StoredProfile::Profile(back) = read(&p, &team, &m).await else {
            panic!("no profile");
        };
        // in the order of their events, whatever the order of their ids
        assert_eq!(
            back.corrections,
            vec![
                c(0, -30),
                c(1, -70),
                c(2, 60),
                c(3, 20),
                c(5, 50),
                c(6, 40),
                c(7, 10)
            ]
        );
        assert_eq!(back.correction(event(4)), None);
    }

    #[tokio::test]
    async fn only_a_match_of_its_team_a_has_a_video() {
        let db = database();
        let p = sqlite(&db);
        let (team, m) = scouted_match(&p).await;
        let (other, theirs) = scouted_match(&p).await;
        p.videos.write(&team.id, &m.id, &profile()).await.unwrap();

        for (team_id, match_id) in [
            (other.id, m.id.clone()),
            (team.id, theirs.id.clone()),
            (team.id, Uuid::new_v4().to_string()),
            (team.id, m.id.to_uppercase()),
            (team.id, "2025-11-08_cortona_volley".into()),
        ] {
            assert!(p.videos.read(&team_id, &match_id).await.is_err());
            assert!(
                p.videos
                    .write(&team_id, &match_id, &VideoProfile::default())
                    .await
                    .is_err()
            );
        }
        assert_eq!(video_rows(&db), (1, 2, 2));
        assert_eq!(read(&p, &other, &theirs).await, StoredProfile::Missing);

        // a match removed: its video goes with it (of this device, D16),
        // no longer read, nor saved
        p.match_writer.remove(&team.id, &m.id).await.unwrap();
        assert!(p.videos.read(&team.id, &m.id).await.is_err());
        assert!(
            p.videos
                .write(&team.id, &m.id, &VideoProfile::default())
                .await
                .is_err()
        );
        assert_eq!(video_rows(&db), (0, 0, 0));
    }

    /// Its paths are of this computer: an archive leaves it out.
    #[tokio::test]
    async fn the_video_isnt_exported() {
        let db = database();
        let p = sqlite(&db);
        let (team, m) = scouted_match(&p).await;
        p.videos.write(&team.id, &m.id, &profile()).await.unwrap();
        let id = Uuid::parse_str(&m.id).unwrap();
        for subject in [Subject::Match(id), Subject::TeamWithMatches(team.id)] {
            let names: Vec<String> =
                unzip(&export(&db, subject, crate::tests::clock::now()).unwrap())
                    .unwrap()
                    .into_iter()
                    .map(|(name, _)| name)
                    .collect();
            assert!(names.iter().any(|n| n == "events.json"), "{names:?}");
            assert!(!names.iter().any(|n| n.contains("video")), "{names:?}");
        }
    }

    fn repoint(from: &str, to: &str) -> Repoint {
        Repoint {
            from: vec![from.into()],
            to: to.into(),
            name: "moved.mp4".into(),
            size: None,
            content: None,
        }
    }

    /// Every file moved at once, `name` kept where there was one.
    #[tokio::test]
    async fn all_the_files_are_repointed() {
        let db = database();
        let p = sqlite(&db);
        let (team, m) = scouted_match(&p).await;
        p.videos.write(&team.id, &m.id, &profile()).await.unwrap();
        p.videos
            .repoint_all(&[
                repoint("videos/20251108 182500.mp4", "/new/a.mp4"),
                repoint("/Volumes/camera/parte 2.mp4", "/new/b.mp4"),
            ])
            .await
            .unwrap();
        let StoredProfile::Profile(stored) = read(&p, &team, &m).await else {
            panic!("no profile");
        };
        let files = stored.files;
        let seen: Vec<_> = files
            .iter()
            .map(|f| (f.path.as_str(), f.name.as_deref()))
            .collect();
        assert_eq!(
            seen,
            [
                ("/new/a.mp4", Some("moved.mp4")),
                ("/new/b.mp4", Some("parte 2 del pomeriggio.mp4"))
            ]
        );
    }

    /// What a copy read of the file is kept by the files that don't know
    /// it; a file of another size or digest is another file, left as it is.
    /// The work of the job of the identities: the paths without a SHA-256
    /// of the matches not removed, each once (with a size one row knows),
    /// the oldest match first, then by path.
    #[tokio::test]
    async fn the_files_to_identify() {
        let db = database();
        let p = sqlite(&db);
        let (team, m) = scouted_match(&p).await;
        let older = p
            .match_writer
            .create(
                &team,
                crate::match_form::MatchInput::against(
                    "Arezzo Volley",
                    (start() - Duration::days(7)).fixed_offset(),
                    true,
                    DEFAULT_MAX_SUBSTITUTIONS,
                    "",
                    vec![],
                ),
            )
            .await
            .unwrap();
        let file = |path: &str, size: Option<u64>, sha256: Option<&str>| VideoFile {
            path: path.into(),
            size,
            sha256: sha256.map(String::from),
            ..Default::default()
        };
        let profile = |files| VideoProfile {
            files,
            ..Default::default()
        };
        p.videos
            .write(
                &team.id,
                &m.id,
                &profile(vec![
                    file("c.mp4", Some(3), None),
                    file("a.mp4", None, None),
                    file("b.mp4", Some(7), Some(DIGEST)),
                ]),
            )
            .await
            .unwrap();
        p.videos
            .write(
                &team.id,
                &older.id,
                &profile(vec![
                    file("z.mp4", None, None),
                    file("a.mp4", Some(4), None),
                ]),
            )
            .await
            .unwrap();
        let pending = || async {
            p.videos
                .pending_identities()
                .await
                .unwrap()
                .into_iter()
                .map(|f| (f.path, f.size))
                .collect::<Vec<_>>()
        };
        let at = |path: &str, size: Option<u64>| (path.to_string(), size);
        assert_eq!(
            pending().await,
            [
                at("a.mp4", Some(4)),
                at("z.mp4", None),
                at("c.mp4", Some(3))
            ]
        );

        // a removed match is not read for, nor is what it knew
        p.match_writer
            .remove(&team.id, &older.id.to_string())
            .await
            .unwrap();
        assert_eq!(pending().await, [at("a.mp4", None), at("c.mp4", Some(3))]);
    }

    #[tokio::test]
    async fn the_identity_found_is_kept_only_by_the_same_file() {
        let db = database();
        let p = sqlite(&db);
        let (team, m) = scouted_match(&p).await;
        p.videos.write(&team.id, &m.id, &profile()).await.unwrap();
        let content = |size, digest: &str| Content {
            size,
            digest: digest.into(),
        };
        let found = "b".repeat(64);
        // the file without a digest learns it: one row
        let written = p
            .videos
            .identify(
                &["/Volumes/camera/parte 2.mp4".into()],
                &content(42, &found),
            )
            .await
            .unwrap();
        assert_eq!(written, 1);
        let with = |from: &str, to: &str, content| Repoint {
            content: Some(content),
            ..repoint(from, to)
        };
        p.videos
            .repoint_all(&[
                with(
                    "/Volumes/camera/parte 2.mp4",
                    "/new/b.mp4",
                    content(42, &found),
                ),
                with(
                    "videos/20251108 182500.mp4",
                    "/new/a.mp4",
                    content(7, &found),
                ),
            ])
            .await
            .unwrap();
        let identities = || async {
            let StoredProfile::Profile(stored) = read(&p, &team, &m).await else {
                panic!("no profile");
            };
            stored
                .files
                .into_iter()
                .map(|f| (f.path, f.size, f.sha256))
                .collect::<Vec<_>>()
        };
        let expected = [
            (
                "/new/a.mp4".to_string(),
                Some(1_234_567_890_123),
                Some(DIGEST.to_string()),
            ),
            ("/new/b.mp4".to_string(), Some(42), Some(found.clone())),
        ];
        assert_eq!(identities().await, expected);

        // of another size: not this file, none learned anything
        let written = p
            .videos
            .identify(&["/new/b.mp4".into()], &content(43, &"c".repeat(64)))
            .await
            .unwrap();
        assert_eq!(written, 0);
        // the same size, another digest: not this file either
        let written = p
            .videos
            .identify(&["/new/b.mp4".into()], &content(42, &"c".repeat(64)))
            .await
            .unwrap();
        assert_eq!(written, 0);
        // the same identity: known already, nothing learned
        let written = p
            .videos
            .identify(&["/new/b.mp4".into()], &content(42, &found))
            .await
            .unwrap();
        assert_eq!(written, 0);
        assert_eq!(identities().await, expected);
    }

    /// A file that can't be moved leaves the ones before it as they were.
    #[tokio::test]
    async fn repointing_all_or_nothing() {
        let db = database();
        let p = sqlite(&db);
        let (team, m) = scouted_match(&p).await;
        p.videos.write(&team.id, &m.id, &profile()).await.unwrap();
        db.write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER refuse BEFORE UPDATE ON match_video_files
                     WHEN NEW.path = '/refused.mp4'
                     BEGIN SELECT RAISE(ABORT, 'refused'); END;",
            )
            .unwrap();
            Ok(())
        })
        .unwrap();
        let before = read(&p, &team, &m).await;
        assert!(
            p.videos
                .repoint_all(&[
                    repoint("videos/20251108 182500.mp4", "/new/a.mp4"),
                    repoint("/Volumes/camera/parte 2.mp4", "/refused.mp4"),
                ])
                .await
                .is_err()
        );
        assert_eq!(read(&p, &team, &m).await, before);
    }

    /// The adapter alone, on rows not read from the database: the events
    /// of a removed set aren't there, the files in the order of their
    /// places whatever the order of the rows.
    #[tokio::test]
    async fn the_adapter_on_rows_as_given() {
        let p = sqlite(&database());
        let (_, m) = scouted_match(&p).await;
        let id = Uuid::new_v4();
        let set = SetRows::of(&m.sets[0], id).unwrap();
        let events = EventRefs::of(std::slice::from_ref(&set));
        let mut rows = VideoRows::of(&profile(), id, &events).unwrap();
        assert_eq!(rows.profile(&events), profile());

        rows.files.reverse();
        assert_eq!(rows.profile(&events), profile());

        let mut removed = set;
        removed.row.deleted = true;
        let none = EventRefs::of(&[removed]);
        assert_eq!(none.id(event(0)), None);
        assert!(VideoRows::of(&profile(), id, &none).is_err());
    }
}
