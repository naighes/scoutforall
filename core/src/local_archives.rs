//! The archives of the data (TODO/000): the default one is the data folder
//! itself, the others are folders of its own, totally separate, under
//! `.archives/<id>/` (hidden: the versions before this one skip it). What
//! tells them apart is in `archive.json`, read without opening their
//! database.
//!
//! The default archive has no id, no descriptor and a name of the app's:
//! it can't be renamed nor deleted from here.

use crate::{
    errors::{AppError, IOError},
    storage::{Store, StoreEntry, layout, write_json},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// An archive beside the default one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalArchive {
    pub id: Uuid,
    /// `None` when its descriptor is missing or can't be read: listed all
    /// the same, its data are there.
    pub name: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum LocalArchiveError {
    #[error("an archive needs a name")]
    EmptyName,
    #[error("no such archive")]
    NotFound,
    #[error("the open archive can't be deleted")]
    Open,
    #[error(transparent)]
    Storage(#[from] AppError),
}

/// `archive.json`: the fields of a newer version are kept as they are.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Descriptor {
    name: String,
    #[serde(flatten)]
    others: serde_json::Map<String, serde_json::Value>,
}

/// The archives by name, then the ones whose name can't be read.
pub async fn list(store: &dyn Store) -> Result<Vec<LocalArchive>, AppError> {
    let ids = store
        .list(layout::ARCHIVES)
        .await?
        .into_iter()
        .filter_map(|entry| match entry {
            StoreEntry::Folder(name) => Uuid::parse_str(&name).ok(),
            StoreEntry::Blob(_) => None,
        });
    let mut archives = Vec::new();
    for id in ids {
        let name = descriptor(store, &id).await.ok().flatten().map(|d| d.name);
        archives.push(LocalArchive { id, name });
    }
    archives.sort_by_cached_key(|a| {
        (
            a.name.is_none(),
            a.name.as_deref().map(str::to_lowercase),
            a.id,
        )
    });
    Ok(archives)
}

/// A new empty archive.
pub async fn create(store: &dyn Store, name: &str) -> Result<LocalArchive, LocalArchiveError> {
    let name = trimmed(name)?;
    let id = Uuid::new_v4();
    write(
        store,
        &id,
        Descriptor {
            name: name.clone(),
            ..Descriptor::default()
        },
    )
    .await?;
    Ok(LocalArchive {
        id,
        name: Some(name),
    })
}

/// A descriptor that can't be read isn't written over.
pub async fn rename(store: &dyn Store, id: Uuid, name: &str) -> Result<(), LocalArchiveError> {
    let name = trimmed(name)?;
    existing(store, &id).await?;
    let kept = descriptor(store, &id).await?.unwrap_or_default();
    write(store, &id, Descriptor { name, ..kept }).await?;
    Ok(())
}

/// Removes the archive and all it holds, for good; `open` is the one the
/// app is working on.
pub async fn delete(
    store: &dyn Store,
    id: Uuid,
    open: Option<Uuid>,
) -> Result<(), LocalArchiveError> {
    match open == Some(id) {
        true => Err(LocalArchiveError::Open),
        false => {
            existing(store, &id).await?;
            store.remove_folder(&layout::archive_folder(&id)).await?;
            Ok(())
        }
    }
}

fn trimmed(name: &str) -> Result<String, LocalArchiveError> {
    match name.trim() {
        "" => Err(LocalArchiveError::EmptyName),
        name => Ok(name.to_string()),
    }
}

async fn existing(store: &dyn Store, id: &Uuid) -> Result<(), LocalArchiveError> {
    match store.exists(&layout::archive_folder(id)).await? {
        true => Ok(()),
        false => Err(LocalArchiveError::NotFound),
    }
}

async fn descriptor(store: &dyn Store, id: &Uuid) -> Result<Option<Descriptor>, AppError> {
    store
        .read(&layout::archive_descriptor(id))
        .await?
        .map(|bytes| serde_json::from_slice(&bytes).map_err(|e| AppError::IO(IOError::from(e))))
        .transpose()
}

async fn write(store: &dyn Store, id: &Uuid, descriptor: Descriptor) -> Result<(), AppError> {
    write_json(store, &layout::archive_descriptor(id), &descriptor).await
}
