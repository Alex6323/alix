use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::{
    deck::{Deck, DeckError},
    store::{self, Store, StoreError},
};

#[derive(Debug, Error)]
pub enum StateError {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(transparent)]
    Deck(#[from] DeckError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("{path}: deck is not initialized")]
    MissingDeckId { path: PathBuf },
    #[error("{path}: expected a progress document or directory")]
    InvalidStorePath { path: PathBuf },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserFiles {
    root: PathBuf,
}

impl UserFiles {
    pub fn new(root: impl AsRef<Path>) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn progress(&self) -> PathBuf {
        self.private_root().join("progress")
    }

    pub fn progress_for(&self, deck_id: &str) -> PathBuf {
        self.progress().join(format!("{deck_id}.json"))
    }

    pub fn exam_ideas_for(&self, deck_id: &str) -> PathBuf {
        self.private_root()
            .join("exam")
            .join(format!("{deck_id}.json"))
    }

    pub fn exam_prepared_for(&self, deck_id: &str) -> PathBuf {
        self.private_root()
            .join("exam")
            .join(format!("{deck_id}.prepared.json"))
    }

    pub fn exam_dir(&self) -> PathBuf {
        self.private_root().join("exam")
    }

    pub fn exam_carried_for(&self, deck_id: &str) -> PathBuf {
        self.exam_dir()
            .join(crate::exam_carried::held_file_name(deck_id))
    }

    pub fn exam_kept(&self) -> PathBuf {
        self.private_root().join("exam").join("remote.json")
    }

    pub fn recent(&self) -> PathBuf {
        self.private_root().join("recent.json")
    }

    pub fn local_manifest(&self) -> PathBuf {
        self.root.join(crate::config::LOCAL_MANIFEST)
    }

    pub fn private_root(&self) -> PathBuf {
        self.root
            .join(crate::workspace::PRIVATE_PATTERNS[0].trim_end_matches('/'))
    }
}

pub fn deck_id_from_document(path: &Path) -> Option<&str> {
    path.file_name()?
        .to_str()?
        .strip_suffix(".json")
        .filter(|id| !id.is_empty())
}

pub fn open_store(deck_path: &Path, user_root: &Path) -> Result<Store, StateError> {
    let (files, deck, deck_id) = prepare(deck_path, user_root)?;
    Ok(open_deck_store(&files, &deck_id, &deck.subject)?)
}

pub fn open_deck_store(
    files: &UserFiles,
    deck_id: &str,
    subject: &str,
) -> Result<Store, StoreError> {
    let mut store = Store::open_deck(files.progress_for(deck_id), deck_id, subject)?;
    store.device = store::device_label();
    Ok(store)
}

pub fn open_stores(deck_paths: &[PathBuf], user_root: &Path) -> Result<Store, StateError> {
    if let [deck_path] = deck_paths {
        return open_store(deck_path, user_root);
    }
    let decks = deck_paths
        .iter()
        .map(Deck::load)
        .collect::<Result<Vec<_>, _>>()?;
    let mut store = Store::open_for_decks(UserFiles::new(user_root).progress(), &decks)?;
    store.device = store::device_label();
    Ok(store)
}

pub fn open_aggregate_store(user_root: &Path) -> Result<Store, StateError> {
    let mut store = Store::open(UserFiles::new(user_root).progress())?;
    store.device = store::device_label();
    Ok(store)
}

/// The viewing-side open (listings, the server boot): per-document read
/// granularity, failed deck ids collected into the store instead of failing
/// it (see Store::open_aggregate_tolerant).
pub fn open_aggregate_store_tolerant(user_root: &Path) -> Result<Store, StateError> {
    let mut store = Store::open_aggregate_tolerant(UserFiles::new(user_root).progress())?;
    store.device = store::device_label();
    Ok(store)
}

pub fn prepare(
    deck_path: &Path,
    user_root: &Path,
) -> Result<(UserFiles, Deck, String), StateError> {
    let deck = Deck::load(deck_path)?;
    let deck_id = require_deck_id(&deck, deck_path)?.to_string();
    Ok((UserFiles::new(user_root), deck, deck_id))
}

pub fn retire_replaced_progress(store_path: &Path, deck_id: &str) -> Result<bool, StateError> {
    let progress = progress_document_for(store_path, deck_id)?;
    match std::fs::metadata(&progress) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Ok(true),
        Err(source) if store::is_absence(&source) => return Ok(true),
        Err(source) => {
            return Err(StateError::Io {
                path: progress,
                source,
            });
        }
    }
    let (_, _, data) = store::read_deck_data(&progress, deck_id, None)?;
    if !data.cards.is_empty() || !data.deck.is_empty() {
        return Ok(false);
    }
    std::fs::remove_file(&progress).map_err(|source| StateError::Io {
        path: progress,
        source,
    })?;
    Ok(true)
}

fn require_deck_id<'a>(deck: &'a Deck, path: &Path) -> Result<&'a str, StateError> {
    deck.deck_token
        .as_deref()
        .ok_or_else(|| StateError::MissingDeckId {
            path: path.to_path_buf(),
        })
}

pub(crate) fn progress_document_for(
    store_path: &Path,
    deck_id: &str,
) -> Result<PathBuf, StateError> {
    let progress = if store_path
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name == "progress")
        && store_path
            .extension()
            .is_some_and(|extension| extension == "json")
    {
        store_path
            .parent()
            .ok_or_else(|| StateError::InvalidStorePath {
                path: store_path.to_path_buf(),
            })?
    } else if store_path
        .file_name()
        .is_some_and(|name| name == "progress")
    {
        store_path
    } else {
        return Err(StateError::InvalidStorePath {
            path: store_path.to_path_buf(),
        });
    };
    if !progress
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name == ".alix")
    {
        return Err(StateError::InvalidStorePath {
            path: store_path.to_path_buf(),
        });
    }
    Ok(progress.join(format!("{deck_id}.json")))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn deck(path: &Path, deck_id: &str, card_id: &str) {
        std::fs::write(
            path,
            format!(
                "---\nformat-version: 1\nid: \"deck-{deck_id}\"\n---\n## question\nanswer\n<!-- id: card-{card_id} -->\n"
            ),
        )
        .unwrap();
    }

    #[test]
    fn user_files_address_private_documents() {
        let files = UserFiles::new("/data/alix");
        assert_eq!(
            Path::new("/data/alix/.alix/progress/deck1.json"),
            files.progress_for("deck1")
        );
        assert_eq!(Path::new("/data/alix/.alix/recent.json"), files.recent());
        assert_eq!(
            Path::new("/data/alix/alix.local.toml"),
            files.local_manifest()
        );
    }

    #[test]
    fn document_file_names_round_trip_deck_ids() {
        assert_eq!(
            Some("01abc"),
            deck_id_from_document(Path::new("/decks/progress/01abc.json"))
        );
        assert_eq!(
            None,
            deck_id_from_document(Path::new("/decks/progress/.json"))
        );
        assert_eq!(
            None,
            deck_id_from_document(Path::new("/decks/progress/01abc"))
        );
    }

    #[test]
    fn saving_a_deck_creates_only_its_progress_document() {
        let dir = tempfile::tempdir().unwrap();
        let deck_path = dir.path().join("deck.md");
        deck(&deck_path, "deck1", "card1");

        let mut store = open_store(&deck_path, dir.path()).unwrap();
        store.get_or_insert("card-card1");
        store.save().unwrap();

        assert_eq!(
            dir.path().join(".alix/progress/deck-deck1.json"),
            store.path().to_path_buf()
        );
        assert!(dir.path().join(".alix/progress/deck-deck1.json").is_file());
        assert_eq!(
            vec![dir.path().join(".alix"), dir.path().join("deck.md")],
            {
                let mut entries = std::fs::read_dir(dir.path())
                    .unwrap()
                    .map(|entry| entry.unwrap().path())
                    .collect::<Vec<_>>();
                entries.sort();
                entries
            }
        );
    }

    #[test]
    fn renaming_a_deck_keeps_its_identity_derived_progress_document() {
        let dir = tempfile::tempdir().unwrap();
        let old_path = dir.path().join("old.md");
        let new_path = dir.path().join("new.md");
        deck(&old_path, "deck1", "card1");
        let mut store = open_store(&old_path, dir.path()).unwrap();
        store.get_or_insert("card-card1");
        store.set_deck_passed("deck-deck1", 1, &crate::store::ExamStamp::default());
        store.save().unwrap();
        std::fs::rename(&old_path, &new_path).unwrap();

        let renamed = open_store(&new_path, dir.path()).unwrap();

        assert_eq!(
            dir.path().join(".alix/progress/deck-deck1.json"),
            renamed.path()
        );
        assert!(renamed.get("card-card1").is_some());
        assert!(renamed.deck_passed("deck-deck1"));
    }

    #[test]
    fn aggregate_open_finds_deck_level_state_by_deck_id_after_a_rename() {
        // The prior bug: doctor/`reset --orphans` scan through
        // `open_aggregate_store`, which (unlike `open_store`) passes no
        // `current_subject` hint, so a subject-keyed rebind never fires
        // there. Deck-level state and orphan detection must key off the
        // stable deck id, never off the filename, or a plain rename
        // orphans the deck's mastery/badge/last-depth state.
        let dir = tempfile::tempdir().unwrap();
        let old_path = dir.path().join("old.md");
        deck(&old_path, "deck1", "card1");
        let mut store = open_store(&old_path, dir.path()).unwrap();
        store.set_deck_passed("deck-deck1", 1, &crate::store::ExamStamp::default());
        store.set_last_launch("deck-deck1", crate::depth::Launch::Recall);
        store.save().unwrap();

        let new_path = dir.path().join("new.md");
        std::fs::rename(&old_path, &new_path).unwrap();

        let aggregate = open_aggregate_store(dir.path()).unwrap();
        assert!(
            aggregate.deck_passed("deck-deck1"),
            "deck-level state must survive a rename, found by the deck id"
        );
        assert_eq!(
            Some(crate::depth::Launch::Recall),
            aggregate.last_launch("deck-deck1"),
            "last-launch state must survive a rename, found by the deck id"
        );

        let known_deck_ids: HashSet<String> = std::iter::once("deck-deck1".to_string()).collect();
        let orphans = aggregate.orphans(
            &HashSet::new(),
            &known_deck_ids,
            &std::collections::HashMap::new(),
        );
        assert!(
            orphans.decks.is_empty(),
            "a renamed-but-still-known deck must not report as an orphan: {orphans:?}"
        );
    }

    #[test]
    fn aggregate_progress_saves_only_the_changed_owning_document() {
        let dir = tempfile::tempdir().unwrap();
        let first_path = dir.path().join("first.md");
        let second_path = dir.path().join("second.md");
        deck(&first_path, "deck1", "card1");
        deck(&second_path, "deck2", "card2");
        let paths = [first_path, second_path];
        let mut aggregate = open_stores(&paths, dir.path()).unwrap();
        aggregate.get_or_insert("card-card1");
        aggregate.get_or_insert("card-card2");
        aggregate.save().unwrap();
        let first = dir.path().join(".alix/progress/deck-deck1.json");
        let second = dir.path().join(".alix/progress/deck-deck2.json");
        let second_before = std::fs::read(&second).unwrap();

        aggregate.remove("card-card1");
        aggregate.save().unwrap();

        assert_ne!(std::fs::read(first).unwrap(), second_before);
        assert_eq!(std::fs::read(second).unwrap(), second_before);
    }

    #[test]
    fn a_corrupt_sibling_document_never_blocks_opening_for_other_decks() {
        let dir = tempfile::tempdir().unwrap();
        let first_path = dir.path().join("first.md");
        let second_path = dir.path().join("second.md");
        deck(&first_path, "deck1", "card1");
        deck(&second_path, "deck2", "card2");
        let paths = [first_path, second_path];
        let mut aggregate = open_stores(&paths, dir.path()).unwrap();
        aggregate.get_or_insert("card-card1");
        aggregate.save().unwrap();
        std::fs::write(
            dir.path().join(".alix/progress/deck-other.json"),
            "{ corrupt",
        )
        .unwrap();

        let reopened = open_stores(&paths, dir.path()).unwrap();
        assert!(
            reopened.get("card-card1").is_some(),
            "the expected decks' progress must survive a damaged sibling"
        );
        assert!(
            reopened.progress_error("deck-other"),
            "the skipped sibling must be reported, not silently absent"
        );
        assert!(!reopened.progress_error("deck-deck1"));
    }

    #[test]
    fn tolerance_never_extends_to_the_decks_the_open_is_for() {
        let dir = tempfile::tempdir().unwrap();
        let first_path = dir.path().join("first.md");
        let second_path = dir.path().join("second.md");
        deck(&first_path, "deck1", "card1");
        deck(&second_path, "deck2", "card2");
        let paths = [first_path, second_path];
        let mut aggregate = open_stores(&paths, dir.path()).unwrap();
        aggregate.get_or_insert("card-card1");
        aggregate.save().unwrap();
        std::fs::write(
            dir.path().join(".alix/progress/deck-deck1.json"),
            "{ corrupt",
        )
        .unwrap();

        let error = match open_stores(&paths, dir.path()) {
            Ok(_) => panic!("an expected deck's own corrupt document must fail the open"),
            Err(error) => error,
        };
        match error {
            StateError::Store(crate::store::StoreError::Format { path, .. }) => {
                assert!(path.ends_with("deck-deck1.json"), "{}", path.display());
            }
            other => panic!("expected a Format error naming the document, got {other:?}"),
        }
    }

    #[test]
    fn a_deck_without_an_identity_cannot_create_state() {
        let dir = tempfile::tempdir().unwrap();
        let deck_path = dir.path().join("deck.md");
        std::fs::write(&deck_path, "## question\nanswer\n").unwrap();

        let error = match open_store(&deck_path, dir.path()) {
            Ok(_) => panic!("an uninitialized deck opened state"),
            Err(error) => error,
        };

        assert!(matches!(error, StateError::MissingDeckId { .. }));
        assert!(!dir.path().join(".alix").exists());
    }

    #[test]
    fn progress_with_any_single_kind_of_state_is_never_retired() {
        let filled = [
            ("cards", r#""cards":{"card-r1":{}}"#),
            ("deck", r#""cards":{},"deck":{"last_launch":"recall"}"#),
        ];
        for (kind, body) in filled {
            let dir = tempfile::tempdir().unwrap();
            let progress = dir.path().join(".alix/progress");
            std::fs::create_dir_all(&progress).unwrap();
            let doc = progress.join("deck-r.json");
            std::fs::write(
                &doc,
                format!(
                    r#"{{"version":1,"deck_id":"deck-r","subject":"r.md","revision":1,{body}}}"#
                ),
            )
            .unwrap();
            let retired = retire_replaced_progress(&doc, "deck-r").unwrap();
            assert!(!retired, "{kind}-bearing progress must be kept");
            assert!(doc.is_file(), "{kind}: the document must stay in place");
        }
    }

    #[cfg(unix)]
    #[test]
    fn progress_whose_lookup_fails_is_an_error_and_is_not_reported_retired() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let progress = dir.path().join(".alix/progress");
        std::fs::create_dir_all(&progress).unwrap();
        let doc = progress.join("deck-r.json");
        std::fs::write(
            &doc,
            r#"{"version":1,"deck_id":"deck-r","subject":"r.md","revision":1,"cards":{"card-r1":{}}}"#,
        )
        .unwrap();
        let permissions = std::fs::metadata(&progress).unwrap().permissions();
        std::fs::set_permissions(&progress, std::fs::Permissions::from_mode(0o600)).unwrap();
        let denied = doc.try_exists().is_err();
        let retired = retire_replaced_progress(&doc, "deck-r");
        std::fs::set_permissions(&progress, permissions).unwrap();
        if !denied {
            eprintln!("skipped: the runner can search the folder");
            return;
        }
        assert!(
            matches!(retired, Err(StateError::Io { .. })) && doc.is_file(),
            "a denied lookup: {retired:?}, document kept: {}",
            doc.is_file()
        );
    }

    #[test]
    fn progress_document_files_require_both_the_progress_parent_and_json_extension() {
        let root = Path::new("/decks/.alix");
        assert_eq!(
            root.join("progress/deck-next.json"),
            progress_document_for(&root.join("progress/deck-current.json"), "deck-next").unwrap()
        );
        assert_eq!(
            root.join("progress/deck-next.json"),
            progress_document_for(&root.join("progress"), "deck-next").unwrap()
        );
        assert!(matches!(
            progress_document_for(&root.join("progress/deck-current.txt"), "deck-next"),
            Err(StateError::InvalidStorePath { .. })
        ));
        assert!(matches!(
            progress_document_for(&root.join("other/deck-current.json"), "deck-next"),
            Err(StateError::InvalidStorePath { .. })
        ));
        assert!(matches!(
            progress_document_for(Path::new("/decks/progress/deck-current.json"), "deck-next"),
            Err(StateError::InvalidStorePath { .. })
        ));
    }
}
