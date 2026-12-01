//! The export of a whole archive (TODO/000): all it holds, apart from what
//! was removed and what is of this device. Importing it makes a new
//! archive.

//!
//! The format is the one of the other archives (`archive`: a manifest, a
//! JSON per table, the images apart), with `scope: "archive"` in the
//! manifest, and the preferences of the archive in `preferences.json`:
//! - the rows not removed; those removed only when what's exported tells
//!   of them (a player of a match, a gym, a competition, the team of a
//!   match);
//! - the persons whole, in a team or not;
//! - the contacts only when asked for;
//! - not the upload queue (of this device), the cache of the lists
//!   (derived), the terms, the choice about the statistics and the other
//!   settings of the user.

use crate::{
    db,
    errors::AppError,
    providers::sqlite::{
        Database, archive,
        archive::{
            Contacts, Kind, MANIFEST, Manifest, Row, Scope, WHOLE_FORMAT, cited_by, ids,
            json_of_ids, pretty, select, without_contacts, zip_files,
        },
        archive_assets, sqlite, training_archive,
    },
    settings::ARCHIVE_KEYS,
    video::in_archive,
};
use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde_json::{Map, Value as Json};
use std::path::Path;
use uuid::Uuid;
use zip::CompressionMethod::Deflated;

pub const PREFERENCES: &str = "preferences.json";

/// The tables exported, in the order they're written (the foreign keys),
/// each with the order of its rows; those of the training follow
/// (`training_archive::OWN`).
const TABLES: [(&str, &str); 10] = [
    ("venues", "id"),
    ("persons", "id"),
    ("teams", "id"),
    ("team_members", "team_id, position"),
    ("competitions", "id"),
    ("matches", "start, id"),
    ("match_roster", "match_id, team_id, number"),
    ("sets", "match_id, number"),
    ("set_lineups", "match_id, set_number, side"),
    ("events", "match_id, set_number, seq"),
];

/// How much of each thing an archive holds, to tell before exporting what
/// goes in the file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Contents {
    pub teams: usize,
    /// in a team or not
    pub persons: usize,
    pub matches: usize,
    /// the sessions of the training
    pub sessions: usize,
    /// the files of video the matches are linked to, each counted once:
    /// only their names go in the export
    pub videos: usize,
    /// those of them held by the archive, to be kept apart
    pub videos_inside: usize,
}

/// What the archive of `db`, in `folder`, holds.
pub fn contents(db: &Database, folder: &Path) -> Result<Contents, AppError> {
    db.read(|tx| {
        let count = |from: &str| -> Result<usize, AppError> {
            tx.query_row(&format!("SELECT count(*) FROM {from}"), [], |row| {
                row.get::<_, i64>(0)
            })
            .map_err(sqlite)
            .map(|n| usize::try_from(n).unwrap_or_default())
        };
        let videos = video_paths(tx)?;
        Ok(Contents {
            teams: count("teams WHERE deleted = 0")?,
            persons: count("persons WHERE deleted = 0")?,
            matches: count("matches WHERE deleted = 0")?,
            sessions: count(
                "training_sessions s JOIN teams t ON t.id = s.team_id
                 WHERE s.deleted = 0 AND t.deleted = 0",
            )?,
            videos: videos.len(),
            videos_inside: videos
                .iter()
                .filter(|path| in_archive(folder, path))
                .count(),
        })
    })
}

/// The saved paths of the video of the matches not removed.
fn video_paths(tx: &Connection) -> Result<Vec<String>, AppError> {
    tx.prepare(
        "SELECT DISTINCT f.path FROM match_video_files f
         JOIN matches m ON m.id = f.match_id WHERE m.deleted = 0",
    )
    .and_then(|mut statement| {
        statement
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()
    })
    .map_err(sqlite)
}

/// The whole archive of `db` as zip bytes, exported `now`: of `settings`
/// (the `config.json` of the archive) only its preferences.
pub fn export(
    db: &Database,
    settings: &Map<String, Json>,
    contacts: Contacts,
    now: DateTime<Utc>,
) -> Result<Vec<u8>, AppError> {
    let (tables, images) = db.read(|tx| {
        let mut tables = tables(tx)?;
        let images = archive_assets::gather(tx, &mut tables)?;
        Ok((tables, images))
    })?;
    let tables: Vec<(&str, Vec<Row>)> = match contacts {
        Contacts::Included => tables,
        Contacts::Left => tables.into_iter().map(without_contacts).collect(),
    };
    let manifest = Manifest {
        format: WHOLE_FORMAT,
        schema: db::schema_version(),
        kind: Kind::Team,
        contents: None,
        scope: Some(Scope::Archive),
        id: Uuid::nil(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        exported_at: now,
    };
    let preferences: Map<String, Json> = settings
        .iter()
        .filter(|(key, _)| ARCHIVE_KEYS.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let mut files = vec![
        (MANIFEST.to_string(), pretty(&manifest)?),
        (PREFERENCES.to_string(), pretty(&preferences)?),
    ];
    for (table, rows) in &tables {
        files.push((format!("{table}.json"), pretty(rows)?));
    }
    files.extend(images);
    zip_files(&files, Deflated)
}

/// The rows exported, by table: see the module.
fn tables(tx: &Connection) -> Result<Vec<(&'static str, Vec<Row>)>, AppError> {
    let matches = json_of_ids(&ids(tx, "SELECT id FROM matches WHERE deleted = 0", &[])?);
    // the teams of the matches too, whatever their flag
    let teams = ids(
        tx,
        "SELECT id FROM teams WHERE deleted = 0
         UNION SELECT team_a FROM matches WHERE deleted = 0
         UNION SELECT team_b FROM matches WHERE deleted = 0 AND team_b IS NOT NULL",
        &[],
    )?;
    let cited = json_of_ids(&cited_by(tx, &matches)?);
    let of_matches = [matches, json_of_ids(&teams), cited];
    // the training of a removed team is removed with it
    let trained = ids(tx, "SELECT id FROM teams WHERE deleted = 0", &[])?;
    let of_training = ["[]".to_string(), json_of_ids(&trained), "[]".to_string()];
    let own = training_archive::OWN
        .iter()
        .map(|(table, order)| {
            select(
                tx,
                &format!(
                    "SELECT * FROM {table} WHERE {} ORDER BY {order}",
                    training_archive::filter(table)
                ),
                &of_training,
            )
            .map(|rows| (*table, rows))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let own = training_archive::freed(own);
    let attendance = json_of_ids(&column_of(&own, "training_attendance", "person_id"));
    let gyms = json_of_ids(&column_of(&own, "training_sessions", "venue_id"));
    TABLES
        .iter()
        .map(|(table, order)| {
            let (filter, params) = match *table {
                "venues" => (
                    "deleted = 0 OR id IN (SELECT value FROM json_each(?1))
                     OR id IN (SELECT venue_id FROM matches
                               WHERE id IN (SELECT value FROM json_each(?2)))"
                        .to_string(),
                    [gyms.clone(), of_matches[0].clone(), String::new()],
                ),
                "persons" => (
                    "deleted = 0 OR id IN (SELECT value FROM json_each(?1))
                     OR id IN (SELECT value FROM json_each(?2))"
                        .to_string(),
                    [of_matches[2].clone(), attendance.clone(), String::new()],
                ),
                "competitions" => (
                    format!("deleted = 0 OR {}", archive::filter(table)),
                    of_matches.clone(),
                ),
                _ => (archive::filter(table), of_matches.clone()),
            };
            select(
                tx,
                &format!("SELECT * FROM {table} WHERE {filter} ORDER BY {order}"),
                &params,
            )
            .map(|rows| (*table, rows))
        })
        .chain(own.into_iter().map(Ok))
        .collect()
}

/// The texts of a column of the rows of a table.
fn column_of(tables: &[(&str, Vec<Row>)], table: &str, column: &str) -> Vec<String> {
    tables
        .iter()
        .filter(|(name, _)| *name == table)
        .flat_map(|(_, rows)| rows.iter())
        .filter_map(|row| archive::text(row, column).map(String::from))
        .collect()
}
