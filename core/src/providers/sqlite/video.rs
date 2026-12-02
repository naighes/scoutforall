//! The profiles of the videos of the matches in the database (TODO/001,
//! step 15): `match_videos`, `match_video_files`,
//! `match_video_corrections`, turned into the profile of today by
//! `VideoRows`, from A's side.
//!
//! - The video is of this device (its files are paths of this computer):
//!   the profile is replaced as a whole when saved, as the roster of a
//!   match, never synced, and exported only with a whole archive, its
//!   paths rewritten (`whole_archive`).
//! - Its events are referred to by their ids: an event corrected in its
//!   row (`SetWriter::update`) keeps its correction; an event undone, or
//!   of a set removed, no longer has one (with the files, the same index
//!   pointed to the event after it).
//! - A removed match, or one of another team A, has no video to read or
//!   save.

use crate::{
    domain::{
        MatchVideo, MatchVideoFile, VideoAnchor, VideoCorrection,
        adapters::{EventRefs, VideoRows},
        sql::Sql,
    },
    errors::{AppError, IOError},
    providers::sqlite::{Database, matches::match_uuid, not_found, rows::set_rows, sqlite},
    video::{PendingIdentity, Repoint, StoredProfile, VideoProfile, VideoProfiles, VideoUse},
    video_copy::Content,
};
use async_trait::async_trait;
use chrono::{DateTime, FixedOffset, Utc};
use rusqlite::{OptionalExtension, Transaction, params};
use std::collections::HashMap;
use uuid::Uuid;

pub struct SqliteVideoProfiles(pub Database);

#[async_trait]
impl VideoProfiles for SqliteVideoProfiles {
    async fn read(&self, team_id: &Uuid, match_id: &str) -> Result<StoredProfile, AppError> {
        self.0.read(|tx| {
            let id = match_of(tx, team_id, match_id)?;
            let events = EventRefs::of(&set_rows(tx, id)?);
            Ok(match video_rows(tx, id)? {
                Some(rows) => StoredProfile::Profile(rows.profile(&events)),
                None => StoredProfile::Missing,
            })
        })
    }

    async fn uses(&self) -> Result<Vec<VideoUse>, AppError> {
        self.0.read(|tx| {
            tx.prepare(
                "SELECT m.id, a.name, coalesce(b.name, m.team_b_name, ''), m.start, f.path, f.name, f.size
                 FROM match_video_files f
                 JOIN matches m ON m.id = f.match_id
                 JOIN teams a ON a.id = m.team_a
                 LEFT JOIN teams b ON b.id = m.team_b
                 WHERE m.deleted = 0
                 ORDER BY julianday(m.start), m.id, f.position",
            )
            .and_then(|mut statement| {
                statement
                    .query_map([], |r| {
                        Ok(VideoUse {
                            match_id: r.get::<_, Sql<Uuid>>(0)?.0,
                            team: r.get(1)?,
                            opponent: r.get(2)?,
                            start: r.get::<_, Sql<DateTime<FixedOffset>>>(3)?.0,
                            path: r.get(4)?,
                            name: r.get(5)?,
                            size: r
                                .get::<_, Option<i64>>(6)?
                                .and_then(|s| u64::try_from(s).ok()),
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()
            })
            .map_err(sqlite)
        })
    }

    async fn repoint_all(&self, all: &[Repoint]) -> Result<(), AppError> {
        self.0.write(|tx| {
            all.iter().try_for_each(|one| {
                one.from.iter().try_for_each(|path| {
                    tx.execute(
                        "UPDATE match_video_files SET path = ?2, name = coalesce(name, ?3),
                         size = coalesce(size, ?4) WHERE path = ?1",
                        params![
                            path,
                            one.to,
                            one.name,
                            one.size.and_then(|s| i64::try_from(s).ok())
                        ],
                    )
                    .map(|_| ())
                    .map_err(sqlite)
                })?;
                one.content.as_ref().map_or(Ok(()), |content| {
                    fill_identity(tx, &one.to, content).map(drop)
                })
            })
        })
    }

    async fn pending_identities(&self) -> Result<Vec<PendingIdentity>, AppError> {
        self.0.read(|tx| {
            tx.prepare(
                "SELECT f.path, max(f.size)
                 FROM match_video_files f
                 JOIN matches m ON m.id = f.match_id
                 WHERE m.deleted = 0
                 GROUP BY f.path
                 HAVING max(f.sha256) IS NULL
                 ORDER BY min(julianday(m.start)), f.path",
            )
            .and_then(|mut statement| {
                statement
                    .query_map([], |r| {
                        Ok(PendingIdentity {
                            path: r.get(0)?,
                            size: r
                                .get::<_, Option<i64>>(1)?
                                .and_then(|s| u64::try_from(s).ok()),
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()
            })
            .map_err(sqlite)
        })
    }

    async fn identify(&self, paths: &[String], content: &Content) -> Result<usize, AppError> {
        self.0.write(|tx| {
            paths.iter().try_fold(0, |written, path| {
                fill_identity(tx, path, content).map(|n| written + n)
            })
        })
    }

    async fn write(
        &self,
        team_id: &Uuid,
        match_id: &str,
        profile: &VideoProfile,
    ) -> Result<(), AppError> {
        self.0.write(|tx| {
            let id = match_of(tx, team_id, match_id)?;
            let events = EventRefs::of(&set_rows(tx, id)?);
            write_video(tx, &VideoRows::of(profile, id, &events)?)
        })
    }
}

/// The id of the match of team A `team_id`, not removed.
fn match_of(tx: &Transaction, team_id: &Uuid, match_id: &str) -> Result<Uuid, AppError> {
    let id = match_uuid(match_id)?;
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM matches WHERE id = ?1 AND team_a = ?2 AND deleted = 0)",
        params![Sql(id), Sql(*team_id)],
        |row| row.get::<_, bool>(0),
    )
    .map_err(sqlite)
    .and_then(|found| match found {
        true => Ok(id),
        false => Err(not_found(&format!("match {match_id} of team {team_id}"))),
    })
}

/// The video of the match, if any: the files in their order, the
/// corrections in the order of the ids of their events.
pub(crate) fn video_rows(tx: &Transaction, match_id: Uuid) -> Result<Option<VideoRows>, AppError> {
    type AnchorColumns = (Option<Sql<DateTime<Utc>>>, Option<i64>, Option<Sql<Uuid>>);
    let anchor: Option<AnchorColumns> = tx
        .query_row(
            "SELECT anchor_at, anchor_offset_ms, anchor_event FROM match_videos
             WHERE match_id = ?1",
            [Sql(match_id)],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(sqlite)?;
    let Some(anchor) = anchor else {
        return Ok(None);
    };
    let anchor = match anchor {
        (Some(at), Some(offset_ms), event) => Some(VideoAnchor {
            at: at.0,
            offset_ms,
            event: event.map(|e| e.0),
        }),
        (None, None, None) => None,
        (at, offset, event) => {
            return Err(AppError::IO(IOError::Msg(format!(
                "video of match {match_id}: anchor not valid: {:?}, {offset:?}, {:?}",
                at.map(|a| a.0),
                event.map(|e| e.0)
            ))));
        }
    };
    let files = tx
        .prepare(
            "SELECT position, path, name, start, size, sha256 FROM match_video_files
             WHERE match_id = ?1 ORDER BY position",
        )
        .and_then(|mut statement| {
            statement
                .query_map([Sql(match_id)], |r| {
                    Ok(MatchVideoFile {
                        match_id,
                        position: r.get(0)?,
                        path: r.get(1)?,
                        name: r.get(2)?,
                        start: r
                            .get::<_, Option<Sql<DateTime<FixedOffset>>>>(3)?
                            .map(|s| s.0),
                        size: r
                            .get::<_, Option<i64>>(4)?
                            .and_then(|s| u64::try_from(s).ok()),
                        sha256: r.get(5)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(sqlite)?;
    let corrections = tx
        .prepare(
            "SELECT event_id, by_ms FROM match_video_corrections
             WHERE match_id = ?1 ORDER BY event_id",
        )
        .and_then(|mut statement| {
            statement
                .query_map([Sql(match_id)], |r| {
                    Ok(VideoCorrection {
                        match_id,
                        event_id: r.get::<_, Sql<Uuid>>(0)?.0,
                        by_ms: r.get(1)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(sqlite)?;
    Ok(Some(VideoRows {
        row: MatchVideo { match_id, anchor },
        files,
        corrections,
    }))
}

/// No video for the match: of this device, it goes with the match.
pub(crate) fn forget_video(tx: &Transaction, match_id: Uuid) -> Result<(), AppError> {
    let id = Sql(match_id);
    tx.execute(
        "DELETE FROM match_video_corrections WHERE match_id = ?1",
        [id],
    )
    .and_then(|_| tx.execute("DELETE FROM match_video_files WHERE match_id = ?1", [id]))
    .and_then(|_| tx.execute("DELETE FROM match_videos WHERE match_id = ?1", [id]))
    .map(|_| ())
    .map_err(sqlite)
}

/// What the files saved as `path` are, for the ones that don't know it: a
/// file of another size or with another digest is another file, left as it
/// is. How many rows learned something.
fn fill_identity(tx: &Transaction, path: &str, content: &Content) -> Result<usize, AppError> {
    let size =
        i64::try_from(content.size).map_err(|e| AppError::IO(IOError::Msg(e.to_string())))?;
    tx.execute(
        "UPDATE match_video_files SET size = coalesce(size, ?2), sha256 = coalesce(sha256, ?3)
         WHERE path = ?1 AND (size IS NULL OR size = ?2) AND (sha256 IS NULL OR sha256 = ?3)
           AND (size IS NULL OR sha256 IS NULL)",
        params![path, size, content.digest],
    )
    .map_err(sqlite)
}

/// What the database knows of the files by their paths, in the whole
/// archive: the same file can be in other matches.
fn identities(
    tx: &Transaction,
) -> Result<HashMap<String, (Option<u64>, Option<String>)>, AppError> {
    tx.prepare(
        "SELECT path, max(size), max(sha256) FROM match_video_files
         WHERE size IS NOT NULL OR sha256 IS NOT NULL GROUP BY path",
    )
    .and_then(|mut statement| {
        statement
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    (
                        r.get::<_, Option<i64>>(1)?
                            .and_then(|s| u64::try_from(s).ok()),
                        r.get::<_, Option<String>>(2)?,
                    ),
                ))
            })?
            .collect::<Result<HashMap<_, _>, _>>()
    })
    .map_err(sqlite)
}

/// The file with what the database already knows of it, which a profile
/// read before may not have (the screen open while the identity was
/// found): what it says counts; the SHA-256 of a file of another size is
/// not its own.
fn identified(
    file: &MatchVideoFile,
    known: &HashMap<String, (Option<u64>, Option<String>)>,
) -> MatchVideoFile {
    let (size, sha256) = known.get(&file.path).cloned().unwrap_or_default();
    let same = match (file.size, size) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    };
    MatchVideoFile {
        size: file.size.or(size),
        sha256: file.sha256.clone().or(sha256.filter(|_| same)),
        ..file.clone()
    }
}

/// The video of the match, in place of the one it had.
pub(crate) fn write_video(tx: &Transaction, video: &VideoRows) -> Result<(), AppError> {
    let id = Sql(video.row.match_id);
    let known = identities(tx)?;
    tx.execute(
        "DELETE FROM match_video_corrections WHERE match_id = ?1",
        [id],
    )
    .and_then(|_| tx.execute("DELETE FROM match_video_files WHERE match_id = ?1", [id]))
    .map_err(sqlite)?;
    let anchor = video.row.anchor;
    tx.execute(
        "INSERT INTO match_videos (match_id, anchor_at, anchor_offset_ms, anchor_event)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (match_id) DO UPDATE SET anchor_at = excluded.anchor_at,
             anchor_offset_ms = excluded.anchor_offset_ms,
             anchor_event = excluded.anchor_event",
        params![
            id,
            anchor.map(|a| Sql(a.at)),
            anchor.map(|a| a.offset_ms),
            anchor.and_then(|a| a.event).map(Sql),
        ],
    )
    .map_err(sqlite)?;
    video
        .files
        .iter()
        .map(|f| identified(f, &known))
        .try_for_each(|f| {
            tx.execute(
            "INSERT INTO match_video_files (match_id, position, path, name, start, size, sha256)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                id,
                f.position,
                f.path,
                f.name,
                f.start.map(Sql),
                f.size.and_then(|s| i64::try_from(s).ok()),
                f.sha256
            ],
        )
        .map(|_| ())
        .map_err(sqlite)
        })?;
    video.corrections.iter().try_for_each(|c| {
        tx.execute(
            "INSERT INTO match_video_corrections (match_id, event_id, by_ms)
             VALUES (?1, ?2, ?3)",
            params![id, Sql(c.event_id), c.by_ms],
        )
        .map(|_| ())
        .map_err(sqlite)
    })
}
