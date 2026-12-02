//! The archives of the data (TODO/000): the default one is the data folder
//! itself, the others are folders of its own, totally separate, under
//! `.archives/<id>/` (hidden: the versions before this one skip it). What
//! tells them apart is in `archive.json`, read without opening their
//! database.
//!
//! The default archive has no id, no descriptor and a name of the app's:
//! it can't be renamed nor deleted from here.
//!
//! No two archives have the same name, whatever the case: the one of the
//! default archive is taken too, in every language of the app.

use crate::{
    errors::{AppError, IOError},
    localization::{Labels, labels},
    shapes::enums::LanguageEnum,
    storage::{Store, StoreEntry, layout, write_json},
};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;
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
    #[error("another archive has that name")]
    NameTaken,
    #[error("no such archive")]
    NotFound,
    #[error("the open archive can't be deleted")]
    Open,
    #[error(transparent)]
    Storage(#[from] AppError),
}

impl LocalArchiveError {
    pub fn message(&self, labels: &Labels) -> String {
        match self {
            Self::EmptyName => labels.name_cannot_be_empty.to_string(),
            Self::NameTaken => labels.archive_name_taken.to_string(),
            Self::NotFound => labels.archive_not_found.to_string(),
            Self::Open => labels.archive_is_open.to_string(),
            Self::Storage(e) => e.message(labels),
        }
    }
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
    free(store, &name, None).await?;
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
    free(store, &name, Some(id)).await?;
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

pub(crate) fn trimmed(name: &str) -> Result<String, LocalArchiveError> {
    match name.trim() {
        "" => Err(LocalArchiveError::EmptyName),
        name => Ok(name.to_string()),
    }
}

/// `name` as compared: composed (NFC, so "à" and "a" + accent are the
/// same), then lowercase.
fn folded(name: &str) -> String {
    name.nfc().collect::<String>().to_lowercase()
}

/// An error when `name` is the one of the default archive or of an archive
/// other than `own`.
pub(crate) async fn free(
    store: &dyn Store,
    name: &str,
    own: Option<Uuid>,
) -> Result<(), LocalArchiveError> {
    let wanted = folded(name);
    let same = |other: &str| folded(other.trim()) == wanted;
    let default = LanguageEnum::ALL
        .into_iter()
        .any(|language| same(labels(language).main_archive));
    let taken = default
        || list(store)
            .await?
            .iter()
            .any(|a| Some(a.id) != own && a.name.as_deref().is_some_and(same));
    match taken {
        true => Err(LocalArchiveError::NameTaken),
        false => Ok(()),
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

/// The descriptor of an archive being made in `folder`, not yet listed.
pub(crate) async fn describe(store: &dyn Store, folder: &str, name: &str) -> Result<(), AppError> {
    let descriptor = Descriptor {
        name: name.to_string(),
        ..Descriptor::default()
    };
    write_json(
        store,
        &layout::child(folder, layout::ARCHIVE_DESCRIPTOR),
        &descriptor,
    )
    .await
}

async fn write(store: &dyn Store, id: &Uuid, descriptor: Descriptor) -> Result<(), AppError> {
    write_json(store, &layout::archive_descriptor(id), &descriptor).await
}
