//! Every name-taking endpoint resolves through the Catalog owner's cached
//! [`ResolutionMaps`], so no client-supplied name is ever turned into a
//! filesystem path except here.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::Arc,
};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::{SelectOptions, dto::*};
use crate::{
    assemble,
    augment::AugmentCache,
    cache::DeckCache,
    card::Card,
    config::ReviewConfig,
    deck,
    depth::{Depth, Launch, depth_name},
    picker,
    recent::RecentDecks,
    store::Store,
};

/// The generic red-row line: the real failure detail belongs to `alix
/// doctor`, not a picker row.
const PROGRESS_ERROR_META: &str = "progress for this deck cannot be read; run alix doctor";
pub(super) const DECK_ERROR_META: &str = "this deck cannot be read; run alix doctor";

/// Per-deck IO routing, keyed by each deck's stable id, not its filename.
pub(super) struct DeckFiles {
    pub(super) paths: HashMap<String, PathBuf>,
    /// Absent for a deck whose text couldn't be read (it can't have cards
    /// removed then).
    snapshots: HashMap<String, String>,
    /// What this sitting last wrote, so anything else on disk is someone
    /// else's edit and the snapshot must not be replayed over it.
    written: HashMap<String, String>,
    removed: HashMap<String, BTreeSet<usize>>,
    removed_region_lines: HashMap<String, BTreeSet<usize>>,
}

impl DeckFiles {
    pub(super) fn new(paths: HashMap<String, PathBuf>) -> Self {
        let snapshots = paths
            .iter()
            .filter_map(|(deck_id, path)| {
                std::fs::read_to_string(path)
                    .ok()
                    .map(|text| (deck_id.clone(), text))
            })
            .collect();
        Self {
            paths,
            snapshots,
            written: HashMap::new(),
            removed: HashMap::new(),
            removed_region_lines: HashMap::new(),
        }
    }

    pub(super) fn path(&self, deck_id: &str) -> Option<&Path> {
        self.paths.get(deck_id).map(PathBuf::as_path)
    }

    pub(super) fn append_note(
        &mut self,
        deck_id: &str,
        card_id: &str,
        notes: &[String],
    ) -> Result<(), String> {
        let path = self
            .paths
            .get(deck_id)
            .ok_or_else(|| format!("no deck file known for {deck_id}"))?;
        crate::personal::append_note(path, deck_id, card_id, notes).map_err(|e| e.to_string())
    }

    /// Err before anything else is mutated when the deck moved under this
    /// sitting: a removal replays the session-start text, which would carry
    /// that text over whatever is on disk now.
    pub(super) fn check_writable(&self, deck_id: &str) -> Result<(), String> {
        let (Some(path), Some(original)) = (self.paths.get(deck_id), self.snapshots.get(deck_id))
        else {
            return Ok(());
        };
        let current = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        if current == *self.written.get(deck_id).unwrap_or(original) {
            return Ok(());
        }
        Err(format!(
            "{} changed on disk since this sitting opened; reopen the deck before removing cards",
            path.display()
        ))
    }

    pub(super) fn remove_block(&mut self, deck_id: &str, line: usize) -> Result<(), String> {
        self.removed
            .entry(deck_id.to_string())
            .or_default()
            .insert(line);
        self.rewrite(deck_id)
    }

    /// A region card's removal address: exact directive lines inside a
    /// surviving block, never a block boundary.
    pub(super) fn remove_region_lines(
        &mut self,
        deck_id: &str,
        lines: &[usize],
    ) -> Result<(), String> {
        self.removed_region_lines
            .entry(deck_id.to_string())
            .or_default()
            .extend(lines.iter().copied());
        self.rewrite(deck_id)
    }

    fn rewrite(&mut self, deck_id: &str) -> Result<(), String> {
        self.check_writable(deck_id)?;
        let (Some(path), Some(original)) = (self.paths.get(deck_id), self.snapshots.get(deck_id))
        else {
            return Ok(());
        };
        let blocks: Vec<usize> = self
            .removed
            .get(deck_id)
            .map(|set| set.iter().copied().collect())
            .unwrap_or_default();
        let exact: Vec<usize> = self
            .removed_region_lines
            .get(deck_id)
            .map(|set| set.iter().copied().collect())
            .unwrap_or_default();
        match deck::rewrite_without_reporting(path, original, &blocks, &exact) {
            Ok(written) => {
                self.written.insert(deck_id.to_string(), written);
                Ok(())
            }
            Err((error, committed)) => {
                if let Some(written) = committed {
                    self.written.insert(deck_id.to_string(), written);
                }
                Err(format!("could not update {}: {error}", path.display()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deck_files_routes_by_deck_id_never_by_the_filename() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("whatever-its-called.md");
        std::fs::write(&path, "## q\na\n").unwrap();
        let mut paths = HashMap::new();
        paths.insert("stable-deck-id".to_string(), path.clone());
        let mut files = DeckFiles::new(paths);

        assert_eq!(Some(&path), files.paths.get("stable-deck-id"));
        assert_eq!(None, files.paths.get("whatever-its-called.md"));

        files
            .append_note("stable-deck-id", "card-q1", &["a note".to_string()])
            .expect("routes to the file through its deck_id, not its filename");
        let text = std::fs::read_to_string(crate::personal::sidecar_path(&path)).unwrap();
        assert!(text.contains("a note"), "sidecar:\n{text}");
        assert_eq!(
            "## q\na\n",
            std::fs::read_to_string(&path).unwrap(),
            "the authored deck is never rewritten"
        );
    }

    #[test]
    fn a_post_rename_error_does_not_make_the_sitting_reject_its_own_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.md");
        let deck_id = "deck-9w2c7x4k1m8q3z5t0v6b2n4d8f";
        let original = "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n## one\na\n<!-- id: card-4jkya9q3m8z0tw5v9y2b4n6d8f -->\n## two\nb\n<!-- id: card-6v3c7x4k1m8q3z5t0b2n4d8f9w -->\n## three\nc\n<!-- id: card-3f7k2m9q1x8w5z0t6v4b2n8d7c -->\n";
        std::fs::write(&path, original).unwrap();
        let mut paths = HashMap::new();
        paths.insert(deck_id.to_string(), path.clone());
        let mut files = DeckFiles::new(paths);

        crate::fsio::fault::fail_after(crate::fsio::fault::After::Rename);
        assert!(
            files.remove_block(deck_id, 5).is_err(),
            "directory durability failed after the replacement"
        );
        assert!(
            !std::fs::read_to_string(&path).unwrap().contains("## one"),
            "the rename already replaced the deck despite the reported error"
        );

        assert!(
            files.remove_block(deck_id, 8).is_ok(),
            "the next ordinary removal must not mistake the first removal's completed rename for an external edit"
        );

        let after = std::fs::read_to_string(&path).unwrap();
        assert!(
            !after.contains("## one"),
            "first card remains gone:\n{after}"
        );
        assert!(
            !after.contains("## two"),
            "second card is removed:\n{after}"
        );
        assert!(after.contains("## three"), "third card remains:\n{after}");
    }

    #[test]
    fn removing_a_card_never_overwrites_external_edits_since_session_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.md");
        let deck_id = "deck-9w2c7x4k1m8q3z5t0v6b2n4d8f";
        let original = "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n## remove\na\n<!-- id: card-4jkya9q3m8z0tw5v9y2b4n6d8f -->\n## keep\nold answer\n<!-- id: card-6v3c7x4k1m8q3z5t0b2n4d8f9w -->\n";
        std::fs::write(&path, original).unwrap();
        let mut paths = HashMap::new();
        paths.insert(deck_id.to_string(), path.clone());
        let mut files = DeckFiles::new(paths);

        let externally_edited = original.replace("old answer", "edited while reviewing");
        std::fs::write(&path, externally_edited).unwrap();

        let outcome = files.remove_block(deck_id, 5);

        assert!(outcome.is_err(), "the conflict is reported, not swallowed");
        let after = std::fs::read_to_string(&path).unwrap();
        assert!(
            after.contains("edited while reviewing"),
            "the session-start snapshot overwrote a newer editor save:\n{after}"
        );
    }

    #[test]
    fn a_second_removal_replays_over_this_sittings_own_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.md");
        let deck_id = "deck-9w2c7x4k1m8q3z5t0v6b2n4d8f";
        let original = "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n## one\na\n<!-- id: card-4jkya9q3m8z0tw5v9y2b4n6d8f -->\n## two\nb\n<!-- id: card-6v3c7x4k1m8q3z5t0b2n4d8f9w -->\n## three\nc\n<!-- id: card-3f7k2m9q1x8w5z0t6v4b2n8d7c -->\n";
        std::fs::write(&path, original).unwrap();
        let mut paths = HashMap::new();
        paths.insert(deck_id.to_string(), path.clone());
        let mut files = DeckFiles::new(paths);

        assert!(files.remove_block(deck_id, 5).is_ok(), "the first removal");
        assert!(
            files.remove_block(deck_id, 8).is_ok(),
            "our own write is not a conflict"
        );

        let after = std::fs::read_to_string(&path).unwrap();
        assert!(!after.contains("## one"), "first card gone:\n{after}");
        assert!(!after.contains("## two"), "second card gone:\n{after}");
        assert!(after.contains("## three"), "third card kept:\n{after}");
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "one row from every catalog input, as its caller holds them"
)]
pub(super) fn deck_item_dto(
    e: &picker::DeckEntry,
    store: &Store,
    decks_root: &Path,
    with_lock: bool,
    augment: &AugmentCache,
    review: ReviewConfig,
    cache: &mut DeckCache,
    activity: &HashMap<String, u64>,
) -> DeckItemDto {
    let recent = e.last_used_ms.is_some();
    match cache.load(&e.path) {
        Ok(deck) => {
            let s = picker::deck_status(&deck, store, augment, Some(decks_root), with_lock, review);
            let deck_tokens: HashSet<String> = deck.deck_token.iter().cloned().collect();
            let last_launch = store
                .last_launch(deck.deck_token.as_deref().unwrap_or_default())
                .unwrap_or_else(|| {
                    crate::depth::default_depth(
                        &deck.cards,
                        augment,
                        &crate::choice::ColumnPools::new(&deck.cards),
                    )
                    .into()
                })
                .name();
            DeckItemDto {
                name: e.name.clone(),
                selectable: assemble::selectable(&e.path),
                label: e.label.clone(),
                meta: if s.progress_error {
                    Some(PROGRESS_ERROR_META.to_string())
                } else {
                    (!s.badge.is_empty()).then_some(s.badge)
                },
                state: if s.progress_error {
                    "error"
                } else {
                    state_name(s.state)
                },
                locked: s.locked,
                reviewable: s.reviewable,
                reviewable_recognize: s.reviewable_recognize,
                can_recognize: s.can_recognize,
                reviewable_recall: s.reviewable_recall,
                reviewable_reconstruct: s.reviewable_reconstruct,
                mastered: s.mastered,
                exam: s.exam.into(),
                is_trace: s.is_trace,
                examable_now: s.examable_now,
                examable: s.examable,
                exam_prepared: s.exam_prepared,
                recent,
                is_workspace: false,
                description: None,
                members: Vec::new(),
                path: e.path_hint.clone(),
                icon: None,
                icon_svg: false,
                has_topology: augment.has_topology_for(&deck_tokens),
                badge_depth: s.badge_depth.map(depth_name),
                badge_dotted: s.badge_dotted,
                new_cards: s.new_cards,
                crammable: s.crammable,
                last_launch,
                track_confidence: store
                    .track_confidence(deck.deck_token.as_deref().unwrap_or_default()),
                deadline: None, // a deadline is a workspace-level setting, not a deck's
                last_activity_ms: deck
                    .deck_token
                    .as_deref()
                    .and_then(|deck_id| activity.get(deck_id).copied())
                    .filter(|_| !s.progress_error),
            }
        }
        // A deck that fails to load stays selectable (so opening it surfaces
        // the real error), but nothing is honestly reviewable, so those
        // fields are false.
        Err(_) => DeckItemDto {
            name: e.name.clone(),
            selectable: true,
            label: e.label.clone(),
            meta: Some(DECK_ERROR_META.to_string()),
            state: "error",
            locked: false,
            reviewable: false,
            reviewable_recognize: false,
            can_recognize: false,
            reviewable_recall: false,
            reviewable_reconstruct: false,
            mastered: false,
            exam: crate::exam_status::ExamRow::default().into(),
            is_trace: false,
            examable_now: false,
            examable: false,
            exam_prepared: false,
            recent,
            is_workspace: false,
            description: None,
            members: Vec::new(),
            path: e.path_hint.clone(),
            icon: None,
            icon_svg: false,
            has_topology: false,
            badge_depth: None,
            badge_dotted: false,
            new_cards: false,
            crammable: false,
            last_launch: Launch::default().name(),
            track_confidence: false,
            deadline: None,
            last_activity_ms: None,
        },
    }
}

/// Each member nests under the `requires:` that gates it; badges come from
/// the workspace's own store (or the served root store for a plain folder).
pub(super) fn workspace_members(
    e: &picker::DeckEntry,
    decks_root: &Path,
    with_lock: bool,
    review: ReviewConfig,
    instance_store: &Store,
    retained: &HashMap<PathBuf, Arc<Store>>,
    cache: &mut DeckCache,
) -> (Vec<MemberDto>, picker::WorkspaceReadiness) {
    let review = review.for_workspace(&e.path);
    let is_ws = cache.is_workspace(&e.path);
    // The owner's projection is authoritative for every document it has
    // ATTEMPTED, active or retained: opening such a store from disk here
    // could resurrect members as new while the owner holds unflushed truth
    // or the document is briefly unavailable (an editor or sync tool
    // mid-rename). A member session's single-document store attempted only
    // its own document, so it must not stand in for the whole workspace (a
    // damaged sibling would resurrect as startable): the workspace view is
    // the retained or freshly opened workspace store with the owner's held
    // document OVERLAID, so sibling truth comes from disk while the owner's
    // document, and any dependency gate reading it, keeps the owner's
    // authoritative verdicts.
    let ws_store_root = crate::workspace::store_path(&e.path);
    let active_in_root = instance_store.path().starts_with(&ws_store_root);
    let projection_covers = is_ws && active_in_root && instance_store.is_aggregate();
    let retained_store = (is_ws && !projection_covers)
        .then(|| {
            retained
                .iter()
                .find(|(path, store)| path.starts_with(&ws_store_root) && store.is_aggregate())
                .map(|(_, store)| Arc::clone(store))
        })
        .flatten();
    // A whole-root failure (the progress root exists but is not a usable
    // directory) is the AllFailed case, matching the listing path: no store,
    // every member red. Flattening it to None would fabricate fresh rows.
    let own_workspace_store = (is_ws && !projection_covers && retained_store.is_none())
        .then(|| crate::state::open_aggregate_store_tolerant(&ws_store_root));
    let root_failed = matches!(own_workspace_store, Some(Err(_)));
    let own_workspace_store = own_workspace_store.and_then(Result::ok);
    let fallback = retained_store.as_deref().or(own_workspace_store.as_ref());
    // Every owner-held document store overlays the base: the retained ones
    // (their document may be mid-rename on disk, or awaiting a save retry)
    // and the active session's last, so the newest verdicts win.
    let overlaid = (is_ws && !projection_covers)
        .then(|| {
            fallback.map(|base| {
                let mut view = base.clone();
                for (path, held) in retained {
                    if path.starts_with(&ws_store_root) {
                        view.overlay_owner(held);
                    }
                }
                if active_in_root {
                    view.overlay_owner(instance_store);
                }
                view
            })
        })
        .flatten();
    let store: Option<&Store> = if !is_ws || projection_covers {
        Some(instance_store)
    } else {
        overlaid.as_ref().or(fallback)
    };
    let paths: Vec<PathBuf> = e.members.iter().map(|m| m.path.clone()).collect();
    let activity = store.map(Store::last_activity_by_deck).unwrap_or_default();
    let augment = AugmentCache::open_for_workspace(&e.path).ok();
    // Load each member deck once, deriving its status, whether it has a
    // topology, and its last-used session depth from the same parse.
    type LoadedMember = (
        Option<picker::DeckStatus>,
        bool,
        &'static str,
        Option<Arc<crate::deck::Deck>>,
        bool,
    );
    let loaded: Vec<LoadedMember> = paths
        .iter()
        .map(|p| {
            let deck = cache.load(p).ok();
            let status = match (store, augment.as_ref(), deck.as_ref()) {
                (Some(st), Some(a), Some(d)) => Some(picker::deck_status(
                    d,
                    st,
                    a,
                    Some(decks_root),
                    with_lock,
                    review,
                )),
                _ => None,
            };
            let has_topology = match (augment.as_ref(), deck.as_ref()) {
                (Some(a), Some(d)) => {
                    let tokens: HashSet<String> = d.deck_token.iter().cloned().collect();
                    a.has_topology_for(&tokens)
                }
                _ => false,
            };
            let last_launch = match (store, augment.as_ref(), deck.as_ref()) {
                (Some(st), Some(ag), Some(d)) => st
                    .last_launch(d.deck_token.as_deref().unwrap_or_default())
                    .unwrap_or_else(|| {
                        crate::depth::default_depth(
                            &d.cards,
                            ag,
                            &crate::choice::ColumnPools::new(&d.cards),
                        )
                        .into()
                    }),
                _ => Launch::default(),
            };
            let track_confidence = match (store, deck.as_ref()) {
                (Some(st), Some(d)) => {
                    st.track_confidence(d.deck_token.as_deref().unwrap_or_default())
                }
                _ => false,
            };
            (
                status,
                has_topology,
                last_launch.name(),
                deck,
                track_confidence,
            )
        })
        .collect();
    // A member whose deck failed to load counts toward neither `ready` nor
    // `total` (the rule itself lives in `picker::workspace_readiness`).
    let member_statuses: Vec<picker::DeckStatus> = loaded
        .iter()
        .filter_map(|(status, _, _, _, _)| status.clone())
        .collect();
    let readiness = picker::workspace_readiness(&member_statuses);
    let members_loaded: Vec<(PathBuf, Option<Arc<crate::deck::Deck>>)> = paths
        .iter()
        .cloned()
        .zip(loaded.iter().map(|(_, _, _, deck, _)| deck.clone()))
        .collect();
    let parent = picker::member_parents(&members_loaded, decks_root);
    let key: Vec<(bool, String)> = e
        .members
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let blocked = loaded[i]
                .0
                .as_ref()
                .is_some_and(|s| s.locked || (with_lock && !s.reviewable));
            (blocked, m.label.clone())
        })
        .collect();
    let order = crate::listing::dependency_forest_by(&parent, &key, |left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| crate::title::natural_cmp(&left.1, &right.1))
    });
    let members = order
        .into_iter()
        .map(|(i, prefix)| {
            let m = &e.members[i];
            // Each tree branch segment is three columns wide (see picker).
            let indent = prefix.chars().count() / 3;
            let has_topology = loaded[i].1;
            let last_launch = loaded[i].2;
            let track_confidence = loaded[i].4;
            match &loaded[i].0 {
                Some(s) => MemberDto {
                    name: m.name.clone(),
                    selectable: assemble::selectable(&m.path),
                    label: m.label.clone(),
                    meta: if s.progress_error {
                        Some(PROGRESS_ERROR_META.to_string())
                    } else {
                        (!s.badge.is_empty()).then(|| s.badge.clone())
                    },
                    state: if s.progress_error {
                        "error"
                    } else {
                        state_name(s.state)
                    },
                    locked: s.locked,
                    reviewable: s.reviewable,
                    reviewable_recognize: s.reviewable_recognize,
                    can_recognize: s.can_recognize,
                    reviewable_recall: s.reviewable_recall,
                    reviewable_reconstruct: s.reviewable_reconstruct,
                    mastered: s.mastered,
                    exam: s.exam.into(),
                    is_trace: s.is_trace,
                    examable_now: s.examable_now,
                    examable: s.examable,
                    exam_prepared: s.exam_prepared,
                    indent,
                    tree: prefix.clone(),
                    has_topology,
                    badge_depth: s.badge_depth.map(depth_name),
                    badge_dotted: s.badge_dotted,
                    new_cards: s.new_cards,
                    crammable: s.crammable,
                    last_launch,
                    track_confidence,
                    last_activity_ms: loaded[i]
                        .3
                        .as_ref()
                        .and_then(|deck| deck.deck_token.as_deref())
                        .and_then(|deck_id| activity.get(deck_id).copied())
                        .filter(|_| !s.progress_error),
                },
                // Mirrors deck_item_dto's failed-load fallback: still
                // selectable, nothing reviewable.
                None => MemberDto {
                    name: m.name.clone(),
                    selectable: true,
                    label: m.label.clone(),
                    meta: Some(
                        if root_failed {
                            PROGRESS_ERROR_META
                        } else {
                            DECK_ERROR_META
                        }
                        .to_string(),
                    ),
                    state: "error",
                    locked: false,
                    reviewable: false,
                    reviewable_recognize: false,
                    can_recognize: false,
                    reviewable_recall: false,
                    reviewable_reconstruct: false,
                    mastered: false,
                    exam: crate::exam_status::ExamRow::default().into(),
                    is_trace: false,
                    examable_now: false,
                    examable: false,
                    exam_prepared: false,
                    indent,
                    tree: prefix.clone(),
                    has_topology,
                    badge_depth: None,
                    badge_dotted: false,
                    new_cards: false,
                    crammable: false,
                    last_launch,
                    track_confidence,
                    last_activity_ms: None,
                },
            }
        })
        .collect();
    (members, readiness)
}

pub(super) fn icon_field(
    icon: Option<&Path>,
    keys: &ImageKeys,
    icons: &mut HashMap<String, PathBuf>,
) -> (Option<String>, bool) {
    match icon {
        Some(path) => {
            let key = keys.key(path);
            icons.insert(key.clone(), path.to_path_buf());
            let is_svg = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
            (Some(format!("/img/{key}")), is_svg)
        }
        None => (None, false),
    }
}

/// `with_lock` is false for the browse screen: locking gates review only, so
/// any deck stays browsable.
#[expect(
    clippy::too_many_arguments,
    reason = "the catalog entry point takes the whole build input set"
)]
pub(super) fn deck_catalog(
    decks_root: &Path,
    recent: &RecentDecks,
    store: &Store,
    retained: &HashMap<PathBuf, Arc<Store>>,
    with_lock: bool,
    keys: &ImageKeys,
    icons: &mut HashMap<String, PathBuf>,
    review: ReviewConfig,
    cache: &mut DeckCache,
) -> Result<DeckListDto, std::io::Error> {
    let mut workspaces = Vec::new();
    let mut recent_decks = Vec::new();
    let mut folders = Vec::new();
    let activity = store.last_activity_by_deck();
    let augment = AugmentCache::open_for_workspace(decks_root)
        .unwrap_or_else(|_| AugmentCache::open(Path::new("")));
    for e in picker::catalog(decks_root, recent, cache)? {
        if e.is_workspace {
            let is_ws = cache.is_workspace(&e.path);
            let (members, readiness) =
                workspace_members(&e, decks_root, with_lock, review, store, retained, cache);
            // A deadline is a real workspace's own setting (`alix.local.toml`);
            // a plain folder never has one.
            let deadline = is_ws
                .then(|| review.for_workspace(&e.path).deadline)
                .flatten()
                .map(|date| {
                    let today = crate::time::local_date(crate::time::now_ms());
                    DeadlineDto {
                        date: date.format("%Y-%m-%d").to_string(),
                        days_left: (date - today).num_days(),
                        ready: readiness.ready,
                        total: readiness.total,
                    }
                });
            let last_activity_ms = members.iter().filter_map(|m| m.last_activity_ms).max();
            let meta = if let Some(error) = &e.error {
                error.clone()
            } else if is_ws {
                match last_activity_ms {
                    Some(at) => format!(
                        "{} · {}",
                        picker::deck_count(members.len()),
                        picker::progress_age(at, crate::time::now_ms())
                    ),
                    None => picker::deck_count(members.len()),
                }
            } else {
                picker::deck_count(members.len())
            };
            let (icon, icon_svg) = icon_field(e.icon.as_deref(), keys, icons);
            // A group row's `reviewable` is the aggregate of its members (it
            // stays unselectable itself; `selectable: false` below owns that).
            let reviewable = members.iter().any(|m| m.reviewable);
            let reviewable_recognize = members.iter().any(|m| m.reviewable_recognize);
            let can_recognize = members.iter().any(|m| m.can_recognize);
            let reviewable_recall = members.iter().any(|m| m.reviewable_recall);
            let reviewable_reconstruct = members.iter().any(|m| m.reviewable_reconstruct);
            let dto = DeckItemDto {
                meta: Some(meta),
                state: if e.error.is_some() {
                    "error"
                } else if is_ws {
                    "workspace"
                } else {
                    "folder"
                },
                locked: false,
                selectable: false,
                reviewable,
                reviewable_recognize,
                can_recognize,
                reviewable_recall,
                reviewable_reconstruct,
                mastered: false,
                exam: crate::exam_status::ExamRow::default().into(),
                is_trace: false,
                examable_now: false,
                examable: false,
                exam_prepared: false,
                recent: e.last_used_ms.is_some(),
                is_workspace: true,
                description: e.description,
                members,
                path: e.path_hint,
                name: e.name,
                label: e.label,
                icon,
                icon_svg,
                has_topology: false,
                badge_depth: None,
                badge_dotted: false,
                new_cards: false,
                crammable: false,
                last_launch: Launch::default().name(),
                track_confidence: false,
                deadline,
                last_activity_ms,
            };
            if is_ws {
                workspaces.push(dto);
            } else {
                folders.push(dto);
            }
            continue;
        }
        // A loose deck inside a workspace belongs to it (reached by opening
        // the workspace), so it's excluded from Recent.
        if crate::workspace::root_for_deck(&e.path).is_some() {
            continue;
        }
        recent_decks.push(deck_item_dto(
            &e, store, decks_root, with_lock, &augment, review, cache, &activity,
        ));
    }
    Ok(DeckListDto {
        workspaces,
        recent: recent_decks,
        folders,
    })
}

pub(super) struct Selection {
    pub(super) deck: PathBuf,
    pub(super) opts: SelectOptions,
}

/// Parses a selection body without resolving its name: resolution is the
/// Catalog owner's job, so no filesystem path is ever built from request
/// input outside it.
pub(super) fn parse_selection(
    request_body: &super::body::CappedBody,
) -> Option<(String, SelectOptions)> {
    #[derive(Deserialize)]
    struct Body {
        deck: String,
        #[serde(default)]
        topology: Option<String>,
        #[serde(default)]
        region: Option<String>,
        #[serde(default)]
        depth: Option<Depth>,
        #[serde(default)]
        cram: bool,
        #[serde(default)]
        skip_introduction: bool,
        #[serde(default)]
        session: Option<usize>,
        #[serde(default)]
        track_confidence: Option<bool>,
    }
    let body: Body = super::json_body(request_body)?;
    if body.deck.is_empty() {
        return None;
    }
    Some((
        body.deck,
        SelectOptions {
            topology: body.topology,
            region: body.region,
            depth: body.depth,
            cram: body.cram,
            skip_introduction: body.skip_introduction,
            session: body.session,
            // The web serves on the wall clock; only embedders inject time.
            now_ms: None,
            track_confidence: body.track_confidence,
        },
    ))
}

/// A name matching more than one container/member resolves to `Ambiguous`
/// (silently picking one was dangerous behind `/api/reset`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Resolved {
    One(PathBuf),
    /// A container row: its directory and member files, so a caller never
    /// reconstructs one from the other.
    Many {
        dir: PathBuf,
        files: Vec<PathBuf>,
    },
    Ambiguous,
    Unknown,
}

/// Resolution treats an unreadable root as "no names known" (requests then
/// 400 as before); only the listing endpoint surfaces the root error itself.
/// The complete name map derived from one discovery pass: row and member
/// names to validated targets, plus directory rows by bare name for
/// destination resolution. A name seen more than once resolves to
/// `Ambiguous`, never silently picking one of several same-named entries.
pub(super) struct ResolutionMaps {
    pub(super) map: HashMap<String, Resolved>,
    pub(super) dirs: HashMap<String, Vec<PathBuf>>,
}

pub(super) fn resolution_maps(
    decks_root: &Path,
    recent: &RecentDecks,
    cache: &mut DeckCache,
) -> Result<ResolutionMaps, std::io::Error> {
    let mut map: HashMap<String, Resolved> = HashMap::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut dirs: HashMap<String, Vec<PathBuf>> = HashMap::new();
    for e in picker::catalog(decks_root, recent, cache)? {
        if e.path.is_dir() {
            dirs.entry(e.name.clone()).or_default().push(e.path.clone());
        }
        for m in &e.members {
            if seen.insert(m.name.clone()) {
                map.insert(m.name.clone(), Resolved::One(m.path.clone()));
            } else {
                map.insert(m.name.clone(), Resolved::Ambiguous);
            }
        }
        let row = if e.members.is_empty() {
            Resolved::One(e.path)
        } else {
            Resolved::Many {
                dir: e.path.clone(),
                files: e.members.iter().map(|m| m.path.clone()).collect(),
            }
        };
        if seen.insert(e.name.clone()) {
            map.insert(e.name, row);
        } else {
            map.insert(e.name, Resolved::Ambiguous);
        }
    }
    Ok(ResolutionMaps { map, dirs })
}

/// Resolution treats an unreadable root as "no names known" (requests then
/// 400 as before); only the listing endpoint surfaces the root error itself.
/// Production resolution goes through the Catalog owner's cached maps; these
/// one-shot wrappers serve the unit tests' fixtures.
#[cfg(test)]
pub(super) fn resolve_row(
    name: &str,
    decks_root: &Path,
    recent: &RecentDecks,
    cache: &mut DeckCache,
) -> Resolved {
    resolution_maps(decks_root, recent, cache)
        .ok()
        .and_then(|maps| maps.map.get(name).cloned())
        .unwrap_or(Resolved::Unknown)
}

/// A workspace/folder row collapses to its directory; `/api/reset` instead
/// matches on `Resolved` directly since it wants the member list.
pub(super) fn resolved_path(resolved: Resolved) -> Option<PathBuf> {
    match resolved {
        Resolved::One(p) => Some(p),
        Resolved::Many { dir, .. } => Some(dir),
        Resolved::Ambiguous | Resolved::Unknown => None,
    }
}

/// `None` for an unknown name or one duplicated across containers (the
/// caller then rejects with 400); never a client-crafted path.
#[cfg(test)]
pub(super) fn resolve_dest(
    dest: Option<&str>,
    decks_root: &Path,
    recent: &RecentDecks,
    cache: &mut DeckCache,
) -> Option<PathBuf> {
    let Some(name) = dest.filter(|d| !d.is_empty()) else {
        return Some(crate::workspace::member_dir(decks_root));
    };
    let maps = resolution_maps(decks_root, recent, cache).ok()?;
    match maps.dirs.get(name)?.as_slice() {
        [only] => Some(crate::workspace::member_dir(only)),
        _ => None, // ambiguous: more than one dir row shares this name
    }
}

/// Keys picture addresses with a secret drawn at every launch, so an address
/// can be learned only from an API response, never computed from a path.
#[derive(Clone)]
pub(super) struct ImageKeys {
    secret: [u8; 16],
}

impl ImageKeys {
    pub(super) fn mint() -> Result<Self, getrandom::Error> {
        let mut secret = [0; 16];
        getrandom::getrandom(&mut secret)?;
        Ok(Self { secret })
    }

    #[cfg(test)]
    pub(super) fn from_secret(secret: [u8; 16]) -> Self {
        Self { secret }
    }

    pub(super) fn key(&self, path: &Path) -> String {
        let digest = Sha256::new()
            .chain_update(self.secret)
            .chain_update(path.as_os_str().as_encoded_bytes())
            .finalize();
        digest[..8].iter().fold(String::new(), |mut key, byte| {
            let _ = write!(key, "{byte:02x}");
            key
        })
    }

    pub(super) fn address(&self, path: &Path) -> String {
        format!("/img/{}", self.key(path))
    }

    pub(super) fn for_card<'a>(&'a self, card: &'a Card) -> PictureAddresses<'a> {
        let paths = card
            .images
            .iter()
            .chain(&card.images_back)
            .map(|image| image.src.as_path())
            .chain(
                card.resolved_diagrams
                    .iter()
                    .map(|diagram| diagram.png.as_path()),
            )
            .map(|path| (path.display().to_string(), path))
            .collect();
        PictureAddresses { keys: self, paths }
    }

    #[cfg(test)]
    pub(super) fn without_card(&self) -> PictureAddresses<'_> {
        PictureAddresses {
            keys: self,
            paths: HashMap::new(),
        }
    }
}

// A card view names a picture by its lossy display string; the address keys
// the card's own path, as the image allowlist does.
pub(super) struct PictureAddresses<'a> {
    keys: &'a ImageKeys,
    paths: HashMap<String, &'a Path>,
}

impl PictureAddresses<'_> {
    pub(super) fn address(&self, shown: &str) -> String {
        let path = self.paths.get(shown).copied().unwrap_or(Path::new(shown));
        self.keys.address(path)
    }
}

pub(super) fn collect_images(keys: &ImageKeys, cards: &[Card]) -> HashMap<String, PathBuf> {
    let mut images = HashMap::new();
    for card in cards {
        for image in card.images.iter().chain(&card.images_back) {
            images.insert(keys.key(&image.src), image.src.clone());
        }
        // Frozen diagram rasters ride the same allowlist, or their
        // /img/<key> URLs would 404: nothing else registers them.
        for diagram in &card.resolved_diagrams {
            images.insert(keys.key(&diagram.png), diagram.png.clone());
        }
    }
    images
}
