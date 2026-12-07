use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::{
    state::UserFiles,
    store::{self, Writer},
    sync::{
        SYNC_PULL_MANIFEST_VERSION, SyncDeckDto, SyncFileDto, SyncPullManifest, fingerprint,
        fingerprint_reader,
    },
    token,
};

pub const PAIRED_DIR: &str = "paired";
pub const KIND_WORKSPACE: &str = "workspace";
pub const KIND_DECK: &str = "deck";
pub const MANIFEST_IN_ZIP: &str = ".alix/pull.json";
const PULL_DIR: &str = "pull";
const STAGING_DIR: &str = "staging";
const PUSHED_FILE: &str = "pushed.json";
const CONFLICTS_FILE: &str = "conflicts.json";
const PULLED_SUFFIX: &str = ".pulled";
const OLD_SUFFIX: &str = ".old";
const NEXT_SUFFIX: &str = ".next";
const STATE_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairedRoot {
    dir: PathBuf,
}

impl PairedRoot {
    pub fn new(dir: impl AsRef<Path>) -> Self {
        Self {
            dir: dir.as_ref().to_path_buf(),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn root_id(&self) -> String {
        self.dir
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    fn private(&self) -> PathBuf {
        UserFiles::new(&self.dir).private_root()
    }

    pub fn manifest_path(&self, entry: &str) -> PathBuf {
        self.private().join(PULL_DIR).join(format!("{entry}.json"))
    }

    pub fn staging_zip(&self, entry: &str) -> PathBuf {
        self.staging().join(format!("{entry}.zip"))
    }

    pub fn staging(&self) -> PathBuf {
        self.private().join(STAGING_DIR)
    }

    fn pushed_path(&self) -> PathBuf {
        self.private().join(PUSHED_FILE)
    }

    fn conflicts_path(&self) -> PathBuf {
        self.private().join(CONFLICTS_FILE)
    }

    pub fn entry_root(&self, kind: &str, entry: &str) -> PathBuf {
        if kind == KIND_WORKSPACE {
            self.dir.join(entry)
        } else {
            self.dir.clone()
        }
    }

    pub fn document_path(&self, kind: &str, entry: &str, deck_id: &str) -> PathBuf {
        UserFiles::new(self.entry_root(kind, entry)).progress_for(deck_id)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Pushed {
    pub desktop: Option<u64>,
    pub phone: u64,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PushedFile {
    version: u32,
    decks: BTreeMap<String, Pushed>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "snake_case")]
pub enum Conflict {
    Push {
        desktop_revision: Option<u64>,
        pulled_revision: Option<u64>,
        desktop_writer: Option<Writer>,
    },
    Pull {
        pulled_revision: Option<u64>,
        pulled_writer: Option<Writer>,
    },
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConflictsFile {
    version: u32,
    decks: BTreeMap<String, Conflict>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushItem {
    pub deck_id: String,
    pub entry: String,
    pub document: PathBuf,
    pub base: Option<u64>,
    pub phone_revision: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PushOutcome {
    Accepted {
        revision: u64,
    },
    Conflict {
        desktop_revision: Option<u64>,
        desktop_writer: Option<Writer>,
    },
    NotServed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    KeepPhone,
    TakeDesktop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    Done,
    Push(PushItem),
    Pull { entry: String },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PullReport {
    pub entry: String,
    pub kind: String,
    pub landed: Vec<String>,
    pub kept: Vec<String>,
    pub conflicts: Vec<String>,
    pub phone_only: Vec<String>,
    pub removed: Vec<String>,
    pub replaced: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeckState {
    pub deck_id: String,
    pub path: String,
    pub unpushed: bool,
    pub phone_saves: u64,
    pub phone_at_ms: Option<u64>,
    pub phone_cards: u64,
    pub conflict: Option<Conflict>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PulledEntry {
    pub entry: String,
    pub kind: String,
    pub fingerprint: String,
    pub decks: Vec<DeckState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DocumentPlan {
    Land,
    KeepUnpushed,
    Conflict,
}

struct DocumentHead {
    revision: u64,
    writer: Option<Writer>,
    cards: u64,
}

pub fn root_dir(support: &Path, root_id: &str) -> Result<PathBuf> {
    if !crate::sync::is_root_id(root_id) {
        bail!("`{root_id}` is not a root id");
    }
    Ok(support.join(PAIRED_DIR).join(root_id))
}

pub fn manifests(root: &PairedRoot) -> Result<Vec<SyncPullManifest>> {
    let dir = root.private().join(PULL_DIR);
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Ok(out);
    };
    for entry in entries {
        let path = entry?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            out.push(read_manifest(&path)?);
        }
    }
    out.sort_by(|left, right| left.entry.cmp(&right.entry));
    Ok(out)
}

fn read_manifest(path: &Path) -> Result<SyncPullManifest> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let manifest: SyncPullManifest = serde_json::from_str(&text)
        .with_context(|| format!("{} is not a pull manifest", path.display()))?;
    if manifest.version != SYNC_PULL_MANIFEST_VERSION {
        bail!(
            "{} is manifest version {}, this build reads {}",
            path.display(),
            manifest.version,
            SYNC_PULL_MANIFEST_VERSION
        );
    }
    Ok(manifest)
}

fn check_manifest(root: &PairedRoot, manifest: &SyncPullManifest) -> Result<()> {
    if manifest.root_id != root.root_id() {
        bail!(
            "the pull names root `{}` but this pairing is root `{}`",
            manifest.root_id,
            root.root_id()
        );
    }
    check_entry_name(&manifest.entry)?;
    if manifest.kind != KIND_WORKSPACE && manifest.kind != KIND_DECK {
        bail!("`{}` is not an entry kind", manifest.kind);
    }
    for file in &manifest.files {
        owned_path(manifest, &file.path)?;
    }
    for deck in &manifest.decks {
        if !matches!(
            token::parse_id(&deck.deck_id),
            Some((token::Kind::Deck, ..))
        ) {
            bail!("`{}` is not a deck id", deck.deck_id);
        }
        owned_path(manifest, &deck.path)?;
        let listed = manifest
            .files
            .iter()
            .any(|f| f.path == document_rel(&deck.deck_id));
        if deck.revision.is_some() != listed {
            bail!(
                "deck `{}` has revision {:?} but its document is {}listed",
                deck.deck_id,
                deck.revision,
                if listed { "" } else { "not " }
            );
        }
    }
    Ok(())
}

fn check_entry_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.starts_with('.')
        || name.contains('/')
        || name.contains('\\')
        || name.ends_with(OLD_SUFFIX)
    {
        bail!("`{name}` is not an entry name");
    }
    Ok(())
}

fn document_rel(deck_id: &str) -> String {
    format!(".alix/progress/{deck_id}.json")
}

fn member_files(manifest: &SyncPullManifest, deck: &SyncDeckDto) -> Vec<String> {
    let sidecar = sidecar_rel(&deck.path);
    let augment = format!("augment/{}.json", deck.deck_id);
    let assets = format!("assets/{}/", deck.deck_id);
    let sources = format!("{}/{}/", crate::sources::ROOT, deck.deck_id);
    let document = document_rel(&deck.deck_id);
    manifest
        .files
        .iter()
        .map(|file| file.path.clone())
        .filter(|path| {
            manifest.kind == KIND_DECK
                || *path == deck.path
                || *path == sidecar
                || *path == augment
                || *path == document
                || path.starts_with(&assets)
                || path.starts_with(&sources)
        })
        .collect()
}

/// A deck's roots file lives under `sources/<deck-id>/` on the phone alone:
/// a pull never lists it, and a landing never counts it as phone-only.
fn stays_on_phone(rel: &str) -> bool {
    let mut parts = rel.split('/');
    parts.next() == Some(crate::sources::ROOT) && parts.any(crate::workspace::is_private_name)
}

/// Keeps the phone's roots file when an incoming `sources/<deck-id>/`
/// replaces the live one: it moves into the incoming folder first.
fn carry_roots(live: &Path, incoming: &Path) -> Result<()> {
    let roots = live.join(crate::sources::ROOTS);
    if roots.is_file() {
        std::fs::rename(&roots, incoming.join(crate::sources::ROOTS))
            .with_context(|| format!("cannot keep {}", roots.display()))?;
    }
    Ok(())
}

fn per_deck_unit(rel: &str) -> Option<String> {
    let parts: Vec<&str> = rel.split('/').collect();
    (parts.len() >= 3 && (parts[0] == "assets" || parts[0] == crate::sources::ROOT))
        .then(|| format!("{}/{}", parts[0], parts[1]))
}

fn sidecar_rel(rel: &str) -> String {
    let (dir, name) = rel.rsplit_once('/').unwrap_or(("", rel));
    let twin = crate::personal::sidecar_path(Path::new(name))
        .to_string_lossy()
        .into_owned();
    if dir.is_empty() {
        twin
    } else {
        format!("{dir}/{twin}")
    }
}

fn owned_path(manifest: &SyncPullManifest, path: &str) -> Result<Vec<String>> {
    let parts: Vec<String> = path.split('/').map(str::to_string).collect();
    let bad = parts.is_empty()
        || parts.iter().any(|part| {
            part.is_empty()
                || part == "."
                || part == ".."
                || part.contains('\\')
                || part.ends_with(OLD_SUFFIX)
        });
    if bad {
        bail!("`{path}` is not an entry-relative path");
    }
    if parts[0] == ".alix" {
        let document = parts.len() == 3 && parts[1] == "progress" && parts[2].ends_with(".json");
        if !document && path != MANIFEST_IN_ZIP {
            bail!("`{path}` is private phone state, never desktop-owned");
        }
    }
    if stays_on_phone(path) {
        bail!("`{path}` is machine-local and never travels");
    }
    if manifest.kind == KIND_DECK {
        let sidecar = crate::personal::sidecar_path(Path::new(&manifest.entry))
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let single = parts.len() == 1;
        let allowed = (single && parts[0] == manifest.entry)
            || (single && parts[0] == sidecar)
            || (single && parts[0] == crate::config::LOCAL_MANIFEST)
            || parts[0] == "augment"
            || parts[0] == "assets"
            || parts[0] == crate::sources::ROOT
            || parts[0] == ".alix";
        if !allowed {
            bail!(
                "`{path}` is outside what deck entry `{}` owns",
                manifest.entry
            );
        }
    }
    Ok(parts)
}

fn rel_path(base: &Path, rel: &str) -> PathBuf {
    let mut out = base.to_path_buf();
    for part in rel.split('/') {
        out.push(part);
    }
    out
}

fn walk_files(dir: &Path) -> Result<Vec<String>> {
    let mut out = Vec::new();
    walk_into(dir, "", &mut out)?;
    out.sort();
    Ok(out)
}

fn walk_into(dir: &Path, prefix: &str, out: &mut Vec<String>) -> Result<()> {
    for entry in std::fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let kind = std::fs::symlink_metadata(&path)?.file_type();
        if kind.is_symlink() {
            bail!("`{rel}` is a link, and a pull lands files only");
        }
        if kind.is_dir() {
            walk_into(&path, &rel, out)?;
        } else {
            out.push(rel);
        }
    }
    Ok(())
}

fn verify_files(unpacked: &Path, manifest: &SyncPullManifest, present: &[String]) -> Result<()> {
    let listed: BTreeSet<&str> = manifest.files.iter().map(|f| f.path.as_str()).collect();
    for rel in present {
        if rel != MANIFEST_IN_ZIP && !listed.contains(rel.as_str()) {
            bail!("the pull carries `{rel}`, which its manifest does not list");
        }
    }
    for file in &manifest.files {
        if file.path == MANIFEST_IN_ZIP {
            continue;
        }
        let path = rel_path(unpacked, &file.path);
        let bytes = std::fs::read(&path)
            .with_context(|| format!("the manifest lists `{}` but the pull lacks it", file.path))?;
        if bytes.len() as u64 != file.bytes {
            bail!(
                "`{}` is {} bytes, the manifest says {}",
                file.path,
                bytes.len(),
                file.bytes
            );
        }
        let actual = fingerprint(&bytes);
        if actual != file.fingerprint {
            bail!(
                "`{}` fingerprints to {actual}, the manifest says {}",
                file.path,
                file.fingerprint
            );
        }
    }
    Ok(())
}

fn write_json_atomic(path: &Path, value: &impl Serialize) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(&tmp, path).with_context(|| format!("cannot write {}", path.display()))?;
    Ok(())
}

fn read_state<T: Default + for<'de> Deserialize<'de>>(
    path: &Path,
    version_of: fn(&T) -> u32,
) -> Result<T> {
    if !path.exists() {
        return Ok(T::default());
    }
    let text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let value: T =
        serde_json::from_str(&text).with_context(|| format!("{} is unreadable", path.display()))?;
    if version_of(&value) != STATE_VERSION {
        bail!(
            "{} is version {}, this build reads {STATE_VERSION}",
            path.display(),
            version_of(&value)
        );
    }
    Ok(value)
}

fn read_pushed(root: &PairedRoot) -> Result<BTreeMap<String, Pushed>> {
    Ok(read_state::<PushedFile>(&root.pushed_path(), |f| f.version)?.decks)
}

fn write_pushed(root: &PairedRoot, decks: &BTreeMap<String, Pushed>) -> Result<()> {
    write_json_atomic(
        &root.pushed_path(),
        &PushedFile {
            version: STATE_VERSION,
            decks: decks.clone(),
        },
    )
}

pub fn conflicts(root: &PairedRoot) -> Result<BTreeMap<String, Conflict>> {
    Ok(read_state::<ConflictsFile>(&root.conflicts_path(), |f| f.version)?.decks)
}

fn write_conflicts(root: &PairedRoot, decks: &BTreeMap<String, Conflict>) -> Result<()> {
    write_json_atomic(
        &root.conflicts_path(),
        &ConflictsFile {
            version: STATE_VERSION,
            decks: decks.clone(),
        },
    )
}

/// An unreadable document reads as absent: it holds nothing to push, and a
/// pull lands the desktop copy over it.
fn document_head(path: &Path, deck_id: &str) -> Result<Option<DocumentHead>> {
    if !path.is_file() {
        return Ok(None);
    }
    match store::read_deck_data(path, deck_id, None) {
        Ok((revision, _, data)) => Ok(Some(DocumentHead {
            revision,
            writer: data.writer,
            cards: data.cards.len() as u64,
        })),
        Err(
            store::StoreError::Format { .. }
            | store::StoreError::Version { .. }
            | store::StoreError::DeckOwner { .. },
        ) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn document_plan(
    head: Option<&DocumentHead>,
    state: Option<&Pushed>,
    desktop: Option<u64>,
) -> DocumentPlan {
    let Some(head) = head else {
        return DocumentPlan::Land;
    };
    let unpushed = state.is_none_or(|s| s.phone != head.revision);
    if !unpushed {
        return DocumentPlan::Land;
    }
    let desktop_moved = state.map_or(desktop.is_some(), |s| s.desktop != desktop);
    if desktop_moved {
        DocumentPlan::Conflict
    } else {
        DocumentPlan::KeepUnpushed
    }
}

pub fn plan_pushes(root: &PairedRoot) -> Result<Vec<PushItem>> {
    let pushed = read_pushed(root)?;
    let conflicts = conflicts(root)?;
    let manifests = manifests(root)?;
    let mut seen = BTreeSet::new();
    let mut items = Vec::new();
    for manifest in &manifests {
        for deck in &manifest.decks {
            if conflicts.contains_key(&deck.deck_id) || !seen.insert(deck.deck_id.clone()) {
                continue;
            }
            let document = root.document_path(&manifest.kind, &manifest.entry, &deck.deck_id);
            let Some(head) = document_head(&document, &deck.deck_id)? else {
                continue;
            };
            let state = pushed.get(&deck.deck_id);
            if state.is_some_and(|s| s.phone == head.revision) {
                continue;
            }
            items.push(PushItem {
                deck_id: deck.deck_id.clone(),
                entry: manifest.entry.clone(),
                document,
                base: state.and_then(|s| s.desktop),
                phone_revision: head.revision,
            });
        }
    }
    let mut scanned = BTreeSet::new();
    for manifest in &manifests {
        let dir = root
            .entry_root(&manifest.kind, &manifest.entry)
            .join(".alix")
            .join("progress");
        if !scanned.insert(dir.clone()) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut names: Vec<String> = entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        for name in names {
            let Some(deck_id) = name.strip_suffix(".json") else {
                continue;
            };
            if conflicts.contains_key(deck_id) || !seen.insert(deck_id.to_string()) {
                continue;
            }
            let document = dir.join(&name);
            let Ok(Some(head)) = document_head(&document, deck_id) else {
                continue;
            };
            let state = pushed.get(deck_id);
            if state.is_some_and(|s| s.phone == head.revision) {
                continue;
            }
            items.push(PushItem {
                deck_id: deck_id.to_string(),
                entry: manifest.entry.clone(),
                document,
                base: state.and_then(|s| s.desktop),
                phone_revision: head.revision,
            });
        }
    }
    Ok(items)
}

pub fn record_push(root: &PairedRoot, item: &PushItem, outcome: PushOutcome) -> Result<()> {
    let mut pushed = read_pushed(root)?;
    let mut marks = conflicts(root)?;
    match outcome {
        PushOutcome::Accepted { revision } => {
            pushed.insert(
                item.deck_id.clone(),
                Pushed {
                    desktop: Some(revision),
                    phone: item.phone_revision,
                },
            );
            marks.remove(&item.deck_id);
        }
        PushOutcome::Conflict {
            desktop_revision,
            desktop_writer,
        } => {
            marks.insert(
                item.deck_id.clone(),
                Conflict::Push {
                    desktop_revision,
                    pulled_revision: item.base,
                    desktop_writer,
                },
            );
        }
        PushOutcome::NotServed => return Ok(()),
    }
    write_pushed(root, &pushed)?;
    write_conflicts(root, &marks)
}

pub fn pulled_entries(root: &PairedRoot) -> Result<Vec<PulledEntry>> {
    let pushed = read_pushed(root)?;
    let marks = conflicts(root)?;
    let mut out = Vec::new();
    for manifest in manifests(root)? {
        let mut decks = Vec::new();
        for deck in &manifest.decks {
            let document = root.document_path(&manifest.kind, &manifest.entry, &deck.deck_id);
            let head = document_head(&document, &deck.deck_id)?;
            let pushed_phone = pushed.get(&deck.deck_id).map(|s| s.phone);
            let unpushed = head
                .as_ref()
                .is_some_and(|h| pushed_phone.is_none_or(|p| p != h.revision));
            let phone_saves = head
                .as_ref()
                .map_or(0, |h| h.revision.saturating_sub(pushed_phone.unwrap_or(0)));
            let phone_at_ms = head
                .as_ref()
                .and_then(|h| h.writer.as_ref().map(|w| w.at_ms));
            let phone_cards = head.as_ref().map_or(0, |h| h.cards);
            decks.push(DeckState {
                deck_id: deck.deck_id.clone(),
                path: deck.path.clone(),
                unpushed,
                phone_saves,
                phone_at_ms,
                phone_cards,
                conflict: marks.get(&deck.deck_id).cloned(),
            });
        }
        let fingerprint = crate::sync::entry_fingerprint(&manifest.files);
        out.push(PulledEntry {
            entry: manifest.entry,
            kind: manifest.kind,
            fingerprint,
            decks,
        });
    }
    Ok(out)
}

pub fn apply_unpacked(
    root: &PairedRoot,
    unpacked: &Path,
    hook: &mut dyn FnMut(&str) -> Result<()>,
) -> Result<PullReport> {
    if !unpacked.starts_with(root.staging()) {
        bail!(
            "an unpacked pull must sit under {}",
            root.staging().display()
        );
    }
    let manifest = read_manifest(&unpacked.join(MANIFEST_IN_ZIP))?;
    check_manifest(root, &manifest)?;
    let present = walk_files(unpacked)?;
    verify_files(unpacked, &manifest, &present)?;
    for deck in &manifest.decks {
        crate::sources::load_verified(unpacked, &deck.deck_id)?;
    }
    let previous_path = root.manifest_path(&manifest.entry);
    let previous = previous_path
        .exists()
        .then(|| read_manifest(&previous_path))
        .transpose()?;
    if let Some(previous) = &previous {
        check_manifest(root, previous)?;
        if previous.kind != manifest.kind {
            bail!(
                "entry `{}` was pulled as a {} and is now a {}",
                manifest.entry,
                previous.kind,
                manifest.kind
            );
        }
    }
    let owned_before: BTreeSet<String> = previous
        .iter()
        .flat_map(|p| p.files.iter().map(|f| f.path.clone()))
        .collect();
    let new_files: BTreeSet<String> = manifest.files.iter().map(|f| f.path.clone()).collect();
    let mut pushed = read_pushed(root)?;
    let mut marks = conflicts(root)?;
    let entry_root = root.entry_root(&manifest.kind, &manifest.entry);
    let mut report = PullReport {
        entry: manifest.entry.clone(),
        kind: manifest.kind.clone(),
        ..Default::default()
    };
    let mut plans: Vec<(SyncDeckDto, DocumentPlan)> = Vec::new();
    let mut keep_docs = BTreeSet::new();
    for deck in &manifest.decks {
        let rel = document_rel(&deck.deck_id);
        let live = rel_path(&entry_root, &rel);
        let head = document_head(&live, &deck.deck_id)?;
        if head.is_none() && live.is_file() && deck.revision.is_some() {
            report.replaced.push(deck.deck_id.clone());
        }
        let plan = document_plan(head.as_ref(), pushed.get(&deck.deck_id), deck.revision);
        match plan {
            DocumentPlan::Land => report.landed.push(deck.deck_id.clone()),
            DocumentPlan::KeepUnpushed => {
                report.kept.push(deck.deck_id.clone());
                keep_docs.insert(rel);
            }
            DocumentPlan::Conflict => {
                report.conflicts.push(deck.deck_id.clone());
                keep_docs.insert(rel);
            }
        }
        plans.push((deck.clone(), plan));
    }
    let new_deck_ids: BTreeSet<&str> = manifest
        .decks
        .iter()
        .map(|deck| deck.deck_id.as_str())
        .collect();
    let mut retained: BTreeSet<String> = BTreeSet::new();
    if let Some(previous) = &previous {
        for deck in &previous.decks {
            if new_deck_ids.contains(deck.deck_id.as_str()) {
                continue;
            }
            let live = rel_path(&entry_root, &document_rel(&deck.deck_id));
            let head = document_head(&live, &deck.deck_id)?;
            let unpushed = head.as_ref().is_some_and(|h| {
                pushed
                    .get(&deck.deck_id)
                    .is_none_or(|s| s.phone != h.revision)
            });
            if !unpushed && !marks.contains_key(&deck.deck_id) {
                continue;
            }
            report.kept.push(deck.deck_id.clone());
            retained.extend(member_files(previous, deck));
        }
    }
    std::fs::remove_file(unpacked.join(MANIFEST_IN_ZIP))?;
    for (deck, plan) in &plans {
        let rel = document_rel(&deck.deck_id);
        let staged = rel_path(unpacked, &rel);
        let live = rel_path(&entry_root, &rel);
        match plan {
            DocumentPlan::Land => {}
            DocumentPlan::KeepUnpushed => {
                if staged.exists() {
                    std::fs::remove_file(&staged)?;
                }
                if manifest.kind == KIND_WORKSPACE {
                    std::fs::create_dir_all(staged.parent().unwrap_or(unpacked))?;
                    std::fs::copy(&live, &staged)?;
                }
            }
            DocumentPlan::Conflict => {
                if staged.exists() {
                    std::fs::rename(&staged, pulled_path(&staged))?;
                }
                if manifest.kind == KIND_WORKSPACE {
                    std::fs::create_dir_all(staged.parent().unwrap_or(unpacked))?;
                    std::fs::copy(&live, &staged)?;
                }
            }
        }
    }
    let next_path = next_manifest_path(&previous_path);
    hook("manifest-next")?;
    write_json_atomic(&next_path, &manifest)?;
    keep_unchanged_modified_times(&entry_root, unpacked, &manifest.files)?;
    if manifest.kind == KIND_WORKSPACE {
        if entry_root.is_dir() {
            for rel in walk_files(&entry_root)? {
                let carried = retained.contains(&rel);
                if (owned_before.contains(&rel) && !carried) || rel == MANIFEST_IN_ZIP {
                    continue;
                }
                let dest = rel_path(unpacked, &rel);
                if dest.exists() {
                    continue;
                }
                std::fs::create_dir_all(dest.parent().unwrap_or(unpacked))?;
                std::fs::copy(rel_path(&entry_root, &rel), &dest)?;
                if !carried && !stays_on_phone(&rel) {
                    report.phone_only.push(rel);
                }
            }
        }
        for rel in &owned_before {
            if !new_files.contains(rel)
                && !keep_docs.contains(rel)
                && !retained.contains(rel)
                && rel_path(&entry_root, rel).exists()
            {
                report.removed.push(rel.clone());
            }
        }
        let old = old_path(&entry_root);
        hook("swap-out")?;
        if entry_root.exists() {
            std::fs::rename(&entry_root, &old)?;
        }
        hook("swap-in")?;
        std::fs::rename(unpacked, &entry_root)?;
        hook("swap-done")?;
        if old.exists() {
            std::fs::remove_dir_all(&old)?;
        }
    } else {
        for rel in &owned_before {
            if new_files.contains(rel) || keep_docs.contains(rel) || retained.contains(rel) {
                continue;
            }
            let live = rel_path(&root.dir, rel);
            if live.exists() {
                hook(&format!("remove:{rel}"))?;
                std::fs::remove_file(&live)?;
                report.removed.push(rel.clone());
            }
        }
        for (rel, is_dir) in landing_units(unpacked, &manifest.entry)? {
            hook(&format!("land:{rel}"))?;
            let src = rel_path(unpacked, &rel);
            let dest = rel_path(&root.dir, &rel);
            std::fs::create_dir_all(dest.parent().unwrap_or(&root.dir))?;
            if is_dir {
                let old = old_path(&dest);
                if dest.exists() {
                    if rel.starts_with(crate::sources::ROOT) {
                        carry_roots(&dest, &src)?;
                    }
                    std::fs::rename(&dest, &old)?;
                }
                std::fs::rename(&src, &dest)?;
                if old.exists() {
                    std::fs::remove_dir_all(&old)?;
                }
            } else {
                std::fs::rename(&src, &dest)?;
            }
        }
        std::fs::remove_dir_all(unpacked)?;
    }
    hook("manifest")?;
    std::fs::rename(&next_path, &previous_path)?;
    hook("state")?;
    for (deck, plan) in &plans {
        let live = rel_path(&entry_root, &document_rel(&deck.deck_id));
        match plan {
            DocumentPlan::Land => {
                match (deck.revision, document_head(&live, &deck.deck_id)?) {
                    (Some(desktop), Some(head)) => {
                        pushed.insert(
                            deck.deck_id.clone(),
                            Pushed {
                                desktop: Some(desktop),
                                phone: head.revision,
                            },
                        );
                    }
                    _ => {
                        pushed.remove(&deck.deck_id);
                    }
                }
                marks.remove(&deck.deck_id);
            }
            DocumentPlan::KeepUnpushed => {}
            DocumentPlan::Conflict => {
                let pulled = document_head(&pulled_path(&live), &deck.deck_id)?;
                marks.insert(
                    deck.deck_id.clone(),
                    Conflict::Pull {
                        pulled_revision: deck.revision,
                        pulled_writer: pulled.and_then(|h| h.writer),
                    },
                );
            }
        }
    }
    write_pushed(root, &pushed)?;
    write_conflicts(root, &marks)?;
    Ok(report)
}

fn pulled_path(document: &Path) -> PathBuf {
    let mut name = document.file_name().unwrap_or_default().to_os_string();
    name.push(PULLED_SUFFIX);
    document.with_file_name(name)
}

fn old_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(OLD_SUFFIX);
    path.with_file_name(name)
}

/// Assets and sources land per deck directory (one rename), everything else
/// per file, the deck file last so a crash never shows a new deck beside old
/// parts.
fn landing_units(unpacked: &Path, deck_file: &str) -> Result<Vec<(String, bool)>> {
    let mut units: Vec<(String, bool)> = Vec::new();
    let mut seen = BTreeSet::new();
    for rel in walk_files(unpacked)? {
        if let Some(dir) = per_deck_unit(&rel) {
            if seen.insert(dir.clone()) {
                units.push((dir, true));
            }
        } else if rel != deck_file {
            units.push((rel, false));
        }
    }
    if unpacked.join(deck_file).is_file() {
        units.push((deck_file.to_string(), false));
    }
    Ok(units)
}

fn next_manifest_path(manifest_path: &Path) -> PathBuf {
    let mut name = manifest_path.file_name().unwrap_or_default().to_os_string();
    name.push(NEXT_SUFFIX);
    manifest_path.with_file_name(name)
}

fn settle_next_manifest(
    root: &PairedRoot,
    entry: &str,
    unpacked_present: bool,
) -> Result<Option<String>> {
    let manifest_path = root.manifest_path(entry);
    let next = next_manifest_path(&manifest_path);
    if !next.is_file() {
        return Ok(None);
    }
    if unpacked_present {
        std::fs::remove_file(&next)?;
        return Ok(Some(format!("discarded the staged manifest for {entry}")));
    }
    std::fs::rename(&next, &manifest_path)?;
    Ok(Some(format!("promoted the staged manifest for {entry}")))
}

fn staged_entries(root: &PairedRoot) -> BTreeSet<String> {
    let Ok(entries) = std::fs::read_dir(root.staging()) else {
        return BTreeSet::new();
    };
    entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect()
}

pub fn recover(root: &PairedRoot) -> Result<Vec<String>> {
    let mut actions = Vec::new();
    let unpacked = staged_entries(root);
    for dir in [
        root.dir.clone(),
        root.dir.join(crate::assets::ROOT),
        root.dir.join(crate::sources::ROOT),
    ] {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries {
            let path = entry?.path();
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let Some(live_name) = name.strip_suffix(OLD_SUFFIX) else {
                continue;
            };
            if !path.is_dir() {
                continue;
            }
            let live = dir.join(live_name);
            if live.exists() {
                std::fs::remove_dir_all(&path)?;
                actions.push(format!("removed {name}"));
            } else {
                std::fs::rename(&path, &live)?;
                actions.push(format!("restored {live_name}"));
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir(root.private().join(PULL_DIR)) {
        let mut names: Vec<String> = entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        for name in names {
            let Some(entry) = name.strip_suffix(&format!(".json{NEXT_SUFFIX}")) else {
                continue;
            };
            if let Some(action) = settle_next_manifest(root, entry, unpacked.contains(entry))? {
                actions.push(action);
            }
        }
    }
    if root.staging().exists() {
        std::fs::remove_dir_all(root.staging())?;
        actions.push("cleared staging".to_string());
    }
    Ok(actions)
}

pub fn resolve_conflict(root: &PairedRoot, deck_id: &str, choice: Choice) -> Result<Resolution> {
    let mut marks = conflicts(root)?;
    let Some(mark) = marks.remove(deck_id) else {
        bail!("no conflict is recorded for `{deck_id}`");
    };
    let manifest = manifests(root)?
        .into_iter()
        .find(|m| m.decks.iter().any(|d| d.deck_id == deck_id))
        .with_context(|| format!("no pulled entry carries `{deck_id}`"))?;
    let document = root.document_path(&manifest.kind, &manifest.entry, deck_id);
    let mut pushed = read_pushed(root)?;
    let resolution = match (mark, choice) {
        (
            Conflict::Pull {
                pulled_revision, ..
            },
            Choice::TakeDesktop,
        ) => {
            let pulled = pulled_path(&document);
            if pulled.exists() {
                std::fs::rename(&pulled, &document)?;
            } else if document.exists() {
                std::fs::remove_file(&document)?;
            }
            match (pulled_revision, document_head(&document, deck_id)?) {
                (Some(desktop), Some(head)) => {
                    pushed.insert(
                        deck_id.to_string(),
                        Pushed {
                            desktop: Some(desktop),
                            phone: head.revision,
                        },
                    );
                }
                _ => {
                    pushed.remove(deck_id);
                }
            }
            Resolution::Done
        }
        (
            Conflict::Pull {
                pulled_revision, ..
            },
            Choice::KeepPhone,
        ) => {
            let pulled = pulled_path(&document);
            if pulled.exists() {
                std::fs::remove_file(&pulled)?;
            }
            let head = document_head(&document, deck_id)?
                .with_context(|| format!("the phone holds no document for `{deck_id}`"))?;
            pushed.entry(deck_id.to_string()).or_default().desktop = pulled_revision;
            Resolution::Push(PushItem {
                deck_id: deck_id.to_string(),
                entry: manifest.entry,
                document,
                base: pulled_revision,
                phone_revision: head.revision,
            })
        }
        (
            Conflict::Push {
                desktop_revision, ..
            },
            Choice::KeepPhone,
        ) => {
            let head = document_head(&document, deck_id)?
                .with_context(|| format!("the phone holds no document for `{deck_id}`"))?;
            pushed.entry(deck_id.to_string()).or_default().desktop = desktop_revision;
            Resolution::Push(PushItem {
                deck_id: deck_id.to_string(),
                entry: manifest.entry,
                document,
                base: desktop_revision,
                phone_revision: head.revision,
            })
        }
        (Conflict::Push { .. }, Choice::TakeDesktop) => {
            if let Some(head) = document_head(&document, deck_id)? {
                pushed.entry(deck_id.to_string()).or_default().phone = head.revision;
            }
            Resolution::Pull {
                entry: manifest.entry,
            }
        }
    };
    write_pushed(root, &pushed)?;
    write_conflicts(root, &marks)?;
    Ok(resolution)
}

pub fn remove_entry(root: &PairedRoot, entry: &str) -> Result<()> {
    let all = manifests(root)?;
    let manifest = all
        .iter()
        .find(|m| m.entry == entry)
        .with_context(|| format!("`{entry}` is not a pulled entry"))?;
    let others: Vec<&SyncPullManifest> = all.iter().filter(|m| m.entry != entry).collect();
    let entry_root = root.entry_root(&manifest.kind, entry);
    if manifest.kind == KIND_WORKSPACE {
        if entry_root.exists() {
            std::fs::remove_dir_all(&entry_root)?;
        }
    } else {
        let mut seen = BTreeSet::new();
        for file in &manifest.files {
            let unit = per_deck_unit(&file.path).unwrap_or_else(|| file.path.clone());
            if !seen.insert(unit.clone()) {
                continue;
            }
            let shared = others.iter().any(|m| {
                m.files
                    .iter()
                    .any(|f| f.path == unit || f.path.starts_with(&format!("{unit}/")))
            });
            if shared {
                continue;
            }
            let live = rel_path(&root.dir, &unit);
            if live.is_dir() {
                std::fs::remove_dir_all(&live)?;
            } else if live.exists() {
                std::fs::remove_file(&live)?;
            }
        }
    }
    let mut pushed = read_pushed(root)?;
    let mut marks = conflicts(root)?;
    for deck in &manifest.decks {
        let elsewhere = others
            .iter()
            .any(|m| m.decks.iter().any(|d| d.deck_id == deck.deck_id));
        if !elsewhere {
            pushed.remove(&deck.deck_id);
            marks.remove(&deck.deck_id);
        }
    }
    std::fs::remove_file(root.manifest_path(entry))?;
    write_pushed(root, &pushed)?;
    write_conflicts(root, &marks)
}

pub fn orphans(root: &PairedRoot, listed: &[String]) -> Result<Vec<String>> {
    Ok(manifests(root)?
        .into_iter()
        .map(|manifest| manifest.entry)
        .filter(|entry| !listed.contains(entry))
        .collect())
}

pub fn tidy_renamed(root: &PairedRoot, listed: &[String]) -> Result<Vec<(String, String)>> {
    let all = manifests(root)?;
    let states = pulled_entries(root)?;
    let mut renamed = Vec::new();
    for manifest in &all {
        if listed.contains(&manifest.entry) || manifest.decks.is_empty() {
            continue;
        }
        let dirty = states.iter().any(|s| {
            s.entry == manifest.entry && s.decks.iter().any(|d| d.unpushed || d.conflict.is_some())
        });
        if dirty || has_phone_only(root, manifest)? {
            continue;
        }
        let target = all.iter().find(|other| {
            other.entry != manifest.entry
                && listed.contains(&other.entry)
                && manifest
                    .decks
                    .iter()
                    .all(|d| other.decks.iter().any(|o| o.deck_id == d.deck_id))
        });
        if let Some(target) = target {
            renamed.push((manifest.entry.clone(), target.entry.clone()));
        }
    }
    for (old, _) in &renamed {
        remove_entry(root, old)?;
    }
    Ok(renamed)
}

fn has_phone_only(root: &PairedRoot, manifest: &SyncPullManifest) -> Result<bool> {
    if manifest.kind != KIND_WORKSPACE {
        return Ok(false);
    }
    let entry_root = root.entry_root(&manifest.kind, &manifest.entry);
    if !entry_root.is_dir() {
        return Ok(false);
    }
    let owned: BTreeSet<&str> = manifest.files.iter().map(|f| f.path.as_str()).collect();
    Ok(walk_files(&entry_root)?
        .iter()
        .any(|rel| !owned.contains(rel.as_str()) && !stays_on_phone(rel)))
}

pub fn needs_space(compressed: u64, unpacked: u64) -> u64 {
    compressed.saturating_add(unpacked)
}

#[cfg(all(unix, feature = "sync-client"))]
pub fn free_space(path: &Path) -> Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes())
        .with_context(|| format!("{} holds a NUL byte", path.display()))?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: c_path is a valid NUL-terminated string and stat is a zeroed
    // struct the call fills in.
    let code = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
    if code != 0 {
        return Err(std::io::Error::last_os_error())
            .with_context(|| format!("cannot stat the filesystem of {}", path.display()));
    }
    Ok((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
}

fn keep_unchanged_modified_times(
    entry_root: &Path,
    unpacked: &Path,
    files: &[SyncFileDto],
) -> Result<()> {
    for file in files {
        let live = rel_path(entry_root, &file.path);
        let meta = match std::fs::metadata(&live) {
            Ok(meta) => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(error).with_context(|| format!("cannot stat {}", live.display()));
            }
        };
        let staged = rel_path(unpacked, &file.path);
        if !meta.is_file() || meta.len() != file.bytes || !staged.is_file() {
            continue;
        }
        let (_, live_fingerprint) = fingerprint_reader(std::fs::File::open(&live)?)?;
        if live_fingerprint != file.fingerprint {
            continue;
        }
        std::fs::File::options()
            .write(true)
            .open(&staged)?
            .set_modified(meta.modified()?)?;
    }
    Ok(())
}

#[cfg(feature = "sync-client")]
pub fn unpack(zip_path: &Path, dest: &Path) -> Result<()> {
    let file = std::fs::File::open(zip_path)
        .with_context(|| format!("cannot open {}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .with_context(|| format!("{} is not a readable zip archive", zip_path.display()))?;
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index)?;
        if entry.is_symlink() {
            let name = entry.name()?.trim_end_matches('/').to_string();
            bail!("`{name}` is a link, and a pull lands files only");
        }
    }
    archive
        .extract(dest)
        .with_context(|| format!("cannot extract {}", zip_path.display()))?;
    Ok(())
}

#[cfg(feature = "sync-client")]
pub fn apply_pull(
    root: &PairedRoot,
    entry: &str,
    zip_path: &Path,
    hook: &mut dyn FnMut(&str) -> Result<()>,
) -> Result<PullReport> {
    check_entry_name(entry)?;
    let dest = root.staging().join(entry);
    if dest.exists() {
        std::fs::remove_dir_all(&dest)?;
    }
    std::fs::create_dir_all(&dest)?;
    let result = unpack(zip_path, &dest).and_then(|()| apply_unpacked(root, &dest, hook));
    if result.is_err() {
        let unpacked_present = dest.exists();
        if unpacked_present {
            std::fs::remove_dir_all(&dest)?;
        }
        settle_next_manifest(root, entry, unpacked_present)?;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        store::Store,
        sync::{SyncFileDto, SyncPullManifest},
    };

    const ROOT_ID: &str = "root-9w2c7x4k1m8q3z5t0v6b2n4d8f";
    const DECK_A: &str = "deck-9w2c7x4k1m8q3z5t0v6b2n4d8f";
    const DECK_B: &str = "deck-9w2c7x4k1m8q3z5t0v6b2n4d8g";
    const DECK_C: &str = "deck-9w2c7x4k1m8q3z5t0v6b2n4d8h";

    #[test]
    fn a_root_dir_is_derived_only_from_a_canonical_root_id() {
        let support = Path::new("/phone-support");
        assert_eq!(
            root_dir(support, ROOT_ID).unwrap(),
            support.join(PAIRED_DIR).join(ROOT_ID)
        );
        for bad in [
            "../../decks",
            "/outside",
            "root-abc",
            "root-",
            "",
            "root-9W2C7X4K1M8Q3Z5T0V6B2N4D8F",
            "root-9w2c7x4k1m8q3z5t0v6b2n4d8f/x",
            "9w2c7x4k1m8q3z5t0v6b2n4d8f",
        ] {
            assert!(
                root_dir(support, bad).is_err(),
                "{bad:?} must not derive a root dir"
            );
        }
    }

    fn fresh_root() -> (tempfile::TempDir, PairedRoot) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(PAIRED_DIR).join(ROOT_ID);
        std::fs::create_dir_all(&dir).unwrap();
        (tmp, PairedRoot::new(dir))
    }

    /// A progress document with `saves` saves, so `revision == saves`.
    fn document_bytes(deck_id: &str, saves: u64) -> Vec<u8> {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(format!("{deck_id}.json"));
        for _ in 0..saves {
            let store = Store::open_deck(&path, deck_id, "subject").unwrap();
            store.save().unwrap();
        }
        std::fs::read(&path).unwrap()
    }

    fn bump(path: &Path, deck_id: &str) {
        Store::open_deck(path, deck_id, "subject")
            .unwrap()
            .save()
            .unwrap();
    }

    fn bump_as(path: &Path, deck_id: &str, device: &str) {
        let mut store = Store::open_deck(path, deck_id, "subject").unwrap();
        store.device = Some(device.to_string());
        store.save().unwrap();
    }

    fn revision(path: &Path, deck_id: &str) -> Option<u64> {
        document_head(path, deck_id).unwrap().map(|h| h.revision)
    }

    fn manifest_json(root: &PairedRoot, entry: &str) -> String {
        serde_json::to_string(&read_manifest(&root.manifest_path(entry)).unwrap()).unwrap()
    }

    struct Bundle<'a> {
        entry: &'a str,
        kind: &'a str,
        files: Vec<(String, Vec<u8>)>,
        decks: Vec<(String, String, Option<u64>)>,
    }

    impl<'a> Bundle<'a> {
        fn new(entry: &'a str, kind: &'a str) -> Self {
            Self {
                entry,
                kind,
                files: Vec::new(),
                decks: Vec::new(),
            }
        }

        fn file(mut self, rel: &str, bytes: &[u8]) -> Self {
            self.files.push((rel.to_string(), bytes.to_vec()));
            self
        }

        fn deck(mut self, rel: &str, deck_id: &str, saves: Option<u64>) -> Self {
            if let Some(saves) = saves {
                self.files
                    .push((document_rel(deck_id), document_bytes(deck_id, saves)));
            }
            self.decks
                .push((rel.to_string(), deck_id.to_string(), saves));
            self
        }

        fn manifest(&self, root_id: &str) -> SyncPullManifest {
            SyncPullManifest {
                version: SYNC_PULL_MANIFEST_VERSION,
                root_id: root_id.to_string(),
                entry: self.entry.to_string(),
                kind: self.kind.to_string(),
                files: self
                    .files
                    .iter()
                    .map(|(path, bytes)| SyncFileDto {
                        path: path.clone(),
                        bytes: bytes.len() as u64,
                        fingerprint: fingerprint(bytes),
                    })
                    .collect(),
                decks: self
                    .decks
                    .iter()
                    .map(|(path, deck_id, revision)| SyncDeckDto {
                        path: path.clone(),
                        deck_id: deck_id.clone(),
                        revision: *revision,
                    })
                    .collect(),
            }
        }

        /// Writes the unpacked pull under the root's staging directory.
        fn unpack(&self, root: &PairedRoot) -> PathBuf {
            self.unpack_with(root, self.manifest(&root.root_id()))
        }

        fn unpack_with(&self, root: &PairedRoot, manifest: SyncPullManifest) -> PathBuf {
            let dir = root.staging().join(self.entry);
            if dir.exists() {
                std::fs::remove_dir_all(&dir).unwrap();
            }
            for (rel, bytes) in &self.files {
                let path = rel_path(&dir, rel);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, bytes).unwrap();
            }
            let manifest_path = dir.join(MANIFEST_IN_ZIP);
            std::fs::create_dir_all(manifest_path.parent().unwrap()).unwrap();
            std::fs::write(manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
            dir
        }
    }

    fn apply(root: &PairedRoot, bundle: &Bundle) -> PullReport {
        let dir = bundle.unpack(root);
        apply_unpacked(root, &dir, &mut |_| Ok(())).unwrap()
    }

    fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
        if !dir.is_dir() {
            return BTreeMap::new();
        }
        walk_files(dir)
            .unwrap()
            .into_iter()
            .map(|rel| {
                let bytes = std::fs::read(rel_path(dir, &rel)).unwrap();
                (rel, bytes)
            })
            .collect()
    }

    fn desktop_owned(root: &PairedRoot, bundle: &Bundle) -> BTreeMap<String, Vec<u8>> {
        let entry_root = root.entry_root(bundle.kind, bundle.entry);
        bundle
            .files
            .iter()
            .map(|(rel, _)| {
                (
                    rel.clone(),
                    std::fs::read(rel_path(&entry_root, rel)).unwrap(),
                )
            })
            .collect()
    }

    fn workspace_bundle<'a>() -> Bundle<'a> {
        Bundle::new("Biology", KIND_WORKSPACE)
            .file("alix.toml", b"title = \"Biology\"\n")
            .file("alix.local.toml", b"[review]\n")
            .file("decks/cells.md", b"## q\na\n")
            .file("decks/cells.local.md", b"note\n")
            .file("assets/icon.svg", b"<svg/>")
            .file(&format!("augment/{DECK_A}.json"), b"{}")
            .deck("decks/cells.md", DECK_A, Some(3))
            .deck("decks/organs.md", DECK_B, None)
            .file("decks/organs.md", b"## q2\na2\n")
    }

    fn deck_bundle<'a>() -> Bundle<'a> {
        Bundle::new("physics.md", KIND_DECK)
            .file("physics.md", b"## q\na\n")
            .file("physics.local.md", b"note\n")
            .file("alix.local.toml", b"[review]\n")
            .file(&format!("augment/{DECK_C}.json"), b"{}")
            .file(&format!("assets/{DECK_C}/one.png"), b"png")
            .deck("physics.md", DECK_C, Some(2))
    }

    #[test]
    fn a_first_pull_lands_every_entry_shape_byte_for_byte() {
        for bundle in [workspace_bundle(), deck_bundle()] {
            let (_tmp, root) = fresh_root();
            let report = apply(&root, &bundle);
            let expected: BTreeMap<String, Vec<u8>> = bundle.files.iter().cloned().collect();
            assert_eq!(
                desktop_owned(&root, &bundle),
                expected,
                "{}: tree",
                bundle.entry
            );
            assert!(
                root.manifest_path(bundle.entry).is_file(),
                "{}: manifest",
                bundle.entry
            );
            assert!(
                !root.staging().join(bundle.entry).exists(),
                "{}: staging",
                bundle.entry
            );
            assert_eq!(report.kept, Vec::<String>::new(), "{}: kept", bundle.entry);
            assert_eq!(
                report.conflicts,
                Vec::<String>::new(),
                "{}: conflicts",
                bundle.entry
            );
            let pushed = read_pushed(&root).unwrap();
            for (_, deck_id, saves) in &bundle.decks {
                match saves {
                    Some(saves) => assert_eq!(
                        pushed.get(deck_id),
                        Some(&Pushed {
                            desktop: Some(*saves),
                            phone: *saves
                        }),
                        "{}: pushed state of {deck_id}",
                        bundle.entry
                    ),
                    None => assert!(!pushed.contains_key(deck_id), "{}: no state", bundle.entry),
                }
            }
        }
    }

    #[test]
    fn a_second_pull_replaces_removes_and_carries_by_ownership() {
        let (_tmp, root) = fresh_root();
        apply(&root, &workspace_bundle());
        let entry_root = root.entry_root(KIND_WORKSPACE, "Biology");
        let mine = entry_root.join("decks/mine.md");
        std::fs::write(&mine, b"## phone\nborn\n").unwrap();
        let organs_doc = entry_root.join(document_rel(DECK_B));
        bump(&organs_doc, DECK_B);
        let second = Bundle::new("Biology", KIND_WORKSPACE)
            .file("alix.toml", b"title = \"Biology 2\"\n")
            .file("alix.local.toml", b"[review]\n")
            .file("decks/cell-biology.md", b"## q\na\n")
            .file("decks/cells.local.md", b"note\n")
            .file(&format!("augment/{DECK_A}.json"), b"{}")
            .deck("decks/cell-biology.md", DECK_A, Some(4))
            .deck("decks/organs.md", DECK_B, None)
            .file("decks/organs.md", b"## q2\na2\n");
        let report = apply(&root, &second);
        let expected: BTreeMap<String, Vec<u8>> = second.files.iter().cloned().collect();
        assert_eq!(
            desktop_owned(&root, &second),
            expected,
            "desktop-owned tree"
        );
        assert!(
            !entry_root.join("decks/cells.md").exists(),
            "renamed member's old file"
        );
        assert!(
            !entry_root.join("assets/icon.svg").exists(),
            "removed entry-level file"
        );
        assert_eq!(
            std::fs::read(&mine).unwrap(),
            b"## phone\nborn\n",
            "phone-only deck"
        );
        assert_eq!(
            revision(&organs_doc, DECK_B),
            Some(1),
            "phone-only document"
        );
        assert_eq!(report.phone_only, vec!["decks/mine.md".to_string()]);
        assert_eq!(
            report.removed,
            vec!["assets/icon.svg".to_string(), "decks/cells.md".to_string()]
        );
        assert_eq!(report.landed, vec![DECK_A.to_string()]);
        assert_eq!(
            report.kept,
            vec![DECK_B.to_string()],
            "a phone-born document the desktop still lacks"
        );
    }

    #[test]
    fn a_deleted_member_with_unpushed_progress_keeps_its_files_and_document() {
        let (_tmp, root) = fresh_root();
        apply(&root, &workspace_bundle());
        let entry_root = root.entry_root(KIND_WORKSPACE, "Biology");
        let cells_doc = entry_root.join(document_rel(DECK_A));
        bump(&cells_doc, DECK_A);
        let second = Bundle::new("Biology", KIND_WORKSPACE)
            .file("alix.toml", b"title = \"Biology\"\n")
            .file("decks/organs.md", b"## q2\na2\n")
            .deck("decks/organs.md", DECK_B, None);
        let report = apply(&root, &second);
        for rel in [
            "decks/cells.md".to_string(),
            "decks/cells.local.md".to_string(),
            format!("augment/{DECK_A}.json"),
            document_rel(DECK_A),
        ] {
            assert!(
                entry_root.join(&rel).is_file(),
                "retained member file {rel}"
            );
        }
        assert_eq!(
            revision(&cells_doc, DECK_A),
            Some(4),
            "the unpushed document keeps its revision"
        );
        assert_eq!(
            report.kept,
            vec![DECK_A.to_string()],
            "kept names the deleted member"
        );
        assert_eq!(
            report.removed,
            vec!["alix.local.toml".to_string(), "assets/icon.svg".to_string()],
            "removed excludes the retained member"
        );
        assert!(
            !report
                .phone_only
                .iter()
                .any(|p| p.starts_with("decks/cells")),
            "retained files are not phone-only rows: {:?}",
            report.phone_only
        );
    }

    #[test]
    fn a_deleted_member_without_phone_progress_is_removed() {
        let (_tmp, root) = fresh_root();
        apply(&root, &workspace_bundle());
        let entry_root = root.entry_root(KIND_WORKSPACE, "Biology");
        let second = Bundle::new("Biology", KIND_WORKSPACE)
            .file("alix.toml", b"title = \"Biology\"\n")
            .file("decks/organs.md", b"## q2\na2\n")
            .deck("decks/organs.md", DECK_B, None);

        let report = apply(&root, &second);

        for rel in [
            "decks/cells.md".to_string(),
            "decks/cells.local.md".to_string(),
            format!("augment/{DECK_A}.json"),
            document_rel(DECK_A),
        ] {
            assert!(
                !entry_root.join(&rel).exists(),
                "clean deleted member file survived: {rel}"
            );
        }
        assert!(
            !report.kept.contains(&DECK_A.to_string()),
            "clean deleted member was reported as kept"
        );
    }

    #[test]
    fn an_unreadable_progress_document_is_not_pushed_and_the_next_pull_replaces_it() {
        let (_tmp, root) = fresh_root();
        apply(&root, &workspace_bundle());
        let document = root.document_path(KIND_WORKSPACE, "Biology", DECK_A);
        std::fs::write(&document, br#"{"version":1,"not_a_progress_field":true}"#).unwrap();

        let pushes =
            plan_pushes(&root).expect("planning: an unreadable document does not fail the sync");
        assert!(
            pushes.iter().all(|item| item.deck_id != DECK_A),
            "planning: the unreadable document is not pushed: {pushes:?}"
        );

        let report = apply(&root, &workspace_bundle());
        assert_eq!(
            vec![DECK_A.to_string()],
            report.replaced,
            "pull: the unreadable document is reported as replaced"
        );
        assert_eq!(
            Some(3),
            revision(&document, DECK_A),
            "pull: the desktop copy now stands in its place"
        );
    }

    #[test]
    fn a_pull_keeps_a_removed_member_with_unpushed_progress_reviewable() {
        let (_tmp, root) = fresh_root();
        apply(&root, &workspace_bundle());
        let entry = root.entry_root(KIND_WORKSPACE, "Biology");
        let member = entry.join("decks/cells.md");
        let document = root.document_path(KIND_WORKSPACE, "Biology", DECK_A);
        bump(&document, DECK_A);
        let item = plan_pushes(&root).unwrap().remove(0);
        record_push(&root, &item, PushOutcome::NotServed).unwrap();

        let without_reviewed_member = Bundle::new("Biology", KIND_WORKSPACE)
            .file("alix.toml", b"title = \"Biology\"\n")
            .file("decks/organs.md", b"## q2\na2\n")
            .deck("decks/organs.md", DECK_B, None);
        let report = apply(&root, &without_reviewed_member);

        assert!(
            member.is_file(),
            "the deleted desktop member must stay reviewable after its push was refused"
        );
        assert_eq!(
            revision(&document, DECK_A),
            Some(4),
            "the unpushed phone document must survive the pull"
        );
        assert!(
            report.kept.contains(&DECK_A.to_string()),
            "the sync report must name the kept orphan"
        );
        assert!(
            plan_pushes(&root)
                .unwrap()
                .iter()
                .any(|item| item.deck_id == DECK_A),
            "the kept orphan must remain pushable and reviewable"
        );
    }

    #[test]
    fn pulled_entries_count_the_phone_saves_since_the_last_push_and_their_time() {
        let (_tmp, root) = fresh_root();
        apply(&root, &deck_bundle());
        let doc = root.document_path(KIND_DECK, "physics.md", DECK_C);
        let state = |root: &PairedRoot| pulled_entries(root).unwrap().remove(0).decks.remove(0);
        let landed = state(&root);
        assert_eq!(
            (landed.unpushed, landed.phone_saves),
            (false, 0),
            "landed: nothing the phone wrote"
        );

        bump_as(&doc, DECK_C, "phone");
        bump_as(&doc, DECK_C, "phone");
        let reviewed = state(&root);
        let head = document_head(&doc, DECK_C).unwrap().unwrap();
        assert_eq!(
            (reviewed.unpushed, reviewed.phone_saves),
            (true, 2),
            "two saves since the pull"
        );
        assert_eq!(
            reviewed.phone_at_ms,
            head.writer.map(|w| w.at_ms),
            "the last phone save's time"
        );
        assert!(
            reviewed.phone_at_ms.is_some(),
            "a phone save stamps its writer"
        );

        let items = plan_pushes(&root).unwrap();
        record_push(&root, &items[0], PushOutcome::Accepted { revision: 3 }).unwrap();
        let pushed = state(&root);
        assert_eq!(
            (pushed.unpushed, pushed.phone_saves),
            (false, 0),
            "pushed: nothing left to discard"
        );
    }

    #[test]
    fn pulled_entries_count_the_cards_with_progress_in_the_phone_document() {
        let (_tmp, root) = fresh_root();
        apply(&root, &deck_bundle());
        let doc = root.document_path(KIND_DECK, "physics.md", DECK_C);
        let state = |root: &PairedRoot| pulled_entries(root).unwrap().remove(0).decks.remove(0);

        bump_as(&doc, DECK_C, "phone");
        assert_eq!(
            state(&root).phone_cards,
            0,
            "a settings-only save holds no card progress"
        );

        let mut store = Store::open_deck(&doc, DECK_C, "subject").unwrap();
        store.get_or_insert("card-a");
        store.get_or_insert("card-b");
        store.save().unwrap();
        assert_eq!(state(&root).phone_cards, 2, "two cards with progress");
    }

    #[test]
    fn pulled_entries_count_a_never_pushed_phone_document_from_zero() {
        let (_tmp, root) = fresh_root();
        apply(&root, &workspace_bundle());
        let doc = root.document_path(KIND_WORKSPACE, "Biology", DECK_B);
        let state = |root: &PairedRoot| {
            pulled_entries(root)
                .unwrap()
                .remove(0)
                .decks
                .into_iter()
                .find(|deck| deck.deck_id == DECK_B)
                .unwrap()
        };
        let landed = state(&root);
        assert_eq!(
            (landed.unpushed, landed.phone_saves, landed.phone_at_ms),
            (false, 0, None),
            "a pull with no desktop document starts with no phone history"
        );

        bump_as(&doc, DECK_B, "phone");
        let reviewed = state(&root);
        let head = document_head(&doc, DECK_B).unwrap().unwrap();
        assert_eq!(
            (reviewed.unpushed, reviewed.phone_saves),
            (true, 1),
            "the first never-pushed phone save starts the count at one"
        );
        assert_eq!(
            reviewed.phone_at_ms,
            head.writer.map(|writer| writer.at_ms),
            "the never-pushed document reports its first phone save time"
        );
    }

    #[test]
    fn a_card_new_on_both_copies_keeps_one_id_for_phone_history_and_exam_scope() {
        let (_tmp, root) = fresh_root();
        let desktop = tempfile::tempdir().unwrap();
        let desktop_deck = desktop.path().join("physics.md");
        std::fs::write(
            &desktop_deck,
            format!("---\nformat-version: 1\nid: \"{DECK_C}\"\n---\n## new\nb\n"),
        )
        .unwrap();
        let pull = |root: &PairedRoot| {
            let catalog = crate::sync::SyncCatalog::load(
                desktop.path(),
                &crate::recent::RecentDecks::load(desktop.path().join("recent.json")),
                &mut crate::cache::DeckCache::default(),
            )
            .unwrap();
            let staged = catalog
                .stage_pull("physics.md", &root.root_id(), &root.staging())
                .unwrap();
            apply_unpacked(root, &staged.root, &mut |_| Ok(())).unwrap();
        };

        pull(&root);
        let phone_deck = rel_path(&root.entry_root(KIND_DECK, "physics.md"), "physics.md");
        let phone_id = crate::assemble::stamp_and_load_deck(&phone_deck)
            .unwrap()
            .cards[0]
            .id()
            .unwrap();
        let doc = root.document_path(KIND_DECK, "physics.md", DECK_C);
        let mut phone = Store::open_deck(&doc, DECK_C, "subject").unwrap();
        let card_ids = |deck: &crate::deck::Deck| -> Vec<String> {
            crate::exam_status::exam_topics(deck, None)
                .into_iter()
                .flat_map(|topic| topic.card_ids)
                .collect()
        };
        let asked = card_ids(&crate::deck::Deck::load(&phone_deck).unwrap());
        let known = card_ids(&crate::exam::open_for_exam(&desktop_deck).unwrap());
        assert!(
            !asked.is_empty() && asked == known,
            "a phone sitting's card scope: asked {asked:?}, desktop knows {known:?}"
        );
        phone.get_or_insert(&phone_id).total_reviews = 1;
        phone.save().unwrap();
        crate::assemble::stamp_for_session(&desktop_deck).unwrap();
        pull(&root);

        let landed_id = crate::deck::Deck::load(&phone_deck).unwrap().cards[0]
            .id()
            .unwrap();
        let phone = Store::open_deck(&doc, DECK_C, "subject").unwrap();
        assert!(
            phone
                .get(&landed_id)
                .is_some_and(|state| state.total_reviews == 1),
            "the card is now {landed_id}; the phone's review sits under {phone_id}"
        );
    }

    #[test]
    fn a_pull_keeps_or_conflicts_an_unpushed_document_by_desktop_movement() {
        let (_tmp, root) = fresh_root();
        apply(&root, &deck_bundle());
        let doc = root.document_path(KIND_DECK, "physics.md", DECK_C);
        bump(&doc, DECK_C);
        let same_desktop = deck_bundle();
        let report = apply(&root, &same_desktop);
        assert_eq!(
            report.kept,
            vec![DECK_C.to_string()],
            "desktop unchanged: kept"
        );
        assert_eq!(revision(&doc, DECK_C), Some(3), "phone document untouched");
        assert!(
            !pulled_path(&doc).exists(),
            "no pulled copy when the desktop did not move"
        );
        assert!(conflicts(&root).unwrap().is_empty(), "no mark when kept");

        let moved = Bundle::new("physics.md", KIND_DECK)
            .file("physics.md", b"## q\na\n")
            .file("physics.local.md", b"note\n")
            .file("alix.local.toml", b"[review]\n")
            .file(&format!("augment/{DECK_C}.json"), b"{}")
            .file(&format!("assets/{DECK_C}/one.png"), b"png")
            .deck("physics.md", DECK_C, Some(5));
        let report = apply(&root, &moved);
        assert_eq!(
            report.conflicts,
            vec![DECK_C.to_string()],
            "desktop moved: conflict"
        );
        assert_eq!(revision(&doc, DECK_C), Some(3), "phone document still live");
        assert_eq!(
            revision(&pulled_path(&doc), DECK_C),
            Some(5),
            "desktop copy kept aside"
        );
        assert_eq!(
            conflicts(&root).unwrap().get(DECK_C),
            Some(&Conflict::Pull {
                pulled_revision: Some(5),
                pulled_writer: None
            })
        );
        assert_eq!(
            plan_pushes(&root).unwrap(),
            Vec::new(),
            "a conflicted deck is not pushed"
        );

        assert_eq!(
            resolve_conflict(&root, DECK_C, Choice::TakeDesktop).unwrap(),
            Resolution::Done
        );
        assert_eq!(
            revision(&doc, DECK_C),
            Some(5),
            "take-desktop swaps the pulled copy in"
        );
        assert!(!pulled_path(&doc).exists());
        assert_eq!(
            read_pushed(&root).unwrap().get(DECK_C),
            Some(&Pushed {
                desktop: Some(5),
                phone: 5
            })
        );
        assert!(conflicts(&root).unwrap().is_empty());
    }

    #[test]
    fn keep_phone_after_a_pull_conflict_pushes_over_the_desktop_revision() {
        let (_tmp, root) = fresh_root();
        apply(&root, &deck_bundle());
        let doc = root.document_path(KIND_DECK, "physics.md", DECK_C);
        bump(&doc, DECK_C);
        let mut moved = deck_bundle();
        moved.decks.clear();
        moved.files.retain(|(rel, _)| !rel.starts_with(".alix/"));
        let moved = moved.deck("physics.md", DECK_C, Some(7));
        apply(&root, &moved);
        let resolution = resolve_conflict(&root, DECK_C, Choice::KeepPhone).unwrap();
        assert_eq!(
            resolution,
            Resolution::Push(PushItem {
                deck_id: DECK_C.to_string(),
                entry: "physics.md".to_string(),
                document: doc.clone(),
                base: Some(7),
                phone_revision: 3,
            })
        );
        assert!(
            !pulled_path(&doc).exists(),
            "keep-phone discards the pulled copy"
        );
        assert_eq!(
            plan_pushes(&root).unwrap().len(),
            1,
            "the deck is pushable again"
        );
    }

    #[test]
    fn push_plan_rows() {
        let (_tmp, root) = fresh_root();
        apply(&root, &workspace_bundle());
        let cells = root.document_path(KIND_WORKSPACE, "Biology", DECK_A);
        let organs = root.document_path(KIND_WORKSPACE, "Biology", DECK_B);
        assert_eq!(
            plan_pushes(&root).unwrap(),
            Vec::new(),
            "pulled, unchanged: nothing"
        );

        bump(&cells, DECK_A);
        bump(&organs, DECK_B);
        let items = plan_pushes(&root).unwrap();
        assert_eq!(
            items,
            vec![
                PushItem {
                    deck_id: DECK_A.to_string(),
                    entry: "Biology".to_string(),
                    document: cells.clone(),
                    base: Some(3),
                    phone_revision: 4,
                },
                PushItem {
                    deck_id: DECK_B.to_string(),
                    entry: "Biology".to_string(),
                    document: organs.clone(),
                    base: None,
                    phone_revision: 1,
                },
            ],
            "reviewed after the pull, and phone-born with no desktop document"
        );

        record_push(&root, &items[0], PushOutcome::Accepted { revision: 4 }).unwrap();
        record_push(
            &root,
            &items[1],
            PushOutcome::Conflict {
                desktop_revision: Some(2),
                desktop_writer: Some(Writer {
                    device: "desk".to_string(),
                    at_ms: 5,
                }),
            },
        )
        .unwrap();
        assert_eq!(
            plan_pushes(&root).unwrap(),
            Vec::new(),
            "accepted and conflicted: nothing"
        );
        assert_eq!(
            read_pushed(&root).unwrap().get(DECK_A),
            Some(&Pushed {
                desktop: Some(4),
                phone: 4
            })
        );
        assert_eq!(
            conflicts(&root).unwrap().get(DECK_B),
            Some(&Conflict::Push {
                desktop_revision: Some(2),
                pulled_revision: None,
                desktop_writer: Some(Writer {
                    device: "desk".to_string(),
                    at_ms: 5
                })
            })
        );

        bump(&cells, DECK_A);
        assert_eq!(
            plan_pushes(&root).unwrap()[0].base,
            Some(4),
            "the next push descends from the accepted desktop revision"
        );

        let keep = resolve_conflict(&root, DECK_B, Choice::KeepPhone).unwrap();
        assert!(
            matches!(&keep, Resolution::Push(item) if item.base == Some(2) && item.phone_revision == 1),
            "keep-phone repushes with the 409's desktop revision: {keep:?}"
        );
        record_push(
            &root,
            &plan_pushes(&root).unwrap()[1],
            PushOutcome::NotServed,
        )
        .unwrap();
        assert!(organs.exists(), "an unserved deck's document stays");
    }

    #[test]
    fn take_desktop_after_a_push_conflict_lets_the_next_pull_land() {
        let (_tmp, root) = fresh_root();
        apply(&root, &deck_bundle());
        let doc = root.document_path(KIND_DECK, "physics.md", DECK_C);
        bump(&doc, DECK_C);
        let item = plan_pushes(&root).unwrap().remove(0);
        record_push(
            &root,
            &item,
            PushOutcome::Conflict {
                desktop_revision: Some(9),
                desktop_writer: None,
            },
        )
        .unwrap();
        assert_eq!(
            resolve_conflict(&root, DECK_C, Choice::TakeDesktop).unwrap(),
            Resolution::Pull {
                entry: "physics.md".to_string()
            }
        );
        let mut fresh = deck_bundle();
        fresh.decks.clear();
        fresh.files.retain(|(rel, _)| !rel.starts_with(".alix/"));
        let report = apply(&root, &fresh.deck("physics.md", DECK_C, Some(9)));
        assert_eq!(report.landed, vec![DECK_C.to_string()]);
        assert_eq!(revision(&doc, DECK_C), Some(9));
    }

    #[test]
    fn document_plan_rows() {
        let head = |revision| DocumentHead {
            revision,
            writer: None,
            cards: 0,
        };
        let state = |desktop, phone| Pushed { desktop, phone };
        let rows = [
            ("no phone document", None, None, None, DocumentPlan::Land),
            (
                "unchanged since the pull",
                Some(head(3)),
                Some(state(Some(3), 3)),
                Some(3),
                DocumentPlan::Land,
            ),
            (
                "unchanged, desktop moved",
                Some(head(3)),
                Some(state(Some(3), 3)),
                Some(4),
                DocumentPlan::Land,
            ),
            (
                "unpushed, desktop same",
                Some(head(4)),
                Some(state(Some(3), 3)),
                Some(3),
                DocumentPlan::KeepUnpushed,
            ),
            (
                "unpushed, desktop moved",
                Some(head(4)),
                Some(state(Some(3), 3)),
                Some(4),
                DocumentPlan::Conflict,
            ),
            (
                "unpushed, desktop reset",
                Some(head(4)),
                Some(state(Some(3), 3)),
                None,
                DocumentPlan::Conflict,
            ),
            (
                "phone-born, desktop none",
                Some(head(1)),
                None,
                None,
                DocumentPlan::KeepUnpushed,
            ),
            (
                "phone-born, desktop now has one",
                Some(head(1)),
                None,
                Some(1),
                DocumentPlan::Conflict,
            ),
            (
                "pushed then reviewed, desktop at the push",
                Some(head(5)),
                Some(state(Some(4), 4)),
                Some(4),
                DocumentPlan::KeepUnpushed,
            ),
        ];
        for (name, head, state, desktop, expected) in rows {
            assert_eq!(
                document_plan(head.as_ref(), state.as_ref(), desktop),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn a_crash_at_any_step_leaves_the_old_or_the_new_entry() {
        let shapes: Vec<(Bundle, Bundle)> = vec![
            (workspace_bundle(), {
                Bundle::new("Biology", KIND_WORKSPACE)
                    .file("alix.toml", b"title = \"Biology 2\"\n")
                    .file("decks/cells.md", b"## q\nchanged\n")
                    .file(&format!("augment/{DECK_A}.json"), b"{\"x\":1}")
                    .deck("decks/cells.md", DECK_A, Some(4))
            }),
            (deck_bundle(), {
                Bundle::new("physics.md", KIND_DECK)
                    .file("physics.md", b"## q\nchanged\n")
                    .file(&format!("augment/{DECK_C}.json"), b"{\"x\":1}")
                    .file(&format!("assets/{DECK_C}/two.png"), b"png2")
                    .deck("physics.md", DECK_C, Some(3))
            }),
        ];
        for (first, second) in shapes {
            let (_tmp, root) = fresh_root();
            apply(&root, &first);
            let entry_root = root.entry_root(first.kind, first.entry);
            let old_tree = tree(&entry_root);
            let old_manifest = manifest_json(&root, first.entry);
            let steps = {
                let dir = second.unpack(&root);
                let mut count = 0;
                apply_unpacked(&root, &dir, &mut |_| {
                    count += 1;
                    Ok(())
                })
                .unwrap();
                count
            };
            let new_tree = tree(&entry_root);
            let new_manifest = manifest_json(&root, first.entry);
            assert_ne!(
                old_manifest, new_manifest,
                "{}: manifests differ",
                first.entry
            );
            assert!(steps >= 3, "{}: {steps} steps", first.entry);
            assert_ne!(
                old_tree, new_tree,
                "{}: the second pull changes the tree",
                first.entry
            );
            for fail_at in 1..=steps {
                let (_tmp, root) = fresh_root();
                apply(&root, &first);
                let entry_root = root.entry_root(first.kind, first.entry);
                let dir = second.unpack(&root);
                let mut count = 0;
                let result = apply_unpacked(&root, &dir, &mut |step| {
                    count += 1;
                    if count == fail_at {
                        bail!("crash at {step}");
                    }
                    Ok(())
                });
                assert!(result.is_err(), "{}: step {fail_at} must fail", first.entry);
                recover(&root).unwrap();
                let live = tree(&entry_root);
                assert!(
                    !next_manifest_path(&root.manifest_path(first.entry)).exists(),
                    "{}: step {fail_at}: no staged manifest survives recovery",
                    first.entry
                );
                if first.kind == KIND_WORKSPACE {
                    assert!(
                        live == old_tree || live == new_tree,
                        "{}: step {fail_at} left a mixed tree: {:?}",
                        first.entry,
                        live.keys().collect::<Vec<_>>()
                    );
                    let manifest = manifest_json(&root, first.entry);
                    assert_eq!(
                        manifest == new_manifest,
                        live == new_tree,
                        "{}: step {fail_at}: the manifest must move with the tree",
                        first.entry
                    );
                    assert!(
                        manifest == old_manifest || manifest == new_manifest,
                        "{}: step {fail_at}: the manifest is neither old nor new",
                        first.entry
                    );
                } else {
                    let deck_file = first.entry.to_string();
                    let deck_is_new = live.get(&deck_file) == new_tree.get(&deck_file);
                    for (rel, bytes) in &live {
                        if rel.starts_with(".alix/pull/")
                            || rel.starts_with(".alix/pushed")
                            || rel.starts_with(".alix/conflicts")
                        {
                            continue;
                        }
                        let is_old = old_tree.get(rel) == Some(bytes);
                        let is_new = new_tree.get(rel) == Some(bytes);
                        assert!(
                            is_old || is_new,
                            "{}: step {fail_at} left `{rel}` neither old nor new",
                            first.entry
                        );
                        if deck_is_new && new_tree.contains_key(rel) {
                            assert!(
                                is_new,
                                "{}: step {fail_at}: new deck file beside old `{rel}`",
                                first.entry
                            );
                        }
                    }
                }
                assert!(
                    !root.staging().exists(),
                    "{}: step {fail_at}: staging cleared",
                    first.entry
                );
            }
        }
    }

    #[test]
    fn workspace_recovery_keeps_the_tree_and_ownership_manifest_in_step() {
        let (_tmp, root) = fresh_root();
        apply(&root, &workspace_bundle());
        let with_new_icon = Bundle::new("Biology", KIND_WORKSPACE)
            .file("alix.toml", b"title = \"Biology 2\"\n")
            .file("decks/cells.md", b"## q\nchanged\n")
            .file("assets/new.svg", b"<svg>new</svg>\n")
            .deck("decks/cells.md", DECK_A, Some(4));
        let staged = with_new_icon.unpack(&root);
        let error = apply_unpacked(&root, &staged, &mut |step| {
            if step == "manifest" {
                bail!("process killed before the manifest landed");
            }
            Ok(())
        })
        .unwrap_err();
        assert!(error.to_string().contains("process killed"));
        recover(&root).unwrap();

        let without_new_icon = Bundle::new("Biology", KIND_WORKSPACE)
            .file("alix.toml", b"title = \"Biology 3\"\n")
            .file("decks/cells.md", b"## q\nchanged again\n")
            .deck("decks/cells.md", DECK_A, Some(5));
        apply(&root, &without_new_icon);

        assert!(
            !root.dir().join("Biology/assets/new.svg").exists(),
            "a desktop-owned file added by the interrupted pull must not become phone-only"
        );
    }

    #[test]
    fn recover_rows() {
        let (_tmp, root) = fresh_root();
        let entry = root.dir().join("Biology");
        let old = old_path(&entry);
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("alix.toml"), b"old").unwrap();
        assert_eq!(
            recover(&root).unwrap(),
            vec!["restored Biology".to_string()]
        );
        assert_eq!(
            std::fs::read(entry.join("alix.toml")).unwrap(),
            b"old",
            "sibling absent: restored"
        );

        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(root.staging()).unwrap();
        assert_eq!(
            recover(&root).unwrap(),
            vec![
                "removed Biology.old".to_string(),
                "cleared staging".to_string()
            ]
        );
        assert!(
            !old.exists() && !root.staging().exists(),
            "both present: old removed"
        );

        let assets_old = root.dir().join("assets").join(format!("{DECK_C}.old"));
        std::fs::create_dir_all(&assets_old).unwrap();
        assert_eq!(recover(&root).unwrap(), vec![format!("restored {DECK_C}")]);
        assert!(root.dir().join("assets").join(DECK_C).is_dir());
    }

    #[test]
    fn orphan_rows() {
        let (_tmp, root) = fresh_root();
        apply(&root, &workspace_bundle());
        apply(&root, &deck_bundle());
        let listed = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();

        assert_eq!(
            tidy_renamed(&root, &listed(&["Biology", "physics.md"])).unwrap(),
            Vec::new(),
            "listed entries are untouched"
        );
        assert_eq!(
            tidy_renamed(&root, &listed(&["physics.md"])).unwrap(),
            Vec::new(),
            "a deleted entry stays"
        );
        assert!(root.dir().join("Biology").is_dir());
        assert_eq!(
            orphans(&root, &listed(&["Biology", "physics.md"])).unwrap(),
            Vec::<String>::new(),
            "listed entries are not orphans"
        );
        assert_eq!(
            orphans(&root, &listed(&["physics.md"])).unwrap(),
            vec!["Biology".to_string()],
            "an unlisted entry with a manifest is an orphan"
        );
        assert_eq!(
            root.staging_zip("Biology"),
            root.staging().join("Biology.zip"),
            "the staging zip path is the lib's"
        );

        let renamed = Bundle::new("Life", KIND_WORKSPACE)
            .file("alix.toml", b"title = \"Life\"\n")
            .file("decks/cells.md", b"## q\na\n")
            .deck("decks/cells.md", DECK_A, Some(3))
            .deck("decks/organs.md", DECK_B, None)
            .file("decks/organs.md", b"## q2\na2\n");
        apply(&root, &renamed);
        let cells = root.document_path(KIND_WORKSPACE, "Biology", DECK_A);
        bump(&cells, DECK_A);
        assert_eq!(
            tidy_renamed(&root, &listed(&["Life", "physics.md"])).unwrap(),
            Vec::new(),
            "an orphan with unpushed progress stays"
        );
        record_push(
            &root,
            &plan_pushes(&root).unwrap().remove(0),
            PushOutcome::Accepted { revision: 4 },
        )
        .unwrap();
        std::fs::write(root.dir().join("Biology/decks/mine.md"), b"## phone\n").unwrap();
        assert_eq!(
            tidy_renamed(&root, &listed(&["Life", "physics.md"])).unwrap(),
            Vec::new(),
            "an orphan holding a phone-born member stays"
        );
        std::fs::remove_file(root.dir().join("Biology/decks/mine.md")).unwrap();
        assert_eq!(
            tidy_renamed(&root, &listed(&["Life", "physics.md"])).unwrap(),
            vec![("Biology".to_string(), "Life".to_string())],
            "a clean renamed orphan is tidied"
        );
        assert!(!root.dir().join("Biology").exists());
        assert!(!root.manifest_path("Biology").exists());
        assert_eq!(
            read_pushed(&root).unwrap().get(DECK_A),
            Some(&Pushed {
                desktop: Some(4),
                phone: 4
            }),
            "state of a deck the new entry still carries survives"
        );

        let physics_renamed = Bundle::new("mechanics.md", KIND_DECK)
            .file("mechanics.md", b"## q\na\n")
            .file("alix.local.toml", b"[review]\n")
            .file(&format!("augment/{DECK_C}.json"), b"{}")
            .file(&format!("assets/{DECK_C}/one.png"), b"png")
            .deck("mechanics.md", DECK_C, Some(2));
        apply(&root, &physics_renamed);
        assert_eq!(
            tidy_renamed(&root, &listed(&["Life", "mechanics.md"])).unwrap(),
            vec![("physics.md".to_string(), "mechanics.md".to_string())]
        );
        assert!(
            !root.dir().join("physics.md").exists(),
            "old deck file removed"
        );
        assert!(
            !root.dir().join("physics.local.md").exists(),
            "old sidecar removed"
        );
        assert!(root.dir().join("mechanics.md").exists());
        assert!(
            root.dir().join(format!("augment/{DECK_C}.json")).exists(),
            "shared augment kept"
        );
        assert!(
            root.dir().join(format!("assets/{DECK_C}/one.png")).exists(),
            "shared assets kept"
        );
        assert!(
            root.document_path(KIND_DECK, "mechanics.md", DECK_C)
                .exists(),
            "shared document kept"
        );
        assert!(
            root.dir().join("alix.local.toml").exists(),
            "the root's own local manifest kept"
        );
    }

    #[test]
    fn tidy_renamed_ignores_a_manifest_without_decks() {
        let (_tmp, root) = fresh_root();
        apply(&root, &workspace_bundle());
        apply(
            &root,
            &Bundle::new("Empty", KIND_WORKSPACE).file("alix.toml", b"title = \"Empty\"\n"),
        );

        assert_eq!(
            tidy_renamed(&root, &["Biology".to_string()]).unwrap(),
            Vec::new(),
            "an empty manifest cannot prove a rename by vacuous deck matching"
        );
        assert!(root.dir().join("Empty").is_dir());
        assert!(root.manifest_path("Empty").is_file());
    }

    #[test]
    fn a_refused_pull_moves_nothing() {
        let (_tmp, root) = fresh_root();
        apply(&root, &deck_bundle());
        let live = |root: &PairedRoot| {
            let mut all = tree(root.dir());
            all.retain(|rel, _| !rel.starts_with(".alix/staging/"));
            all
        };
        let before = live(&root);
        type ManifestEdit = fn(&mut SyncPullManifest);
        type DirEdit = fn(&Path);
        let none_m: Option<ManifestEdit> = None;
        let none_d: Option<DirEdit> = None;
        let cases: Vec<(&str, Option<ManifestEdit>, Option<DirEdit>)> = vec![
            (
                "another root",
                Some(|m| m.root_id = "root-other".to_string()),
                none_d,
            ),
            (
                "a parent path",
                Some(|m| m.files[0].path = "../x".to_string()),
                none_d,
            ),
            (
                "phone state",
                Some(|m| m.files[0].path = ".alix/pushed.json".to_string()),
                none_d,
            ),
            (
                "another entry's file",
                Some(|m| m.files[0].path = "Life/decks/x.md".to_string()),
                none_d,
            ),
            (
                "an unknown kind",
                Some(|m| m.kind = "folder".to_string()),
                none_d,
            ),
            (
                "a nested entry name",
                Some(|m| m.entry = "a/b".to_string()),
                none_d,
            ),
            ("a version-1 manifest", Some(|m| m.version = 1), none_d),
            (
                "a bad deck id",
                Some(|m| m.decks[0].deck_id = "deck-x".to_string()),
                none_d,
            ),
            (
                "a revision without a document",
                Some(|m| m.files.retain(|f| !f.path.starts_with(".alix/"))),
                none_d,
            ),
            (
                "a wrong fingerprint",
                Some(|m| m.files[0].fingerprint = "0000000000000".to_string()),
                none_d,
            ),
            (
                "a wrong byte count",
                Some(|m| m.files[0].bytes += 1),
                none_d,
            ),
            (
                "an unlisted file",
                none_m,
                Some(|dir| std::fs::write(dir.join("extra.md"), b"x").unwrap()),
            ),
            (
                "a missing file",
                none_m,
                Some(|dir| std::fs::remove_file(dir.join("physics.local.md")).unwrap()),
            ),
            #[cfg(unix)]
            (
                "a link",
                none_m,
                Some(|dir| {
                    std::fs::remove_file(dir.join("physics.local.md")).unwrap();
                    std::os::unix::fs::symlink(
                        dir.join("physics.md"),
                        dir.join("physics.local.md"),
                    )
                    .unwrap();
                }),
            ),
        ];
        for (name, edit_manifest, edit_dir) in cases {
            let bundle = deck_bundle();
            let mut manifest = bundle.manifest(&root.root_id());
            if let Some(edit) = edit_manifest {
                edit(&mut manifest);
            }
            let dir = bundle.unpack_with(&root, manifest);
            if let Some(edit) = edit_dir {
                edit(&dir);
            }
            let result = apply_unpacked(&root, &dir, &mut |_| Ok(()));
            assert!(result.is_err(), "{name}: must be refused");
            std::fs::remove_dir_all(&dir).unwrap();
            assert_eq!(live(&root), before, "{name}: nothing moved");
        }
    }

    #[test]
    fn a_pull_manifest_of_another_version_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pull.json");
        let stored = r#"{"version":1,"root_id":"root-00000000000000000000000000","entry":"Biology","kind":"deck","files":[],"decks":[]}"#;
        std::fs::write(&path, stored).unwrap();
        assert!(read_manifest(&path).is_err());
        std::fs::write(&path, stored.replace("\"version\":1", "\"version\":2")).unwrap();
        assert!(
            read_manifest(&path).is_ok(),
            "the same document at version 2 reads"
        );
    }

    #[test]
    fn state_files_fail_loud_on_unknown_fields_and_versions() {
        let (_tmp, root) = fresh_root();
        std::fs::create_dir_all(root.pushed_path().parent().unwrap()).unwrap();
        std::fs::write(root.pushed_path(), br#"{"version":1,"decks":{},"extra":1}"#).unwrap();
        assert!(read_pushed(&root).is_err(), "unknown field");
        std::fs::write(root.pushed_path(), br#"{"version":2,"decks":{}}"#).unwrap();
        assert!(read_pushed(&root).is_err(), "version");
        std::fs::write(
            root.conflicts_path(),
            br#"{"version":1,"decks":{"deck-x":{"kind":"lost"}}}"#,
        )
        .unwrap();
        assert!(conflicts(&root).is_err(), "unknown conflict kind");
    }

    #[test]
    fn needs_space_saturates() {
        assert_eq!(needs_space(3, 4), 7);
        assert_eq!(needs_space(u64::MAX, 1), u64::MAX);
    }

    #[cfg(all(unix, feature = "sync-client"))]
    #[test]
    fn free_space_reads_the_filesystem() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(free_space(tmp.path()).unwrap() > 0);
        assert!(free_space(&tmp.path().join("missing")).is_err());
    }

    #[cfg(feature = "sync-client")]
    #[test]
    fn a_zip_pull_unpacks_into_staging_and_applies() {
        use std::io::Write;
        let (_tmp, root) = fresh_root();
        let bundle = deck_bundle();
        let manifest = bundle.manifest(&root.root_id());
        let zip_path = root.dir().parent().unwrap().join("pull.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        let options: zip::write::SimpleFileOptions = Default::default();
        for (rel, bytes) in &bundle.files {
            zip.start_file(rel.clone(), options).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.start_file(MANIFEST_IN_ZIP, options).unwrap();
        zip.write_all(&serde_json::to_vec(&manifest).unwrap())
            .unwrap();
        zip.finish().unwrap();
        let report = apply_pull(&root, "physics.md", &zip_path, &mut |_| Ok(())).unwrap();
        assert_eq!(report.landed, vec![DECK_C.to_string()]);
        assert_eq!(
            std::fs::read(root.dir().join("physics.md")).unwrap(),
            b"## q\na\n"
        );
        assert!(!root.staging().join("physics.md").exists());
    }

    #[cfg(all(unix, feature = "sync-client"))]
    #[test]
    fn a_received_link_is_refused_before_unpack_materializes_any_entry() {
        use std::io::Write;

        for link_first in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let zip_path = tmp.path().join("pull.zip");
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
            let options: zip::write::SimpleFileOptions = Default::default();
            if link_first {
                zip.add_symlink("linked.txt", "plain.txt", options).unwrap();
            }
            zip.start_file("plain.txt", options).unwrap();
            zip.write_all(b"plain").unwrap();
            if !link_first {
                zip.add_symlink("linked.txt", "plain.txt", options).unwrap();
            }
            zip.finish().unwrap();
            let dest = tmp.path().join("unpacked");
            std::fs::create_dir_all(&dest).unwrap();

            let result = unpack(&zip_path, &dest);
            let mut materialized: Vec<String> = std::fs::read_dir(&dest)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            materialized.sort();
            let named_refusal = result
                .as_ref()
                .err()
                .is_some_and(|error| error.to_string().contains("linked.txt"));

            assert!(
                named_refusal && materialized.is_empty(),
                "a received link must be named and refused before extraction writes anything; \
                 link_first: {link_first}, result: {result:?}, materialized: {materialized:?}"
            );
        }
    }

    fn modified_times(dir: &Path) -> BTreeMap<String, std::time::SystemTime> {
        walk_files(dir)
            .unwrap()
            .into_iter()
            .map(|rel| {
                let at = std::fs::metadata(rel_path(dir, &rel))
                    .unwrap()
                    .modified()
                    .unwrap();
                (rel, at)
            })
            .collect()
    }

    /// Stamps every file with one old time, so a re-landed file that keeps
    /// its time is distinguishable from one that was written just now.
    fn age_every_file(dir: &Path) -> std::time::SystemTime {
        let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
        for rel in walk_files(dir).unwrap() {
            std::fs::File::options()
                .write(true)
                .open(rel_path(dir, &rel))
                .unwrap()
                .set_modified(old)
                .unwrap();
        }
        old
    }

    #[test]
    fn a_pull_whose_files_did_not_change_keeps_every_files_modification_time() {
        for bundle in [workspace_bundle(), deck_bundle()] {
            let (_tmp, root) = fresh_root();
            apply(&root, &bundle);
            let live = root.entry_root(bundle.kind, bundle.entry);
            let old = age_every_file(&live);

            apply(&root, &bundle);

            let after = modified_times(&live);
            for (rel, _) in &bundle.files {
                assert_eq!(
                    after.get(rel),
                    Some(&old),
                    "{}: {rel} landed byte-identical, its modification time must stay",
                    bundle.entry
                );
            }
        }
    }

    #[test]
    fn a_pull_that_changes_one_file_moves_only_that_files_modification_time() {
        let (_tmp, root) = fresh_root();
        apply(&root, &workspace_bundle());
        let live = root.entry_root(KIND_WORKSPACE, "Biology");
        let old = age_every_file(&live);
        let mut changed = workspace_bundle();
        for (rel, bytes) in &mut changed.files {
            if rel == "decks/organs.md" {
                *bytes = b"## q2\na2 edited\n".to_vec();
            }
        }

        apply(&root, &changed);

        for (rel, at) in &modified_times(&live) {
            if rel == "decks/organs.md" {
                assert_ne!(*at, old, "{rel} changed, its modification time must move");
            } else {
                assert_eq!(
                    *at, old,
                    "{rel} did not change, its modification time must stay"
                );
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn keeping_modified_times_ignores_only_absent_live_files() {
        let tmp = tempfile::tempdir().unwrap();
        let entry_root = tmp.path().join("live");
        let unpacked = tmp.path().join("unpacked");
        std::fs::create_dir_all(&entry_root).unwrap();
        std::fs::create_dir_all(&unpacked).unwrap();
        let missing = SyncFileDto {
            path: "missing.md".to_string(),
            bytes: 0,
            fingerprint: fingerprint(b""),
        };
        keep_unchanged_modified_times(&entry_root, &unpacked, &[missing]).unwrap();

        std::os::unix::fs::symlink("loop.md", entry_root.join("loop.md")).unwrap();
        let looped = SyncFileDto {
            path: "loop.md".to_string(),
            bytes: 0,
            fingerprint: fingerprint(b""),
        };
        let error = keep_unchanged_modified_times(&entry_root, &unpacked, &[looped])
            .expect_err("a metadata error other than NotFound must surface");
        assert!(
            error.to_string().contains("cannot stat"),
            "the error must name the failed metadata operation: {error:#}"
        );
    }

    #[test]
    fn keeping_modified_times_skips_a_missing_staged_file() {
        let tmp = tempfile::tempdir().unwrap();
        let entry_root = tmp.path().join("live");
        let unpacked = tmp.path().join("unpacked");
        std::fs::create_dir_all(&entry_root).unwrap();
        std::fs::create_dir_all(&unpacked).unwrap();
        std::fs::write(entry_root.join("deck.md"), b"unchanged").unwrap();
        let file = SyncFileDto {
            path: "deck.md".to_string(),
            bytes: b"unchanged".len() as u64,
            fingerprint: fingerprint(b"unchanged"),
        };

        keep_unchanged_modified_times(&entry_root, &unpacked, &[file])
            .expect("an absent staged file has no modification time to preserve");
    }

    #[cfg(unix)]
    #[test]
    fn keeping_modified_times_skips_a_non_file_live_path() {
        let tmp = tempfile::tempdir().unwrap();
        let entry_root = tmp.path().join("live");
        let unpacked = tmp.path().join("unpacked");
        let live = entry_root.join("deck.md");
        std::fs::create_dir_all(&live).unwrap();
        std::fs::create_dir_all(&unpacked).unwrap();
        std::fs::write(unpacked.join("deck.md"), b"staged").unwrap();
        let file = SyncFileDto {
            path: "deck.md".to_string(),
            bytes: std::fs::metadata(&live).unwrap().len(),
            fingerprint: fingerprint(b""),
        };

        keep_unchanged_modified_times(&entry_root, &unpacked, &[file])
            .expect("a non-file live path has no file modification time to preserve");
    }

    #[test]
    fn a_pull_reports_the_entry_and_kind_it_landed() {
        for bundle in [workspace_bundle(), deck_bundle()] {
            let (_tmp, root) = fresh_root();

            let report = apply(&root, &bundle);

            assert_eq!(
                report.entry, bundle.entry,
                "a pull of `{}` must report that entry",
                bundle.entry
            );
            assert_eq!(
                report.kind, bundle.kind,
                "a pull of `{}` must report kind `{}`",
                bundle.entry, bundle.kind
            );
        }
    }

    fn bare_manifest(kind: &str, entry: &str) -> SyncPullManifest {
        SyncPullManifest {
            version: 1,
            root_id: ROOT_ID.to_string(),
            entry: entry.to_string(),
            kind: kind.to_string(),
            files: Vec::new(),
            decks: Vec::new(),
        }
    }

    #[test]
    fn a_paired_roots_id_is_the_name_of_its_directory() {
        let dir = tempfile::tempdir().unwrap();
        let root = PairedRoot::new(dir.path().join(ROOT_ID));
        assert_eq!(
            root.root_id(),
            ROOT_ID,
            "a root's id is the directory name it was opened at"
        );
    }

    #[test]
    fn an_entry_name_is_refused_unless_it_is_one_plain_directory_name() {
        for name in [
            "",
            ".",
            "..",
            ".hidden",
            "decks/organs",
            "decks\\organs",
            "Biology.old",
        ] {
            assert!(
                check_entry_name(name).is_err(),
                "`{name}` is not a plain entry name and must be refused"
            );
        }
        for name in ["Biology", "organs.md", "notes-2026", "old"] {
            assert!(
                check_entry_name(name).is_ok(),
                "`{name}` is a plain entry name and must be accepted"
            );
        }
    }

    #[test]
    fn an_entry_relative_path_is_refused_when_a_part_escapes_or_names_nothing() {
        let manifest = bare_manifest(KIND_WORKSPACE, "Biology");
        for path in [
            "decks//organs.md",
            "decks/./organs.md",
            "decks/../organs.md",
            "..",
            "decks\\organs.md",
            "decks/organs.md.old",
        ] {
            assert!(
                owned_path(&manifest, path).is_err(),
                "`{path}` escapes the entry or names nothing and must be refused"
            );
        }
        for path in ["decks/organs.md", "alix.toml", "assets/deck/card.webp"] {
            assert!(
                owned_path(&manifest, path).is_ok(),
                "`{path}` sits inside the entry and must be accepted"
            );
        }
    }

    #[test]
    fn under_dot_alix_only_a_progress_document_and_the_manifest_are_desktop_owned() {
        let manifest = bare_manifest(KIND_WORKSPACE, "Biology");
        for path in [MANIFEST_IN_ZIP, &document_rel(DECK_A)] {
            assert!(
                owned_path(&manifest, path).is_ok(),
                "`{path}` is what the desktop owns under .alix and must be accepted"
            );
        }
        for path in [
            ".alix/progress",
            ".alix/progress/organs.txt",
            ".alix/progress/nested/organs.json",
            ".alix/pushed.json",
        ] {
            assert!(
                owned_path(&manifest, path).is_err(),
                "`{path}` is private phone state and must be refused"
            );
        }
    }

    #[test]
    fn a_roots_file_under_sources_is_refused_for_either_entry_kind() {
        for kind in [KIND_WORKSPACE, KIND_DECK] {
            let manifest = bare_manifest(kind, "organs.md");
            let error = owned_path(&manifest, "sources/deck-x/manifest.local.toml").unwrap_err();
            assert!(
                error.to_string().contains("manifest.local.toml"),
                "{kind}: the roots file is refused by name: {error}"
            );
            assert!(
                owned_path(&manifest, "sources/deck-x/manifest.toml").is_ok(),
                "{kind}: the sources manifest travels"
            );
        }
    }

    #[test]
    fn a_deck_entry_owns_only_its_own_file_and_the_shared_directories() {
        let manifest = bare_manifest(KIND_DECK, "organs.md");
        for path in [
            "organs.md",
            "augment/x.json",
            "assets/deck/card.webp",
            "sources/deck/manifest.toml",
        ] {
            assert!(
                owned_path(&manifest, path).is_ok(),
                "deck entry `organs.md` owns `{path}` and must accept it"
            );
        }
        for path in ["other.md", "decks/organs.md", "notes/organs.md"] {
            assert!(
                owned_path(&manifest, path).is_err(),
                "deck entry `organs.md` does not own `{path}` and must refuse it"
            );
        }
    }

    fn with_desktop_revision<'a>(
        mut bundle: Bundle<'a>,
        rel: &str,
        deck_id: &str,
        saves: u64,
    ) -> Bundle<'a> {
        let document = document_rel(deck_id);
        bundle.files.retain(|(path, _)| *path != document);
        bundle.decks.retain(|(_, id, _)| id != deck_id);
        bundle.deck(rel, deck_id, Some(saves))
    }

    #[test]
    fn a_pull_conflict_keeps_the_phone_document_live_and_the_desktop_copy_aside_in_every_entry_kind()
     {
        let rows = [
            (
                workspace_bundle as fn() -> Bundle<'static>,
                "decks/cells.md",
                DECK_A,
                3,
            ),
            (deck_bundle, "physics.md", DECK_C, 2),
        ];
        for (bundle, rel, deck_id, saves) in rows {
            let (_tmp, root) = fresh_root();
            let first = bundle();
            apply(&root, &first);
            let doc = root.document_path(first.kind, first.entry, deck_id);
            bump(&doc, deck_id);
            let moved = with_desktop_revision(bundle(), rel, deck_id, saves + 3);
            let report = apply(&root, &moved);
            assert_eq!(
                report.conflicts,
                vec![deck_id.to_string()],
                "{} entry `{}`: the moved desktop revision conflicts",
                first.kind,
                first.entry
            );
            assert_eq!(
                revision(&doc, deck_id),
                Some(saves + 1),
                "{} entry `{}`: the phone document stays live",
                first.kind,
                first.entry
            );
            assert_eq!(
                revision(&pulled_path(&doc), deck_id),
                Some(saves + 3),
                "{} entry `{}`: the desktop copy is kept aside",
                first.kind,
                first.entry
            );
        }
    }

    #[test]
    fn a_deck_entry_repull_removes_only_the_files_the_desktop_dropped_and_keeps_the_phone_document()
    {
        let document = document_rel(DECK_C);
        let drop_sidecar = |mut bundle: Bundle<'static>| {
            bundle.files.retain(|(path, _)| path != "physics.local.md");
            bundle
        };
        let reset_progress = |mut bundle: Bundle<'static>| {
            bundle
                .files
                .retain(|(path, _)| *path != document_rel(DECK_C));
            bundle.decks.clear();
            bundle.deck("physics.md", DECK_C, None)
        };
        let rows = [
            (
                "desktop dropped the sidecar",
                false,
                drop_sidecar(deck_bundle()),
                vec!["physics.local.md".to_string()],
                Some(2),
            ),
            (
                "desktop reset the progress the phone reviewed",
                true,
                reset_progress(deck_bundle()),
                Vec::new(),
                Some(3),
            ),
        ];
        for (name, phone_reviewed, second, removed, phone_revision) in rows {
            let (_tmp, root) = fresh_root();
            apply(&root, &deck_bundle());
            let doc = root.dir().join(&document);
            if phone_reviewed {
                bump(&doc, DECK_C);
            }
            let report = apply(&root, &second);
            assert_eq!(report.removed, removed, "{name}: reported removals");
            assert_eq!(
                revision(&doc, DECK_C),
                phone_revision,
                "{name}: live phone document"
            );
            assert!(
                second
                    .files
                    .iter()
                    .all(|(rel, bytes)| std::fs::read(root.dir().join(rel)).unwrap() == *bytes),
                "{name}: every carried file is live byte for byte"
            );
        }
    }

    #[test]
    fn landing_units_group_each_deck_asset_directory_and_land_the_deck_file_last() {
        let document = document_rel(DECK_C);
        let rows = [
            (vec!["physics.md"], vec![("physics.md".to_string(), false)]),
            (
                vec![
                    "physics.md",
                    "assets/one/a.png",
                    "assets/one/b.png",
                    "assets/two/c.png",
                ],
                vec![
                    ("assets/one".to_string(), true),
                    ("assets/two".to_string(), true),
                    ("physics.md".to_string(), false),
                ],
            ),
            (
                vec!["physics.md", "assets/loose.png"],
                vec![
                    ("assets/loose.png".to_string(), false),
                    ("physics.md".to_string(), false),
                ],
            ),
            (
                vec!["physics.md", document.as_str(), "augment/x.json"],
                vec![
                    (document.clone(), false),
                    ("augment/x.json".to_string(), false),
                    ("physics.md".to_string(), false),
                ],
            ),
        ];
        for (files, expected) in rows {
            let tmp = tempfile::tempdir().unwrap();
            for rel in &files {
                let path = rel_path(tmp.path(), rel);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, b"x").unwrap();
            }
            assert_eq!(
                landing_units(tmp.path(), "physics.md").unwrap(),
                expected,
                "staged files {files:?}"
            );
        }
    }

    #[test]
    fn removing_a_deck_entry_drops_its_asset_directory_document_and_sync_state_and_keeps_the_other_entrys()
     {
        let (_tmp, root) = fresh_root();
        apply(&root, &deck_bundle());
        let chem = Bundle::new("chem.md", KIND_DECK)
            .file("chem.md", b"## q3\na3\n")
            .file(&format!("assets/{DECK_A}/two.png"), b"png")
            .deck("chem.md", DECK_A, Some(1));
        apply(&root, &chem);
        let physics_doc = root.document_path(KIND_DECK, "physics.md", DECK_C);
        let chem_doc = root.document_path(KIND_DECK, "chem.md", DECK_A);
        assert!(physics_doc.exists(), "before removal: physics document");
        assert!(chem_doc.exists(), "before removal: chem document");

        remove_entry(&root, "physics.md").unwrap();

        assert!(
            !root.dir().join(format!("assets/{DECK_C}")).exists(),
            "after removal: the physics asset directory is gone"
        );
        assert!(
            !physics_doc.exists(),
            "after removal: the physics document is gone"
        );
        assert!(
            !root.dir().join("physics.md").exists(),
            "after removal: the physics deck file is gone"
        );
        assert!(
            !root.manifest_path("physics.md").exists(),
            "after removal: the physics manifest is gone"
        );
        assert_eq!(
            tree(root.dir())
                .into_keys()
                .filter(|rel| !rel.starts_with(".alix/") || *rel == document_rel(DECK_A))
                .collect::<Vec<_>>(),
            vec![
                document_rel(DECK_A),
                format!("assets/{DECK_A}/two.png"),
                "chem.md".to_string(),
            ],
            "after removal: only the chem entry's files remain"
        );
        assert_eq!(
            read_pushed(&root).unwrap(),
            BTreeMap::from([(
                DECK_A.to_string(),
                Pushed {
                    desktop: Some(1),
                    phone: 1
                }
            )]),
            "after removal: only the chem deck's pushed state remains"
        );
    }
}
