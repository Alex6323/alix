use std::path::Path;

use anyhow::Result;

pub struct DeckEntry {
    pub title: String,
    pub path: String,
    pub is_workspace: bool,
    pub can_set_deadline: bool,
    pub due: bool,
    pub can_recognize: bool,
    pub is_trace: bool,
    pub mastered: bool,
    pub passed: bool,
    pub exam_badge: Option<String>,
    pub exam_filter: String,
    pub exam_changed: bool,
    pub exam_due: bool,
    pub examable: bool,
    pub locked: bool,
    pub progress_error: bool,
    pub icon: Option<String>,
    pub indent: u32,
    pub tree: String,
    pub deadline: Option<Deadline>,
    pub last_activity_ms: Option<i64>,
    pub last_review: Option<String>,
    pub last_launch: String,
    pub continuable: bool,
    pub exam_in_progress: bool,
}

pub struct Deadline {
    pub date: String,
    pub days_left: i64,
    pub ready: u32,
    pub total: u32,
}

impl From<alix::listing::DeckDeadline> for Deadline {
    fn from(d: alix::listing::DeckDeadline) -> Self {
        Deadline {
            date: d.date.format("%Y-%m-%d").to_string(),
            days_left: d.days_left,
            ready: d.ready as u32,
            total: d.total as u32,
        }
    }
}

impl DeckEntry {
    fn at(s: alix::listing::DeckSummary, now_ms: u64) -> Self {
        DeckEntry {
            last_activity_ms: s.last_activity_ms.and_then(|at| i64::try_from(at).ok()),
            last_review: s.last_activity_ms.map(|at| {
                alix::exam_status::last_review_line(at, now_ms, s.exam_in_progress)
            }),
            last_launch: s.last_launch.name().to_string(),
            continuable: s.continuable,
            exam_in_progress: s.exam_in_progress,
            title: s.title,
            path: s.path.to_string_lossy().into_owned(),
            is_workspace: s.is_workspace,
            can_set_deadline: s.has_manifest,
            due: s.due,
            can_recognize: s.can_recognize,
            is_trace: s.is_trace,
            mastered: s.mastered,
            passed: s.passed,
            exam_badge: s.exam_badge,
            exam_filter: s.exam_filter.label().to_string(),
            exam_changed: s.exam_changed,
            exam_due: s.exam_due,
            examable: s.examable,
            locked: s.locked,
            progress_error: s.progress_error || s.load_error || s.manifest_error.is_some(),
            icon: s.icon.map(|p| p.to_string_lossy().into_owned()),
            indent: s.indent as u32,
            tree: s.tree,
            deadline: s.deadline.map(Deadline::from),
        }
    }
}

pub struct OpenProfile {
    pub lib_ms: u64,
    pub candidates_classified: u64,
    pub manifest_reads: u64,
    pub decks_loaded: u64,
    pub prerequisite_loads: u64,
    pub id_scans: u64,
    pub diagram_geometry_reads: u64,
    pub store_documents_read: u64,
    pub augment_documents_read: u64,
    pub canonicalize_calls: u64,
    pub sidecar_reads: u64,
}

impl OpenProfile {
    fn new(lib_ms: u64, counts: alix::profile::Counts) -> Self {
        OpenProfile {
            lib_ms,
            candidates_classified: counts.candidates_classified,
            manifest_reads: counts.manifest_reads,
            decks_loaded: counts.decks_loaded,
            prerequisite_loads: counts.prerequisite_loads,
            id_scans: counts.id_scans,
            diagram_geometry_reads: counts.diagram_geometry_reads,
            store_documents_read: counts.store_documents_read,
            augment_documents_read: counts.augment_documents_read,
            canonicalize_calls: counts.canonicalize_calls,
            sidecar_reads: counts.sidecar_reads,
        }
    }
}

pub struct RootScreen {
    pub entries: Vec<DeckEntry>,
    pub profile: Option<OpenProfile>,
}

pub struct MembersScreen {
    pub entries: Vec<DeckEntry>,
    pub deadline: Option<Deadline>,
    pub profile: Option<OpenProfile>,
}

fn profiled<T>(profile: bool, f: impl FnOnce() -> T) -> (T, Option<OpenProfile>) {
    if !profile {
        return (f(), None);
    }
    let started = std::time::Instant::now();
    let (value, counts) = alix::profile::collect(f);
    let lib_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    (value, Some(OpenProfile::new(lib_ms, counts)))
}

#[flutter_rust_bridge::frb(sync)]
pub fn set_workspace_deadline(dir: String, date: Option<String>) -> Result<()> {
    alix::workspace::set_deadline_str(Path::new(&dir), date.as_deref())
}

static LISTING_CACHE: std::sync::Mutex<Option<alix::cache::DeckCache>> =
    std::sync::Mutex::new(None);

// Above this many cached paths a listing clears the cache after it runs, so
// a corpus past the bound costs what it cost before the cache, never more.
const LISTING_CACHE_BOUND: usize = 1024;

fn with_listing_cache<T>(f: impl FnOnce(&mut alix::cache::DeckCache) -> T) -> T {
    let mut guard = LISTING_CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let cache = guard.get_or_insert_with(alix::cache::DeckCache::default);
    let out = f(cache);
    if cache.len() > LISTING_CACHE_BOUND {
        *guard = None;
    }
    out
}

pub fn list_root(root: String, now_ms: Option<u64>, profile: bool) -> RootScreen {
    let now = now_ms.unwrap_or_else(alix::time::now_ms);
    let (entries, profile) = profiled(profile, || {
        with_listing_cache(|cache| {
            alix::listing::list_root_with(
                Path::new(&root),
                &alix::config::ReviewConfig::default(),
                now,
                cache,
            )
        })
        .into_iter()
        .map(|row| DeckEntry::at(row, now))
        .collect()
    });
    RootScreen { entries, profile }
}

#[flutter_rust_bridge::frb(sync)]
pub fn deck_title(path: String) -> Option<String> {
    alix::listing::deck_title(Path::new(&path))
}

pub fn list_members(
    root: String,
    dir: String,
    now_ms: Option<u64>,
    profile: bool,
) -> MembersScreen {
    let now = now_ms.unwrap_or_else(alix::time::now_ms);
    let review = alix::config::ReviewConfig::default();
    let ((entries, deadline), profile) = profiled(profile, || {
        let listing = with_listing_cache(|cache| {
            alix::listing::list_members_with(Path::new(&root), Path::new(&dir), &review, now, cache)
        });
        let entries: Vec<DeckEntry> = listing
            .rows
            .into_iter()
            .map(|row| DeckEntry::at(row, now))
            .collect();
        (entries, listing.deadline.map(Deadline::from))
    });
    MembersScreen {
        entries,
        deadline,
        profile,
    }
}

pub struct DeckStrip {
    pub path: String,
    pub card_count: u32,
    pub tiers: Vec<String>,
}

pub fn deck_strips(root: String, decks: Vec<String>, now_ms: Option<u64>) -> Vec<DeckStrip> {
    let now = now_ms.unwrap_or_else(alix::time::now_ms);
    let decks: Vec<std::path::PathBuf> = decks.into_iter().map(Into::into).collect();
    with_listing_cache(|cache| {
        alix::listing::deck_strips_with(
            Path::new(&root),
            &decks,
            &alix::config::ReviewConfig::default(),
            now,
            cache,
        )
    })
    .into_iter()
    .map(|strip| DeckStrip {
        path: strip.path.to_string_lossy().into_owned(),
        card_count: u32::try_from(strip.card_count).unwrap_or(u32::MAX),
        tiers: strip
            .tiers
            .into_iter()
            .map(|tier| tier.wire_name().to_string())
            .collect(),
    })
    .collect()
}

pub struct SearchEntry {
    pub root: String,
    pub entry: DeckEntry,
}

pub fn list_searchable(roots: Vec<String>, now_ms: Option<u64>) -> Vec<SearchEntry> {
    let now = now_ms.unwrap_or_else(alix::time::now_ms);
    let roots: Vec<std::path::PathBuf> = roots.into_iter().map(Into::into).collect();
    with_listing_cache(|cache| {
        alix::listing::list_searchable_with(
            &roots,
            &alix::config::ReviewConfig::default(),
            now,
            cache,
        )
    })
    .into_iter()
    .map(|found| SearchEntry {
        root: found.root.to_string_lossy().into_owned(),
        entry: DeckEntry::at(found.row, now),
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_a_root_with_a_workspace_and_a_loose_deck() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_deck(
            root.join("loose.md"),
            "---\ntitle: Loose\n---\n## q\na\n<!-- id: card-q1 -->\n",
        );
        std::fs::create_dir_all(root.join("ws/decks")).unwrap();
        std::fs::write(root.join("ws/alix.toml"), "title = \"Ws\"\n").unwrap();
        write_deck(root.join("ws/decks/m.md"), "## q\na\n<!-- id: card-q1 -->\n");

        let rows = list_root(root.to_string_lossy().into_owned(), Some(1_000_000), false).entries;
        let titles: Vec<(&str, bool, bool)> = rows
            .iter()
            .map(|r| (r.title.as_str(), r.is_workspace, r.due))
            .collect();
        assert_eq!(titles, [("Loose", false, true), ("Ws", true, true)]);

        let members = list_members(root.to_string_lossy().into_owned(),
            root.join("ws").to_string_lossy().into_owned(),
            Some(1_000_000), false).entries;
        assert_eq!(members.len(), 1);
        assert!(!members[0].is_workspace);
    }

    #[test]
    fn a_deck_that_fails_to_load_crosses_to_the_phone_as_an_error_row() {
        let dir = tempfile::tempdir().unwrap();
        let broken = dir.path().join("broken.md");
        write(
            &broken,
            "---\nformat-version: 1\nid: \"deck-broken\"\n---\n\
             ## front\nanswer\n<!-- blank: span hidden=\"missing\" -->\n",
        );
        assert!(
            alix::deck::Deck::load(&broken).is_err(),
            "fixture must fail to load"
        );

        let entries = list_root(
            dir.path().to_string_lossy().into_owned(),
            Some(T0),
            false,
        )
        .entries;

        assert_eq!(1, entries.len(), "the initialized deck stays listed");
        assert!(
            entries[0].progress_error,
            "the phone must show a diagnostic row and refuse its launch: {}",
            entries[0].title
        );
        let row = &entries[0];
        assert!(
            !row.due
                && !row.can_recognize
                && !row.is_trace
                && !row.mastered
                && !row.passed
                && row.exam_badge.is_none()
                && row.exam_filter == "none"
                && !row.exam_changed
                && !row.exam_due
                && !row.examable
                && !row.locked,
            "an unloadable deck must make no phone-visible study claim"
        );
    }

    const T0: u64 = 1_000_000;

    #[test]
    fn law_one_open_is_one_pass_over_the_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        write(&ws.join("alix.toml"), "title = \"Ws\"\n");
        let members = 6u64;
        for i in 0..members {
            let requires = if i == 0 {
                String::new()
            } else {
                format!("---\nrequires: m{}.md\n---\n", i - 1)
            };
            write_deck(ws.join(format!("decks/m{i}.md")), &format!("{requires}## q{i}\na\n"));
        }
        std::fs::write(ws.join("decks/draft.md"), "## q\na\n").unwrap();
        let candidates = members + 1;
        let root_s = root.to_string_lossy().into_owned();
        let ws_s = ws.to_string_lossy().into_owned();

        let screen = list_members(root_s.clone(), ws_s, Some(T0), true);
        let profile = screen.profile.expect("profiled");
        assert_eq!(members as usize, screen.entries.len(), "every member listed");
        assert_eq!(
            (members, 1, candidates, 0),
            (
                profile.decks_loaded,
                profile.manifest_reads,
                profile.candidates_classified,
                profile.prerequisite_loads,
            ),
            "drill-in: (decks_loaded, manifest_reads, candidates_classified, prerequisite_loads)"
        );

        let screen = list_root(root_s, Some(T0), true);
        let profile = screen.profile.expect("profiled");
        assert_eq!(1, screen.entries.len(), "the root holds one workspace row");
        assert_eq!(
            (0, 1, candidates),
            (
                profile.decks_loaded,
                profile.manifest_reads,
                profile.candidates_classified,
            ),
            "root screen after the drill-in: the process cache serves every member, \
             (decks_loaded, manifest_reads, candidates_classified)"
        );
    }

    #[test]
    fn a_repeat_member_listing_uses_the_process_cache() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        write(&ws.join("alix.toml"), "title = \"Ws\"\n");
        write_deck(ws.join("decks/member.md"), "## q\na\n");
        let root = root.to_string_lossy().into_owned();
        let ws = ws.to_string_lossy().into_owned();

        let first = list_members(root.clone(), ws.clone(), Some(T0), true)
            .profile
            .expect("profiled");
        let second = list_members(root, ws, Some(T0), true)
            .profile
            .expect("profiled");

        assert_eq!(1, first.decks_loaded, "the first listing parses the member");
        assert_eq!(
            0, second.decks_loaded,
            "a repeat member listing must reuse the bridge's process cache"
        );
    }

    #[test]
    fn a_deck_title_reads_that_one_file_wherever_it_lies() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("not-a-listed-root").join("deep");
        std::fs::create_dir_all(&nested).unwrap();
        let titled = nested.join("titled.md");
        write_deck(&titled, "---\ntitle: Loose Deck\n---\n## q\na\n");
        let plain = nested.join("plain-name.md");
        write_deck(&plain, "## q\na\n");
        let title = |path: &Path| deck_title(path.to_string_lossy().into_owned());
        assert_eq!(title(&titled).as_deref(), Some("Loose Deck"));
        assert_eq!(title(&plain).as_deref(), Some("plain-name"));
        assert_eq!(title(&nested.join("missing.md")), None);
    }

    fn write(path: &Path, text: &str) {
        std::fs::write(path, text).unwrap();
    }

    fn write_deck(path: impl AsRef<Path>, text: &str) {
        let path = path.as_ref();
        write(path, text);
        alix::stamp::stamp_deck(path).unwrap();
    }

    fn graduated_not_due(now: u64) -> alix::store::FsrsState {
        alix::store::FsrsState {
            state: 2,
            scheduled_days: 30,
            due_ms: now + 30 * 86_400_000,
            ..Default::default()
        }
    }

    #[test]
    fn mastered_and_exam_due_cross_the_boundary_for_a_sourced_deck() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = root.join("ws");
        let base_path = crate::api::testkit::sourced_member(
            &ws,
            "base.md",
            "## q\na\n<!-- id: card-q1 -->\n",
        );
        write_deck(ws.join("decks/fresh.md"), "## q\na\n");
        let list = || {
            list_members(
                root.to_string_lossy().into_owned(),
                ws.to_string_lossy().into_owned(),
                Some(T0 + 1_000),
                false,
            )
            .entries
        };

        let base_id = alix::deck::Deck::load(&base_path).unwrap().cards[0]
            .id()
            .expect("the fixture stamps its own id");
        let store_path = alix::workspace::root_store_path(&ws);
        let mut store = alix::state::open_store(&base_path, &store_path).unwrap();
        store.get_or_insert(&base_id).recall = Some(graduated_not_due(T0));
        store.get_or_insert(&base_id).total_passes = 1;
        store.save().unwrap();

        let rows = list();
        let base = rows.iter().find(|r| r.title == "base").unwrap();
        assert!(base.exam_due, "every card passed once, not yet mastered");
        assert!(base.examable, "sourced deck has an AI exam");
        assert!(!base.mastered);
        let fresh = rows.iter().find(|r| r.title == "fresh").unwrap();
        assert!(!fresh.mastered);
        assert!(!fresh.examable);

        let mut store = alix::state::open_store(&base_path, &store_path).unwrap();
        let base_deck = alix::deck::Deck::load(&base_path).unwrap();
        let full_marks = alix::store::SittingRecord {
            topics: alix::exam_status::examined_topics(&base_deck)
                .into_iter()
                .map(|topic| alix::store::TopicRecord {
                    topic_id: topic.topic_id,
                    fingerprint: topic.fingerprint,
                    pass: true,
                })
                .collect(),
            full: true,
            pass: 1,
            partial: 0,
            total: 1,
        };
        let start = alix::exam_status::sitting_start(&base_deck, &store, T0 + 1_000, None);
        store.record_exam_result(&base_deck, &full_marks, T0 + 1_000, start.eligible, &start.stamp);
        store.save().unwrap();
        let rows = list();
        let base = rows.iter().find(|r| r.title == "base").unwrap();
        assert!(base.mastered, "mastered once a full sitting scores every point");
        assert!(!base.exam_due, "no longer awaiting the exam");
        assert!(!base.exam_changed, "control: the material is as it was sat");

        let mut text = std::fs::read_to_string(&base_path).unwrap();
        text.push_str("\n# Extra\n<!-- id: topic-extra -->\n\n## q2\nb\n<!-- id: card-q2 -->\n");
        std::fs::write(&base_path, text).unwrap();
        let rows = list();
        let base = rows.iter().find(|r| r.title == "base").unwrap();
        assert!(
            base.exam_changed,
            "a card added to an unsourced topic changes the material the mark was earned on"
        );
    }

    #[test]
    fn locked_and_unlocked_members_cross_the_boundary() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = root.join("ws");
        let members = ws.join("decks");
        crate::api::testkit::sourced_member(&ws, "gate.md", "## q\na\n");
        write_deck(
            members.join("child.md"),
            "---\nrequires: gate\n---\n## q2\nb\n",
        );
        write_deck(members.join("other.md"), "## q\na\n");

        let rows = list_members(root.to_string_lossy().into_owned(),
            ws.to_string_lossy().into_owned(),
            Some(T0), false).entries;
        let child = rows.iter().find(|r| r.title == "child").unwrap();
        assert!(child.locked, "gated by the unmastered gate.md");
        let other = rows.iter().find(|r| r.title == "other").unwrap();
        assert!(!other.locked);
    }

    #[test]
    fn workspace_icon_crosses_to_some_and_a_plain_deck_row_to_none() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("ws/decks")).unwrap();
        write(&root.join("ws/alix.toml"), "");
        std::fs::create_dir_all(root.join("ws/assets")).unwrap();
        write(&root.join("ws/assets/icon.svg"), "<svg/>");
        write_deck(root.join("ws/decks/m.md"), "## q\na\n");
        write_deck(root.join("loose.md"), "## q\na\n");

        let rows = list_root(root.to_string_lossy().into_owned(), Some(T0), false).entries;
        let ws_row = rows.iter().find(|r| r.is_workspace).expect("listed");
        assert_eq!(
            Some(
                root.join("ws/assets/icon.svg")
                    .to_string_lossy()
                    .into_owned()
            ),
            ws_row.icon
        );
        let loose = rows.iter().find(|r| !r.is_workspace).expect("listed");
        assert_eq!(None, loose.icon);
    }

    #[test]
    fn requires_chain_members_carry_tree_and_indent_and_a_loose_row_is_flat() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = root.join("ws");
        let members = ws.join("decks");
        std::fs::create_dir_all(&members).unwrap();
        write(&ws.join("alix.toml"), "");
        write_deck(members.join("base.md"), "## q\na\n");
        write_deck(
            members.join("mid.md"),
            "---\nrequires: base\n---\n## q\na\n",
        );
        write_deck(members.join("tip.md"), "---\nrequires: mid\n---\n## q\na\n");
        write_deck(members.join("other.md"), "## q\na\n");

        let rows = list_members(root.to_string_lossy().into_owned(),
            ws.to_string_lossy().into_owned(),
            Some(T0), false).entries;
        let shape: Vec<(&str, u32, &str)> = rows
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
    fn workspace_deadline_sets_moves_clears_and_lists_across_the_boundary() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        write(&ws.join("alix.toml"), "title = \"Ws\"\n");
        write_deck(ws.join("decks/m.md"), "## q\na\n");
        let ws_s = ws.to_string_lossy().into_owned();
        let root_s = root.to_string_lossy().into_owned();

        assert!(list_members(root_s.clone(), ws_s.clone(), Some(T0), false).deadline.is_none());

        let date = alix::time::local_date(T0) + chrono::Days::new(5);
        let date_s = date.format("%Y-%m-%d").to_string();
        set_workspace_deadline(ws_s.clone(), Some(date_s.clone())).unwrap();
        let text = std::fs::read_to_string(ws.join("alix.local.toml")).unwrap();
        assert!(text.contains(&format!("deadline = \"{date_s}\"")));
        let fetched = list_members(root_s.clone(), ws_s.clone(), Some(T0), false).deadline.unwrap();
        assert_eq!(
            (date_s.as_str(), 5, 0, 1),
            (
                fetched.date.as_str(),
                fetched.days_left,
                fetched.ready,
                fetched.total,
            )
        );
        std::fs::create_dir_all(root.join("plain")).unwrap();
        write_deck(root.join("plain/p.md"), "## q\na\n");
        let rows = list_root(root_s.clone(), Some(T0), false).entries;
        let row = rows.iter().find(|r| r.can_set_deadline).unwrap();
        assert_eq!(
            Some(date_s.as_str()),
            row.deadline.as_ref().map(|d| d.date.as_str())
        );
        let offers: Vec<(bool, bool)> = rows
            .iter()
            .map(|r| (r.is_workspace, r.can_set_deadline))
            .collect();
        assert!(
            offers.contains(&(true, false)),
            "a plain folder of decks is a folder row without the deadline menu: {offers:?}"
        );

        assert!(set_workspace_deadline(ws_s.clone(), Some("someday".into())).is_err());

        set_workspace_deadline(ws_s.clone(), None).unwrap();
        let text = std::fs::read_to_string(ws.join("alix.local.toml")).unwrap();
        assert!(!text.contains("deadline"));
        assert!(list_members(root_s.clone(), ws_s, Some(T0), false).deadline.is_none());
        let rows = list_root(root_s, Some(T0), false).entries;
        assert!(
            rows.iter()
                .find(|r| r.is_workspace)
                .unwrap()
                .deadline
                .is_none()
        );
    }

    #[test]
    fn deck_strips_cross_the_boundary_with_count_and_tier_names() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_deck(root.join("d.md"), "## a\n1\n\n## b\n2\n");
        let path = root.join("d.md").to_string_lossy().into_owned();

        let strips = deck_strips(
            root.to_string_lossy().into_owned(),
            vec![path.clone(), root.join("gone.md").to_string_lossy().into_owned()],
            Some(T0),
        );

        let shape: Vec<(&str, u32, Vec<&str>)> = strips
            .iter()
            .map(|s| (s.path.as_str(), s.card_count, s.tiers.iter().map(String::as_str).collect()))
            .collect();
        assert_eq!(vec![(path.as_str(), 2, vec!["unseen", "unseen"])], shape);
    }

    #[test]
    fn list_searchable_crosses_the_boundary_with_each_rows_root() {
        let phone = tempfile::tempdir().unwrap();
        let paired = tempfile::tempdir().unwrap();
        write_deck(phone.path().join("mine.md"), "## q\na\n");
        std::fs::create_dir_all(paired.path().join("ws/decks")).unwrap();
        write(&paired.path().join("ws/alix.toml"), "title = \"Desk\"\n");
        write_deck(paired.path().join("ws/decks/member.md"), "## q\na\n");
        let roots = [phone.path(), paired.path()].map(|p| p.to_string_lossy().into_owned());

        let rows = list_searchable(roots.to_vec(), Some(T0));

        let shape: Vec<(&str, &str)> = rows
            .iter()
            .map(|r| (r.root.as_str(), r.entry.title.as_str()))
            .collect();
        assert_eq!(
            vec![
                (roots[0].as_str(), "mine"),
                (roots[1].as_str(), "Desk"),
                (roots[1].as_str(), "member"),
            ],
            shape
        );
    }
}
