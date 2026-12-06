use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{
    augment::AugmentCache,
    cache::DeckCache,
    card::Card,
    config::ReviewConfig,
    deck::{self, Deck, DeckState},
    depth::{self, Depth, Launch},
    profile::{self, Counter},
    scheduler::Fsrs,
    session,
    store::{self, Store},
    title, workspace,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeckSummary {
    pub title: String,
    pub path: PathBuf,
    pub is_workspace: bool,
    pub has_manifest: bool,
    pub due: bool,
    pub can_recognize: bool,
    pub ready: bool,
    pub deadline: Option<DeckDeadline>,
    pub is_trace: bool,
    pub last_launch: Launch,
    pub continuable: bool,
    pub mastered: bool,
    pub passed: bool,
    pub exam_badge: Option<String>,
    pub exam_filter: crate::exam_status::ExamFilter,
    pub exam_changed: bool,
    pub exam_due: bool,
    pub examable: bool,
    pub exam_prepared: bool,
    pub locked: bool,
    /// The deck's OWN progress document failed to load, so every
    /// progress-derived claim here is suppressed and review is refused;
    /// siblings are unaffected (per-document read granularity).
    pub progress_error: bool,
    pub load_error: bool,
    pub manifest_error: Option<String>,
    pub icon: Option<PathBuf>,
    pub indent: usize,
    pub tree: String,
    pub last_activity_ms: Option<u64>,
    /// The phone holds an ungraded exam for this deck, written to later than
    /// any review of it.
    pub exam_in_progress: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeckDeadline {
    pub date: chrono::NaiveDate,
    pub days_left: i64,
    pub ready: usize,
    pub total: usize,
}

pub fn deck_label(path: &Path) -> Option<String> {
    parsed_label(&parse_file(path)?)
}

pub fn deck_title(path: &Path) -> Option<String> {
    let deck = parse_file(path)?;
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    Some(
        parsed_label(&deck)
            .filter(|label| !label.is_empty())
            .unwrap_or(stem),
    )
}

fn parse_file(path: &Path) -> Option<crate::parser::ParsedDeck> {
    let text = std::fs::read_to_string(path).ok()?;
    crate::parser::parse("deck.md", &text).ok()
}

fn parsed_label(deck: &crate::parser::ParsedDeck) -> Option<String> {
    deck.title
        .clone()
        .or_else(|| deck.frontmatter.trace.as_deref().map(title::condense))
}

pub fn list_root(root: &Path, review: &ReviewConfig, now_ms: u64) -> Vec<DeckSummary> {
    list_root_with(root, review, now_ms, &mut DeckCache::default())
}

pub fn list_root_with(
    root: &Path,
    review: &ReviewConfig,
    now_ms: u64,
    cache: &mut DeckCache,
) -> Vec<DeckSummary> {
    if workspace::is_workspace(root) {
        return vec![folder_summary(root, root, true, review, now_ms, cache)];
    }
    let (root_store, health) = open_listing_store(&workspace::root_store_path(root));
    let root_activity = activity_of(root_store.as_ref(), root);
    let augment = AugmentCache::open_for_workspace(root).ok();
    let mut names: Vec<PathBuf> = std::fs::read_dir(root)
        .map(|entries| entries.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    names.sort_by(|left, right| {
        title::natural_cmp(
            &left.file_name().unwrap_or_default().to_string_lossy(),
            &right.file_name().unwrap_or_default().to_string_lossy(),
        )
        .then_with(|| left.cmp(right))
    });
    let mut out = Vec::new();
    let mut offered = workspace::SeenPaths::default();
    for path in names {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.starts_with('.') {
            continue;
        }
        let has_manifest = path.is_dir() && workspace::is_workspace(&path);
        if path.is_dir()
            && (has_manifest || workspace::has_decks(&path))
            && offered.first_visit(&path)
        {
            out.push(folder_summary(
                root,
                &path,
                has_manifest,
                review,
                now_ms,
                cache,
            ));
        } else if path.is_file()
            && path.extension().is_some_and(|e| e == "md")
            && !workspace::is_conventional_non_deck(name)
            && !workspace::is_conflict_name(name)
            && !workspace::is_private_name(name)
            && workspace::file_is_deck(&path)
            && offered.first_visit(&path)
        {
            profile::hit(Counter::DecksLoaded);
            let deck = Deck::load(&path).ok();
            out.push(
                deck_summary(
                    &path,
                    deck.as_ref(),
                    root_store.as_ref(),
                    &root_activity,
                    &health,
                    augment.as_ref(),
                    root,
                    review,
                    now_ms,
                    &mut deck::LoadedDecks::default(),
                )
                .0,
            );
        }
    }
    out.sort_by(shown_row_cmp);
    out
}

fn shown_row_cmp(left: &DeckSummary, right: &DeckSummary) -> std::cmp::Ordering {
    right
        .is_workspace
        .cmp(&left.is_workspace)
        .then_with(|| shown_title_cmp(left, right))
        .then_with(|| left.path.cmp(&right.path))
}

fn shown_title_cmp(left: &DeckSummary, right: &DeckSummary) -> std::cmp::Ordering {
    let shown = |row: &DeckSummary| {
        if row.title.is_empty() {
            row.path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            row.title.clone()
        }
    };
    let (left, right) = (shown(left), shown(right));
    title::natural_cmp(&left.to_lowercase(), &right.to_lowercase())
        .then_with(|| title::natural_cmp(&left, &right))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemberListing {
    pub rows: Vec<DeckSummary>,
    pub deadline: Option<DeckDeadline>,
}

pub fn list_members(root: &Path, dir: &Path, review: &ReviewConfig, now_ms: u64) -> MemberListing {
    list_members_with(root, dir, review, now_ms, &mut DeckCache::default())
}

pub fn list_members_with(
    root: &Path,
    dir: &Path,
    review: &ReviewConfig,
    now_ms: u64,
    cache: &mut DeckCache,
) -> MemberListing {
    let Ok(ws) = workspace::Workspace::load(dir) else {
        return MemberListing {
            rows: Vec::new(),
            deadline: deadline_for(dir, &[], review, now_ms),
        };
    };
    let (members, rows, mut table) = member_rows(root, &ws, review, now_ms, cache);
    let deadline = deadline_for(dir, &rows, review, now_ms);
    let parent = member_parents_with(&members, root, &mut table);
    let key: Vec<(bool, String)> = rows
        .iter()
        .map(|(row, loaded)| {
            let blocked = *loaded
                && (row.locked
                    || !(row.is_trace || (row.exam_due && row.examable && !row.locked) || row.due));
            (blocked, row.title.clone())
        })
        .collect();
    let order = dependency_forest_by(&parent, &key, |left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| title::natural_cmp(&left.1, &right.1))
    });
    let rows = order
        .into_iter()
        .map(|(i, prefix)| {
            let mut row = rows[i].0.clone();
            row.indent = prefix.chars().count() / 3;
            row.tree = prefix;
            row
        })
        .collect();
    MemberListing { rows, deadline }
}

type LoadedMembers = Vec<(PathBuf, Option<Arc<Deck>>)>;

fn member_rows(
    root: &Path,
    ws: &workspace::Workspace,
    review: &ReviewConfig,
    now_ms: u64,
    cache: &mut DeckCache,
) -> (LoadedMembers, Vec<(DeckSummary, bool)>, deck::LoadedDecks) {
    let dir = ws.path.as_path();
    let (store, health) = member_store(root, dir);
    let activity = activity_of(store.as_ref(), root);
    let augment = AugmentCache::open_for_workspace(dir).ok();
    let mut table = deck::LoadedDecks::for_workspace(ws);
    let in_workspace = workspace::has_manifest(dir);
    let members: LoadedMembers = ws
        .members
        .iter()
        .map(|m| {
            let deck = if in_workspace {
                cache.load_with(m, &ws.settings).ok()
            } else {
                profile::hit(Counter::DecksLoaded);
                Deck::load(m).ok().map(Arc::new)
            };
            table.insert_member(m, deck.clone());
            (m.clone(), deck)
        })
        .collect();
    let rows: Vec<(DeckSummary, bool)> = members
        .iter()
        .map(|(m, deck)| {
            deck_summary(
                m,
                deck.as_deref(),
                store.as_ref(),
                &activity,
                &health,
                augment.as_ref(),
                root,
                review,
                now_ms,
                &mut table,
            )
        })
        .collect();
    (members, rows, table)
}

fn deadline_for(
    dir: &Path,
    rows: &[(DeckSummary, bool)],
    review: &ReviewConfig,
    now_ms: u64,
) -> Option<DeckDeadline> {
    if !workspace::is_workspace(dir) {
        return None;
    }
    let date = (*review).for_workspace(dir).deadline?;
    let loadable = rows.iter().filter(|(_, loaded)| *loaded);
    Some(DeckDeadline {
        date,
        days_left: (date - crate::time::local_date(now_ms)).num_days(),
        ready: loadable.clone().filter(|(m, _)| m.ready).count(),
        total: loadable.count(),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeckStrip {
    pub path: PathBuf,
    pub card_count: usize,
    pub tiers: Vec<session::CardTier>,
}

pub fn deck_strips(
    root: &Path,
    decks: &[PathBuf],
    review: &ReviewConfig,
    now_ms: u64,
) -> Vec<DeckStrip> {
    deck_strips_with(root, decks, review, now_ms, &mut DeckCache::default())
}

pub fn deck_strips_with(
    root: &Path,
    decks: &[PathBuf],
    review: &ReviewConfig,
    now_ms: u64,
    cache: &mut DeckCache,
) -> Vec<DeckStrip> {
    let mut stores: HashMap<PathBuf, (Option<Store>, ProgressHealth)> = HashMap::new();
    decks
        .iter()
        .filter_map(|path| {
            let deck = cache.load(path).ok()?;
            let (store, health) = stores
                .entry(listing_store_path(root, path))
                .or_insert_with_key(|store_path| open_listing_store(store_path));
            if health.error_for(Some(&deck)) {
                return None;
            }
            Some(DeckStrip {
                path: path.clone(),
                card_count: deck.cards.len(),
                tiers: session::deck_tiers(
                    &deck.cards,
                    store.as_ref()?,
                    now_ms,
                    review.retire_after_days,
                ),
            })
        })
        .collect()
}

fn listing_store_path(root: &Path, deck: &Path) -> PathBuf {
    let dir = workspace::content_root(deck);
    if workspace::is_workspace(&dir) {
        workspace::store_path(&dir)
    } else {
        workspace::root_store_path(root)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchableRow {
    pub root: PathBuf,
    pub row: DeckSummary,
}

pub fn list_searchable(
    roots: &[PathBuf],
    review: &ReviewConfig,
    now_ms: u64,
) -> Vec<SearchableRow> {
    list_searchable_with(roots, review, now_ms, &mut DeckCache::default())
}

pub fn list_searchable_with(
    roots: &[PathBuf],
    review: &ReviewConfig,
    now_ms: u64,
    cache: &mut DeckCache,
) -> Vec<SearchableRow> {
    let mut out = Vec::new();
    for root in roots {
        for row in list_root_with(root, review, now_ms, cache) {
            let members = if row.is_workspace {
                list_members_with(root, &row.path, review, now_ms, cache).rows
            } else {
                Vec::new()
            };
            out.push(SearchableRow {
                root: root.clone(),
                row,
            });
            out.extend(members.into_iter().map(|row| SearchableRow {
                root: root.clone(),
                row,
            }));
        }
    }
    out.sort_by(|left, right| shown_row_cmp(&left.row, &right.row));
    out
}

pub fn sync_conflicts_under(root: &Path) -> Vec<PathBuf> {
    let mut out = store::sync_conflicts(&workspace::root_store_path(root));
    out.extend(crate::augment::sync_conflicts(root));
    let mut entries: Vec<PathBuf> = std::fs::read_dir(root)
        .map(|entries| entries.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    entries.sort();
    let mut walked = workspace::SeenPaths::default();
    for path in entries {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() && workspace::is_workspace(&path) && walked.first_visit(&path) {
            out.extend(store::sync_conflicts(&workspace::store_path(&path)));
            out.extend(crate::augment::sync_conflicts(&path));
        }
    }
    out.sort();
    let mut reported = workspace::SeenPaths::default();
    out.retain(|path| reported.first_visit(path));
    out
}

/// Which decks' progress documents failed to read: per-deck ids from the
/// tolerant open, or everything when the store itself cannot be opened
/// (directory damage, a cross-document ownership conflict). A missing
/// progress directory is a FRESH store, never damage.
enum ProgressHealth {
    PerDeck(std::collections::HashSet<String>),
    AllFailed,
}

impl ProgressHealth {
    fn error_for(&self, deck: Option<&Deck>) -> bool {
        match self {
            ProgressHealth::AllFailed => true,
            ProgressHealth::PerDeck(failed) => deck
                .and_then(|d| d.deck_token.as_deref())
                .is_some_and(|token| failed.contains(token)),
        }
    }
}

fn open_listing_store(path: &Path) -> (Option<Store>, ProgressHealth) {
    match crate::state::open_aggregate_store_tolerant(path) {
        Ok(store) => {
            let failed = store.failed_decks().keys().cloned().collect();
            (Some(store), ProgressHealth::PerDeck(failed))
        }
        Err(_) => (None, ProgressHealth::AllFailed),
    }
}

#[derive(Default)]
struct Activity {
    reviewed: HashMap<String, u64>,
    held_exams: HashMap<String, u64>,
}

fn activity_of(store: Option<&Store>, root: &Path) -> Activity {
    let files = crate::state::UserFiles::new(workspace::root_store_path(root));
    Activity {
        reviewed: store.map(Store::last_activity_by_deck).unwrap_or_default(),
        held_exams: crate::exam_carried::held_in_progress(&files.exam_dir()),
    }
}

fn member_store(root: &Path, dir: &Path) -> (Option<Store>, ProgressHealth) {
    let path = if workspace::is_workspace(dir) {
        workspace::store_path(dir)
    } else {
        workspace::root_store_path(root)
    };
    open_listing_store(&path)
}

fn folder_summary(
    root: &Path,
    dir: &Path,
    has_manifest: bool,
    review: &ReviewConfig,
    now_ms: u64,
    cache: &mut DeckCache,
) -> DeckSummary {
    let (ws, manifest_error) = match workspace::Workspace::load(dir) {
        Ok(ws) => (Some(ws), None),
        Err(error) => (None, Some(error.to_string())),
    };
    let title = ws.as_ref().map(|ws| ws.display_name()).unwrap_or_else(|| {
        dir.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    let rows = ws
        .as_ref()
        .map(|ws| member_rows(root, ws, review, now_ms, cache).1)
        .unwrap_or_default();
    let icon = ws.and_then(|ws| ws.icon);
    let due = rows.iter().any(|(m, _)| m.due);
    let can_recognize = rows.iter().any(|(m, _)| m.can_recognize);
    let deadline = deadline_for(dir, &rows, review, now_ms);
    DeckSummary {
        last_activity_ms: rows
            .iter()
            .filter_map(|(row, _)| row.last_activity_ms)
            .max(),
        exam_in_progress: false,
        title,
        path: dir.to_path_buf(),
        is_workspace: true,
        has_manifest,
        due,
        can_recognize,
        ready: false,
        deadline,
        is_trace: false,
        last_launch: Launch::default(),
        continuable: false,
        mastered: false,
        passed: false,
        exam_badge: None,
        exam_filter: crate::exam_status::ExamFilter::None,
        exam_changed: false,
        exam_due: false,
        examable: false,
        exam_prepared: false,
        locked: false,
        progress_error: false,
        load_error: false,
        manifest_error,
        icon,
        indent: 0,
        tree: String::new(),
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "one row from every listing input; a struct would be built for each member"
)]
fn deck_summary(
    path: &Path,
    deck: Option<&Deck>,
    store: Option<&Store>,
    activity: &Activity,
    health: &ProgressHealth,
    augment: Option<&AugmentCache>,
    decks_dir: &Path,
    review: &ReviewConfig,
    now_ms: u64,
    table: &mut deck::LoadedDecks,
) -> (DeckSummary, bool) {
    let stem = path
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let loaded = deck.is_some();
    let title = deck.map(|d| d.display_name()).unwrap_or_default();
    let is_trace = deck.is_some_and(|d| d.is_trace());
    let examable = deck.is_some_and(|d| d.declares_sources());
    let exam_prepared = deck.is_some_and(exam_prepared);
    // `augment` is `Some` exactly when `store` is, so gating on all three
    // preserves that invariant for `deck_due`.
    let due = match (deck, store, augment) {
        (Some(d), Some(s), Some(a)) => deck_due(d, s, a, review, now_ms),
        _ => false,
    };
    let deck_id = deck.and_then(|d| d.deck_token.as_deref());
    let reviewed_ms = deck_id.and_then(|id| activity.reviewed.get(id).copied());
    let held_exam_ms = deck_id.and_then(|id| activity.held_exams.get(id).copied());
    let last_activity_ms = reviewed_ms.max(held_exam_ms);
    let exam_in_progress = held_exam_ms.is_some() && held_exam_ms >= reviewed_ms;
    let pools = deck.map(|d| crate::choice::ColumnPools::new(&d.cards));
    let can_recognize = match (deck, augment, &pools) {
        (Some(d), Some(a), Some(p)) => depth::deck_recognizable(&d.cards, a, p),
        _ => false,
    };
    let (mastered, exam_due, ready, locked) = match (deck, store) {
        (Some(d), Some(s)) => {
            let deck_id = d.deck_token.as_deref().unwrap_or_default();
            let state = d.state(s);
            (
                s.deck_mastered(deck_id),
                state == DeckState::ExamDue,
                deadline_ready(
                    s.deck_passed(deck_id),
                    state == DeckState::Finished,
                    examable,
                ),
                deck::is_locked_with(d, Some(decks_dir), s, table),
            )
        }
        _ => (false, false, false, false),
    };
    let exam = match (deck, store) {
        (Some(d), Some(s)) => crate::exam_status::exam_row(d, s, None),
        _ => crate::exam_status::ExamRow::default(),
    };
    let last_launch = match (deck, store, augment, &pools) {
        (Some(d), Some(s), Some(a), Some(p)) => s
            .last_launch(d.deck_token.as_deref().unwrap_or_default())
            .unwrap_or_else(|| depth::default_depth(&d.cards, a, p).into()),
        _ => Launch::default(),
    };
    let continuable = match (deck, store, augment) {
        (Some(d), Some(s), Some(a)) => {
            is_trace || launch_has_cards(d, s, a, review, now_ms, last_launch, due)
        }
        _ => false,
    };
    let progress_error = health.error_for(deck);
    // An error row makes NO progress-derived claims: even "due" would be a
    // fabrication (an empty view of an unreadable document reads as fresh).
    let row = DeckSummary {
        title: if title.is_empty() { stem } else { title },
        path: path.to_path_buf(),
        is_workspace: false,
        has_manifest: false,
        due: due && !progress_error,
        can_recognize,
        ready: ready && !progress_error,
        deadline: None,
        is_trace,
        last_launch,
        continuable: continuable && !progress_error,
        mastered: mastered && !progress_error,
        passed: exam.passed_at_ms.is_some() && !progress_error,
        exam_badge: exam.badge(now_ms).filter(|_| !progress_error),
        exam_filter: if progress_error {
            crate::exam_status::ExamFilter::None
        } else {
            exam.filter
        },
        exam_changed: exam.exam_changed && !progress_error,
        exam_due: exam_due && !progress_error,
        examable,
        exam_prepared,
        locked,
        progress_error,
        load_error: !loaded,
        manifest_error: None,
        icon: None,
        indent: 0,
        tree: String::new(),
        last_activity_ms: last_activity_ms.filter(|_| !progress_error),
        exam_in_progress: exam_in_progress && !progress_error,
    };
    (row, loaded)
}

fn launch_has_cards(
    deck: &Deck,
    store: &Store,
    augment: &AugmentCache,
    review: &ReviewConfig,
    now_ms: u64,
    launch: Launch,
    due: bool,
) -> bool {
    let Some(depth) = launch.depth() else {
        return !deck.cards.is_empty();
    };
    if !due {
        return false;
    }
    let scheduler = Fsrs::new(review.retention, review.introduction_cooldown_ms);
    let retire = review.retire_after_days;
    if depth != Depth::Recognize {
        return session::has_eligible(&deck.cards, store, &scheduler, depth, now_ms, retire)
            || session::has_eligible(
                &crate::assemble::personal_cards(deck).cards,
                store,
                &scheduler,
                depth,
                now_ms,
                retire,
            );
    }
    let locks = session::LockGraph::build(&deck.cards).evaluate(store);
    let pools = crate::choice::ColumnPools::new(&deck.cards);
    deck.cards.iter().any(|c| {
        session::eligible_for_session(c, store, &scheduler, depth, now_ms, retire, &locks)
            && depth::card_recognizable(c, augment, &pools)
    })
}

fn deck_due(
    deck: &Deck,
    store: &Store,
    augment: &AugmentCache,
    review: &ReviewConfig,
    now_ms: u64,
) -> bool {
    let scheduler = Fsrs::new(review.retention, review.introduction_cooldown_ms);
    let retire = review.retire_after_days;
    // Recognize needs both due AND recognizable, or an un-augmented deck
    // over-reports as due.
    let locks = session::LockGraph::build(&deck.cards).evaluate(store);
    let pools = crate::choice::ColumnPools::new(&deck.cards);
    let recognize_due = deck.cards.iter().any(|c| {
        session::eligible_for_session(
            c,
            store,
            &scheduler,
            Depth::Recognize,
            now_ms,
            retire,
            &locks,
        ) && depth::card_recognizable(c, augment, &pools)
    });
    recognize_due
        || session::has_eligible(
            &deck.cards,
            store,
            &scheduler,
            Depth::Recall,
            now_ms,
            retire,
        )
        || session::has_eligible(
            &deck.cards,
            store,
            &scheduler,
            Depth::Reconstruct,
            now_ms,
            retire,
        )
        || session::has_eligible(
            &crate::assemble::personal_cards(deck).cards,
            store,
            &scheduler,
            Depth::Recall,
            now_ms,
            retire,
        )
}

#[cfg(feature = "full")]
fn exam_prepared(deck: &Deck) -> bool {
    deck.declares_sources() && crate::exam::has_current_prepared(deck)
}

#[cfg(not(feature = "full"))]
fn exam_prepared(_deck: &Deck) -> bool {
    false
}

pub fn deadline_ready(passed: bool, finished: bool, examable: bool) -> bool {
    passed || (finished && !examable)
}

pub struct WorkspaceReadiness {
    pub ready: usize,
    pub total: usize,
}

pub fn workspace_readiness(statuses: &[DeckStatus]) -> WorkspaceReadiness {
    let ready = statuses
        .iter()
        .filter(|s| deadline_ready(s.passed, s.state == DeckState::Finished, s.examable))
        .count();
    WorkspaceReadiness {
        ready,
        total: statuses.len(),
    }
}

#[derive(Clone)]
pub struct DeckStatus {
    pub state: DeckState,
    pub badge: String,
    pub locked: bool,
    pub reviewable: bool,
    pub reviewable_recognize: bool,
    pub can_recognize: bool,
    pub reviewable_recall: bool,
    pub reviewable_reconstruct: bool,
    pub passed: bool,
    pub mastered: bool,
    pub exam: crate::exam_status::ExamRow,
    pub is_trace: bool,
    pub examable_now: bool,
    pub examable: bool,
    pub exam_prepared: bool,
    pub badge_depth: Option<Depth>,
    pub badge_dotted: bool,
    pub new_cards: bool,
    pub crammable: bool,
    pub progress_error: bool,
}

fn badge_depth_for(deck_id: &str, cards: &[Card], store: &Store) -> (Option<Depth>, bool) {
    const DEPTHS: [Depth; 3] = [Depth::Reconstruct, Depth::Recall, Depth::Recognize];
    if let Some(depth) = DEPTHS
        .into_iter()
        .find(|&depth| store::badge_solid(cards, store, depth))
    {
        return (Some(depth), false);
    }
    let earned = DEPTHS
        .into_iter()
        .find(|&depth| store.badge_earned(deck_id, depth).is_some());
    let dotted = earned.is_some();
    (earned, dotted)
}

pub fn deck_status(
    deck: &Deck,
    store: &Store,
    augment: &AugmentCache,
    decks_dir: Option<&Path>,
    enforce_locks: bool,
    review: ReviewConfig,
) -> DeckStatus {
    let state = deck.state(store);
    let total = deck.cards.len();
    let retired = deck
        .cards
        .iter()
        .filter(|card| session::is_retired(card, store, review.retire_after_days))
        .count();
    // The selected session appends the deck's personal cards, so read the
    // sidecar once and share it between recall due-ness and crammability.
    let personal = crate::assemble::personal_cards(deck).cards;
    // "mastered" is reserved for passing the exam; a deck without exam
    // grounding that's merely fully drilled stays "done".
    let deck_id = deck.deck_token.as_deref().unwrap_or_default();
    let mastered = matches!(state, DeckState::Finished) && store.deck_mastered(deck_id);
    let exam = crate::exam_status::exam_row(deck, store, Some(&personal));
    let badge = match exam.badge(session::now_ms()) {
        Some(mut badge) => {
            let to_drill = total - retired;
            if exam.mastered_at_ms.is_some() && to_drill > 0 {
                badge.push_str(&format!(" · {to_drill} to drill"));
            }
            badge
        }
        None => match state {
            DeckState::Finished => "done ✓".to_string(),
            DeckState::ExamDue => "exam due".to_string(),
            DeckState::NotStarted | DeckState::Started => String::new(),
        },
    };
    let actually_locked = deck::is_locked(deck, decks_dir, store);
    let locked = enforce_locks && actually_locked;
    // examable_now doesn't require drilling first: you can test out early. The
    // exam re-sit cooldown is enforced at the launch sites, not here.
    let examable = deck.declares_sources();
    let examable_now = examable && !actually_locked;
    let scheduler = crate::scheduler::Fsrs::new(review.retention, review.introduction_cooldown_ms);
    let now = session::now_ms();
    // A card counts only if it's both unrecognized AND recognizable; an
    // un-augmented card must never count as due.
    let locks = session::LockGraph::build(&deck.cards).evaluate(store);
    let pools = crate::choice::ColumnPools::new(&deck.cards);
    let reviewable_recognize = deck.cards.iter().any(|card| {
        session::eligible_for_session(
            card,
            store,
            &scheduler,
            Depth::Recognize,
            now,
            review.retire_after_days,
            &locks,
        ) && depth::card_recognizable(card, augment, &pools)
    });
    let can_recognize = depth::deck_recognizable(&deck.cards, augment, &pools);
    let reviewable_recall = session::has_eligible(
        &deck.cards,
        store,
        &scheduler,
        Depth::Recall,
        now,
        review.retire_after_days,
    ) || session::has_eligible(
        &personal,
        store,
        &scheduler,
        Depth::Recall,
        now,
        review.retire_after_days,
    );
    // A deck fully settled at Recall reads due again immediately at
    // Reconstruct (the scheduler's cross-depth immediacy rule), not a bug.
    let reviewable_reconstruct = session::has_eligible(
        &deck.cards,
        store,
        &scheduler,
        Depth::Reconstruct,
        now,
        review.retire_after_days,
    );
    // Locked never blocks drilling: a prerequisite-locked deck with due
    // cards is still reviewable.
    let reviewable = deck.is_trace()
        || (matches!(state, DeckState::ExamDue) && examable_now)
        || reviewable_recognize
        || reviewable_recall
        || reviewable_reconstruct;
    let (badge_depth, badge_dotted) = badge_depth_for(deck_id, &deck.cards, store);
    let new_cards = deck.cards.iter().any(|card| {
        !locks.is_locked(card) && card.id().and_then(|id| store.progress(&id)).is_none()
    });
    // An unreadable progress document voids every progress-derived claim:
    // the empty view would otherwise read as fresh-and-due, and any session
    // or exam it invites would mint fresh progress over the damaged file.
    let progress_error = store.progress_error(deck_id);
    DeckStatus {
        state,
        badge: if progress_error { String::new() } else { badge },
        locked,
        reviewable: reviewable && !progress_error,
        reviewable_recognize: reviewable_recognize && !progress_error,
        can_recognize,
        reviewable_recall: reviewable_recall && !progress_error,
        reviewable_reconstruct: reviewable_reconstruct && !progress_error,
        passed: store.deck_passed(deck_id) && !progress_error,
        mastered: mastered && !progress_error,
        exam: if progress_error {
            crate::exam_status::ExamRow::default()
        } else {
            exam
        },
        is_trace: deck.is_trace(),
        examable_now: examable_now && !progress_error,
        examable,
        exam_prepared: exam_prepared(deck),
        badge_depth: badge_depth.filter(|_| !progress_error),
        badge_dotted: badge_dotted && !progress_error,
        new_cards: new_cards && !progress_error,
        crammable: deck
            .cards
            .iter()
            .chain(personal.iter())
            .any(|card| !session::is_retired(card, store, review.retire_after_days))
            && !progress_error,
        progress_error,
    }
}

pub fn member_parents(
    members: &[(PathBuf, Option<Arc<Deck>>)],
    decks_dir: &Path,
) -> Vec<Option<usize>> {
    member_parents_with(members, decks_dir, &mut deck::LoadedDecks::default())
}

fn member_parents_with(
    members: &[(PathBuf, Option<Arc<Deck>>)],
    decks_dir: &Path,
    table: &mut deck::LoadedDecks,
) -> Vec<Option<usize>> {
    let canonical: Vec<PathBuf> = members.iter().map(|(m, _)| table.canonical(m)).collect();
    let position: HashMap<&Path, usize> = canonical
        .iter()
        .enumerate()
        .map(|(i, c)| (c.as_path(), i))
        .collect();
    members
        .iter()
        .enumerate()
        .map(|(i, (m, deck))| {
            let deck = deck.as_ref()?;
            deck.requires.iter().find_map(|req| {
                let dep = table.canonical(&deck::resolve_dep(req, Some(decks_dir), m.parent())?);
                position.get(dep.as_path()).copied().filter(|&j| j != i)
            })
        })
        .collect()
}

/// Each branch segment is exactly 3 chars wide, so a caller recovers nesting
/// depth as `prefix.chars().count() / 3`.
pub fn dependency_forest<K: Ord>(parent: &[Option<usize>], key: &[K]) -> Vec<(usize, String)> {
    dependency_forest_by(parent, key, Ord::cmp)
}

pub(crate) fn dependency_forest_by<K>(
    parent: &[Option<usize>],
    key: &[K],
    mut compare: impl FnMut(&K, &K) -> std::cmp::Ordering,
) -> Vec<(usize, String)> {
    let n = parent.len();
    let mut children = vec![Vec::new(); n];
    let mut roots = Vec::new();
    for (i, p) in parent.iter().enumerate() {
        match *p {
            Some(p) if p < n && p != i => children[p].push(i),
            _ => roots.push(i),
        }
    }
    roots.sort_by(|a, b| compare(&key[*a], &key[*b]));
    for kids in &mut children {
        kids.sort_by(|a, b| compare(&key[*a], &key[*b]));
    }

    let mut out = Vec::new();
    let mut visited = vec![false; n];
    let root_count = roots.len();
    for (k, &r) in roots.iter().enumerate() {
        visit_node(
            r,
            "",
            k + 1 == root_count,
            true,
            &children,
            &mut visited,
            &mut out,
        );
    }
    // A node unreached from any root (a dependency cycle) becomes its own root.
    for i in 0..n {
        if !visited[i] {
            visit_node(i, "", true, true, &children, &mut visited, &mut out);
        }
    }
    out
}

fn visit_node(
    i: usize,
    ancestor: &str,
    is_last: bool,
    is_root: bool,
    children: &[Vec<usize>],
    visited: &mut [bool],
    out: &mut Vec<(usize, String)>,
) {
    if visited[i] {
        return;
    }
    visited[i] = true;
    let connector = if is_root {
        ""
    } else if is_last {
        "└─ "
    } else {
        "├─ "
    };
    out.push((i, format!("{ancestor}{connector}")));
    let child_ancestor = if is_root {
        String::new()
    } else if is_last {
        format!("{ancestor}   ")
    } else {
        format!("{ancestor}│  ")
    };
    let kids = &children[i];
    for (k, &c) in kids.iter().enumerate() {
        visit_node(
            c,
            &child_ancestor,
            k + 1 == kids.len(),
            false,
            children,
            visited,
            out,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduler::{Grade, Scheduler};

    const T0: u64 = 1_000_000;
    const MUCH_LATER: u64 = T0 + 30 * 86_400_000;

    fn write(path: &Path, text: &str) {
        let text = if path.extension().is_some_and(|extension| extension == "md")
            && !path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(workspace::is_conventional_non_deck)
            && crate::parser::is_deck_content(text)
            && crate::parser::deck_identity(text).ok().flatten().is_none()
        {
            let id: String = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("deck")
                .chars()
                .filter(|ch| ch.is_ascii_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect();
            if let Some(rest) = text.strip_prefix("---\n") {
                format!("---\nformat-version: 1\nid: \"deck-{id}\"\n{rest}")
            } else {
                format!("---\nformat-version: 1\nid: \"deck-{id}\"\n---\n{text}")
            }
        } else {
            text.to_string()
        };
        std::fs::write(path, text).unwrap();
    }

    fn no_augment() -> AugmentCache {
        AugmentCache::open(Path::new("unused-generated.json"))
    }

    fn arm(augment: &mut AugmentCache, cards: &[Card]) {
        for card in cards {
            augment.set_distractors(
                &card.id().unwrap(),
                vec!["w1".into(), "w2".into(), "w3".into()],
                card.content_fingerprint,
            );
        }
    }

    #[test]
    fn a_trace_deck_lists_flagged_so_a_client_never_opens_a_doomed_review() {
        let dir = tempfile::tempdir().unwrap();
        write(
            &dir.path().join("walk.md"),
            "---\ntrace: How it flows\n---\n## hop?\nstep\n<!-- id: card-qhop -->\n",
        );
        write(
            &dir.path().join("facts.md"),
            "## q?\na\n<!-- id: card-qfacts -->\n",
        );
        let rows = list_root(dir.path(), &ReviewConfig::default(), T0);
        let flags: Vec<(&str, bool)> = rows
            .iter()
            .map(|r| (r.title.as_str(), r.is_trace))
            .collect();
        // The trace name is condensed here too now (D10): one name per deck
        // across every surface.
        assert_eq!(vec![("facts", false), ("How It Flows", true)], flags);
    }

    fn settle(user_root: &Path, deck_path: &Path) {
        let mut store = crate::state::open_store(deck_path, user_root).unwrap();
        let deck = Deck::load(deck_path).unwrap();
        let scheduler = Fsrs::default();
        for card in &deck.cards {
            let state = store.get_or_insert(&card.id().unwrap());
            scheduler.apply(state, Depth::Recognize, Grade::Pass, T0, false);
            scheduler.apply(state, Depth::Recall, Grade::Pass, T0, false);
            scheduler.apply(state, Depth::Reconstruct, Grade::Pass, T0, false);
        }
        store.save().unwrap();
    }

    #[test]
    fn a_root_lists_workspaces_before_loose_decks_and_each_by_the_title_shown() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let deck = |file: &str, title: &str, id: &str| {
            write(
                &root.join(file),
                &format!("---\ntitle: {title}\n---\n## q\na\n<!-- id: card-{id} -->\n"),
            );
        };
        let workspace = |folder: &str, title: &str, id: &str| {
            std::fs::create_dir_all(root.join(folder).join("decks")).unwrap();
            write(
                &root.join(folder).join("alix.toml"),
                &format!("title = \"{title}\"\n"),
            );
            write(
                &root.join(folder).join("decks/m.md"),
                &format!("## q\na\n<!-- id: card-{id} -->\n"),
            );
        };
        deck("a-first-file.md", "Zebra crossing", "qzebra");
        deck("sodium.md", "Anti-Baking Soda", "qsoda");
        deck("m-file.md", "deck 10", "qten");
        deck("n-file.md", "deck 9", "qnine");
        workspace("zeta", "Alpha", "qalpha");
        workspace("b-folder", "rust", "qrust");
        workspace("c-folder", "English", "qenglish");

        let rows = list_root(root, &ReviewConfig::default(), T0);
        let shown: Vec<(&str, bool)> = rows
            .iter()
            .map(|row| (row.title.as_str(), row.is_workspace))
            .collect();
        assert_eq!(
            shown,
            [
                ("Alpha", true),
                ("English", true),
                ("rust", true),
                ("Anti-Baking Soda", false),
                ("deck 9", false),
                ("deck 10", false),
                ("Zebra crossing", false),
            ],
            "workspaces first, then decks, each by title without regard to case or file name"
        );
    }

    #[test]
    fn lists_titles_and_kinds_and_skips_dot_names() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            &root.join("b-loose.md"),
            "---\ntitle: Loose Deck\n---\n## q\na\n<!-- id: card-qloose -->\n",
        );
        std::fs::create_dir_all(root.join("a-ws/decks")).unwrap();
        write(&root.join("a-ws/alix.toml"), "title = \"My Workspace\"\n");
        write(
            &root.join("a-ws/decks/m.md"),
            "## q\na\n<!-- id: card-qm -->\n",
        );
        std::fs::create_dir(root.join("c-plain")).unwrap();
        write(
            &root.join("c-plain/d.md"),
            "## q\na\n<!-- id: card-qd -->\n",
        );
        std::fs::create_dir(root.join(".hidden")).unwrap();
        write(
            &root.join(".hidden/x.md"),
            "## q\na\n<!-- id: card-qx -->\n",
        );
        write(&root.join("README.md"), "# A Readme\nprose\n");

        let rows = list_root(root, &ReviewConfig::default(), T0);
        let names: Vec<(&str, bool, bool)> = rows
            .iter()
            .map(|r| (r.title.as_str(), r.is_workspace, r.has_manifest))
            .collect();
        assert_eq!(
            names,
            [
                ("c-plain", true, false),
                ("My Workspace", true, true),
                ("Loose Deck", false, false),
            ]
        );
    }

    #[test]
    fn a_workspace_whose_manifest_fails_to_parse_is_an_error_row_not_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = root.join("broken");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        write(&ws.join("alix.toml"), "title = \"Broken\"\nexam = \"x\"\n");
        write(&ws.join("decks/m.md"), "## q\na\n<!-- id: card-qm -->\n");

        let rows = list_root(root, &ReviewConfig::default(), T0);
        assert_eq!(1, rows.len(), "{rows:?}");
        let row = &rows[0];
        assert!(row.is_workspace, "{row:?}");
        assert_eq!("broken", row.title, "never a default title");
        assert!(
            row.manifest_error
                .as_deref()
                .is_some_and(|error| error.contains("`exam`")),
            "the row carries the parse message: {row:?}"
        );
        assert!(!row.due, "an error row lists no member state: {row:?}");
        assert!(
            list_members(root, &ws, &ReviewConfig::default(), T0)
                .rows
                .is_empty(),
            "an unparseable workspace lists no members"
        );

        #[cfg(unix)]
        {
            let other = tempfile::tempdir().unwrap();
            let ws = other.path().join("dangling");
            std::fs::create_dir_all(ws.join("decks")).unwrap();
            std::os::unix::fs::symlink(other.path().join("gone.toml"), ws.join("alix.toml"))
                .unwrap();
            write(&ws.join("decks/m.md"), "## q\na\n<!-- id: card-qm -->\n");
            let rows = list_root(other.path(), &ReviewConfig::default(), T0);
            assert!(
                rows.len() == 1 && rows[0].is_workspace && rows[0].manifest_error.is_some(),
                "a dangling manifest is a present workspace that fails to load: {rows:?}"
            );
        }
    }

    #[test]
    fn root_listing_orders_numbered_decks_naturally() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["10.md", "100.md", "11.md"] {
            write(&dir.path().join(name), "## q\na\n<!-- id: card-q -->\n");
        }

        let rows = list_root(dir.path(), &ReviewConfig::default(), T0);
        let titles: Vec<&str> = rows.iter().map(|row| row.title.as_str()).collect();

        assert_eq!(["10", "11", "100"], titles.as_slice());
    }

    /// Codex: identity deduplicates what is OFFERED, so a spelling that never
    /// becomes a row must not spend the deck's identity on the way past.
    #[cfg(unix)]
    #[test]
    fn an_ineligible_alias_cannot_hide_the_deck_it_points_at() {
        let dir = tempfile::tempdir().unwrap();
        let deck = dir.path().join("z-spanish.md");
        write(&deck, "## q\na\n<!-- id: card-qz -->\n");
        std::os::unix::fs::symlink(&deck, dir.path().join("a-not-a-deck.txt")).unwrap();

        let rows = list_root(dir.path(), &ReviewConfig::default(), T0);

        let titles: Vec<&str> = rows.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(
            ["z-spanish"],
            titles.as_slice(),
            "the alias sorts first and is not a deck, so it must leave the deck listable"
        );
    }

    #[test]
    fn a_members_own_unreadable_document_reds_only_that_member() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        std::fs::write(ws.join("alix.toml"), "title = \"W\"\n").unwrap();
        write(&ws.join("decks").join("a.md"), "## qa\nans-a\n");
        write(&ws.join("decks").join("b.md"), "## qb\nans-b\n");
        let progress = workspace::store_path(&ws).join(".alix/progress");
        std::fs::create_dir_all(&progress).unwrap();
        std::fs::write(progress.join("deck-b.json"), "{ not json").unwrap();

        let rows = list_members(root, &ws, &ReviewConfig::default(), T0).rows;
        let a = rows.iter().find(|r| r.title == "a").unwrap();
        let b = rows.iter().find(|r| r.title == "b").unwrap();
        assert!(
            !a.progress_error,
            "a sibling with a healthy document lists normally"
        );
        assert!(
            b.progress_error,
            "the member whose OWN document is unreadable reds out"
        );
        assert!(
            !b.due && !b.mastered && !b.exam_due,
            "an error row makes no progress claims"
        );
    }

    #[test]
    fn a_healthy_siblings_loaded_progress_survives_an_unreadable_document() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        std::fs::write(ws.join("alix.toml"), "title = \"W\"\n").unwrap();
        write(&ws.join("decks").join("a.md"), "## qa\nans-a\n");
        write(&ws.join("decks").join("b.md"), "## qb\nans-b\n");
        let progress = workspace::store_path(&ws).join(".alix/progress");
        std::fs::create_dir_all(&progress).unwrap();
        std::fs::write(
            progress.join("deck-a.json"),
            r#"{"version":1,"deck_id":"deck-a","subject":"a.md","revision":1,"cards":{},"deck":{"passed_at_ms":1,"mastered_at_ms":1,"exam_stamp":{"sourced":"x","unsourced_cards":[]}}}"#,
        )
        .unwrap();
        std::fs::write(progress.join("deck-b.json"), "{ not json").unwrap();

        let rows = list_members(root, &ws, &ReviewConfig::default(), T0).rows;
        let a = rows.iter().find(|r| r.title == "a").unwrap();
        let b = rows.iter().find(|r| r.title == "b").unwrap();
        assert!(!a.progress_error);
        assert!(
            a.mastered,
            "the bad later document must not erase the healthy sibling's loaded progress"
        );
        assert!(b.progress_error);
    }

    #[test]
    fn a_deck_that_fails_to_load_is_an_error_row_at_the_root_and_in_a_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        std::fs::write(ws.join("alix.toml"), "title = \"W\"\n").unwrap();
        let broken = "## front\nanswer\n<!-- blank: span hidden=\"missing\" -->\n";
        for path in [root.join("broken.md"), ws.join("decks").join("broken.md")] {
            write(&path, broken);
            assert!(
                Deck::load(&path).is_err(),
                "fixture must fail to load: {path:?}"
            );
        }
        write(&ws.join("decks").join("fine.md"), "## q\na\n");

        let root_rows = list_root(root, &ReviewConfig::default(), T0);
        let member_rows = list_members(root, &ws, &ReviewConfig::default(), T0).rows;
        for (listing, rows) in [("root", &root_rows), ("workspace", &member_rows)] {
            let row = rows.iter().find(|r| r.title == "broken").unwrap();
            assert!(
                row.load_error,
                "{listing}: the unloadable deck is an error row"
            );
            assert!(
                !row.progress_error,
                "{listing}: its progress is not the cause"
            );
        }
        let fine = member_rows.iter().find(|r| r.title == "fine").unwrap();
        assert!(!fine.load_error, "a loadable sibling is not an error row");
    }

    #[test]
    fn a_listed_row_carries_the_exam_unlock_badge_and_filter() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        write(&ws.join("alix.toml"), "");
        let path = ws.join("decks/d.md");
        write(
            &path,
            "---\nformat-version: 1\nid: deck-d\n---\n\
             # A\n\n## a1\nx\n<!-- id: card-a1 -->\n\n# B\n\n## b1\nx\n<!-- id: card-b1 -->\n",
        );
        crate::sources::testkit::sourced(path.clone());
        let deck = Deck::load(&path).unwrap();
        let mut store = crate::state::open_store(&path, &workspace::store_path(&ws)).unwrap();
        let topics = crate::exam_status::examined_topics(&deck);
        let topic = |at: usize, pass| crate::store::TopicRecord {
            topic_id: topics[at].topic_id.clone(),
            fingerprint: topics[at].fingerprint.clone(),
            pass,
        };
        let start = crate::exam_status::sitting_start(&deck, &store, T0, None);
        store.record_exam_result(
            &deck,
            &crate::store::SittingRecord {
                topics: vec![topic(0, true), topic(1, false)],
                full: true,
                pass: 1,
                partial: 1,
                total: 2,
            },
            T0,
            start.eligible,
            &start.stamp,
        );
        store.save().unwrap();

        let rows = list_members(root, &ws, &ReviewConfig::default(), T0).rows;
        let row = rows.iter().find(|r| r.title == "d").unwrap();

        assert!(!row.passed, "one topic still needs work");
        assert_eq!(
            Some("last exam (1 Jan) 1.5 / 2"),
            row.exam_badge.as_deref(),
            "the badge is the lib's"
        );
        assert_eq!(crate::exam_status::ExamFilter::Partial, row.exam_filter);
    }

    /// Cram serves cards regardless of due-ness, so a deck settled or in
    /// cooldown at every depth stays crammable; only having no servable card
    /// left (every card retired, or none at all) ends it.
    #[test]
    fn crammable_tracks_servable_cards_not_due_ness() {
        let dir = tempfile::tempdir().unwrap();
        let deck_path = dir.path().join("rust.md");
        std::fs::write(
            &deck_path,
            "---\nformat-version: 1\nid: \"deck-rust\"\n---\n## q1\na1\n<!-- id: card-q1 -->\n",
        )
        .unwrap();
        let deck = Deck::load(&deck_path).unwrap();
        let review = ReviewConfig::default();
        let now = session::now_ms();
        let card_id = deck.cards[0].id().unwrap();

        let mut store = Store::open(dir.path().join("deck1.json")).unwrap();
        let status = deck_status(&deck, &store, &no_augment(), None, false, review);
        assert!(status.crammable, "an untouched deck can be crammed");

        let entry = store.get_or_insert(&card_id);
        entry.recognize = Some(graduated_not_due(now));
        entry.recall = Some(graduated_not_due(now));
        entry.reconstruct = Some(graduated_not_due(now));
        let status = deck_status(&deck, &store, &no_augment(), None, false, review);
        assert!(!status.reviewable, "precondition: nothing is due");
        assert!(
            status.crammable,
            "nothing due is exactly when cram is the point"
        );

        let cap = review.retire_after_days.expect("a default cap");
        let entry = store.get_or_insert(&card_id);
        if let Some(recall) = entry.recall.as_mut() {
            recall.scheduled_days = cap;
        }
        let status = deck_status(&deck, &store, &no_augment(), None, false, review);
        assert!(
            !status.crammable,
            "a fully retired deck has no card cram could serve"
        );
    }

    /// The selected session appends the deck's personal sidecar cards, so a
    /// capability computed from authored cards alone lies on a mature deck
    /// whose authored cards have all retired.
    #[test]
    fn crammable_counts_a_personal_card_when_authored_cards_are_retired() {
        let dir = tempfile::tempdir().unwrap();
        let deck_path = dir.path().join("rust.md");
        std::fs::write(
            &deck_path,
            "---\nformat-version: 1\nid: \"deck-rust\"\n---\n## authored\nanswer\n<!-- id: card-authored -->\n",
        )
        .unwrap();
        crate::personal::append_cards(
            &deck_path,
            "deck-rust",
            "## personal\nanswer\n<!-- topic: deck-rust -->\n<!-- id: card-personal -->\n",
        )
        .unwrap();
        let deck = Deck::load(&deck_path).unwrap();
        let review = ReviewConfig::default();
        let now = session::now_ms();
        let mut store = Store::open(dir.path().join("deck1.json")).unwrap();

        let cap = review.retire_after_days.expect("a default cap");
        store.get_or_insert("card-authored").recall = Some(crate::store::FsrsState {
            state: 2,
            scheduled_days: cap,
            due_ms: now + 30 * 86_400_000,
            ..Default::default()
        });
        store.get_or_insert("card-personal").introduced_ms = Some(now);

        let personal = crate::assemble::personal_cards(&deck).cards;
        let cram = session::Session::new(
            personal,
            &mut store,
            Box::new(crate::scheduler::Fsrs::new(
                review.retention,
                review.introduction_cooldown_ms,
            )),
            session::SessionOptions {
                cram: true,
                retire_after_days: review.retire_after_days,
                ..Default::default()
            },
            now,
        );
        assert_eq!(
            1, cram.initial_size,
            "precondition: cram really can serve it"
        );

        let status = deck_status(&deck, &store, &no_augment(), None, false, review);
        assert!(
            !status.reviewable,
            "precondition: the personal card is cooling"
        );
        assert!(
            status.crammable,
            "the selected session appends the non-retired personal card, so a cram can serve it"
        );
    }

    #[test]
    fn a_deck_status_over_an_unreadable_document_voids_every_progress_claim() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(&root.join("a.md"), "## qa\nans-a\n<!-- id: card-qa1 -->\n");
        let progress = root.join(".alix/progress");
        std::fs::create_dir_all(&progress).unwrap();
        std::fs::write(progress.join("deck-a.json"), "{ not json").unwrap();

        let store = crate::state::open_aggregate_store_tolerant(root).unwrap();
        let deck = Deck::load(root.join("a.md")).unwrap();
        let status = deck_status(
            &deck,
            &store,
            &no_augment(),
            None,
            true,
            ReviewConfig::default(),
        );

        assert!(status.progress_error);
        assert!(!status.reviewable, "an error status makes no due claim");
        assert!(!status.reviewable_recognize);
        assert!(!status.reviewable_recall);
        assert!(!status.reviewable_reconstruct);
        assert!(
            !status.new_cards,
            "a fabricated 'new' reading is still a progress claim"
        );
        assert!(status.badge.is_empty());
        assert!(status.badge_depth.is_none());
        assert!(!status.badge_dotted);
        assert!(!status.mastered);
        assert!(!status.examable_now);
        assert!(
            !status.crammable,
            "an unreadable document must not invite a cram either"
        );
    }

    /// Each status signal owns a distinct boundary: the mastered badge counts
    /// only unretired cards, reviewability is the union of independent ways to
    /// start, and damaged progress suppresses even an otherwise available exam.
    #[test]
    fn deck_status_keeps_badge_and_reviewability_boundaries_independent() {
        let dir = tempfile::tempdir().unwrap();
        let review = ReviewConfig::default();
        let now = session::now_ms();
        let cap = review
            .retire_after_days
            .expect("the default retirement cap");

        let (_badge_root, badge_decks) = crate::sources::testkit::workspace_decks();
        let badge_path = badge_decks.join("badge.md");
        write(
            &badge_path,
            "---\nformat-version: 1\nid: deck-badge\n---\n## one\na\n<!-- id: card-one -->\n## two\nb\n<!-- id: card-two -->\n",
        );
        let badge_deck = Deck::load(crate::sources::testkit::sourced(badge_path)).unwrap();
        let mut badge_store = Store::open(dir.path().join("badge.json")).unwrap();
        badge_store.record_full_marks(&badge_deck, now);
        badge_store.get_or_insert("card-one").recall = Some(crate::store::FsrsState {
            state: 2,
            scheduled_days: cap,
            due_ms: now,
            ..Default::default()
        });

        let status = deck_status(
            &badge_deck,
            &badge_store,
            &no_augment(),
            None,
            false,
            review,
        );
        assert!(status.mastered);
        assert!(
            status.badge.ends_with(" · 1 to drill"),
            "one of two cards remains below the retirement cap: {}",
            status.badge
        );

        badge_store.get_or_insert("card-two").recall = Some(crate::store::FsrsState {
            state: 2,
            scheduled_days: cap,
            due_ms: now,
            ..Default::default()
        });
        let status = deck_status(
            &badge_deck,
            &badge_store,
            &no_augment(),
            None,
            false,
            review,
        );
        assert!(
            !status.badge.contains("to drill"),
            "a fully retired deck has no residual drill count: {}",
            status.badge
        );

        let trace_path = dir.path().join("trace.md");
        write(
            &trace_path,
            "---\nformat-version: 1\nid: \"deck-trace\"\ntrace: Trace only\n---\n",
        );
        let trace = Deck::load(&trace_path).unwrap();
        let trace_store = Store::open(dir.path().join("trace.json")).unwrap();

        let source_path = badge_decks.join("source.md");
        write(
            &source_path,
            "---\nformat-version: 1\nid: \"deck-source\"\n---\n",
        );
        let source = Deck::load(crate::sources::testkit::sourced(source_path)).unwrap();
        let source_store = Store::open(dir.path().join("source.json")).unwrap();

        let exam_path = badge_decks.join("exam.md");
        write(
            &exam_path,
            "---\nformat-version: 1\nid: \"deck-exam\"\n---\n## q\na\n<!-- id: card-exam -->\n",
        );
        let exam = Deck::load(crate::sources::testkit::sourced(exam_path)).unwrap();
        let mut exam_store = Store::open(dir.path().join("exam.json")).unwrap();
        exam_store.get_or_insert("card-exam").recall = Some(crate::store::FsrsState {
            state: 2,
            scheduled_days: cap,
            due_ms: now,
            ..Default::default()
        });
        exam_store.get_or_insert("card-exam").total_passes = 1;

        for (label, status, expected) in [
            (
                "trace",
                deck_status(&trace, &trace_store, &no_augment(), None, false, review),
                true,
            ),
            (
                "exam capability alone",
                deck_status(&source, &source_store, &no_augment(), None, false, review),
                false,
            ),
            (
                "exam due",
                deck_status(&exam, &exam_store, &no_augment(), None, false, review),
                true,
            ),
        ] {
            assert_eq!(expected, status.reviewable, "{label}");
        }

        let error_root = dir.path().join("error");
        std::fs::create_dir_all(error_root.join("decks")).unwrap();
        write(&error_root.join("alix.toml"), "");
        let error_path = error_root.join("decks/error.md");
        write(
            &error_path,
            "---\nformat-version: 1\nid: \"deck-error\"\n---\n## q\na\n<!-- id: card-error -->\n",
        );
        let error_path = crate::sources::testkit::sourced(error_path);
        let progress = error_root.join(".alix/progress");
        std::fs::create_dir_all(&progress).unwrap();
        std::fs::write(progress.join("deck-error.json"), "{ not json").unwrap();
        let error_store = crate::state::open_aggregate_store_tolerant(&error_root).unwrap();
        let error_deck = Deck::load(&error_path).unwrap();
        let status = deck_status(
            &error_deck,
            &error_store,
            &no_augment(),
            None,
            false,
            review,
        );
        assert!(status.examable, "precondition: an exam would be available");
        assert!(
            status.progress_error,
            "precondition: progress is unreadable"
        );
        assert!(
            !status.examable_now,
            "damaged progress suppresses an otherwise available exam"
        );
    }

    #[test]
    fn an_existing_non_directory_progress_root_reds_every_member() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        std::fs::write(ws.join("alix.toml"), "title = \"W\"\n").unwrap();
        write(&ws.join("decks").join("a.md"), "## qa\nans-a\n");
        write(&ws.join("decks").join("b.md"), "## qb\nans-b\n");
        let store_root = workspace::store_path(&ws);
        let progress = store_root.join(".alix/progress");
        std::fs::create_dir_all(progress.parent().unwrap()).unwrap();
        std::fs::write(progress, "not a directory").unwrap();

        let rows = list_members(root, &ws, &ReviewConfig::default(), T0).rows;
        assert_eq!(2, rows.len());
        assert!(
            rows.iter().all(|row| row.progress_error),
            "an existing invalid store root is damage, not a fresh missing store: {rows:#?}"
        );
    }

    #[test]
    fn a_root_that_is_a_workspace_collapses_to_one_entry() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(&root.join("alix.toml"), "title = \"The Root\"\n");
        std::fs::create_dir(root.join("decks")).unwrap();
        write(&root.join("decks/a.md"), "## q\na\n<!-- id: card-qa -->\n");
        let rows = list_root(root, &ReviewConfig::default(), T0);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "The Root");
        assert!(rows[0].is_workspace);
        assert!(rows[0].due, "a fresh deck has new cards");
        let members = list_members(root, root, &ReviewConfig::default(), T0).rows;
        assert_eq!(members.len(), 1);
    }

    #[test]
    fn an_empty_initialized_workspace_is_still_a_workspace_row() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(&root.join("alix.toml"), "title = \"The Root\"\n");

        let rows = list_root(root, &ReviewConfig::default(), T0);

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "The Root");
        assert!(rows[0].is_workspace);
        assert!(!rows[0].due);
        assert!(
            list_members(root, root, &ReviewConfig::default(), T0)
                .rows
                .is_empty()
        );
    }

    #[test]
    fn due_reads_each_entrys_own_store_and_the_injected_clock() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            &root.join("loose.md"),
            "## q\na\n<!-- id: card-qloose -->\n",
        );
        std::fs::create_dir_all(root.join("ws/decks")).unwrap();
        write(&root.join("ws/alix.toml"), "");
        write(
            &root.join("ws/decks/m.md"),
            "## q\na\n<!-- id: card-qm -->\n",
        );

        settle(
            &workspace::store_path(&root.join("ws")),
            &root.join("ws/decks/m.md"),
        );
        settle(&workspace::root_store_path(root), &root.join("loose.md"));

        let just_after = list_root(root, &ReviewConfig::default(), T0 + 1_000);
        assert!(
            just_after.iter().all(|r| !r.due),
            "everything settled: {just_after:?}"
        );
        let later = list_root(root, &ReviewConfig::default(), MUCH_LATER);
        assert!(later.iter().all(|r| r.due), "schedules elapsed: {later:?}");
    }

    #[test]
    fn sync_conflicts_under_covers_the_root_and_workspace_stores() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            &root.join("loose.md"),
            "## q\na\n<!-- id: card-qloose -->\n",
        );
        std::fs::create_dir_all(root.join("ws/decks")).unwrap();
        write(&root.join("ws/alix.toml"), "");
        write(
            &root.join("ws/decks/m.md"),
            "## q\na\n<!-- id: card-qm -->\n",
        );

        std::fs::create_dir_all(root.join(".alix/progress")).unwrap();
        std::fs::create_dir(root.join("augment")).unwrap();
        std::fs::create_dir_all(root.join("ws/.alix/progress")).unwrap();
        std::fs::create_dir(root.join("ws/augment")).unwrap();
        let root_conflict =
            root.join(".alix/progress/loose.sync-conflict-20260714-101112-AAAAAAA.json");
        let root_augment = root.join("augment/loose.sync-conflict-20260714-101112-DDDDDDD.json");
        let ws_conflict =
            root.join("ws/.alix/progress/member.sync-conflict-20260715-101112-BBBBBBB.json");
        let ws_augment = root.join("ws/augment/member.sync-conflict-20260715-101112-EEEEEEE.json");
        write(&root_conflict, "{}");
        write(&root_augment, "{}");
        write(&ws_conflict, "{}");
        write(&ws_augment, "{}");
        write(
            &root.join("ws/notes.sync-conflict-20260715-101112-CCCCCCC.json"),
            "{}",
        );

        let mut expected = vec![root_conflict, root_augment, ws_conflict, ws_augment];
        expected.sort();
        assert_eq!(sync_conflicts_under(root), expected);
        assert_eq!(
            sync_conflicts_under(&root.join("nowhere")),
            Vec::<PathBuf>::new()
        );
    }

    /// The mobile bridge exposes this list, and one physical conflict named
    /// twice reads as two files to resolve.
    #[cfg(unix)]
    #[test]
    fn sync_conflicts_under_reports_one_physical_workspace_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("ws/decks")).unwrap();
        write(&root.join("ws/alix.toml"), "");
        write(
            &root.join("ws/decks/m.md"),
            "## q\na\n<!-- id: card-qm -->\n",
        );
        std::fs::create_dir_all(root.join("ws/.alix/progress")).unwrap();
        let conflict =
            root.join("ws/.alix/progress/member.sync-conflict-20260715-101112-BBBBBBB.json");
        write(&conflict, "{}");
        std::os::unix::fs::symlink(root.join("ws"), root.join("alias")).unwrap();

        let found = sync_conflicts_under(root);
        assert_eq!(
            1,
            found.len(),
            "one physical workspace under two names is one conflict to resolve: {found:?}"
        );
        assert_eq!(
            conflict.canonicalize().unwrap(),
            found[0].canonicalize().unwrap(),
            "either spelling is a valid path to the same file, but only one of them is offered"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_member_reachable_under_two_names_is_one_row_and_one_deadline_unit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("decks")).unwrap();
        write(&root.join("alix.toml"), "");
        let date = crate::time::local_date(T0) + chrono::Days::new(3);
        write(
            &root.join("alix.local.toml"),
            &format!("[review]\ndeadline = \"{}\"\n", date.format("%Y-%m-%d")),
        );
        let member = root.join("decks/facts.md");
        write(&member, "## q\na\n<!-- id: card-qfacts -->\n");
        std::os::unix::fs::symlink(&member, root.join("decks/facts-alias.md")).unwrap();

        let review = ReviewConfig::default();
        let rows = list_members(root, root, &review, T0).rows;

        assert_eq!(
            1,
            rows.len(),
            "one physical member is one deck to study: {:?}",
            rows.iter().map(|row| &row.title).collect::<Vec<_>>()
        );

        let deadline = list_members(root, root, &review, T0)
            .deadline
            .expect("a set deadline lists");
        assert_eq!(
            (0, 1),
            (deadline.ready, deadline.total),
            "one physical member is one unit of the deadline denominator"
        );
    }

    #[test]
    fn unreadable_entries_degrade_instead_of_failing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(&root.join("broken.md"), "## q with no answer\n");
        write(&root.join("ok.md"), "## q\na\n<!-- id: card-qok -->\n");
        let rows = list_root(root, &ReviewConfig::default(), T0);
        let broken = rows.iter().find(|r| r.title == "broken").expect("listed");
        assert!(!broken.due);
        assert!(rows.iter().any(|r| r.title == "ok" && r.due));
        assert_eq!(
            list_root(&root.join("nowhere"), &ReviewConfig::default(), T0),
            []
        );
    }

    #[test]
    fn dependency_forest_nests_dependents_under_prerequisites() {
        let names: Vec<String> = [
            "data-model",
            "lapses",
            "grading",
            "stability",
            "queue-building",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let parent = vec![None, Some(0), Some(1), Some(0), Some(0)];
        let order = dependency_forest(&parent, &names);
        assert_eq!(
            vec![
                (0, "".to_string()),
                (1, "├─ ".to_string()),
                (2, "│  └─ ".to_string()),
                (4, "├─ ".to_string()),
                (3, "└─ ".to_string()),
            ],
            order
        );
    }

    #[test]
    fn dependency_forest_survives_a_cycle() {
        let names = vec!["a".to_string(), "b".to_string()];
        let parent = vec![Some(1), Some(0)];
        let order = dependency_forest(&parent, &names);
        let mut indices: Vec<usize> = order.iter().map(|(i, _)| *i).collect();
        indices.sort();
        assert_eq!(vec![0, 1], indices);
    }

    #[test]
    fn dependency_forest_keeps_parent_validity_and_root_layout_independent() {
        let cases = [
            (
                "parent below child",
                vec![None, Some(0)],
                vec!["root", "child"],
                vec![(0, ""), (1, "└─ ")],
            ),
            (
                "parent equal to child",
                vec![None, Some(1)],
                vec!["z-root", "a-self"],
                vec![(1, ""), (0, "")],
            ),
            (
                "parent above child",
                vec![Some(1), None],
                vec!["child", "parent"],
                vec![(1, ""), (0, "└─ ")],
            ),
            (
                "parent at upper bound",
                vec![Some(2), None],
                vec!["a-invalid", "z-root"],
                vec![(0, ""), (1, "")],
            ),
            (
                "several roots and their final children",
                vec![None, None, Some(1), Some(0)],
                vec!["beta-root", "alpha-root", "alpha-child", "beta-child"],
                vec![(1, ""), (2, "└─ "), (0, ""), (3, "└─ ")],
            ),
        ];

        for (label, parent, key, expected) in cases {
            let forest = dependency_forest(&parent, &key);
            let actual = forest
                .iter()
                .map(|(index, prefix)| (*index, prefix.as_str()))
                .collect::<Vec<_>>();
            assert_eq!(expected, actual, "{label}: exact forest order and layout");
        }
    }

    #[test]
    fn listing_status_fields_match_deck_status_for_the_same_deck_and_store() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        write(&ws.join("alix.toml"), "title = \"WS\"\n");
        write(
            &ws.join("decks/base.md"),
            "---\nformat-version: 1\nid: \"deck-base1\"\n---\n## q\na\n<!-- id: card-qbase -->\n",
        );
        crate::sources::testkit::sourced(ws.join("decks/base.md"));
        write(
            &ws.join("decks/advanced.md"),
            "---\nformat-version: 1\nid: \"deck-adv1\"\nrequires: base\n---\n## q2\nb\n<!-- id: card-qadv -->\n",
        );
        write(
            &ws.join("decks/walk.md"),
            "---\nformat-version: 1\nid: \"deck-walk1\"\ntrace: How it flows\n---\n## hop?\nstep\n<!-- id: card-qhop -->\n",
        );

        let store_path = workspace::store_path(&ws);
        let base_id = Deck::load(ws.join("decks/base.md")).unwrap().cards[0]
            .id()
            .unwrap();
        let paths = workspace::deck_files(&ws);
        let mut store = crate::state::open_stores(&paths, &store_path).unwrap();
        store.get_or_insert(&base_id).recall = Some(graduated_not_due(T0));
        store.get_or_insert(&base_id).total_passes = 1;
        store.save().unwrap();
        let review = ReviewConfig::default();

        let assert_parity = |rows: &[DeckSummary], store: &Store| {
            assert_eq!(3, rows.len());
            for row in rows {
                let deck = Deck::load(&row.path).unwrap();
                let status = deck_status(&deck, store, &no_augment(), Some(root), true, review);
                assert_eq!(row.mastered, status.mastered, "mastered: {}", row.title);
                assert_eq!(
                    row.exam_due,
                    status.state == DeckState::ExamDue,
                    "exam_due: {}",
                    row.title
                );
                assert_eq!(row.examable, status.examable, "examable: {}", row.title);
                assert_eq!(row.locked, status.locked, "locked: {}", row.title);
                assert_eq!(row.is_trace, status.is_trace, "is_trace: {}", row.title);
                assert_eq!(
                    row.can_recognize, status.can_recognize,
                    "can_recognize: {}",
                    row.title
                );
            }
        };

        let rows = list_members(root, &ws, &review, T0 + 1_000).rows;
        let store = crate::state::open_stores(&paths, &store_path).unwrap();
        assert_parity(&rows, &store);
        let base = rows.iter().find(|r| r.title == "base").unwrap();
        assert!(base.exam_due);
        assert!(!base.mastered);
        let advanced = rows.iter().find(|r| r.title == "advanced").unwrap();
        assert!(advanced.locked);
        let walk = rows.iter().find(|r| r.title == "How It Flows").unwrap();
        assert!(walk.is_trace);
        assert!(!walk.examable);

        let mut store = crate::state::open_stores(&paths, &store_path).unwrap();
        let base_deck = Deck::load(ws.join("decks/base.md")).unwrap();
        store.record_full_marks(&base_deck, T0 + 1_000);
        store.save().unwrap();

        let rows = list_members(root, &ws, &review, T0 + 1_000).rows;
        let store = crate::state::open_stores(&paths, &store_path).unwrap();
        assert_parity(&rows, &store);
        let base = rows.iter().find(|r| r.title == "base").unwrap();
        assert!(base.mastered);
        assert!(!base.exam_due);
        let advanced = rows.iter().find(|r| r.title == "advanced").unwrap();
        assert!(!advanced.locked, "base mastered: advanced should unlock");
    }

    #[test]
    fn last_launch_falls_back_to_the_default_depth_then_remembers_after_being_set() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(&root.join("d.md"), "## q\na\n<!-- id: card-qd -->\n");

        let rows = list_root(root, &ReviewConfig::default(), T0);
        let row = rows.iter().find(|r| r.title == "d").expect("listed");
        assert_eq!(Launch::default(), row.last_launch);

        let store_path = workspace::root_store_path(root);
        let mut store = crate::state::open_store(&root.join("d.md"), &store_path).unwrap();
        store.set_last_launch("deck-d", Launch::Reconstruct);
        store.save().unwrap();

        let rows = list_root(root, &ReviewConfig::default(), T0);
        let row = rows.iter().find(|r| r.title == "d").expect("listed");
        assert_eq!(Launch::Reconstruct, row.last_launch);
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Edges {
        None,
        FilenameChain,
        IdChain,
    }

    #[derive(Clone, Copy, Debug)]
    struct Shape {
        members: usize,
        edges: Edges,
        external: usize,
        id_external: usize,
    }

    struct LawWorkspace {
        _root: tempfile::TempDir,
        root: PathBuf,
        ws: PathBuf,
        candidates: u64,
        members: u64,
    }

    fn stamped(path: &Path, text: &str) -> String {
        std::fs::write(path, text).unwrap();
        crate::stamp::stamp_deck(path).unwrap();
        Deck::load(path).unwrap().deck_token.unwrap()
    }

    fn requires_block(values: &[String]) -> String {
        if values.is_empty() {
            return String::new();
        }
        let mut out = String::from("---\nrequires:\n");
        for value in values {
            out.push_str(&format!("  - {value}\n"));
        }
        out.push_str("---\n");
        out
    }

    fn law_workspace(shape: Shape) -> LawWorkspace {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        std::fs::write(ws.join("alix.toml"), "title = \"Law\"\n").unwrap();

        let mut externals: Vec<String> = Vec::new();
        for n in 0..shape.external {
            let name = format!("alix-law-external-{n}.md");
            stamped(&root.join(&name), "## q\na\n");
            externals.push(name);
        }
        for n in 0..shape.id_external {
            let id = stamped(
                &root.join(format!("alix-law-id-external-{n}.md")),
                "## q\na\n",
            );
            assert_eq!(
                deck::RequiresMode::DeckId,
                deck::classify_require(&id),
                "{id}: a minted deck id classifies as a deck-id requires"
            );
            externals.push(id);
        }

        let mut previous: Option<(String, String)> = None;
        for i in 0..shape.members {
            let name = format!("m{i:03}.md");
            let mut requires = if i == 0 {
                externals.clone()
            } else {
                Vec::new()
            };
            if let Some((prev_name, prev_id)) = &previous {
                match shape.edges {
                    Edges::None => {}
                    Edges::FilenameChain => requires.push(prev_name.clone()),
                    Edges::IdChain => {
                        assert_eq!(
                            deck::RequiresMode::DeckId,
                            deck::classify_require(prev_id),
                            "{prev_id}: the chain edge classifies as a deck-id requires"
                        );
                        requires.push(prev_id.clone());
                    }
                }
            }
            let path = ws.join("decks").join(&name);
            let id = stamped(&path, &format!("{}## q{i}\na\n", requires_block(&requires)));
            let deck = Deck::load(&path).unwrap();
            let mut store = crate::state::open_store(&path, &ws).unwrap();
            let state = store.get_or_insert(&deck.cards[0].id().unwrap());
            Fsrs::default().apply(state, Depth::Recognize, Grade::Pass, T0, false);
            store.save().unwrap();
            previous = Some((name, id));
        }
        std::fs::write(ws.join("decks/alix-law-draft.md"), "## q\na\n").unwrap();

        let documents = std::fs::read_dir(ws.join(".alix/progress"))
            .map(|entries| entries.flatten().count())
            .unwrap_or(0);
        assert_eq!(
            shape.members, documents,
            "{shape:?}: one progress document per member"
        );
        LawWorkspace {
            _root: dir,
            root,
            ws,
            candidates: shape.members as u64 + 1,
            members: shape.members as u64,
        }
    }

    fn counts_for(shape: Shape) -> (LawWorkspace, crate::profile::Counts) {
        let law = law_workspace(shape);
        let (rows, counts) = crate::profile::collect(|| {
            list_members(&law.root, &law.ws, &ReviewConfig::default(), T0).rows
        });
        assert_eq!(
            rows.len(),
            shape.members,
            "{shape:?}: every member is listed"
        );
        (law, counts)
    }

    fn l1_shapes() -> Vec<Shape> {
        let mut shapes = Vec::new();
        for members in [1, 8, 64] {
            for edges in [Edges::None, Edges::FilenameChain, Edges::IdChain] {
                for external in [0, 1] {
                    for id_external in [0, 1] {
                        shapes.push(Shape {
                            members,
                            edges,
                            external,
                            id_external,
                        });
                    }
                }
            }
        }
        shapes
    }

    /// An unmastered, sourced gate deck in its own workspace under `root`;
    /// returns the `requires:` path that names it from another workspace.
    fn external_gate(root: &Path) -> &'static str {
        let gate_ws = root.join("gatews");
        std::fs::create_dir_all(gate_ws.join("decks")).unwrap();
        write(&gate_ws.join("alix.toml"), "");
        let path = gate_ws.join("decks/gate.md");
        write(&path, "## q\na\n<!-- id: card-qgate -->\n");
        crate::sources::testkit::sourced(path);
        "gatews/decks/gate"
    }

    #[test]
    fn two_members_entering_one_cycle_at_different_nodes_are_both_locked() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        write(&ws.join("alix.toml"), "");
        write(&ws.join("decks/w.md"), "## w\n1\n<!-- id: card-qw -->\n");
        crate::sources::testkit::sourced(ws.join("decks/w.md"));
        write(
            &ws.join("decks/x.md"),
            "---\nrequires:\n  - y\n  - w\n---\n## x\n1\n<!-- id: card-qx -->\n",
        );
        write(
            &ws.join("decks/y.md"),
            "---\nrequires: x\n---\n## y\n1\n<!-- id: card-qy -->\n",
        );
        write(
            &ws.join("decks/a.md"),
            "---\nrequires: x\n---\n## a\n1\n<!-- id: card-qa -->\n",
        );
        write(
            &ws.join("decks/b.md"),
            "---\nrequires: y\n---\n## b\n1\n<!-- id: card-qb -->\n",
        );

        let rows = list_members(root, &ws, &ReviewConfig::default(), T0).rows;
        let locked: Vec<(&str, bool)> = rows.iter().map(|r| (r.title.as_str(), r.locked)).collect();
        for (title, want) in [
            ("a", true),
            ("b", true),
            ("x", true),
            ("y", true),
            ("w", false),
        ] {
            let got = locked.iter().find(|(t, _)| *t == title).map(|(_, l)| *l);
            assert_eq!(
                Some(want),
                got,
                "{title}: w's unfinished exam reaches every member through the x <-> y cycle, whichever member enters it first ({locked:?})"
            );
        }
    }

    #[test]
    fn law_a_member_listing_reads_every_file_once() {
        for shape in l1_shapes() {
            let (law, counts) = counts_for(shape);
            let externals = (shape.external + shape.id_external) as u64;
            let expected = [
                ("candidates_classified", law.candidates),
                ("decks_loaded", law.members),
                ("prerequisite_loads", externals),
                ("manifest_reads", 1),
                ("id_scans", shape.id_external as u64),
                ("store_documents_read", law.members),
                ("augment_documents_read", 0),
            ];
            for (name, want) in expected {
                let got = match name {
                    "candidates_classified" => counts.candidates_classified,
                    "decks_loaded" => counts.decks_loaded,
                    "prerequisite_loads" => counts.prerequisite_loads,
                    "manifest_reads" => counts.manifest_reads,
                    "id_scans" => counts.id_scans,
                    "store_documents_read" => counts.store_documents_read,
                    "augment_documents_read" => counts.augment_documents_read,
                    _ => unreachable!(),
                };
                assert_eq!(want, got, "{shape:?}: {name} (want {want}, got {got})");
            }
            assert!(
                counts.sidecar_reads <= law.members,
                "{shape:?}: sidecar_reads {} exceeds the member count",
                counts.sidecar_reads
            );
        }
    }

    #[test]
    fn law_a_cache_serves_a_repeat_listing_without_a_parse() {
        for shape in l1_shapes() {
            let law = law_workspace(shape);
            let mut cache = DeckCache::default();
            let review = ReviewConfig::default();
            let mut listing = || {
                crate::profile::collect(|| {
                    list_members_with(&law.root, &law.ws, &review, T0, &mut cache).rows
                })
            };
            let (first_rows, first) = listing();
            let (second_rows, second) = listing();
            assert_eq!(
                first_rows, second_rows,
                "{shape:?}: a cached listing is the same listing"
            );
            assert_eq!(
                first.decks_loaded, law.members,
                "{shape:?}: the first listing parses every member"
            );
            assert_eq!(
                second.decks_loaded, 0,
                "{shape:?}: a repeat listing over unchanged members parses none"
            );
            for (which, counts) in [("first", &first), ("second", &second)] {
                assert_eq!(
                    counts.manifest_reads, 1,
                    "{shape:?}: the {which} listing reads the workspace manifest once"
                );
            }
        }
    }

    #[test]
    fn law_a_member_listing_has_no_superlinear_term() {
        for edges in [Edges::FilenameChain, Edges::IdChain] {
            let at = |members: usize| {
                counts_for(Shape {
                    members,
                    edges,
                    external: 0,
                    id_external: 0,
                })
                .1
            };
            let (small, double, large) = (at(8), at(16), at(80));
            for counter in crate::profile::ALL_COUNTERS {
                let (s, d, l) = (small.get(counter), double.get(counter), large.get(counter));
                assert_eq!(
                    l as i128 - s as i128,
                    9 * (d as i128 - s as i128),
                    "{edges:?}: {counter:?} at 8, 16, 80 members reads {s}, {d}, {l}; affine means (80) - (8) == 9 x ((16) - (8))"
                );
            }
        }
    }

    #[test]
    fn the_collector_sees_every_read_of_a_member_listing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        write(&ws.join("alix.toml"), "");
        write(&ws.join("decks/base.md"), "## q\na\n");
        write(
            &ws.join("decks/mid.md"),
            "---\nrequires: base\n---\n## q\na\n",
        );
        write(
            &ws.join("decks/tip.md"),
            "---\nrequires: mid\n---\n## q\na\n",
        );
        write(&ws.join("decks/other.md"), "## q\na\n");
        std::fs::write(ws.join("decks/draft.md"), "## q\na\n").unwrap();

        let (rows, counts) =
            crate::profile::collect(|| list_members(root, &ws, &ReviewConfig::default(), T0).rows);
        assert_eq!(rows.len(), 4, "the draft is a candidate, not a member");
        let observed = [
            ("candidates_classified", counts.candidates_classified),
            ("manifest_reads", counts.manifest_reads),
            ("decks_loaded", counts.decks_loaded),
            ("prerequisite_loads", counts.prerequisite_loads),
            ("id_scans", counts.id_scans),
            ("diagram_geometry_reads", counts.diagram_geometry_reads),
            ("store_documents_read", counts.store_documents_read),
            ("augment_documents_read", counts.augment_documents_read),
            ("canonicalize_calls", counts.canonicalize_calls),
            ("sidecar_reads", counts.sidecar_reads),
        ];
        let expected = [
            ("candidates_classified", 5),
            ("manifest_reads", 1),
            ("decks_loaded", 4),
            ("prerequisite_loads", 0),
            ("id_scans", 0),
            ("diagram_geometry_reads", 0),
            ("store_documents_read", 0),
            ("augment_documents_read", 0),
            ("canonicalize_calls", 5),
            ("sidecar_reads", 0),
        ];
        assert_eq!(
            observed, expected,
            "one list_members over a four-member chain workspace"
        );
        assert_eq!(
            counts.canonicalize_calls, counts.candidates_classified,
            "a listing resolves each candidate's physical path once, when the workspace lists it"
        );
    }

    #[test]
    fn list_members_orders_and_indents_a_requires_chain_like_the_dependency_forest() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        write(&ws.join("alix.toml"), "");
        write(
            &ws.join("decks/base.md"),
            "## q\na\n<!-- id: card-qbase -->\n",
        );
        write(
            &ws.join("decks/mid.md"),
            "---\nrequires: base\n---\n## q\na\n<!-- id: card-qmid -->\n",
        );
        write(
            &ws.join("decks/tip.md"),
            "---\nrequires: mid\n---\n## q\na\n<!-- id: card-qtip -->\n",
        );
        write(
            &ws.join("decks/other.md"),
            "## q\na\n<!-- id: card-qother -->\n",
        );

        let rows = list_members(root, &ws, &ReviewConfig::default(), T0).rows;
        let shape: Vec<(&str, usize, &str)> = rows
            .iter()
            .map(|r| (r.title.as_str(), r.indent, r.tree.as_str()))
            .collect();
        assert_eq!(
            vec![
                ("base", 0, ""),
                ("mid", 1, "└─ "),
                ("tip", 2, "   └─ "),
                ("other", 0, ""),
            ],
            shape
        );
    }

    #[test]
    fn list_members_sorts_an_exam_due_sibling_before_a_merely_locked_one() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        write(&ws.join("alix.toml"), "");
        let gate = external_gate(root);
        write(
            &ws.join("decks/aaa-locked.md"),
            &format!("---\nrequires: {gate}\n---\n## q2\nb\n<!-- id: card-qlocked -->\n"),
        );
        write(
            &ws.join("decks/zzz-examdue.md"),
            "---\n---\n## q\na\n<!-- id: card-qexamdue -->\n",
        );
        crate::sources::testkit::sourced(ws.join("decks/zzz-examdue.md"));

        let store_path = workspace::store_path(&ws);
        let examdue_id = Deck::load(ws.join("decks/zzz-examdue.md")).unwrap().cards[0]
            .id()
            .unwrap();
        let mut store =
            crate::state::open_store(&ws.join("decks/zzz-examdue.md"), &store_path).unwrap();
        let entry = store.get_or_insert(&examdue_id);
        entry.recognize = Some(graduated_not_due(T0));
        entry.recall = Some(graduated_not_due(T0));
        entry.reconstruct = Some(graduated_not_due(T0));
        entry.total_passes = 1;
        store.save().unwrap();

        let rows = list_members(root, &ws, &ReviewConfig::default(), T0 + 1_000).rows;
        assert_eq!(2, rows.len());
        let examdue = rows.iter().find(|r| r.title == "zzz-examdue").unwrap();
        assert!(examdue.exam_due, "every card passed once: ExamDue");
        assert!(!examdue.due, "settled at every depth: nothing due");
        assert!(!examdue.locked);
        let locked = rows.iter().find(|r| r.title == "aaa-locked").unwrap();
        assert!(locked.locked, "gated by the unmastered gate deck");

        let titles: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(
            vec!["zzz-examdue", "aaa-locked"],
            titles,
            "the startable exam-due deck must sort before the locked sibling"
        );
    }

    #[test]
    fn list_members_sorts_a_load_failed_member_as_not_blocked() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let gate = external_gate(root);
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        write(&ws.join("alix.toml"), "");
        write(&ws.join("decks/zzz-broken.md"), "## q with no answer\n");
        write(
            &ws.join("decks/aaa-locked.md"),
            &format!("---\nrequires: {gate}\n---\n## q2\nb\n<!-- id: card-qlocked -->\n"),
        );

        let rows = list_members(root, &ws, &ReviewConfig::default(), T0).rows;
        assert_eq!(2, rows.len());
        let locked = rows.iter().find(|r| r.title == "aaa-locked").unwrap();
        assert!(locked.locked, "gated by the unmastered gate deck");

        let titles: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(
            vec!["zzz-broken", "aaa-locked"],
            titles,
            "a load-failed member must sort as not-blocked, before a locked sibling"
        );
    }

    #[test]
    fn workspace_icon_resolves_only_for_workspace_rows() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("ws/decks")).unwrap();
        write(&root.join("ws/alix.toml"), "");
        std::fs::create_dir_all(root.join("ws/assets")).unwrap();
        write(&root.join("ws/assets/icon.svg"), "<svg/>");
        write(
            &root.join("ws/decks/m.md"),
            "## q\na\n<!-- id: card-qm -->\n",
        );
        write(
            &root.join("loose.md"),
            "## q\na\n<!-- id: card-qloose -->\n",
        );

        let rows = list_root(root, &ReviewConfig::default(), T0);
        let ws_row = rows.iter().find(|r| r.is_workspace).expect("listed");
        assert_eq!(Some(root.join("ws/assets/icon.svg")), ws_row.icon);
        let deck_row = rows.iter().find(|r| !r.is_workspace).expect("listed");
        assert_eq!(None, deck_row.icon);
    }

    fn graduated_not_due(now: u64) -> crate::store::FsrsState {
        crate::store::FsrsState {
            state: 2, // Review (graduated)
            scheduled_days: 30,
            due_ms: now + 30 * 86_400_000,
            ..Default::default()
        }
    }

    fn write_due_personal_card(store: &mut Store, deck: &Path, deck_id: &str) {
        let block = "## personal front\npersonal back\n<!-- id: card-vq1 -->\n";
        let id = crate::parser::parse_str(deck_id, block).unwrap()[0]
            .id()
            .unwrap();
        crate::personal::append_cards(
            deck,
            deck_id,
            &block.replace("<!-- id:", &format!("<!-- topic: {deck_id} -->\n<!-- id:")),
        )
        .unwrap();
        store.get_or_insert(&id).introduced_ms = Some(0);
    }

    #[test]
    fn deck_status_reviewable_true_when_only_a_personal_card_is_due() {
        let dir = tempfile::tempdir().unwrap();
        let deck_path = dir.path().join("rust.md");
        std::fs::write(
            &deck_path,
            "---\nformat-version: 1\nid: \"deck-rust\"\n---\n## q1\na1\n<!-- id: card-q1 -->\n",
        )
        .unwrap();
        let deck = Deck::load(&deck_path).unwrap();

        let mut store = Store::open(dir.path().join("deck1.json")).unwrap();
        let now = session::now_ms();
        let card_id = deck.cards[0].id().unwrap();
        let entry = store.get_or_insert(&card_id);
        entry.recognize = Some(graduated_not_due(now));
        entry.recall = Some(graduated_not_due(now));
        entry.reconstruct = Some(graduated_not_due(now));

        let status = deck_status(
            &deck,
            &store,
            &no_augment(),
            None,
            false,
            ReviewConfig::default(),
        );
        assert_eq!("done ✓", status.badge);
        assert!(!status.reviewable);

        write_due_personal_card(&mut store, &deck_path, deck.deck_token.as_deref().unwrap());
        let status = deck_status(
            &deck,
            &store,
            &no_augment(),
            None,
            false,
            ReviewConfig::default(),
        );
        assert!(status.reviewable);
        assert_eq!("done ✓", status.badge);
    }

    const GATE_PARENT: &str = "card-9w2c7x4k1m8q3z5t0v6b2n4d8f";
    const GATE_CHILD: &str = "card-3k5m9q2w7x4c1t8z0v6b2n4d8f";
    const GATE_DECK: &str = "---\nformat-version: 1\nid: \"deck-gate\"\n---\n## Parent\nparent answer\n<!-- id: card-9w2c7x4k1m8q3z5t0v6b2n4d8f -->\n\n### Child\nchild answer\n<!-- id: card-3k5m9q2w7x4c1t8z0v6b2n4d8f -->\n";

    /// Spec law 5: one fixture (a `##` parent still in Learning, an unseen
    /// `###` child) asked of every count, status and queue reader, in each
    /// order mode. A reader that skipped the gate would claim work the queue
    /// refuses to serve.
    #[test]
    fn every_reader_agrees_a_locked_sub_card_is_neither_due_nor_new() {
        use crate::session::{Order, Session, SessionOptions};

        let now = session::now_ms();
        for (label, order, topology) in [
            ("scheduled", Order::Scheduled, false),
            ("sequential", Order::Sequential, false),
            ("topology", Order::Scheduled, true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let deck_path = dir.path().join("gate.md");
            write(&deck_path, GATE_DECK);
            let deck = Deck::load(&deck_path).unwrap();
            assert_eq!(2, deck.cards.len(), "{label}: fixture shape");

            let mut store = Store::open(dir.path().join("progress.json")).unwrap();
            store.get_or_insert(GATE_PARENT).recall = Some(crate::store::FsrsState {
                stability: 10.0,
                state: 1,
                last_review_ms: now,
                due_ms: now + 30 * 86_400_000,
                ..Default::default()
            });
            assert!(
                !store
                    .progress(GATE_PARENT)
                    .and_then(|state| state.recall.as_ref())
                    .is_some_and(crate::store::FsrsState::graduated),
                "{label}: the parent must still be in Learning"
            );

            let options = SessionOptions {
                order,
                topology: topology.then(|| {
                    crate::augment::TopologyOrder::from_walk(&[
                        GATE_PARENT.to_string(),
                        GATE_CHILD.to_string(),
                    ])
                }),
                ..Default::default()
            };
            let scheduler = crate::scheduler::Fsrs::new(
                0.9,
                crate::scheduler::DEFAULT_INTRODUCTION_COOLDOWN_MS,
            );
            let session = Session::new(
                deck.cards.clone(),
                &mut store,
                Box::new(scheduler),
                options,
                now,
            );

            assert_eq!(0, session.initial_size, "{label}: queue serves nothing");
            assert!(
                !session.has_due_now(&store, now),
                "{label}: has_due_now agrees with the empty queue"
            );
            assert_eq!(
                (0, 0),
                session.remaining_split(&store, now),
                "{label}: the done summary claims no backlog"
            );
            assert_eq!(
                Some(
                    store
                        .progress(GATE_PARENT)
                        .unwrap()
                        .recall
                        .as_ref()
                        .unwrap()
                        .due_ms
                ),
                session.next_due_at(&store),
                "{label}: next_due_at reports the parent, never the locked child"
            );
            assert_eq!(
                (1, 2),
                session.deck_progress(&store),
                "{label}: a locked card still counts toward the deck total"
            );

            let status = deck_status(
                &deck,
                &store,
                &no_augment(),
                None,
                false,
                ReviewConfig::default(),
            );
            assert!(
                !status.new_cards,
                "{label}: a locked card is not new work to offer"
            );
            assert!(
                !status.reviewable_recall,
                "{label}: the picker agrees nothing is drillable at Recall"
            );

            // The parent graduates while the sitting stands: the built roster
            // is frozen, the backlog readers move.
            store.get_or_insert(GATE_PARENT).recall = Some(crate::store::FsrsState {
                stability: 10.0,
                state: 2,
                last_review_ms: now,
                due_ms: now + 30 * 86_400_000,
                ..Default::default()
            });
            assert_eq!(
                0, session.initial_size,
                "{label}: the running roster does not mutate under the learner"
            );
            assert_eq!(
                (0, 1),
                session.remaining_split(&store, now),
                "{label}: the done summary surfaces the freed child"
            );
            assert!(
                session.has_due_now(&store, now),
                "{label}: a restart would now find work"
            );
            let status = deck_status(
                &deck,
                &store,
                &no_augment(),
                None,
                false,
                ReviewConfig::default(),
            );
            assert!(
                status.new_cards,
                "{label}: the picker offers the freed child"
            );

            let mut session = session;
            assert!(
                session.restart(&mut store, now),
                "{label}: restart picks the freed child up"
            );
            assert_eq!(1, session.initial_size, "{label}: only the child is left");
            assert_eq!(
                Some(GATE_CHILD.to_string()),
                session.current_id(),
                "{label}: and it is what gets served"
            );

            // Resetting the parent re-locks a child that already carries a
            // schedule: the one shape where a LOCKED card has a due time.
            store.get_or_insert(GATE_CHILD).recall = Some(crate::store::FsrsState {
                stability: 10.0,
                state: 2,
                last_review_ms: now,
                due_ms: now + 1,
                ..Default::default()
            });
            assert!(
                store.remove(GATE_PARENT),
                "{label}: reset --card the parent"
            );
            assert_eq!(
                None,
                session.next_due_at(&store),
                "{label}: a re-locked child is never the next review"
            );
            assert_eq!(
                (0, 1),
                session.remaining_split(&store, now + 2),
                "{label}: the reset parent is new work again, the child is not due"
            );
        }
    }

    #[test]
    fn an_initialized_deck_with_unstamped_cards_is_reviewable() {
        let dir = tempfile::tempdir().unwrap();
        let deck_path = dir.path().join("rust.md");
        std::fs::write(
            &deck_path,
            "---\nformat-version: 1\nid: \"deck-rust\"\n---\n## q1\na1\n## q2\na2\n",
        )
        .unwrap();
        let deck = Deck::load(&deck_path).unwrap();
        assert!(
            deck.cards.iter().all(|c| c.id().is_none()),
            "fixture must be unstamped"
        );

        let store = Store::open(dir.path().join("deck1.json")).unwrap();
        let status = deck_status(
            &deck,
            &store,
            &no_augment(),
            None,
            false,
            ReviewConfig::default(),
        );
        assert!(
            status.reviewable,
            "new cards in an initialized deck must be drillable"
        );
    }

    #[test]
    fn a_recall_settled_deck_is_still_reviewable_at_reconstruct() {
        let dir = tempfile::tempdir().unwrap();
        let deck_path = dir.path().join("rust.md");
        std::fs::write(&deck_path, "## q1\na1\n<!-- id: card-q1 -->\n").unwrap();
        let deck = Deck::load(&deck_path).unwrap();

        let mut store = Store::open(dir.path().join("deck1.json")).unwrap();
        let now = session::now_ms();
        let card_id = deck.cards[0].id().unwrap();
        store.get_or_insert(&card_id).recall = Some(mature(now, 25.0));

        let status = deck_status(
            &deck,
            &store,
            &no_augment(),
            None,
            false,
            ReviewConfig::default(),
        );
        assert!(!status.reviewable_recall, "nothing due at recall");
        assert!(
            status.reviewable_reconstruct,
            "due now at reconstruct via the immediacy rule"
        );
        assert!(status.reviewable, "reviewable overall via reconstruct");
    }

    #[test]
    fn recognize_reviewability_tracks_unrecognized_recognizable_cards() {
        let dir = tempfile::tempdir().unwrap();
        let deck_path = dir.path().join("rust.md");
        std::fs::write(
            &deck_path,
            "## q1\na1\n<!-- id: card-q1 -->\n## q2\na2\n<!-- id: card-q2 -->\n",
        )
        .unwrap();
        let deck = Deck::load(&deck_path).unwrap();

        let mut store = Store::open(dir.path().join("deck1.json")).unwrap();
        let mut augment = AugmentCache::open(dir.path().join("deck1-generated.json"));
        arm(&mut augment, &deck.cards);
        let now = session::now_ms();
        store.get_or_insert(&deck.cards[0].id().unwrap()).recognize = Some(graduated_not_due(now));

        let status = deck_status(
            &deck,
            &store,
            &augment,
            None,
            false,
            ReviewConfig::default(),
        );
        assert!(status.reviewable_recognize);
        assert!(status.can_recognize);

        store.get_or_insert(&deck.cards[1].id().unwrap()).recognize = Some(graduated_not_due(now));
        let status = deck_status(
            &deck,
            &store,
            &augment,
            None,
            false,
            ReviewConfig::default(),
        );
        assert!(
            !status.reviewable_recognize,
            "every recognizable card is recognized"
        );
        assert!(status.can_recognize, "the deck can still be crammed");
    }

    #[test]
    fn an_unaugmented_deck_is_not_recognizable() {
        let dir = tempfile::tempdir().unwrap();
        let deck_path = dir.path().join("rust.md");
        std::fs::write(
            &deck_path,
            "## q1\na1\n<!-- id: card-q1 -->\n## q2\na2\n<!-- id: card-q2 -->\n",
        )
        .unwrap();
        let deck = Deck::load(&deck_path).unwrap();
        let store = Store::open(dir.path().join("deck1.json")).unwrap();

        let status = deck_status(
            &deck,
            &store,
            &no_augment(),
            None,
            false,
            ReviewConfig::default(),
        );
        assert!(!status.reviewable_recognize);
        assert!(!status.can_recognize);
    }

    #[test]
    fn a_workspace_deadline_lists_with_live_readiness_and_a_plain_folder_has_none() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        write(&ws.join("alix.toml"), "title = \"WS\"\n");
        write(
            &ws.join("decks/done.md"),
            "## q\na\n<!-- id: card-qdone -->\n",
        );
        write(
            &ws.join("decks/fresh.md"),
            "## q2\nb\n<!-- id: card-qfresh -->\n",
        );
        let date = crate::time::local_date(T0) + chrono::Days::new(5);
        write(
            &ws.join("alix.local.toml"),
            &format!("[review]\ndeadline = \"{}\"\n", date.format("%Y-%m-%d")),
        );
        let done_id = Deck::load(ws.join("decks/done.md")).unwrap().cards[0]
            .id()
            .unwrap();
        let mut store =
            crate::state::open_store(&ws.join("decks/done.md"), &workspace::store_path(&ws))
                .unwrap();
        store.get_or_insert(&done_id).recall = Some(graduated_not_due(T0));
        store.save().unwrap();

        let review = ReviewConfig::default();
        let rows = list_root(root, &review, T0);
        let ws_row = rows.iter().find(|r| r.is_workspace).expect("listed");
        let deadline = ws_row.deadline.as_ref().expect("a set deadline lists");
        assert_eq!(date, deadline.date);
        assert_eq!(5, deadline.days_left);
        assert_eq!((1, 2), (deadline.ready, deadline.total));

        let fetched = list_members(root, &ws, &review, T0)
            .deadline
            .expect("fetchable");
        assert_eq!(Some(fetched), ws_row.deadline);

        let plain = root.join("plain");
        std::fs::create_dir(&plain).unwrap();
        write(&plain.join("d.md"), "## q\na\n<!-- id: card-qd -->\n");
        write(
            &plain.join("alix.local.toml"),
            "[review]\ndeadline = \"2027-01-01\"\n",
        );
        let rows = list_root(root, &review, T0);
        let plain_row = rows
            .iter()
            .find(|r| r.path.file_name().is_some_and(|n| n == "plain"))
            .expect("listed");
        assert_eq!(None, plain_row.deadline);
    }

    #[test]
    fn workspace_readiness_keeps_finished_polarity_independent_of_mastery_and_exam() {
        let status = |state, passed, examable| DeckStatus {
            state,
            badge: String::new(),
            locked: false,
            reviewable: false,
            reviewable_recognize: false,
            can_recognize: false,
            reviewable_recall: false,
            reviewable_reconstruct: false,
            passed,
            mastered: false,
            exam: Default::default(),
            is_trace: false,
            examable_now: false,
            examable,
            exam_prepared: false,
            badge_depth: None,
            badge_dotted: false,
            new_cards: false,
            crammable: false,
            progress_error: false,
        };
        let cases = [
            ("not started", DeckState::NotStarted, false, false, false),
            ("started", DeckState::Started, false, false, false),
            ("exam due", DeckState::ExamDue, false, true, false),
            (
                "finished without exam",
                DeckState::Finished,
                false,
                false,
                true,
            ),
            (
                "finished with exam",
                DeckState::Finished,
                false,
                true,
                false,
            ),
            ("passed with exam", DeckState::Finished, true, true, true),
        ];

        for (label, state, passed, examable, expected) in cases {
            let readiness = workspace_readiness(&[status(state, passed, examable)]);
            assert_eq!(
                (usize::from(expected), 1),
                (readiness.ready, readiness.total),
                "{label}: ready count and denominator"
            );
        }
    }

    #[test]
    fn deck_summary_can_recognize_tracks_augmentation() {
        let dir = tempfile::tempdir().unwrap();
        let deck_path = dir.path().join("d.md");
        std::fs::write(&deck_path, "## q1\na1\n<!-- id: card-q1 -->\n").unwrap();
        let deck = Deck::load(&deck_path).unwrap();
        let store = Store::open(dir.path().join("deck1.json")).unwrap();
        let review = ReviewConfig::default();
        let now = session::now_ms();

        let healthy = ProgressHealth::PerDeck(std::collections::HashSet::new());
        let (bare, _) = deck_summary(
            &deck_path,
            Deck::load(&deck_path).ok().as_ref(),
            Some(&store),
            &Activity::default(),
            &healthy,
            Some(&no_augment()),
            dir.path(),
            &review,
            now,
            &mut deck::LoadedDecks::default(),
        );
        assert!(!bare.can_recognize, "un-augmented deck is not recognizable");

        let mut augment = AugmentCache::open(dir.path().join("deck1-generated.json"));
        arm(&mut augment, &deck.cards);
        let (armed, _) = deck_summary(
            &deck_path,
            Deck::load(&deck_path).ok().as_ref(),
            Some(&store),
            &Activity::default(),
            &healthy,
            Some(&augment),
            dir.path(),
            &review,
            now,
            &mut deck::LoadedDecks::default(),
        );
        assert!(
            armed.can_recognize,
            "cached distractors make it recognizable"
        );
    }

    #[test]
    fn deck_due_does_not_over_report_recognize_on_an_unaugmented_deck() {
        let dir = tempfile::tempdir().unwrap();
        let deck_path = dir.path().join("rust.md");
        std::fs::write(&deck_path, "## q1\na1\n<!-- id: card-q1 -->\n").unwrap();
        let deck = Deck::load(&deck_path).unwrap();
        let mut store = Store::open(dir.path().join("deck1.json")).unwrap();
        let now = session::now_ms();
        let entry = store.get_or_insert(&deck.cards[0].id().unwrap());
        entry.recall = Some(graduated_not_due(now));
        entry.reconstruct = Some(graduated_not_due(now));

        assert!(
            !deck_due(&deck, &store, &no_augment(), &ReviewConfig::default(), now),
            "un-augmented settled deck is not due"
        );

        let mut augment = AugmentCache::open(dir.path().join("deck1-generated.json"));
        arm(&mut augment, &deck.cards);
        assert!(
            deck_due(&deck, &store, &augment, &ReviewConfig::default(), now),
            "an augmented unrecognized card is due at Recognize"
        );
    }

    #[test]
    fn deck_due_keeps_recall_and_reconstruct_as_independent_due_paths() {
        let cases = [
            ("neither due", true, true, false),
            ("recall only", false, true, true),
            ("reconstruct only", true, false, true),
            ("both due", false, false, true),
        ];

        for (label, settle_recall, settle_reconstruct, expected) in cases {
            let dir = tempfile::tempdir().unwrap();
            let deck_path = dir.path().join("rust.md");
            std::fs::write(&deck_path, "## q1\na1\n<!-- id: card-q1 -->\n").unwrap();
            let deck = Deck::load(&deck_path).unwrap();
            let mut store = Store::open(dir.path().join("deck1.json")).unwrap();
            let now = T0;
            let entry = store.get_or_insert(&deck.cards[0].id().unwrap());
            if settle_recall {
                entry.recall = Some(graduated_not_due(now));
            }
            if settle_reconstruct {
                entry.reconstruct = Some(graduated_not_due(now));
            }

            assert_eq!(
                expected,
                deck_due(&deck, &store, &no_augment(), &ReviewConfig::default(), now),
                "{label}: each depth is an independent due path"
            );
        }
    }

    /// A personal file's own cards are the reader's, and a deck whose authored
    /// cards have all settled is still due while one of them is unseen.
    #[test]
    fn deck_due_counts_a_card_that_lives_only_in_the_personal_file() {
        let dir = tempfile::tempdir().unwrap();
        let deck_path = dir.path().join("rust.md");
        std::fs::write(
            &deck_path,
            "---\nformat-version: 1\nid: \"deck-r1\"\n---\n## q1\na1\n<!-- id: card-q1 -->\n",
        )
        .unwrap();
        let deck = Deck::load(&deck_path).unwrap();
        let mut store = Store::open(dir.path().join("deck1.json")).unwrap();
        let now = session::now_ms();
        let entry = store.get_or_insert(&deck.cards[0].id().unwrap());
        entry.recall = Some(graduated_not_due(now));
        entry.reconstruct = Some(graduated_not_due(now));

        assert!(
            !deck_due(&deck, &store, &no_augment(), &ReviewConfig::default(), now),
            "the authored card has settled"
        );

        crate::personal::append_cards(
            &deck_path,
            "deck-r1",
            "## mine\nmy answer\n<!-- topic: deck-r1 -->\n<!-- id: card-mine1 -->\n",
        )
        .unwrap();
        let deck = Deck::load(&deck_path).unwrap();

        assert!(
            deck_due(&deck, &store, &no_augment(), &ReviewConfig::default(), now),
            "a card of the reader's own is still waiting"
        );
    }

    fn mature(now: u64, stability: f64) -> crate::store::FsrsState {
        crate::store::FsrsState {
            state: 2,
            stability,
            scheduled_days: 30,
            due_ms: now + 30 * 86_400_000,
            ..Default::default()
        }
    }

    #[test]
    fn the_highest_currently_solid_depth_wins_the_badge() {
        let dir = tempfile::tempdir().unwrap();
        let deck_path = dir.path().join("rust.md");
        std::fs::write(&deck_path, "## q1\na1\n<!-- id: card-q1 -->\n").unwrap();
        let deck = Deck::load(&deck_path).unwrap();

        let mut store = Store::open(dir.path().join("deck1.json")).unwrap();
        let now = session::now_ms();
        let card_id = deck.cards[0].id().unwrap();
        let entry = store.get_or_insert(&card_id);
        entry.recall = Some(mature(now, 25.0));
        entry.reconstruct = Some(mature(now, 30.0));

        let status = deck_status(
            &deck,
            &store,
            &no_augment(),
            None,
            false,
            ReviewConfig::default(),
        );
        assert_eq!(Some(Depth::Reconstruct), status.badge_depth);
        assert!(!status.badge_dotted);
    }

    #[test]
    fn an_earned_but_lapsed_badge_shows_dotted() {
        let dir = tempfile::tempdir().unwrap();
        let deck_path = dir.path().join("rust.md");
        std::fs::write(
            &deck_path,
            "---\nformat-version: 1\nid: \"deck-rust\"\n---\n## q1\na1\n<!-- id: card-q1 -->\n",
        )
        .unwrap();
        let deck = Deck::load(&deck_path).unwrap();

        let mut store = Store::open(dir.path().join("deck1.json")).unwrap();
        let now = session::now_ms();
        let card_id = deck.cards[0].id().unwrap();
        store.get_or_insert(&card_id).recall = Some(mature(now, 25.0));
        crate::store::record_badges(
            &mut store,
            deck.deck_token.as_deref().unwrap(),
            &deck.cards,
            now,
        );

        store.get_or_insert(&card_id).recall = Some(mature(now, 5.0));

        let status = deck_status(
            &deck,
            &store,
            &no_augment(),
            None,
            false,
            ReviewConfig::default(),
        );
        assert_eq!(Some(Depth::Recall), status.badge_depth);
        assert!(status.badge_dotted);
    }

    #[test]
    fn a_not_started_deck_has_an_empty_badge() {
        let dir = tempfile::tempdir().unwrap();
        let deck_path = dir.path().join("rust.md");
        std::fs::write(
            &deck_path,
            "## q1\na1\n<!-- id: card-q1 -->\n## q2\na2\n<!-- id: card-q2 -->\n",
        )
        .unwrap();
        let deck = Deck::load(&deck_path).unwrap();
        let store = Store::open(dir.path().join("deck1.json")).unwrap();

        let status = deck_status(
            &deck,
            &store,
            &no_augment(),
            None,
            false,
            ReviewConfig::default(),
        );
        assert_eq!(DeckState::NotStarted, status.state);
        assert_eq!(
            "", status.badge,
            "the NEW chip is the single new-signal; the badge slot stays empty"
        );
        assert!(status.new_cards);
    }

    #[test]
    fn new_cards_flag_fires_without_touching_badges() {
        let dir = tempfile::tempdir().unwrap();
        let deck_path = dir.path().join("rust.md");
        std::fs::write(
            &deck_path,
            "## q1\na1\n<!-- id: card-q1 -->\n## q2\na2\n<!-- id: card-q2 -->\n",
        )
        .unwrap();
        let deck = Deck::load(&deck_path).unwrap();

        let mut store = Store::open(dir.path().join("deck1.json")).unwrap();
        let now = session::now_ms();
        store.get_or_insert(&deck.cards[0].id().unwrap()).recall = Some(graduated_not_due(now));

        let status = deck_status(
            &deck,
            &store,
            &no_augment(),
            None,
            false,
            ReviewConfig::default(),
        );
        assert!(status.new_cards);
        assert_eq!(
            "", status.badge,
            "a started deck's row no longer carries a k/N counter"
        );
        assert_eq!(None, status.badge_depth);
        assert!(!status.badge_dotted);
    }
    #[test]
    fn a_listing_scan_ignores_deck_like_prose_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let notes = dir.path().join("notes.md");
        let body = "# Notes\n\n## Design\nordinary prose\n";
        std::fs::write(&notes, body).unwrap();
        let summaries = list_root(dir.path(), &ReviewConfig::default(), T0);
        assert!(summaries.is_empty());
        assert_eq!(body, std::fs::read_to_string(&notes).unwrap());
    }

    #[test]
    fn a_deck_title_is_its_title_then_its_condensed_trace_then_its_file_stem() {
        let dir = tempfile::tempdir().unwrap();
        let rows = [
            (
                "titled.md",
                "---\ntitle: Loose Deck\n---\n## q\na\n",
                Some("Loose Deck"),
            ),
            (
                "traced.md",
                "---\ntrace: How does the login flow work?\n---\n## q\na\n",
                Some("How Does the Login Flow Work?"),
            ),
            ("plain-name.md", "## q\na\n", Some("plain-name")),
            ("garbage.md", "---\ntitle: [unterminated\n---\n", None),
        ];
        for (name, text, expected) in rows {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            assert_eq!(deck_title(&path).as_deref(), expected, "{name}");
        }
        assert_eq!(
            deck_title(&dir.path().join("missing.md")),
            None,
            "missing file"
        );
    }

    fn tier_names(tiers: &[session::CardTier]) -> Vec<&'static str> {
        tiers.iter().map(|t| t.wire_name()).collect()
    }

    #[test]
    fn a_deck_strip_counts_every_card_and_reads_tiers_from_the_decks_own_store() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            &root.join("loose.md"),
            "## a\n1\n<!-- id: card-qla -->\n\n## b\n2\n<!-- id: card-qlb -->\n\n## c\n3\n<!-- id: card-qlc -->\n",
        );
        std::fs::create_dir_all(root.join("ws/decks")).unwrap();
        write(&root.join("ws/alix.toml"), "");
        write(
            &root.join("ws/decks/m.md"),
            "## a\n1\n<!-- id: card-qma -->\n\n## b\n2\n<!-- id: card-qmb -->\n",
        );
        settle(
            &workspace::store_path(&root.join("ws")),
            &root.join("ws/decks/m.md"),
        );
        write(&root.join("raw.md"), "## a\n1\n\n## b\n2\n");
        let decks = [
            root.join("loose.md"),
            root.join("ws/decks/m.md"),
            root.join("raw.md"),
        ];

        let strips = deck_strips(root, &decks, &ReviewConfig::default(), T0 + 1_000);

        let shape: Vec<(&Path, usize, usize)> = strips
            .iter()
            .map(|s| (s.path.as_path(), s.card_count, s.tiers.len()))
            .collect();
        assert_eq!(
            vec![
                (decks[0].as_path(), 3, 3),
                (decks[1].as_path(), 2, 2),
                (decks[2].as_path(), 2, 2),
            ],
            shape,
            "one strip per requested deck, in request order, one cell per card even unstamped: (path, card_count, cells)"
        );
        assert_eq!(
            vec!["unseen"; 3],
            tier_names(&strips[0].tiers),
            "the loose deck has no progress in the root store"
        );
        assert!(
            strips[1]
                .tiers
                .iter()
                .all(|t| *t != session::CardTier::Unseen),
            "the member reads the workspace store it was settled in: {:?}",
            tier_names(&strips[1].tiers)
        );
        for strip in &strips {
            let deck = Deck::load(&strip.path).unwrap();
            let store =
                crate::state::open_aggregate_store_tolerant(&listing_store_path(root, &strip.path))
                    .unwrap();
            assert_eq!(
                session::deck_tiers(&deck.cards, &store, T0 + 1_000, None),
                strip.tiers,
                "{}: the strip is the deck's tier cells, the drawer's signal",
                strip.path.display()
            );
        }
    }

    #[test]
    fn a_deck_strip_is_omitted_for_an_unreadable_deck_or_progress_document() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(&root.join("ok.md"), "## q\na\n<!-- id: card-qok -->\n");
        let missing = root.join("missing.md");

        let strips = deck_strips(
            root,
            &[missing, root.join("ok.md")],
            &ReviewConfig::default(),
            T0,
        );
        let paths: Vec<&Path> = strips.iter().map(|s| s.path.as_path()).collect();
        assert_eq!(vec![root.join("ok.md").as_path()], paths);

        let blocked = tempfile::tempdir().unwrap();
        let blocked_root = blocked.path();
        write(
            &blocked_root.join("d.md"),
            "## q\na\n<!-- id: card-qd -->\n",
        );
        let progress = workspace::root_store_path(blocked_root).join(".alix/progress");
        std::fs::create_dir_all(progress.parent().unwrap()).unwrap();
        std::fs::write(progress, "not a directory").unwrap();
        assert!(
            deck_strips(
                blocked_root,
                &[blocked_root.join("d.md")],
                &ReviewConfig::default(),
                T0
            )
            .is_empty(),
            "an unreadable progress store makes no tier claim"
        );
    }

    fn strip_root(decks: usize) -> (tempfile::TempDir, Vec<PathBuf>) {
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<PathBuf> = (0..decks)
            .map(|i| {
                let path = dir.path().join(format!("d{i}.md"));
                write(&path, &format!("## q{i}\na\n<!-- id: card-qd{i} -->\n"));
                path
            })
            .collect();
        settle(&workspace::root_store_path(dir.path()), &paths[0]);
        (dir, paths)
    }

    #[test]
    fn law_deck_strips_parse_each_deck_once_and_scale_linearly() {
        let review = ReviewConfig::default();
        let at = |decks: usize| {
            let (dir, paths) = strip_root(decks);
            let mut cache = DeckCache::default();
            let (strips, first) = crate::profile::collect(|| {
                deck_strips_with(dir.path(), &paths, &review, T0, &mut cache)
            });
            let (_, repeat) = crate::profile::collect(|| {
                deck_strips_with(dir.path(), &paths, &review, T0, &mut cache)
            });
            assert_eq!(decks, strips.len(), "{decks} decks: every deck strips");
            assert_eq!(
                (decks as u64, 0),
                (first.decks_loaded, repeat.decks_loaded),
                "{decks} decks: (first call parses each deck once, a cached repeat parses none)"
            );
            first
        };
        let (small, double, large) = (at(8), at(16), at(80));
        for counter in crate::profile::ALL_COUNTERS {
            let (s, d, l) = (small.get(counter), double.get(counter), large.get(counter));
            assert_eq!(
                l as i128 - s as i128,
                9 * (d as i128 - s as i128),
                "{counter:?} at 8, 16, 80 decks reads {s}, {d}, {l}; affine means (80) - (8) == 9 x ((16) - (8))"
            );
        }
        assert_eq!(
            (small.store_documents_read, large.store_documents_read),
            (1, 1),
            "(8 decks, 80 decks): the one progress document is read once per call, not once per deck"
        );
    }

    #[test]
    fn searchable_rows_cover_every_roots_decks_workspaces_and_members() {
        let phone = tempfile::tempdir().unwrap();
        let paired = tempfile::tempdir().unwrap();
        for (root, tag) in [(phone.path(), "phone"), (paired.path(), "desk")] {
            write(
                &root.join(format!("{tag}-loose.md")),
                &format!("## q\na\n<!-- id: card-q{tag}l -->\n"),
            );
            std::fs::create_dir_all(root.join("ws/decks")).unwrap();
            write(
                &root.join("ws/alix.toml"),
                &format!("title = \"{tag} ws\"\n"),
            );
            write(
                &root.join(format!("ws/decks/{tag}-member.md")),
                &format!("## q\na\n<!-- id: card-q{tag}m -->\n"),
            );
        }
        let roots = [phone.path().to_path_buf(), paired.path().to_path_buf()];

        let rows = list_searchable(&roots, &ReviewConfig::default(), T0);

        let shape: Vec<(&Path, &str, bool)> = rows
            .iter()
            .map(|r| (r.root.as_path(), r.row.title.as_str(), r.row.is_workspace))
            .collect();
        assert_eq!(
            vec![
                (paired.path(), "desk ws", true),
                (phone.path(), "phone ws", true),
                (paired.path(), "desk-loose", false),
                (paired.path(), "desk-member", false),
                (phone.path(), "phone-loose", false),
                (phone.path(), "phone-member", false),
            ],
            shape,
            "every root's rows in one list, workspaces first, then decks, each by title: (root, title, is_workspace)"
        );
    }
    #[test]
    fn searchable_rows_follow_their_shown_titles_not_their_parent_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("aaa/decks")).unwrap();
        write(&root.join("aaa/alix.toml"), "title = \"Aaa\"\n");
        write(
            &root.join("aaa/decks/m.md"),
            "---\ntitle: Match Zulu\n---\n## q\na\n<!-- id: card-qm -->\n",
        );
        write(
            &root.join("zzz.md"),
            "---\ntitle: Match Beta\n---\n## q\na\n<!-- id: card-ql -->\n",
        );

        let rows = list_searchable(&[root.to_path_buf()], &ReviewConfig::default(), T0);

        let matches: Vec<&str> = rows
            .iter()
            .map(|r| r.row.title.as_str())
            .filter(|title| title.starts_with("Match"))
            .collect();
        assert_eq!(
            vec!["Match Beta", "Match Zulu"],
            matches,
            "a member of an earlier workspace must not precede a loose deck with an earlier title"
        );
    }
    #[test]
    fn a_row_reports_its_latest_review_walk_or_exam_and_a_folder_its_latest_member() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        write(&ws.join("alix.toml"), "title = \"Ws\"\n");
        for name in ["a", "b"] {
            stamped(&ws.join(format!("decks/{name}.md")), "## q\na\n");
        }
        stamped(
            &ws.join("decks/c.md"),
            "---\ndirection: both\n---\n## q\na\n",
        );
        stamped(&root.join("loose.md"), "## q\na\n");
        let member = |name: &str| ws.join(format!("decks/{name}.md"));
        let ids = |path: &Path| -> Vec<String> {
            Deck::load(path)
                .unwrap()
                .cards
                .iter()
                .filter_map(Card::id)
                .collect()
        };
        let review = |deck: &Path, store_path: &Path, id: &str, at: u64| {
            let mut store = crate::state::open_store(deck, store_path).unwrap();
            store.get_or_insert(id).record_review(
                at,
                crate::scheduler::Grade::Pass,
                Depth::Recall,
                false,
            );
            store.save().unwrap();
        };
        let ws_store = workspace::store_path(&ws);
        let seen = || {
            let members = list_members(root, &ws, &ReviewConfig::default(), T0);
            let mut by_title: Vec<(String, Option<u64>)> = members
                .rows
                .iter()
                .map(|row| (row.title.clone(), row.last_activity_ms))
                .collect();
            by_title.sort();
            let top = list_root(root, &ReviewConfig::default(), T0);
            let folder = top.iter().find(|row| row.is_workspace).expect("ws row");
            let loose = top.iter().find(|row| !row.is_workspace).expect("loose row");
            (by_title, folder.last_activity_ms, loose.last_activity_ms)
        };
        let rows = |a, b, c| {
            vec![
                ("a".to_string(), a),
                ("b".to_string(), b),
                ("c".to_string(), c),
            ]
        };

        assert_eq!(
            (rows(None, None, None), None, None),
            seen(),
            "untouched: no row reports activity"
        );

        review(&member("a"), &ws_store, &ids(&member("a"))[0], 100);
        assert_eq!(
            (rows(Some(100), None, None), Some(100), None),
            seen(),
            "a review at 100 on a"
        );

        let mut store = crate::state::open_store(&member("b"), &ws_store).unwrap();
        store.get_or_insert(&ids(&member("b"))[0]).walked_ms = Some(200);
        store.save().unwrap();
        assert_eq!(
            (rows(Some(100), Some(200), None), Some(200), None),
            seen(),
            "a walked card at 200 on b counts without a review"
        );

        let mut store = crate::state::open_store(&member("b"), &ws_store).unwrap();
        store.get_or_insert(&ids(&member("b"))[0]).introduced_ms = Some(250);
        store.save().unwrap();
        assert_eq!(
            (rows(Some(100), Some(250), None), Some(250), None),
            seen(),
            "a card introduced at 250 on b counts without a review"
        );

        let halves = ids(&member("c"));
        assert_eq!(
            2,
            halves.len(),
            "fixture: c has a forward and a reversed half"
        );
        review(&member("c"), &ws_store, &halves[1], 300);
        assert_eq!(
            (rows(Some(100), Some(250), Some(300)), Some(300), None),
            seen(),
            "a review at 300 on the reversed half of c"
        );

        let deck_a = Deck::load(member("a")).unwrap();
        let mut store = crate::state::open_store(&member("a"), &ws_store).unwrap();
        store.record_sitting(
            deck_a.deck_token.as_deref().unwrap(),
            &[],
            &crate::store::SittingRecord {
                topics: Vec::new(),
                full: true,
                pass: 0,
                partial: 0,
                total: 1,
            },
            400,
            false,
            &crate::store::ExamStamp::default(),
        );
        store.save().unwrap();
        assert_eq!(
            (rows(Some(400), Some(250), Some(300)), Some(400), None),
            seen(),
            "an exam sitting at 400 on a"
        );

        let loose = root.join("loose.md");
        review(
            &loose,
            &workspace::root_store_path(root),
            &ids(&loose)[0],
            50,
        );
        assert_eq!(
            (rows(Some(400), Some(250), Some(300)), Some(400), Some(50)),
            seen(),
            "a loose deck reads the root store and leaves the workspace alone"
        );
    }
}
