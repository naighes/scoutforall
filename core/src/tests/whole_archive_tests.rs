//! The export of a whole archive (`providers::sqlite::whole_archive`).

#[cfg(test)]
mod tests {
    use crate::providers::sqlite::{
        Database,
        whole_archive::{Contents, contents},
    };
    use std::path::Path;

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
}
