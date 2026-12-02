//! The archives of the data beside the default one: listed, created,
//! renamed and deleted.

#[cfg(test)]
mod tests {
    use crate::{
        local_archives::{LocalArchiveError, create, delete, list, rename},
        localization::labels,
        shapes::enums::LanguageEnum,
        storage::{Store, StoreEntry, fs::FsStore, layout},
    };
    use uuid::Uuid;

    fn data() -> (tempfile::TempDir, FsStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = FsStore::new(dir.path());
        (dir, store)
    }

    async fn names(store: &dyn Store) -> Vec<Option<String>> {
        let archives = list(store).await.unwrap();
        archives.into_iter().map(|a| a.name).collect()
    }

    fn named(names: &[&str]) -> Vec<Option<String>> {
        names.iter().map(|n| Some(n.to_string())).collect()
    }

    #[tokio::test]
    async fn the_archives_created_are_listed_by_name() {
        let (dir, store) = data();
        assert!(list(&store).await.unwrap().is_empty());

        create(&store, "  Volley Roma ").await.unwrap();
        let ostia = create(&store, "ostia").await.unwrap();

        assert_eq!(names(&store).await, named(&["ostia", "Volley Roma"]));
        let folder = dir.path().join(".archives").join(ostia.id.to_string());
        assert!(folder.join("archive.json").is_file());
    }

    #[tokio::test]
    async fn the_archives_are_hidden_from_the_root() {
        let (_dir, store) = data();
        create(&store, "Roma").await.unwrap();
        assert_eq!(
            store.list(layout::ROOT).await.unwrap(),
            Vec::<StoreEntry>::new()
        );
    }

    #[tokio::test]
    async fn a_name_is_needed() {
        let (_dir, store) = data();
        assert!(matches!(
            create(&store, "  ").await,
            Err(LocalArchiveError::EmptyName)
        ));
        let roma = create(&store, "Roma").await.unwrap();
        assert!(matches!(
            rename(&store, roma.id, "").await,
            Err(LocalArchiveError::EmptyName)
        ));
        assert_eq!(names(&store).await, named(&["Roma"]));
    }

    #[tokio::test]
    async fn no_two_archives_have_the_same_name() {
        let (_dir, store) = data();
        create(&store, "Roma").await.unwrap();
        let ostia = create(&store, "Ostia").await.unwrap();

        assert!(matches!(
            create(&store, " ROMA ").await,
            Err(LocalArchiveError::NameTaken)
        ));
        assert!(matches!(
            rename(&store, ostia.id, "roma").await,
            Err(LocalArchiveError::NameTaken)
        ));
        // its own name, written otherwise
        rename(&store, ostia.id, "OSTIA").await.unwrap();

        assert_eq!(names(&store).await, named(&["OSTIA", "Roma"]));
    }

    #[tokio::test]
    async fn composed_and_decomposed_names_are_the_same() {
        let (_dir, store) = data();
        create(&store, "Citt\u{e0}").await.unwrap();

        // "a" and the combining grave accent, as macOS file names have it
        assert!(matches!(
            create(&store, "CITTA\u{300}").await,
            Err(LocalArchiveError::NameTaken)
        ));
    }

    #[tokio::test]
    async fn the_name_of_the_default_archive_is_taken_in_every_language() {
        let (_dir, store) = data();
        let roma = create(&store, "Roma").await.unwrap();
        for language in LanguageEnum::ALL {
            let name = labels(language).main_archive.to_uppercase();
            assert!(matches!(
                create(&store, &name).await,
                Err(LocalArchiveError::NameTaken)
            ));
            assert!(matches!(
                rename(&store, roma.id, &name).await,
                Err(LocalArchiveError::NameTaken)
            ));
        }
        assert_eq!(names(&store).await, named(&["Roma"]));
    }

    #[tokio::test]
    async fn renaming_keeps_what_a_newer_version_wrote() {
        let (_dir, store) = data();
        let roma = create(&store, "Roma").await.unwrap();
        let key = layout::archive_descriptor(&roma.id);
        store
            .write(&key, br#"{"name":"Roma","newer":{"id":7}}"#)
            .await
            .unwrap();

        rename(&store, roma.id, " Ostia ").await.unwrap();

        let written: serde_json::Value =
            serde_json::from_slice(&store.read(&key).await.unwrap().unwrap()).unwrap();
        assert_eq!(written["name"], "Ostia");
        assert_eq!(written["newer"]["id"], 7);
    }

    #[tokio::test]
    async fn an_unreadable_name_is_listed_last_and_not_written_over() {
        let (_dir, store) = data();
        let broken = create(&store, "Roma").await.unwrap();
        create(&store, "Ostia").await.unwrap();
        let key = layout::archive_descriptor(&broken.id);
        store.write(&key, b"not json").await.unwrap();

        assert_eq!(names(&store).await, vec![Some("Ostia".to_string()), None]);
        assert!(matches!(
            rename(&store, broken.id, "Anzio").await,
            Err(LocalArchiveError::Storage(_))
        ));
        assert_eq!(store.read(&key).await.unwrap().unwrap(), b"not json");
    }

    #[tokio::test]
    async fn deleting_removes_the_archive_and_all_it_holds() {
        let (dir, store) = data();
        let roma = create(&store, "Roma").await.unwrap();
        let ostia = create(&store, "Ostia").await.unwrap();
        let held = format!("{}/scout4all.db", layout::archive_folder(&roma.id));
        store.write(&held, b"data").await.unwrap();

        delete(&store, roma.id, Some(ostia.id)).await.unwrap();

        assert_eq!(names(&store).await, named(&["Ostia"]));
        let folder = dir.path().join(".archives").join(roma.id.to_string());
        assert!(!folder.exists());
    }

    #[tokio::test]
    async fn the_open_archive_is_not_deleted() {
        let (_dir, store) = data();
        let roma = create(&store, "Roma").await.unwrap();
        assert!(matches!(
            delete(&store, roma.id, Some(roma.id)).await,
            Err(LocalArchiveError::Open)
        ));
        assert_eq!(names(&store).await, named(&["Roma"]));
    }

    #[tokio::test]
    async fn an_archive_that_is_not_there_is_an_error() {
        let (_dir, store) = data();
        let missing = Uuid::new_v4();
        assert!(matches!(
            rename(&store, missing, "Roma").await,
            Err(LocalArchiveError::NotFound)
        ));
        assert!(matches!(
            delete(&store, missing, None).await,
            Err(LocalArchiveError::NotFound)
        ));
        assert!(list(&store).await.unwrap().is_empty());
    }
}
