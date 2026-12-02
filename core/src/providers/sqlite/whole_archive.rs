//! The export of a whole archive (TODO/000): all it holds, apart from what
//! was removed and what is of this device. Importing it makes a new
//! archive: nothing is merged.
//!
//! Importing, the rows are checked as those of the other archives (the
//! version, the constraints of the schema, every match replayed), then the
//! database they make is copied in the folder of a new archive, built aside
//! (`.archives/<id>.part`, not listed) and renamed when whole: an import
//! that fails, or stops, leaves no archive. What stopped ones left is
//! removed by the next.
//!
//! The format is the one of the other archives (`archive`: a manifest, a
//! JSON per table, the images apart), with `scope: "archive"` in the
//! manifest, and the preferences of the archive in `preferences.json`:
//! - the rows not removed; those removed only when what's exported tells
//!   of them (a player of a match, a gym, a competition, the team of a
//!   match);
//! - the persons whole, in a team or not;
//! - the contacts only when asked for;
//! - the video of the matches, not its files: of those the archive holds
//!   the path in it, of the others only the name; what refers to an event
//!   not exported is left out;
//! - not the upload queue (of this device), the cache of the lists
//!   (derived), the terms, the choice about the statistics and the other
//!   settings of the user.

use crate::{
    db::{self, MIGRATIONS},
    errors::{AppError, IOError},
    legacy::{archive::read_archive, migrate::unzip},
    local_archives::{self, LocalArchive, LocalArchiveError},
    localization::{Labels, Language},
    providers::sqlite::{
        Database, archive,
        archive::{
            Contacts, Kind, MANIFEST, Manifest, Row, Scope, WHOLE_FORMAT, cited_by, ids, invalid,
            json_of_ids, load, pretty, select, staged_replays, without_contacts, zip_files,
        },
        archive_assets, sqlite, training_archive,
    },
    settings::ARCHIVE_KEYS,
    storage::{Store, StoreEntry, layout, write_json},
    video::{file_name, in_archive, is_document, resolved_path},
};
use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde_json::{Map, Value as Json};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, Metadata},
    path::{Component, Path, PathBuf},
};
use uuid::Uuid;
use zip::CompressionMethod::Deflated;

pub const PREFERENCES: &str = "preferences.json";

/// The tables exported, in the order they're written (the foreign keys),
/// each with the order of its rows; those of the training follow
/// (`training_archive::OWN`).
const TABLES: [(&str, &str); 13] = [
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
    ("match_videos", "match_id"),
    ("match_video_files", "match_id, position"),
    ("match_video_corrections", "match_id, event_id"),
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
    /// the files themselves stay out of the export
    pub videos: usize,
    /// those of them in the folder of the archive, to be kept apart: not
    /// the missing ones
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
                .filter(|path| in_archive(folder, path) && resolved_path(folder, path).is_file())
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

/// The whole archive of `db`, in `folder`, as zip bytes, exported `now`:
/// of `settings` (the `config.json` of the archive) only its preferences.
pub fn export(
    db: &Database,
    folder: &Path,
    settings: &Map<String, Json>,
    contacts: Contacts,
    now: DateTime<Utc>,
) -> Result<Vec<u8>, AppError> {
    let (tables, images) = db.read(|tx| {
        let mut tables = tables(tx)?;
        let images = archive_assets::gather(tx, &mut tables)?;
        Ok((tables, images))
    })?;
    let tables = portable(tables, folder);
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
    let preferences = of_the_archive(settings);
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

/// Of `settings` only the preferences of an archive.
fn of_the_archive(settings: &Map<String, Json>) -> Map<String, Json> {
    settings
        .iter()
        .filter(|(key, _)| ARCHIVE_KEYS.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// A whole archive read and checked, not yet written anywhere.
pub struct Staged {
    /// the rows and the images, with the schema of today
    db: Connection,
    preferences: Map<String, Json>,
}

/// The whole archive in the zip `archive`, checked: nothing is written.
/// Not valid when it's not the export of a whole archive (said apart when
/// it's a team, a match or a training), or a row or a
/// match of it isn't; newer when this version of the app can't read it.
pub fn check(archive: &[u8], language: &Language) -> Result<Staged, AppError> {
    let labels = language.labels();
    let files = unzip(archive).map_err(|e| invalid(labels, e))?;
    let file = |name: &str| {
        files
            .iter()
            .find(|(file, _)| file == name)
            .map(|(_, data)| data)
    };
    let partial = || AppError::IO(IOError::Msg(labels.partial_archive_file.to_string()));
    let manifest: Manifest = file(MANIFEST)
        // without, one of a version before the database, if anything
        .ok_or_else(|| match read_archive(archive, labels) {
            Ok(_) => partial(),
            Err(_) => invalid(labels, MANIFEST),
        })
        .and_then(|data| serde_json::from_slice(data).map_err(|e| invalid(labels, e)))?;
    let schema = readable(&manifest, labels)?;
    let preferences: Map<String, Json> = file(PREFERENCES)
        .ok_or_else(|| invalid(labels, PREFERENCES))
        .and_then(|data| serde_json::from_slice(data).map_err(|e| invalid(labels, e)))?;
    let mut staging = db::open_in_memory_with(MIGRATIONS.get(..schema).unwrap_or(MIGRATIONS))?;
    let tables = TABLES.iter().chain(training_archive::OWN.iter());
    load(&staging, tables.map(|(table, _)| *table), &files, labels)?;
    db::migrate(&mut staging, MIGRATIONS)?;
    archive_assets::stage(&staging, &files, labels)?;
    identities(&staging, labels)?;
    video_paths_relative(&staging, labels)?;
    replays(&mut staging, language)?;
    Ok(Staged {
        db: staging,
        preferences: of_the_archive(&preferences),
    })
}

/// The size and the SHA-256 of the files of video, when there are, are
/// possible: not a negative size, 64 lowercase hexadecimal digits.
fn identities(staging: &Connection, labels: &Labels) -> Result<(), AppError> {
    let impossible: i64 = staging
        .query_row(
            "SELECT count(*) FROM match_video_files
             WHERE size < 0
                OR (sha256 IS NOT NULL
                    AND (typeof(sha256) <> 'text' OR length(sha256) <> 64
                         OR sha256 GLOB '*[^0-9a-f]*'))",
            [],
            |row| row.get(0),
        )
        .map_err(sqlite)?;
    match impossible {
        0 => Ok(()),
        n => Err(invalid(
            labels,
            format!("{n} files of video with a size or a digest that cannot be"),
        )),
    }
}

/// The paths of the files of video of the file are the ones the app writes:
/// relative, with plain components only. Not absolute, not `content://`, not
/// with `..`: after the import a removal would offer to delete any file.
fn video_paths_relative(staging: &Connection, labels: &Labels) -> Result<(), AppError> {
    let mut statement = staging
        .prepare("SELECT path FROM match_video_files")
        .map_err(sqlite)?;
    let paths = statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sqlite)?;
    let impossible = paths.iter().filter(|path| !plain_relative(path)).count();
    match impossible {
        0 => Ok(()),
        n => Err(invalid(
            labels,
            format!("{n} files of video with a path that cannot be"),
        )),
    }
}

/// A relative path made only of normal components, `/` or `\\` apart.
fn plain_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.contains("://")
        && !path.contains('\\')
        && !Path::new(path).has_root()
        && Path::new(path)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

/// The version of the schema of the rows, when this app reads them.
fn readable(manifest: &Manifest, labels: &Labels) -> Result<usize, AppError> {
    let known = db::schema_version();
    let newer = |found: i64| AppError::IO(IOError::DatabaseNewer { found, known });
    match (manifest.format, manifest.schema, manifest.scope) {
        (format, _, _) if format > WHOLE_FORMAT => Err(newer(i64::from(format))),
        (_, schema, _) if schema > known => Err(newer(schema)),
        // the export of a team, a match or a training
        (format, _, None) if format < WHOLE_FORMAT => Err(AppError::IO(IOError::Msg(
            labels.partial_archive_file.to_string(),
        ))),
        (WHOLE_FORMAT, schema, Some(Scope::Archive)) if schema >= 1 => {
            usize::try_from(schema).map_err(|e| invalid(labels, e))
        }
        (format, schema, _) => Err(invalid(labels, format!("format {format}, schema {schema}"))),
    }
}

/// Every match reads and replays with this version.
fn replays(staging: &mut Connection, language: &Language) -> Result<(), AppError> {
    let tx = staging.transaction().map_err(sqlite)?;
    select(
        &tx,
        "SELECT * FROM matches WHERE deleted = 0 ORDER BY id",
        &[],
    )?
    .iter()
    .try_for_each(|m| staged_replays(&tx, m, language))
}

/// A new archive named `name` (as `local_archives::create`) with what the
/// zip `archive` holds, in the data folder `data_dir` of `store`: see the
/// module. The video files aren't in it.
pub async fn import(
    store: &dyn Store,
    data_dir: &Path,
    archive: &[u8],
    name: &str,
    language: &Language,
) -> Result<LocalArchive, LocalArchiveError> {
    let name = local_archives::trimmed(name)?;
    local_archives::free(store, &name, None).await?;
    let staged = check(archive, language)?;
    import_staged(store, data_dir, &staged, &name).await
}

/// As `import`, with the archive already `check`ed: the file isn't read
/// again, so a name refused can be written again at no cost.
pub async fn import_staged(
    store: &dyn Store,
    data_dir: &Path,
    staged: &Staged,
    name: &str,
) -> Result<LocalArchive, LocalArchiveError> {
    let name = local_archives::trimmed(name)?;
    local_archives::free(store, &name, None).await?;
    remove_stopped(store).await?;
    let id = Uuid::new_v4();
    let folder = layout::archive_folder(&id);
    let part = format!("{folder}{}", layout::ARCHIVE_PART_SUFFIX);
    let built = async {
        build(store, data_dir, &part, staged, &name).await?;
        fs::rename(data_dir.join(&part), data_dir.join(&folder))
            .map_err(|e| AppError::IO(IOError::from(e)))
    }
    .await;
    match built {
        Ok(()) => Ok(LocalArchive {
            id,
            name: Some(name),
        }),
        Err(e) => {
            // what's left, if it can't be removed now, the next import does
            let _ = store.remove_folder(&part).await;
            Err(e.into())
        }
    }
}

/// The files of an archive with what `staged` holds, in `folder`.
async fn build(
    store: &dyn Store,
    data_dir: &Path,
    folder: &str,
    staged: &Staged,
    name: &str,
) -> Result<(), AppError> {
    local_archives::describe(store, folder, name).await?;
    if !staged.preferences.is_empty() {
        let config = layout::child(folder, layout::CONFIG);
        write_json(store, &config, &staged.preferences).await?;
    }
    let database = data_dir.join(folder).join(layout::DATABASE);
    let path = database
        .to_str()
        .ok_or_else(|| AppError::IO(IOError::Msg(format!("path not valid: {database:?}"))))?;
    // the whole database at once, with its schema and its version
    staged
        .db
        .execute("VACUUM INTO ?1", [path])
        .map_err(sqlite)?;
    // on the disk before the archive is listed: it doesn't see to it
    fs::OpenOptions::new()
        .write(true)
        .open(&database)
        .and_then(|file| file.sync_all())
        .map_err(|e| AppError::IO(IOError::from(e)))?;
    // opened as the app will: what can't be fails now
    db::open(&database).map(drop)
}

/// Removes what the imports stopped halfway left.
async fn remove_stopped(store: &dyn Store) -> Result<(), AppError> {
    let stopped = store
        .list(layout::ARCHIVES)
        .await?
        .into_iter()
        .filter_map(|entry| match entry {
            StoreEntry::Folder(name) => name
                .strip_suffix(layout::ARCHIVE_PART_SUFFIX)
                .and_then(|id| Uuid::parse_str(id).ok())
                .map(|_| layout::child(layout::ARCHIVES, &name)),
            StoreEntry::Blob(_) => None,
        });
    for folder in stopped {
        store.remove_folder(&folder).await?;
    }
    Ok(())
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
                "match_videos" | "match_video_files" | "match_video_corrections" => (
                    "match_id IN (SELECT value FROM json_each(?1))".to_string(),
                    of_matches.clone(),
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

/// The video of the matches as another device can read it: the paths of
/// `portable_path`, nothing of an event not exported (the anchor keeps its
/// time).
fn portable<'a>(tables: Vec<(&'a str, Vec<Row>)>, folder: &Path) -> Vec<(&'a str, Vec<Row>)> {
    let events: HashSet<String> = column_of(&tables, "events", "id").into_iter().collect();
    let exported =
        |row: &Row, column| archive::text(row, column).is_some_and(|e| events.contains(e));
    tables
        .into_iter()
        .map(|(table, rows)| {
            let rows = match table {
                "match_videos" => rows
                    .into_iter()
                    .map(|mut row| {
                        if !exported(&row, "anchor_event") {
                            row.insert("anchor_event".into(), Json::Null);
                        }
                        row
                    })
                    .collect(),
                "match_video_files" => {
                    let outside = outside_paths(folder, &rows);
                    rows.into_iter()
                        .map(|mut row| {
                            let stored = archive::text(&row, "path").map(String::from);
                            if let Some(stored) = stored {
                                let name = archive::text(&row, "name");
                                let path = outside
                                    .get(&resolved_path(folder, &stored))
                                    .cloned()
                                    .unwrap_or_else(|| portable_path(folder, &stored, name));
                                row.insert("path".into(), Json::from(path));
                                if row.get("size").is_none_or(Json::is_null)
                                    && let Some(size) = size_on_disk(folder, &stored)
                                {
                                    row.insert("size".into(), Json::from(size));
                                }
                            }
                            row
                        })
                        .collect()
                }
                "match_video_corrections" => rows
                    .into_iter()
                    .filter(|row| exported(row, "event_id"))
                    .collect(),
                _ => rows,
            };
            (table, rows)
        })
        .collect()
}

/// The path of a file of video to export: relative to the folder of the
/// archive when it holds it, with `/` on every system; otherwise only its
/// name (the one kept, or the end of the path), never where it is.
fn portable_path(folder: &Path, stored: &str, name: Option<&str>) -> String {
    let resolved = resolved_path(folder, stored);
    let inside = in_archive(folder, stored)
        .then(|| resolved.strip_prefix(folder).ok())
        .flatten();
    match (inside, name) {
        (Some(inside), _) => inside
            .components()
            .map(Component::as_os_str)
            .map(|part| part.to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
        (None, Some(name)) => path_part(name),
        (None, None) => path_part(&file_name(stored)),
    }
}

/// A name as the last part of a path the import takes (`plain_relative`):
/// no separator, never empty nor a step out. The name kept by the row,
/// the one the file is found again by, stays as it was.
fn path_part(name: &str) -> String {
    let part = name.replace(['/', '\\'], "_");
    match part.as_str() {
        "" | "." | ".." => "video.mp4".to_string(),
        _ => part,
    }
}

/// The size of the file of a saved path, when it's there to read.
fn size_on_disk(folder: &Path, stored: &str) -> Option<u64> {
    (!is_document(stored))
        .then(|| fs::metadata(resolved_path(folder, stored)).ok())
        .flatten()
        .filter(Metadata::is_file)
        .map(|meta| meta.len())
}

/// The paths exported of the files outside the archive, by where they are
/// (resolved): their name (`portable_path`), or a numbered folder
/// (`1/name`, `2/name`) when another file has the same one, so that the
/// two stay two files: another file outside, or one of the archive with
/// that path (still missing since the archive was imported). The name
/// stays the last part; the numbers taken by the archive are skipped.
fn outside_paths(folder: &Path, rows: &[Row]) -> HashMap<PathBuf, String> {
    let files = rows.iter().filter_map(|row| {
        let stored = archive::text(row, "path")?;
        Some((
            stored,
            portable_path(folder, stored, archive::text(row, "name")),
        ))
    });
    let inside: HashSet<String> = files
        .clone()
        .filter(|(stored, _)| in_archive(folder, stored))
        .map(|(_, path)| path)
        .collect();
    // each file once, the first row telling its name, in the order of the rows
    let mut seen = HashSet::new();
    let by_name = files
        .filter(|(stored, _)| !in_archive(folder, stored))
        .map(|(stored, name)| (resolved_path(folder, stored), name))
        .filter(|(file, _)| seen.insert(file.clone()))
        .fold(
            HashMap::<String, Vec<PathBuf>>::new(),
            |mut by_name, (file, name)| {
                by_name.entry(name).or_default().push(file);
                by_name
            },
        );
    by_name
        .into_iter()
        .flat_map(|(name, files)| {
            let alone = files.len() == 1 && !inside.contains(&name);
            let numbered: Vec<String> = (1..)
                .map(|n| format!("{n}/{name}"))
                .filter(|path| !inside.contains(path))
                .take(files.len())
                .collect();
            files
                .into_iter()
                .zip(numbered)
                .map(move |(file, path)| match alone {
                    true => (file, name.clone()),
                    false => (file, path),
                })
                .collect::<Vec<_>>()
        })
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
