use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use alix::{
    assemble::{load_decks, open_store, store_path_for},
    card::Card,
    config::Config,
    deck::{Deck, DeckState},
    depth::Depth,
    scheduler::{Fsrs, Scheduler},
    state,
    store::Store,
    time::{humanize_ms, now_ms},
    workspace,
};
use anyhow::{Context, Result, bail};

use crate::{
    DeckArgs, ResetArgs,
    common::{confirm, expand_target, one_line},
};

// One depth's cell: its state label plus its due, `-` with no schedule.
fn depth_cell(state: &alix::store::CardState, scheduler: &Fsrs, depth: Depth, now: u64) -> String {
    let Some(fsrs) = state.schedule(depth) else {
        return "-".to_string();
    };
    let label = state_label(Some(fsrs.state));
    let due = scheduler.due_at(state, depth);
    if due <= now {
        format!("{label} due")
    } else {
        format!("{label} {}", humanize_ms(due - now))
    }
}

fn state_label(fsrs_state: Option<u8>) -> &'static str {
    match fsrs_state {
        Some(1) => "learn",
        Some(2) => "review",
        Some(3) => "relearn",
        Some(_) => "new",
        None => "-",
    }
}

pub(crate) fn stats(args: DeckArgs) -> Result<()> {
    let config = Config::load(args.config.as_deref())?;
    let now = now_ms();

    let target = expand_target(&args.target)?;
    for path in &target.decks {
        let store = target.store_for_deck(path)?;
        let deck = Deck::load(path)?;
        let review = config.review.for_workspace(&workspace::content_root(path));
        let scheduler = Fsrs::new(review.retention, review.introduction_cooldown_ms);

        let mut due_now = 0usize;
        let mut due_24h = 0usize;
        let mut due_now_reconstruct = 0usize;
        let mut due_now_recognize = 0usize;
        let mut reviews = 0u32;
        let mut passes = 0u32;
        for card in &deck.cards {
            if let Some(state) = card.id().and_then(|id| store.progress(&id)) {
                // Retired and never-graded cards don't count as due, but still
                // count toward the review totals below.
                if state.scheduled()
                    && !alix::session::is_retired(card, &store, review.retire_after_days)
                {
                    let due = scheduler.due_at(state, Depth::Recall);
                    if due <= now {
                        due_now += 1;
                    } else if due <= now + 86_400_000 {
                        due_24h += 1;
                    }
                    if scheduler.is_due(state, Depth::Reconstruct, now) {
                        due_now_reconstruct += 1;
                    }
                    if scheduler.is_due(state, Depth::Recognize, now) {
                        due_now_recognize += 1;
                    }
                }
                reviews += state.total_reviews;
                passes += state.total_passes;
            }
        }
        let deck_id = deck.deck_token.as_deref().unwrap_or_default();
        // Personal cards count toward "due" (now and within 24h), never toward
        // the card count below: they aren't deck content.
        let personal = alix::assemble::personal_cards(&deck).cards;
        due_now += personal
            .iter()
            .filter(|card| !alix::session::is_retired(card, &store, review.retire_after_days))
            .filter_map(|card| card.id().and_then(|id| store.progress(&id)))
            .filter(|state| scheduler.is_due(state, Depth::Recall, now))
            .count();
        // Derived, not independently counted, so the two figures can't diverge.
        let due_now_recall = due_now;
        due_24h += alix::session::count_due_soon(
            &personal,
            &store,
            &scheduler,
            Depth::Recall,
            now,
            86_400_000,
            review.retire_after_days,
        );

        let exam_changed = alix::exam_status::exam_row(&deck, &store, Some(&personal)).exam_changed;
        let state = match deck.state(&store) {
            _ if store.deck_mastered(deck_id) && exam_changed => "mastered (sources changed)",
            _ if store.deck_mastered(deck_id) => "mastered ✓",
            _ if store.deck_passed(deck_id) && exam_changed => "passed (sources changed)",
            _ if store.deck_passed(deck_id) => "passed ✓",
            DeckState::NotStarted => "not started",
            DeckState::Started => "in progress",
            DeckState::ExamDue => "exam due",
            DeckState::Finished => "finished ✓",
        };
        let ignored = match deck.ignored.len() {
            0 => String::new(),
            n => format!(", {n} ignored"),
        };
        println!(
            "{} ({} cards{ignored})",
            deck.display_name(),
            deck.cards.len()
        );
        println!("  state:   {state}");
        println!("  due:     {due_now} now, {due_24h} within 24h");
        println!("  due now (recognize):   {due_now_recognize}");
        println!("  due now (recall):      {due_now_recall}");
        println!("  due now (reconstruct): {due_now_reconstruct}");
        if reviews > 0 {
            println!(
                "  reviews: {reviews} total, {:.0}% passed",
                100.0 * passes as f64 / reviews as f64
            );
        }
    }
    Ok(())
}

pub(crate) fn list(args: DeckArgs) -> Result<()> {
    let config = Config::load(args.config.as_deref())?;
    let now = now_ms();

    let target = expand_target(&args.target)?;
    for path in &target.decks {
        let store = target.store_for_deck(path)?;
        let deck = Deck::load(path)?;
        let review = config.review.for_workspace(&workspace::content_root(path));
        let scheduler = Fsrs::new(review.retention, review.introduction_cooldown_ms);
        println!("{}", deck.display_name());
        for card in &deck.cards {
            let cells = match card.id().and_then(|id| store.progress(&id)) {
                Some(state) => {
                    // A retired card's due time is moot until `alix reset`.
                    if alix::session::is_retired(card, &store, review.retire_after_days) {
                        "resting".to_string()
                    } else {
                        [Depth::Recognize, Depth::Recall, Depth::Reconstruct]
                            .map(|depth| {
                                format!("{:>11}", depth_cell(state, &scheduler, depth, now))
                            })
                            .join("|")
                    }
                }
                None => format!("{0:>11}|{0:>11}|{0:>11}", "-"),
            };
            let front: String = one_line(&card.question_text()).chars().take(60).collect();
            println!("  [{cells}] {front}");
        }
        for card in &deck.ignored {
            let front: String = one_line(&card.question_text()).chars().take(60).collect();
            println!("  [ignored] {front}");
        }
    }
    Ok(())
}

fn select_reset_ids(cards: &[Card], card: Option<&str>) -> Vec<(String, String)> {
    let stamped: Vec<(String, &Card)> = cards.iter().filter_map(|c| Some((c.id()?, c))).collect();
    // Exact id match only fires when some card actually carries that id, so
    // an ordinary front-substring is never mistaken for an id.
    let exact = card.filter(|q| stamped.iter().any(|(id, _)| id == q));
    let needle = card.filter(|_| exact.is_none()).map(str::to_lowercase);
    stamped
        .into_iter()
        .filter(|(id, c)| match (exact, &needle) {
            (Some(want), _) => id.as_str() == want,
            (None, Some(text)) => c.question_text().to_lowercase().contains(text),
            (None, None) => true,
        })
        .map(|(id, c)| (id, one_line(&c.question_text())))
        .collect()
}

pub(crate) fn reset(args: ResetArgs) -> Result<()> {
    let config = Config::load(args.config.as_deref())?;

    // `--orphans` is explicit opt-in only, never folded into a plain reset.
    if args.orphans {
        return reset_orphans(&args, &config);
    }
    if args.exam {
        return reset_exam(&args, &config);
    }

    // Opened only by the branches that use it (`--all`, exact `--card`): a
    // target reset resolves the TARGET's store below, and an unrelated
    // store's health must not gate it.
    let default_store = || {
        open_store(
            config
                .decks_dir()
                .map(|dir| workspace::root_store_path(&dir)),
        )
    };

    // `store.len()` counts personal-card schedules too, so a store holding
    // only personal cards still reports something to reset.
    if args.all {
        let mut store = default_store()?;
        let n = store.len();
        if n == 0 {
            println!("No stored progress to reset.");
            return Ok(());
        }
        if !confirm(&format!("Reset progress for all {n} card(s)?"), args.yes)? {
            println!("Cancelled.");
            return Ok(());
        }
        store.clear();
        store.save()?;
        println!("Reset {n} card(s).");
        return Ok(());
    }

    let exact_id = args
        .card
        .as_deref()
        .filter(|c| alix::token::parse_prefixed_card_id(c).is_some());
    if let Some(id) = exact_id.filter(|_| args.target.is_none()) {
        let id = id.to_string();
        let store = default_store()?;
        return reset_ids(
            vec![store],
            vec![(id.clone(), String::new())],
            format!("card {id}"),
            args.card.as_deref(),
            false,
            args.yes,
        );
    }

    let Some(target_path) = &args.target else {
        bail!("name a deck, folder, or workspace to reset, or pass `--card <id>` or `--all`");
    };
    let target = expand_target(target_path)?;
    let deck_paths = target.decks.clone();

    let (cards, label, _, _) = load_decks(&deck_paths, &HashMap::new())?;

    // A full-deck reset (no `--card` subset) resets authored-card progress,
    // the "mastered" exam flag, and personal cards together atomically: a
    // declined/failed prompt must leave the store untouched by all of it.
    if args.card.is_none() {
        // Load the decks once, up front, for both the confirm-prompt count
        // and the wipe below: loading twice would let a deck edited on disk
        // in between silently diverge (a renamed back line changes
        // `Card::id()`, orphaning the old schedule).
        let decks_full: Vec<Deck> = deck_paths
            .iter()
            .map(Deck::load)
            .collect::<Result<Vec<_>, _>>()?;

        // A full reset discards per-document state, so each TARGET document
        // opens alone and siblings are never parsed: a readable one resets
        // surgically (orphans keep their opt-in-only rule) and an unreadable
        // one is removed after the confirm, because the discard command must
        // not be blocked by the damage it discards.
        let mut readable: Vec<(Store, &Deck)> = Vec::new();
        let mut unreadable: Vec<PathBuf> = Vec::new();
        for (deck_path, deck) in deck_paths.iter().zip(&decks_full) {
            match state::open_store(deck_path, &workspace::content_root(deck_path)) {
                Ok(store) => readable.push((store, deck)),
                Err(state::StateError::Store(alix::store::StoreError::Format { path, .. })) => {
                    unreadable.push(path)
                }
                Err(error) => return Err(error.into()),
            }
        }

        fn deck_id(deck: &Deck) -> &str {
            deck.deck_token.as_deref().unwrap_or_default()
        }
        // The prompt must count what reset_decks will actually remove: the
        // deduplicated union of stored live, personal, and dormant ids.
        let mut ids: HashSet<String> = HashSet::new();
        let mut mastered = false;
        for (store, deck) in &readable {
            mastered |= store.deck_passed(deck_id(deck));
            let deck_ids = deck
                .cards
                .iter()
                .filter_map(Card::id)
                .chain(alix::personal::card_ids(deck))
                .chain(deck.dormant_base_ids())
                .chain(deck.ignored_ids());
            for id in deck_ids {
                if store.get(&id).is_some() {
                    ids.insert(id);
                }
            }
        }

        if ids.is_empty() && !mastered && unreadable.is_empty() {
            println!("No stored progress to reset in {label}.");
            return Ok(());
        }

        let n = ids.len();
        let prompt = if unreadable.is_empty() {
            format!("Reset progress for {n} card(s) in {label}?")
        } else {
            format!(
                "Reset progress for {n} card(s) in {label} and remove {} unreadable progress document(s)?",
                unreadable.len()
            )
        };
        if !confirm(&prompt, args.yes)? {
            println!("Cancelled.");
            return Ok(());
        }

        // Removal precedes every readable reset: a removal failure must
        // abort while nothing destructive has committed yet.
        for path in &unreadable {
            std::fs::remove_file(path)
                .with_context(|| format!("cannot remove `{}`", path.display()))?;
        }
        let mut wiped = 0;
        for (mut store, deck) in readable {
            wiped += alix::library::reset_decks(&mut store, std::iter::once(deck))?;
        }
        println!("Reset {wiped} card(s).");
        if !unreadable.is_empty() {
            println!(
                "Removed {} unreadable progress document(s).",
                unreadable.len()
            );
        }
        return Ok(());
    }

    let targets = select_reset_ids(&cards, args.card.as_deref());
    reset_ids(
        target.stores()?,
        targets,
        label,
        args.card.as_deref(),
        false,
        args.yes,
    )
}

fn reset_exam(args: &ResetArgs, config: &Config) -> Result<()> {
    let decks_dir = config.decks_dir();
    let groups: Vec<Vec<PathBuf>> = match (&args.target, args.all) {
        (Some(path), _) => vec![expand_target(path)?.decks],
        (None, true) => {
            let root = decks_dir
                .clone()
                .context("`--exam --all` needs a configured decks dir")?;
            workspace::deck_dirs_under(&root)
                .iter()
                .map(|dir| workspace::deck_files(dir))
                .filter(|decks| !decks.is_empty())
                .collect()
        }
        (None, false) => {
            bail!("name a deck, folder, or workspace whose exam to reset, or pass `--all`")
        }
    };

    let mut planned = Vec::new();
    let mut locks = Vec::new();
    for target_paths in groups {
        let scope_dir = target_paths[0]
            .parent()
            .map(|dir| workspace::root_for_member_dir(dir).unwrap_or_else(|| dir.to_path_buf()))
            .context("a deck has no folder")?;
        let mut scope_paths = workspace::deck_files(&scope_dir);
        for path in &target_paths {
            if !scope_paths.contains(path) {
                scope_paths.push(path.clone());
            }
        }
        let store_path = store_path_for(&scope_paths).context("decks do not share a store")?;
        let store = state::open_stores(&scope_paths, &store_path)?;
        let scope: Vec<Deck> = scope_paths
            .iter()
            .map(Deck::load)
            .collect::<Result<_, _>>()?;
        let targets: Vec<Deck> = target_paths
            .iter()
            .map(Deck::load)
            .collect::<Result<_, _>>()?;
        locks.extend(alix::library::decks_an_exam_reset_locks(
            &scope,
            &targets,
            &store,
            decks_dir.as_deref(),
        ));
        planned.push((store, targets));
    }

    if !locks.is_empty() {
        println!("These decks' exams will lock: {}", locks.join(", "));
    }
    let n: usize = planned.iter().map(|(_, targets)| targets.len()).sum();
    if !confirm(&format!("Reset the exam of {n} deck(s)?"), args.yes)? {
        println!("Cancelled.");
        return Ok(());
    }
    for (mut store, targets) in planned {
        for deck in &targets {
            store.clear_deck_exam(deck);
        }
        store.save()?;
    }
    println!("Reset the exam of {n} deck(s).");
    Ok(())
}

fn reset_orphans(args: &ResetArgs, config: &Config) -> Result<()> {
    let folder_scope = |dir: &Path| -> Result<(Vec<PathBuf>, PathBuf)> {
        let store = workspace::root_store_path(dir);
        let found = workspace::classify_deck_files(dir)
            .context("refusing to judge orphans while the target cannot be listed")?;
        Ok((
            found
                .initialized
                .into_iter()
                .chain(found.uninitialized)
                .collect(),
            store,
        ))
    };
    let (deck_paths, store_path) = match &args.target {
        Some(target) if target.is_file() => {
            let decks = vec![target.clone()];
            let store = store_path_for(&decks).context("cannot determine the deck folder")?;
            (decks, store)
        }
        Some(target) if target.is_dir() => folder_scope(target)?,
        Some(target) => bail!("`{}` is neither a deck file nor a folder", target.display()),
        None => folder_scope(&config.decks_dir().context("cannot determine ~/decks")?)?,
    };

    // An unstamped card has no id and no store entry, so it's neither known
    // nor an orphan.
    let mut known_cards: HashSet<String> = HashSet::new();
    let mut known_deck_tokens: HashSet<String> = HashSet::new();
    let mut known_topics: HashMap<String, HashSet<String>> = HashMap::new();
    for path in &deck_paths {
        let deck = Deck::load(path)
            .context("refusing to judge orphans while a deck in the target cannot be read")?;
        if let Some(deck_id) = &deck.deck_token {
            known_topics
                .entry(deck_id.clone())
                .or_default()
                .extend(deck.topic_ids().into_iter().flatten());
        }
        known_deck_tokens.extend(deck.deck_token.clone());
        known_cards.extend(deck.cards.iter().filter_map(Card::id));
        known_cards.extend(alix::personal::card_ids(&deck));
        known_cards.extend(deck.dormant_base_ids());
        known_cards.extend(deck.ignored_ids());
    }

    let mut store = match args.target.as_deref() {
        Some(deck) if deck.is_file() => state::open_store(deck, &store_path)?,
        _ => state::open_aggregate_store(&store_path)?,
    };
    let orphans = store.orphans(&known_cards, &known_deck_tokens, &known_topics);
    if orphans.is_empty() {
        println!("No orphaned progress to reset.");
        return Ok(());
    }
    let n = orphans.len();
    if !confirm(
        &format!("Reset {n} orphaned key(s) (matching no known card, deck or topic)?"),
        args.yes,
    )? {
        println!("Cancelled.");
        return Ok(());
    }
    let removed = store.prune_orphans(&orphans);
    store.save()?;
    println!("Reset {removed} orphaned key(s).");
    Ok(())
}

fn reset_ids(
    mut stores: Vec<Store>,
    targets: Vec<(String, String)>,
    scope: String,
    card_query: Option<&str>,
    from_picker: bool,
    yes: bool,
) -> Result<()> {
    let present: Vec<(usize, String, String)> = stores
        .iter()
        .enumerate()
        .flat_map(|(store_index, store)| {
            targets
                .iter()
                .filter(|(id, _)| store.get(id).is_some())
                .map(move |(id, front)| (store_index, id.clone(), front.clone()))
        })
        .collect();
    if present.is_empty() {
        match card_query {
            Some(query) => println!("No stored progress matching {query:?}."),
            None => println!("No stored progress to reset in {scope}."),
        }
        return Ok(());
    }

    let n = present.len();
    if !from_picker {
        let what = if card_query.is_some() {
            let fronts: Vec<String> = present
                .iter()
                .map(|(_, _, front)| front.chars().take(60).collect())
                .filter(|f: &String| !f.is_empty())
                .collect();
            if fronts.is_empty() {
                scope
            } else {
                fronts.join("; ")
            }
        } else {
            format!("{n} card(s) in {scope}")
        };
        if !confirm(&format!("Reset progress for {what}?"), yes)? {
            println!("Cancelled.");
            return Ok(());
        }
    }

    let mut changed = vec![false; stores.len()];
    for (store_index, id, _) in &present {
        stores[*store_index].remove(id);
        changed[*store_index] = true;
    }
    for (store, changed) in stores.iter_mut().zip(changed) {
        if changed {
            store.save()?;
        }
    }
    println!("Reset {n} card(s).");
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn card(front: &str, back: &str) -> Card {
        let mut c = Card::plain(
            Arc::from("d.md"),
            front.into(),
            vec![back.into()],
            Vec::new(),
            1,
        );
        let slug: String = back
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        c.token = Some(Arc::from(format!("q{slug}").as_str()));
        c
    }

    #[test]
    fn reset_selects_all_without_a_filter() {
        let cards = vec![card("A", "1"), card("B", "2")];
        assert_eq!(2, select_reset_ids(&cards, None).len());
    }

    #[test]
    fn reset_matches_front_substring_case_insensitively() {
        let cards = vec![
            card("Capital of Japan?", "Tokyo"),
            card("Largest planet?", "Jupiter"),
        ];
        let got = select_reset_ids(&cards, Some("japan"));
        assert_eq!(1, got.len());
        assert_eq!("Capital of Japan?", got[0].1);
    }

    #[test]
    fn reset_matches_a_card_id_exactly() {
        let cards = vec![card("A", "1"), card("B", "2")];
        let id = cards[1].id().unwrap();
        assert_eq!(
            vec![(id.clone(), "B".to_string())],
            select_reset_ids(&cards, Some(&id))
        );
    }

    #[test]
    fn reset_front_match_resets_all_cards_sharing_it() {
        let cards = vec![
            card("verb forms", "a"),
            card("verb forms", "b"),
            card("noun", "c"),
        ];
        let got = select_reset_ids(&cards, Some("verb forms"));
        assert_eq!(2, got.len());
        assert_ne!(got[0].0, got[1].0);
    }
}
