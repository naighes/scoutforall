//! The export of a whole archive (TODO/000): all it holds, apart from what
//! was removed and what is of this device. Importing it makes a new
//! archive.

use crate::{
    errors::AppError,
    providers::sqlite::{Database, sqlite},
    video::in_archive,
};
use rusqlite::Connection;
use std::path::Path;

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
