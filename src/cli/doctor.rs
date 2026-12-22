use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use alix::{
    cite::CitationRoots,
    config::ExamConfig,
    deck::{AtRewrite, Deck},
    source::CitationIntegrity,
    trace::{DriftKind, Trace},
    workspace,
};
use anyhow::{Context, Result, bail};

use crate::{
    DoctorArgs,
    common::{one_line, truncate},
};

fn val_name<T: clap::ValueEnum>(value: T) -> String {
    value
        .to_possible_value()
        .map(|p| p.get_name().to_string())
        .unwrap_or_default()
}

#[derive(Clone, Copy, Default)]
struct DriftChecks {
    cite_locators: bool,
    sources: bool,
}

#[derive(Default)]
struct Report {
    errors: Vec<String>,
    warnings: Vec<String>,
    notes: Vec<String>,
    drift: DriftChecks,
    exam: ExamConfig,
    skip_source_findings: bool,
    linked: HashSet<PathBuf>,
}

impl Report {
    fn linked_folder(&mut self, folder: &Path, consequence: &str) {
        let folder = std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf());
        if self.linked.insert(folder.clone()) {
            self.error(format!(
                "{} is a link; {consequence}: replace it with what it points to, or remove it",
                folder.display()
            ));
        }
    }

    fn new(drift: DriftChecks) -> Self {
        Self {
            drift,
            ..Self::default()
        }
    }

    fn error(&mut self, msg: impl Into<String>) {
        self.errors.push(msg.into());
    }
    fn warn(&mut self, msg: impl Into<String>) {
        self.warnings.push(msg.into());
    }
    fn note(&mut self, msg: impl Into<String>) {
        self.notes.push(msg.into());
    }
    fn render(&self) -> bool {
        for e in &self.errors {
            eprintln!("error: {e}");
        }
        for w in &self.warnings {
            eprintln!("warning: {w}");
        }
        for note in &self.notes {
            eprintln!("note: {note}");
        }
        if !self.errors.is_empty() || !self.warnings.is_empty() {
            eprintln!(
                "{} error(s), {} warning(s)",
                self.errors.len(),
                self.warnings.len()
            );
        }
        !self.errors.is_empty()
    }
}

fn deck_findings(path: &Path, report: &mut Report) {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("deck.md");
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            report.error(format!("{}: {e}", path.display()));
            return;
        }
    };
    let deck = match alix::parser::parse(name, &text) {
        Ok(deck) => deck,
        Err(e) => {
            if alix::parser::is_deck_content(&text) {
                report.error(format!("{}: {e}", path.display()));
            }
            return;
        }
    };
    for violation in alix::cite::deck_violations(path, &deck.frontmatter.cite) {
        report.error(format!("{}: {violation}", path.display()));
    }
    let initialized = deck.deck_token.is_some();
    if !initialized && alix::parser::is_deck_content(&text) {
        report.warn(format!(
            "{}: deck-like Markdown is not initialized; run `alix deck init {}` if this is an intended deck",
            path.display(),
            path.display()
        ));
    }

    if deck.frontmatter.sampling.is_some() && deck.tables.is_empty() {
        report.warn(format!(
            "{}: `sampling:` has no effect here; the deck holds no card table",
            path.display()
        ));
    }
    for card in &deck.cards {
        if card.sampling.is_some() && card.row.is_none() {
            report.warn(format!(
                "{}: line {}: `sampling:` has no effect on a card that is not a table row",
                path.display(),
                card.line
            ));
            break;
        }
    }

    invisible_byte_findings(path, &text, report);

    let augment = Deck::load(path)
        .ok()
        .and_then(|deck| alix::augment::AugmentCache::open_for_deck(&deck).ok());
    for diagnostic in alix::math::diagnostics(&deck.cards, augment.as_ref()) {
        report.warn(format!("{}: {diagnostic}", path.display()));
    }
    inline_emphasis_findings(&deck.cards, report);
    span_anchor_findings(path, &deck.cards, report);

    for lint in &deck.lints {
        let msg = lint_message(path, lint);
        if matches!(lint.kind, alix::parser::LintKind::BadValue { .. }) {
            report.error(msg);
        } else {
            report.warn(msg);
        }
    }

    for dupe in alix::topic::same_deck_duplicates(path, &deck.topics) {
        report.error(dupe.to_string());
    }

    let mut tokens: Vec<String> = Vec::new();
    if let Some(t) = &deck.deck_token {
        tokens.push(t.clone());
    }
    for card in &deck.cards {
        if let Some(t) = card.token.as_deref()
            && !tokens.iter().any(|x| x == t)
        {
            tokens.push(t.to_string());
        }
    }
    for topic in &deck.topics {
        if let Some(t) = topic.token.as_deref().map(alix::token::format_topic_id)
            && !tokens.contains(&t)
        {
            tokens.push(t);
        }
    }
    for tok in &tokens {
        if let Some((_, token, _, _, _)) = alix::token::parse_id(tok)
            && !alix::token::is_canonical(token)
        {
            report.warn(format!(
                "{}: id `{tok}` is valid but its token is not canonical (not 26 base32 chars)",
                path.display()
            ));
        }
    }

    for line in alix::stamp::misplaced_id_markers(&text) {
        report.warn(format!(
            "{}: card id marker at line {line} is not the last line of its card; move it \
             there (the position stamping mints at)",
            path.display()
        ));
    }

    if deck.deck_token.is_none() && deck.frontmatter_span.is_some() && deck.frontmatter.unspliceable
    {
        report.warn(format!(
            "{}: cannot stamp: frontmatter is not a block mapping, so no `id:` can be spliced in",
            path.display()
        ));
    }

    // Cloze holes and a reversed twin share one heading; dedup by line so one
    // stamp isn't counted twice.
    let mut unstamped: Vec<usize> = deck
        .cards
        .iter()
        .filter(|c| c.token.is_none())
        .map(|c| c.line)
        .collect();
    unstamped.sort_unstable();
    unstamped.dedup();
    if initialized && !unstamped.is_empty() {
        report.warn(format!(
            "{}: {} entries are card content without ids; open the deck to assign them",
            path.display(),
            unstamped.len()
        ));
    }
    for topic in deck.topics.iter().filter(|topic| topic.token.is_none()) {
        if let Some(heading) = topic.heading.as_deref()
            && initialized
        {
            report.warn(format!(
                "{}: topic `{heading}` has no id (open the deck or run `alix deck init`)",
                path.display()
            ));
        }
    }

    deck_diagram_findings(
        path,
        deck.deck_token.as_deref(),
        &deck.cards,
        &text,
        deck.frontmatter_span,
        report,
    );
    if let Ok(deck) = Deck::load(path) {
        deck_resource_findings(&deck, report);
        deck_source_findings(&deck, report);
    }
}

fn deck_source_findings(deck: &Deck, report: &mut Report) {
    if report.skip_source_findings {
        return;
    }
    let Some(root) = workspace::root_for_deck(&deck.path) else {
        return;
    };
    let exam = report.exam.clone().for_workspace(&root);
    let found = alix::sources::deck_findings(&root, deck, report.drift.sources, &exam);
    if let Some(linked) = &found.linked_folder {
        report.linked_folder(linked, SOURCES_LINKED);
    }
    let at = deck.path.display();
    report
        .errors
        .extend(found.errors.iter().map(|line| format!("{at}: {line}")));
    report
        .warnings
        .extend(found.warnings.iter().map(|line| format!("{at}: {line}")));
    report
        .notes
        .extend(found.notes.iter().map(|line| format!("{at}: {line}")));
}

fn span_anchor_findings(path: &Path, cards: &[alix::card::Card], report: &mut Report) {
    let mut seen = HashSet::new();
    for card in cards {
        for region in &card.span_regions {
            let (Some(minted), Some(bound)) = (region.minted_position, region.bound_position)
            else {
                continue;
            };
            if minted == bound || !seen.insert(region.line) {
                continue;
            }
            let hidden = region.hidden.as_deref().unwrap_or_default();
            let keep_old = match region.minted_occurrence {
                Some(occurrence) => {
                    format!("; to keep the old target instead, set `occurrence={occurrence}`")
                }
                None => String::new(),
            };
            report.warn(format!(
                "{}:{} the span `{hidden}` binds at position:{bound} but its anchor says \
                 position:{minted}; keep the authored occurrence with `alix doctor \
                 --repair-positions` or set position:{bound} yourself{keep_old}",
                path.display(),
                region.line,
            ));
        }
    }
}

fn invisible_byte_findings(path: &Path, text: &str, report: &mut Report) {
    let found = alix::invisible::survey_prose(text.lines());
    if found.stray_tags > 0 {
        report.warn(format!(
            "{}: {} tag character(s) outside a flag sequence: they encode invisible text",
            path.display(),
            found.stray_tags
        ));
    }
    if let Some(line) = alix::invisible::first_fenced_reversal_override(text) {
        report.warn(format!(
            "{}: line {line}: a fence contains bidirectional override characters; \
             rendered order may differ from stored order",
            path.display()
        ));
    }
    let named: Vec<String> = found
        .counts
        .iter()
        .filter(|(label, _)| **label != "TAG")
        .map(|(label, n)| format!("{label} {n}"))
        .collect();
    if !named.is_empty() {
        report.note(format!(
            "{}: invisible characters kept as authored: {} (rendered, never graded)",
            path.display(),
            named.join(", ")
        ));
    }
}

fn inline_emphasis_findings(cards: &[alix::card::Card], report: &mut Report) {
    let mut seen_lines = HashSet::new();
    for card in cards {
        if !seen_lines.insert(card.line) {
            continue;
        }
        let emphasized = std::iter::once(&card.front)
            .chain(card.back.iter())
            .flat_map(|text| alix::inline::parse_inline(text))
            .find(|run| run.bold || run.italic);
        if let Some(run) = emphasized {
            let front = truncate(&one_line(&card.question_text()), 72);
            let snippet = truncate(&one_line(&run.text), 72);
            report.note(format!(
                "inline emphasis will render in \"{front}\": {snippet} \
                 (escape or backtick if unintended)"
            ));
        }
    }
}

/// A `cite:` root must point at real material, never into `assets/`: asset
/// objects are excerpt fragments, and a tutor grounded on fragments would
/// confidently fill the gaps around them.
fn points_into_assets(source: &str) -> bool {
    if alix::deck::is_url(source) {
        return false;
    }
    let root = format!("{}/", alix::assets::ROOT);
    let source = source.trim();
    source.starts_with(&root) || source.contains(&format!("/{root}"))
}

/// Diagram stamps and fences must agree with each other and with their
/// frozen objects. Standalone decks are exempt: they never freeze, and a
/// bare fence there is the designed fallback, not a finding.
fn deck_diagram_findings(
    path: &Path,
    deck_token: Option<&str>,
    cards: &[alix::card::Card],
    text: &str,
    frontmatter_span: Option<(usize, usize)>,
    report: &mut Report,
) {
    let Some(deck_token) = deck_token else {
        return;
    };
    if workspace::root_for_deck(path).is_none() {
        return;
    }
    let found = alix::diagram::fences_in_document(text, frontmatter_span);
    if found.unclosed {
        report.warn(format!(
            "{}: an unclosed mermaid fence cannot be frozen",
            path.display()
        ));
    }
    // A stamp ATTACHED to a fence belongs to it (freeze replaces it in
    // place when stale); a stamp attached to nothing is an orphan only
    // `--repair-diagrams` can remove. The same per-attachment freshness
    // accounting decides the deck-load warning.
    let attached = alix::diagram::attached_stamp_freshness(&found, text);
    for stamp in cards.iter().flat_map(|card| &card.diagrams) {
        match attached.get(&stamp.line) {
            None => report.warn(format!(
                "{}:{}: diagram stamp `{}` is attached to no fence; `alix doctor --repair-diagrams` removes it",
                path.display(),
                stamp.line,
                stamp.fingerprint
            )),
            Some(false) => report.warn(format!(
                "{}:{}: diagram stamp `{}` is stale (its fence was edited); re-run `alix deck init {}` to re-freeze",
                path.display(),
                stamp.line,
                stamp.fingerprint,
                path.display()
            )),
            Some(true) => {
                if let Err(error) = geometry_agreement(path, deck_token, stamp) {
                    report.error(format!(
                        "{}:{}: frozen diagram is inconsistent: {error:#}",
                        path.display(),
                        stamp.line
                    ));
                }
            }
        }
    }
    let unfrozen = found
        .fences
        .iter()
        .filter(|fence| fence.stamp.is_none())
        .count();
    if unfrozen > 0 {
        report.warn(format!(
            "{}: {unfrozen} mermaid fence(s) not frozen; run `alix deck init {}` (needs {})",
            path.display(),
            path.display(),
            alix::diagram::COMMAND
        ));
    }
    // Review silently falls back on a span that cannot project; doctor is
    // the loud channel and judges from the STAMPED geometry itself, so a
    // geometry the load path already refused still gets its precise
    // finding. Records ride every card of a block, so findings dedupe.
    let mut bind_findings: std::collections::BTreeSet<String> = Default::default();
    for card in cards {
        for fence in &card.answer_fences {
            let Some(stamp) = card
                .diagrams
                .iter()
                .find(|stamp| stamp.fingerprint == fence.fingerprint)
            else {
                continue;
            };
            let Ok(geometry) = stamped_geometry(path, deck_token, stamp) else {
                // geometry_agreement above already speaks for unreadable or
                // disagreeing objects.
                continue;
            };
            if let Err(failure) = alix::diagram::validate_label_sources(&geometry, &fence.interior)
            {
                bind_findings.insert(format!(
                    "{}: frozen diagram {}: {failure}; re-run `alix deck init {}` to re-freeze",
                    path.display(),
                    fence.fingerprint,
                    path.display()
                ));
                continue;
            }
            for span in &fence.spans {
                if let Err(failure) =
                    alix::diagram::bind_span(&geometry, span.line, span.start, span.end)
                {
                    bind_findings.insert(format!("{}: {failure}", path.display()));
                }
            }
        }
    }
    for finding in bind_findings {
        report.warn(finding);
    }
}

fn stamped_geometry(
    path: &Path,
    deck_id: &str,
    stamp: &alix::card::DiagramStamp,
) -> anyhow::Result<alix::diagram::DiagramGeometry> {
    let root = workspace::root_for_deck(path).context("not a workspace member")?;
    let owned = alix::assets::deck_dir(&root, deck_id)?;
    let bytes = std::fs::read(owned.join(&stamp.geometry))?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// The stamp names the raster twice: directly (`asset:`) and through the
/// geometry's `image` field. Both routes must name the same object, and the
/// geometry must parse, or serving would pair a raster with the wrong map.
fn geometry_agreement(
    path: &Path,
    deck_id: &str,
    stamp: &alix::card::DiagramStamp,
) -> anyhow::Result<()> {
    let root = workspace::root_for_deck(path).context("not a workspace member")?;
    let owned = alix::assets::deck_dir(&root, deck_id)?;
    if !owned.join(&stamp.asset).is_file() {
        anyhow::bail!("image `{}` is missing from the deck's assets", stamp.asset);
    }
    // Content addressing is only a guarantee if someone re-hashes: existence
    // and name agreement pass for an object whose bytes were replaced.
    for name in [&stamp.asset, &stamp.geometry] {
        alix::assets::verify_object(&owned.join(name))
            .with_context(|| format!("object `{name}`"))?;
    }
    let bytes = std::fs::read(owned.join(&stamp.geometry))
        .with_context(|| format!("geometry `{}` cannot be read", stamp.geometry))?;
    let geometry: alix::diagram::DiagramGeometry = serde_json::from_slice(&bytes)
        .with_context(|| format!("geometry `{}` does not parse", stamp.geometry))?;
    if geometry.image != stamp.asset {
        anyhow::bail!(
            "the geometry names image `{}` but the stamp says `{}`",
            geometry.image,
            stamp.asset
        );
    }
    Ok(())
}

fn deck_resource_findings(deck: &Deck, report: &mut Report) {
    let managed = workspace::root_for_deck(&deck.path).is_some() && deck.deck_token.is_some();
    if deck.declares_sources() {
        for (label, count) in alix::exam::oversized_topics(deck) {
            report.warn(format!(
                "{}: {count} cards in topic `{label}`; the exam asks {} questions per \
                 topic and a pass credits every card in it, so splitting it examines more \
                 of them",
                deck.path.display(),
                alix::exam_ideas::QUESTIONS_PER_TOPIC
            ));
        }
    }
    for (key, root) in &deck.cite {
        if points_into_assets(root) {
            report.warn(format!(
                "{}: `cite:` root `{key}` points into `assets/` (`{root}`); a frozen deck keeps \
                 its real source, not its asset objects",
                deck.path.display()
            ));
        }
    }
    let mut frozen_assets_valid = true;
    let mut has_live_citations = false;
    if managed {
        let live = deck
            .cards
            .iter()
            .flat_map(|card| &card.citations)
            .filter(|citation| citation.asset.is_none())
            .count();
        if live > 0 {
            report.error(format!(
                "{}: {live} live `at:` citation(s) in an initialized workspace member; initialize or update it to freeze deck-owned excerpts",
                deck.path.display()
            ));
            has_live_citations = true;
        }
        if let Err(error) = alix::assets::validate_member(deck) {
            report.error(format!(
                "{}: frozen source assets are invalid: {error:#}",
                deck.path.display()
            ));
            frozen_assets_valid = false;
        }
    }
    if managed && let Some(root) = alix::workspace::root_for_deck(&deck.path) {
        match alix::assets::unreferenced_objects(deck, &root) {
            Ok(orphans) => {
                for orphan in orphans {
                    report.warn(format!(
                        "{}: frozen object `{orphan}` is no longer referenced by the deck",
                        deck.path.display()
                    ));
                }
            }
            Err(error) => report.warn(format!(
                "{}: cannot check frozen objects: {error:#}",
                deck.path.display()
            )),
        }
    }
    if managed && let Ok(text) = std::fs::read_to_string(&deck.path) {
        for image in alix::parser::image_references(&text) {
            if alix::deck::is_url(&image.source) {
                continue;
            }
            if let Err(error) = alix::assets::validate_image(deck, &image.source) {
                report.error(format!(
                    "{}: image `{}` is not a valid deck-owned asset: {error:#}",
                    deck.path.display(),
                    image.source
                ));
            }
        }
    }
    for card in &deck.cards {
        for image in card.images.iter().chain(&card.images_back) {
            if !image.src.exists() {
                report.warn(format!(
                    "{}: card at line {} references a missing image: {}",
                    deck.subject,
                    card.line,
                    image.src.display()
                ));
            }
        }
    }
    let drifts = if report.drift.cite_locators {
        alix::trace::drifted_cards(deck)
    } else {
        Vec::new()
    };
    for drift in drifts {
        let what = match drift.kind {
            DriftKind::SourceGone => "source file is gone".to_string(),
            DriftKind::Rewritten => "no longer found in the source".to_string(),
            DriftKind::Ambiguous => "occurs more than once, so its lines are unclear".to_string(),
            DriftKind::Moved { start, len } => format!(
                "is intact but now at lines {start}-{}; `--repair-cite-locators` rebases it",
                start + len.saturating_sub(1)
            ),
        };
        report.warn(format!(
            "{}: card at line {}: frozen excerpt {} ({})",
            deck.subject, drift.line, what, drift.at
        ));
    }
    if deck.is_trace() && !deck.cards.is_empty() {
        match Trace::from_deck(deck) {
            Ok(trace) => {
                for issue in trace.lint_locators() {
                    let card = deck.cards.get(issue.checkpoint);
                    if card.is_some_and(|card| !card.citations.is_empty()) {
                        continue;
                    }
                    let line = card.map_or(0, |c| c.line);
                    report.warn(format!(
                        "{}: checkpoint at line {}: {}",
                        deck.subject, line, issue.message
                    ));
                }
            }
            Err(e) => report.warn(format!("{}: {e:#}", deck.subject)),
        }
    }
    let roots = CitationRoots::for_deck(deck);
    // One authored `at:` line serves every card its block produced (a
    // table's rows, a cloze block's holes), so the report is per authored
    // citation. Its identity is its own directive line: a card may carry
    // several `at:` lines, and keying on the card would let a healthy one
    // hide a stale sibling.
    let mut reported = std::collections::HashSet::new();
    for card in &deck.cards {
        for citation in &card.citations {
            if !reported.insert(citation.line) {
                continue;
            }
            if let Err(error) = roots.check(&citation.locator, citation.asset.is_some()) {
                report.error(format!(
                    "{}: card at line {}: `at: {}` {error}",
                    deck.subject, card.line, citation.locator
                ));
                continue;
            }
            if citation.asset.is_some() && !frozen_assets_valid {
                continue;
            }

            let counted_by_the_live_error = has_live_citations && citation.asset.is_none();
            let detail = match roots.inspect_citation(citation) {
                Ok(CitationIntegrity::Current(_)) => None,
                Ok(CitationIntegrity::Unfingerprinted { .. }) => {
                    (!counted_by_the_live_error).then(|| {
                        "has no excerpt fingerprint; review it, then run \
                         `alix doctor --repair-cite-locators`"
                            .to_string()
                    })
                }
                Ok(CitationIntegrity::Relocated { locator, .. }) => Some(format!(
                    "the exact excerpt moved to `{locator}`; run \
                     `alix doctor --repair-cite-locators` to rebase it"
                )),
                Ok(CitationIntegrity::Changed) => {
                    Some("the excerpt changed or disappeared; review it manually".to_string())
                }
                Ok(CitationIntegrity::Ambiguous { locators }) => Some(format!(
                    "the excerpt matches several ranges ({}); review it manually",
                    alix::source::labels(&locators)
                )),
                Err(error) => {
                    report.error(format!(
                        "{}: card at line {}: `at: {}` {error:#}",
                        deck.subject, card.line, citation.locator
                    ));
                    None
                }
            };
            if let Some(detail) = detail {
                report.warn(format!(
                    "{}: card at line {}: `at: {}` {detail}",
                    deck.subject, card.line, citation.locator
                ));
            }
        }
    }
    for prereq in alix::deck::nongating_prerequisites(deck) {
        if prereq.is_trace {
            report.warn(format!(
                "{}: requires trace deck `{}`: this edge doesn't gate its exam; \
                 convert it to a fact deck with sources (`alix deck source add`) to make it \
                 a real prerequisite",
                deck.subject, prereq.requirement
            ));
        } else {
            report.warn(format!(
                "{}: requires ungrounded `{}`: this edge doesn't gate its exam; \
                 give it sources (`alix deck source add`) to make it a real prerequisite",
                deck.subject, prereq.requirement
            ));
        }
    }
    let dir = deck.path.parent();
    let unparseable_prereq = |report: &mut Report, req: &str, path: &Path| {
        if Deck::load(path).is_err() {
            report.warn(format!(
                "{}: requires `{req}` but that deck fails to parse; its errors name the fix",
                deck.subject
            ));
        }
    };
    for req in &deck.requires {
        match alix::deck::classify_require(req) {
            alix::deck::RequiresMode::DeckId => {
                match alix::deck::resolve_dep_by_id(req, dir, dir) {
                    None => report.warn(format!(
                        "{}: requires deck id `{req}` but no deck here carries it \
                         (dangling prerequisite); the prerequisite may have been deleted \
                         or live elsewhere; if you meant a file of that name, write the \
                         `.md` extension (`{req}.md`)",
                        deck.subject
                    )),
                    Some(path) => unparseable_prereq(report, req, &path),
                }
                if let Some(shadow) = alix::deck::resolve_dep(req, dir, dir) {
                    report.warn(format!(
                        "{}: the file {} is named like the required deck id `{req}`; \
                         the id wins, the file is not the prerequisite (write `{req}.md` \
                         to require the file itself)",
                        deck.subject,
                        shadow.display()
                    ));
                }
            }
            alix::deck::RequiresMode::WrongTypeCardId => {
                report.error(format!(
                    "{}: requires `{req}` which is a card id, likely pasted by mistake; \
                     a card is never a prerequisite, name the deck's `deck-<token>` id or \
                     its filename",
                    deck.subject
                ));
            }
            alix::deck::RequiresMode::Filename => match alix::deck::resolve_dep(req, dir, dir) {
                None => {
                    report.warn(format!(
                        "{}: requires `{req}` but no such deck exists here (dangling \
                             prerequisite); a filename edge breaks when the prerequisite is \
                             renamed or deleted (a `deck-<token>` id edge survives renames)",
                        deck.subject
                    ));
                    if req.starts_with("deck-") {
                        report.note(format!(
                            "{}: `requires: {req}` looks like a truncated or malformed \
                                 deck id (an id is `deck-` plus 26 base32 chars); it was read \
                                 as a filename",
                            deck.subject
                        ));
                    }
                }
                Some(path) => unparseable_prereq(report, req, &path),
            },
        }
    }
}

fn lint_message(path: &Path, lint: &alix::parser::Lint) -> String {
    use alix::parser::LintKind;
    let detail = match &lint.kind {
        LintKind::UnknownKey { key } => format!("unknown key `{key}` (ignored)"),
        LintKind::BadValue { key, value } => format!("`{key}` has an invalid value `{value}`"),
        LintKind::EmptyValue { key } => format!("`{key}` has an empty value"),
        LintKind::IndentedH2 => {
            "an indented `##` line is content, not a card front (likely a mistype)".to_string()
        }
        LintKind::NoteContainsBlankAnswer { blank, answer } => format!(
            "the note contains the text of blank {blank}'s answer (`{answer}`); \
             the block's other cards show this note"
        ),
        LintKind::QuestionShowsBlankAnswer { answer, at } => {
            let place = match at {
                alix::parser::AnswerShownAt::Topic => "the card's topic prose".to_string(),
                alix::parser::AnswerShownAt::QuestionLine(line) => {
                    format!("line {line}, outside its blank")
                }
            };
            format!(
                "the hidden text `{answer}` shows in {place}; \
                 the card shows its answer before the reveal"
            )
        }
        LintKind::NoteNamesNoBlank { name } => format!(
            "`{name}:` names no named blank of this block, so the line is \
             shown as the block note"
        ),
        LintKind::UntypableSpan { answer } => format!(
            "the hidden span `{answer}` asks the learner to type a LaTeX \
             command; hide a piece that can be typed, or let it be drawn"
        ),
        LintKind::UnclosedComment => {
            "a `<!--` line that never closes with `-->` stays content".to_string()
        }
        LintKind::UnrecognizedComment => "a deck's `<!-- -->` is alix machinery, and this \
             one is not recognized, so it is ignored; write a directive (`key: value`), a \
             locator, or an invocation (`plain`, `cards`, `choices: single`, \
             `choices: multiple`), and put prose in `description:` or a card"
            .to_string(),
        LintKind::BadgeShape { text } => format!(
            "`{text}` is not one of the five alert badges, so this blockquote is a quote \
             and not a note; write `[!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`, or \
             `[!CAUTION]` alone on the line"
        ),
        LintKind::EmptyNote => "this alert badge opens a note with no body, so the card \
             shows nothing for it"
            .to_string(),
        LintKind::HintContainsAnswer { answer } => {
            format!("hint shows the answer line `{answer}` before the reveal")
        }
        LintKind::TopicWithoutCards => "topic has prose but no card below it; a topic \
             introduces the cards under it"
            .to_string(),
        LintKind::StrayTopicLine => "personal topic line belongs to no card".to_string(),
        LintKind::DuplicateTopicHeading { first_line } => format!(
            "two topics share the heading of line {first_line}; they are separate topics \
             that read the same, so rename one"
        ),
        LintKind::UnclosedFence => "a fence opened here never closes; everything after it \
             (cards included) was swallowed as its content"
            .to_string(),
        LintKind::ImageMalformed => "an image embed here is malformed; write \
             `![alt](file.png)` (or escape a literal `![` as `\\![`)"
            .to_string(),
        LintKind::UndecidedTable => "this table declares no mapping; add \
             `<!-- cards -->` below it to make each row a card, or \
             `<!-- plain -->` to keep it a literal table"
            .to_string(),
        LintKind::ChoiceAnswerMixed => {
            "task-list choices are mixed with other answer content; treating the card as plain"
                .to_string()
        }
        LintKind::ChoiceNeedsBothSides => {
            "a checkbox card needs one checked answer and at least one unchecked distractor"
                .to_string()
        }
        LintKind::DuplicateChoiceOption => {
            "a checkbox option repeats earlier option text; keeping the first".to_string()
        }
        LintKind::ChoiceMultiCorrectUnsupported => {
            "multiple checked answers are not supported yet; treating the card as plain".to_string()
        }
        LintKind::ChoiceNoteNamesPosition => {
            "the note identifies an option by number, letter, or position, but choices are \
             shuffled; name the option's claim or mistaken premise instead"
                .to_string()
        }
    };
    format!("{}: line {}: {detail}", path.display(), lint.line)
}

fn sidecar_findings(dir: &Path, report: &mut Report) {
    let paths = alix::workspace::listing_with_sidecars(dir).unwrap_or_default();
    let mut entries = Vec::new();
    for path in &paths {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        entries.push(alix::FileEntry {
            name: name.to_string(),
            deck_id: alix::parser::deck_identity(&text).ok().flatten(),
            personal_for: alix::parser::personal_parent(&text).ok().flatten(),
            card_ids: file_card_ids(name, &text),
        });
    }

    for finding in alix::classify(&entries).1 {
        report.warn(match finding {
            alix::Finding::ParentMissing { file } => {
                format!("{file}: names a deck that is not in this folder")
            }
            alix::Finding::ParentMismatch {
                file,
                named,
                neighbour,
            } => format!(
                "{file}: `{key}: {named}` but the deck it sits beside is {neighbour}",
                key = alix::parser::PERSONAL_PARENT_KEY
            ),
            alix::Finding::DuplicateCardId {
                deck,
                sidecar,
                card,
            } => format!("{sidecar}: card `{card}` is already in {deck}; one schedule, two cards"),
            alix::Finding::SuffixMissing { file } => {
                format!(
                    "{file}: carries `{key}:` but is not named `<deck>.local.md`",
                    key = alix::parser::PERSONAL_PARENT_KEY
                )
            }
        });
    }

    for path in paths.iter().filter(|path| {
        path.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(alix::workspace::is_sidecar_name)
    }) {
        unbadged_note_findings(path, report);
        orphan_note_findings(path, report);
    }
}

fn file_card_ids(name: &str, text: &str) -> Vec<String> {
    let text = alix::parser::without_notes(text);
    let cards = if alix::workspace::is_sidecar_name(name) {
        alix::parser::parse_sidecar(name, &text)
            .map(|parsed| parsed.cards.into_iter().map(|parsed| parsed.card).collect())
    } else {
        alix::parser::parse_str(name, &text)
    };
    cards
        .unwrap_or_default()
        .iter()
        .filter_map(alix::card::Card::id)
        .collect()
}

fn unbadged_note_findings(sidecar: &Path, report: &mut Report) {
    let Ok(text) = std::fs::read_to_string(sidecar) else {
        return;
    };
    for unbadged in alix::parser::unbadged_notes(&text) {
        report.warn(format!(
            "{}:{}: the note for `{}` opens with no badge line (`> [!NOTE]`), so it is not read",
            sidecar.display(),
            unbadged.line,
            unbadged.card
        ));
    }
}

fn orphan_note_findings(sidecar: &Path, report: &mut Report) {
    let deck_path = sidecar.with_file_name(
        sidecar
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(alix::workspace::LOCAL_SIDECAR_SUFFIX))
            .map(|stem| format!("{stem}.md"))
            .unwrap_or_default(),
    );
    let Ok(deck) = Deck::load(&deck_path) else {
        return;
    };
    let personal = alix::personal::read(&deck_path, &deck.subject);
    for warning in &personal.warnings {
        report.error(warning.clone());
    }
    let bound = alix::assemble::bind_personal(
        personal.cards.clone(),
        &std::sync::Arc::from(deck.subject.as_str()),
        &std::sync::Arc::from(deck.deck_token.as_deref().unwrap_or_default()),
        &deck.topic_ids(),
        &deck.topic_contexts(),
    );
    for warning in bound.warnings {
        report.warn(format!("{}:{warning}", sidecar.display()));
    }
    let deck_blocks: Vec<alix::DeckCard> = deck
        .cards
        .iter()
        .filter_map(|card| {
            Some(alix::DeckCard {
                id: card.id()?,
                notes: Vec::new(),
            })
        })
        .collect();
    let (_, orphans) = alix::merge(&deck_blocks, &personal.blocks());
    for orphan in orphans {
        report.warn(format!(
            "{}: a note addresses `{}`, which is in neither the deck nor this file",
            sidecar.display(),
            orphan.card
        ));
    }
}

const SOURCES_LINKED: &str = "the exam refuses it";

struct OwnedRoot {
    name: &'static str,
    linked: &'static str,
    orphan: &'static str,
    owner_reports_links: bool,
}

const OWNED_ROOTS: [OwnedRoot; 2] = [
    OwnedRoot {
        name: alix::assets::ROOT,
        linked: "share and sync refuse it",
        orphan: "; share and sync leave it out",
        owner_reports_links: false,
    },
    OwnedRoot {
        name: alix::sources::ROOT,
        linked: SOURCES_LINKED,
        orphan: "; no exam reads it",
        owner_reports_links: true,
    },
];

fn audit_owned_roots(dir: &Path, known_deck_ids: Option<&HashSet<String>>, report: &mut Report) {
    for root in &OWNED_ROOTS {
        audit_owned_root(dir, root, known_deck_ids, report);
    }
}

fn audit_owned_root(
    dir: &Path,
    root: &OwnedRoot,
    known_deck_ids: Option<&HashSet<String>>,
    report: &mut Report,
) {
    let folder = dir.join(root.name);
    if std::fs::symlink_metadata(&folder).is_ok_and(|metadata| metadata.is_symlink()) {
        report.linked_folder(&folder, root.linked);
        return;
    }
    let entries = match std::fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            report.error(format!("cannot read {}: {error}", folder.display()));
            return;
        }
    };
    for entry in entries {
        let (name, kind) = match entry.and_then(|entry| Ok((entry.file_name(), entry.file_type()?)))
        {
            Ok(found) => found,
            Err(error) => {
                report.error(format!("cannot read {}: {error}", folder.display()));
                continue;
            }
        };
        let name = name.to_string_lossy().into_owned();
        let owned = known_deck_ids.map(|ids| ids.contains(&name));
        if kind.is_symlink() && root.owner_reports_links {
            report.linked_folder(&folder.join(&name), root.linked);
        } else if kind.is_symlink() {
            report.error(format!(
                "{}/{name} is a link; {}: replace it with what it points to, or remove it",
                root.name, root.linked
            ));
        } else if kind.is_dir() && owned == Some(false) {
            report.warn(format!(
                "{}/{name} belongs to no deck in {}{}",
                root.name,
                dir.display(),
                root.orphan
            ));
        }
    }
}

fn workspace_findings(dir: &Path, drift: DriftChecks, exam: Option<&ExamConfig>) -> Report {
    let mut report = Report::new(drift);
    for root in alix::workspace::roots_under(dir) {
        let nested = findings_in(&root, drift, exam);
        report.errors.extend(nested.errors);
        report.warnings.extend(nested.warnings);
        report.notes.extend(nested.notes);
    }
    report
}

fn workspace_manifest_findings(dir: &Path, report: &mut Report) {
    let manifest = dir.join(alix::workspace::MANIFEST);
    if let Some(error) = alix::workspace::manifest_parse_error(dir) {
        report.error(format!("{}: {error}", manifest.display()));
        return;
    }
    for finding in alix::workspace::manifest_findings(dir) {
        let message = format!("{}: {finding}", manifest.display());
        if finding.is_error() {
            report.error(message);
        } else {
            report.warn(message);
        }
    }
    for violation in alix::cite::manifest_violations(dir) {
        report.error(format!("{}: {violation}", manifest.display()));
    }
}

fn findings_in(dir: &Path, drift: DriftChecks, exam: Option<&ExamConfig>) -> Report {
    let mut report = Report {
        exam: exam.cloned().unwrap_or_default(),
        skip_source_findings: exam.is_none(),
        ..Report::new(drift)
    };
    workspace_manifest_findings(dir, &mut report);
    if alix::workspace::has_manifest(dir)
        && alix::workspace::manifest_parse_error(dir).is_none()
        && let Err(error) = alix::workspace::Workspace::load(dir)
    {
        report.error(format!("{error}"));
    }
    for path in alix::workspace::misplaced_deck_files(dir).unwrap_or_default() {
        report.warn(format!(
            "{}: workspace decks belong in {}; this file is not discovered",
            path.display(),
            dir.join(alix::workspace::DECKS).display()
        ));
    }
    for path in alix::workspace::stray_member_entries(dir).unwrap_or_default() {
        report.warn(format!(
            "{}: not a deck; keep only decks in {}",
            path.display(),
            dir.join(alix::workspace::DECKS).display()
        ));
    }
    let found = alix::workspace::classify_deck_files(dir).unwrap_or_default();
    let (deck_files, uninitialized) = (found.initialized, found.uninitialized);
    for path in &deck_files {
        deck_findings(path, &mut report);
    }
    for path in uninitialized {
        deck_findings(&path, &mut report);
    }

    sidecar_findings(dir, &mut report);

    let map = alix::dedup::scan_dir(dir);
    for (kept, excluded, token) in &map.excluded_decks {
        report.warn(format!(
            "duplicate deck token `{token}`: {} is excluded (kept {}); delete the `id:` line in the copy",
            excluded.display(),
            kept.display()
        ));
    }
    for dupe in &map.card_dupes {
        let losers: Vec<String> = dupe
            .losers
            .iter()
            .map(|(p, l)| format!("{}:{}", p.display(), l))
            .collect();
        report.warn(format!(
            "duplicate card token `{}`: {}:{} keeps the progress; also at {}",
            dupe.base,
            dupe.keeper.0.display(),
            dupe.keeper.1,
            losers.join(", ")
        ));
    }
    for dupe in &map.topic_dupes {
        report.error(dupe.to_string());
    }

    let store_path = alix::workspace::root_store_path(dir);
    let mut known_deck_ids = HashSet::new();
    for path in &deck_files {
        if let Ok(deck) = Deck::load(path)
            && let Some(deck_id) = deck.deck_token
        {
            known_deck_ids.insert(deck_id);
        }
    }
    if alix::workspace::is_workspace(dir) {
        let owners = match alix::workspace::folder_owners(dir) {
            Ok(owners) => Some(owners),
            Err(error) => {
                report.warn(format!(
                    "cannot tell which decks in {} own their folders: {error}",
                    dir.display()
                ));
                None
            }
        };
        audit_owned_roots(dir, owners.as_ref(), &mut report);
    }
    match alix::state::open_aggregate_store(&store_path) {
        Ok(store) => {
            let mut known_cards: HashSet<String> = HashSet::new();
            let mut known_topics: HashMap<String, HashSet<String>> = HashMap::new();
            let mut any_fresh = false;
            for path in &deck_files {
                if let Ok(deck) = Deck::load(path) {
                    if let Some(deck_id) = &deck.deck_token {
                        known_topics
                            .entry(deck_id.clone())
                            .or_default()
                            .extend(deck.topic_ids().into_iter().flatten());
                    }
                    for card in &deck.cards {
                        if let Some(id) = card.id() {
                            if store.get(&id).is_none() {
                                any_fresh = true;
                            }
                            known_cards.insert(id);
                        }
                    }
                    known_cards.extend(alix::personal::card_ids(&deck));
                    known_cards.extend(deck.dormant_base_ids());
                    known_cards.extend(deck.ignored_ids());
                }
            }
            let orphans = store.orphans(&known_cards, &known_deck_ids, &known_topics);
            for key in &orphans.cards {
                report.warn(format!(
                    "orphaned store key (card) `{key}` matches no card in {}",
                    dir.display()
                ));
            }
            for key in &orphans.decks {
                report.warn(format!(
                    "orphaned store key (deck) `{key}` matches no deck in {}",
                    dir.display()
                ));
            }
            for (deck_id, topic_id) in &orphans.topics {
                report.warn(format!(
                    "orphaned store key (topic) `{topic_id}` matches no topic in {deck_id}"
                ));
            }
            if !orphans.cards.is_empty() && any_fresh {
                report.warn(
                    "orphaned card progress exists and fresh tokens were minted: a card may have \
                 lost its `<!-- id: -->` comment (e.g. a formatter stripped it) and been \
                 re-stamped, orphaning its old progress; the old progress stays until you run \
                 `alix reset --orphans`"
                        .to_string(),
                );
            }
        }
        Err(error) => report.error(format!("user files: {error}")),
    }
    if let Err(error) = alix::augment::AugmentCache::open_for_workspace(dir) {
        report.error(format!("workspace augmentation: {error}"));
    }
    let user_files = alix::state::UserFiles::new(&store_path);
    let workspace_files = alix::workspace::WorkspaceFiles::new(dir);
    for (kind, data_dir) in [
        ("progress", user_files.progress()),
        ("augmentation", workspace_files.augment()),
    ] {
        for entry in std::fs::read_dir(data_dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            if !path.is_file()
                || path.extension().is_none_or(|extension| extension != "json")
                || alix::workspace::is_private_name(name)
                || alix::workspace::is_conflict_name(name)
            {
                continue;
            }
            let Some(deck_id) = alix::state::deck_id_from_document(&path) else {
                report.warn(format!("unrecognized {kind} document {}", path.display()));
                continue;
            };
            let document_error = match kind {
                "progress" => alix::store::Store::open_deck(&path, deck_id, "")
                    .err()
                    .map(|error| error.to_string()),
                _ => alix::augment::AugmentCache::open_deck(&path, deck_id)
                    .err()
                    .map(|error| error.to_string()),
            };
            if let Some(error) = document_error {
                report.error(format!("{kind} document: {error}"));
                continue;
            }
            if !known_deck_ids.contains(deck_id) {
                report.warn(format!(
                    "orphaned {kind} document {} belongs to no deck in {}",
                    path.display(),
                    dir.display()
                ));
            }
        }
    }
    for conflict in alix::store::sync_conflicts(&store_path) {
        report.warn(format!(
            "synchronization conflict needs deliberate recovery: {}",
            conflict.display()
        ));
    }
    for conflict in alix::augment::sync_conflicts(dir) {
        report.warn(format!(
            "synchronization conflict needs deliberate recovery: {}",
            conflict.display()
        ));
    }
    report
}

fn check(decks: Vec<PathBuf>, drift: DriftChecks, exam: ExamConfig) -> Result<()> {
    let report = check_report(decks, drift, exam);
    if report.render() {
        bail!("{} error(s) found", report.errors.len());
    }
    Ok(())
}

fn check_report(decks: Vec<PathBuf>, drift: DriftChecks, exam: ExamConfig) -> Report {
    let mut report = Report {
        exam,
        ..Report::new(drift)
    };
    let mut manifests_reported = std::collections::HashSet::new();
    let mut inherited_settings: HashMap<PathBuf, alix::deck::DeckSettings> = HashMap::new();
    for path in &decks {
        // Deck::load would error on a directory, so a workspace target is
        // handled separately here.
        if path.is_dir() && alix::workspace::has_manifest(path) {
            if manifests_reported.insert(std::path::absolute(path).unwrap_or_else(|_| path.clone()))
            {
                workspace_manifest_findings(path, &mut report);
            }
            if let Ok(Some(rel)) = alix::workspace::manifest_icon(path)
                && !path.join(&rel).is_file()
            {
                report.warn(format!(
                    "{}: `icon = \"{rel}\"` points at a missing file",
                    path.display()
                ));
            }
            for complaint in alix::config::local_review_lint(path) {
                report.warn(format!("{}: {complaint}", path.display()));
            }
            continue;
        }
        if let Some(workspace) = alix::workspace::root_for_deck(path)
            && manifests_reported.insert(workspace.clone())
        {
            workspace_manifest_findings(&workspace, &mut report);
        }
        if let Ok(deck) = Deck::load(path) {
            println!("{}: {} cards", deck.subject, deck.cards.len());
            if std::fs::read_to_string(path).is_ok_and(|text| {
                matches!(alix::parser::normalize(&text), std::borrow::Cow::Owned(_))
            }) {
                report.warn(format!(
                    "{}: not in canonical bytes; run `alix doctor <dir-or-deck> --normalize`",
                    path.display()
                ));
            }
            let workspace = alix::workspace::root_for_deck(path);
            let inherited = workspace
                .as_ref()
                .map(|root| {
                    inherited_settings
                        .entry(root.clone())
                        .or_insert_with(|| {
                            alix::workspace::Workspace::load(root)
                                .map(|loaded| loaded.settings)
                                .unwrap_or_default()
                        })
                        .clone()
                })
                .unwrap_or_default();
            let either = |own: Option<String>, from_workspace: Option<String>| {
                own.or(from_workspace.map(|value| format!("{value} (workspace)")))
            };
            let (s, d) = (&deck.settings, &inherited);
            let settings: Vec<String> = [
                either(
                    s.reveal.map(|r| format!("reveal: {}", val_name(r))),
                    d.reveal.map(|r| format!("reveal: {}", val_name(r))),
                ),
                either(
                    s.order.map(|o| format!("review: {}", val_name(o))),
                    d.order.map(|o| format!("review: {}", val_name(o))),
                ),
                either(
                    s.exam_strictness
                        .map(|v| format!("strictness: {}", val_name(v))),
                    d.exam_strictness
                        .map(|v| format!("strictness: {}", val_name(v))),
                ),
            ]
            .into_iter()
            .flatten()
            .collect();
            if !settings.is_empty() {
                println!("  settings: {}", settings.join(", "));
            }
            if !deck.requires.is_empty() {
                println!("  requires: {}", deck.requires.join(", "));
            }
            let manifest_roots = workspace
                .as_deref()
                .and_then(|root| alix::workspace::manifest_cite(root).ok())
                .unwrap_or_default();
            let roots: Vec<String> = deck
                .cite
                .iter()
                .map(|(key, root)| format!("{key}: {root}"))
                .chain(
                    manifest_roots
                        .iter()
                        .map(|(key, root)| format!("{key}: {root} (workspace)")),
                )
                .collect();
            if !roots.is_empty() {
                println!("  cite:     {}", roots.join(", "));
            }
            if let Some(desc) = &deck.trace {
                println!("  trace:    {desc}");
            }
        }
        deck_findings(path, &mut report);
    }
    report
}

/// The parsed `position:` token's byte offset in a directive line: outside
/// quoted values (a hidden answer may look exactly like the token) and
/// bounded so `position:1` never matches inside `position:13`.
fn anchor_token_offset(line: &str, token: &str) -> Option<usize> {
    let mut in_quote = false;
    let mut escaped = false;
    for (at, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quote => escaped = true,
            '"' => in_quote = !in_quote,
            _ if in_quote => {}
            _ => {
                if line[at..].starts_with(token)
                    && (at == 0 || line[..at].ends_with(char::is_whitespace))
                    && !line[at + token.len()..].starts_with(|c: char| c.is_ascii_digit())
                {
                    return Some(at);
                }
            }
        }
    }
    None
}

fn repair_positions(paths: &[PathBuf]) -> Result<()> {
    for path in paths {
        let deck = Deck::load(path)?;
        let mut edits: Vec<(usize, u32, u32)> = Vec::new();
        let mut seen = HashSet::new();
        for card in &deck.cards {
            for region in &card.span_regions {
                if let (Some(minted), Some(bound)) = (region.minted_position, region.bound_position)
                    && minted != bound
                    && seen.insert(region.line)
                {
                    edits.push((region.line, minted, bound));
                }
            }
        }
        if edits.is_empty() {
            continue;
        }
        let text = std::fs::read_to_string(path)?;
        let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
        for (line, minted, bound) in &edits {
            let Some(raw) = lines.get_mut(line - 1) else {
                bail!("{}:{line} disappeared while repairing", path.display());
            };
            let old_token = format!("position:{minted}");
            let Some(at) = anchor_token_offset(raw, &old_token) else {
                bail!(
                    "{}:{line} lost `{old_token}` while repairing",
                    path.display()
                );
            };
            raw.replace_range(at..at + old_token.len(), &format!("position:{bound}"));
            println!(
                "rebased {}:{line} position:{minted} -> position:{bound}",
                path.display()
            );
        }
        let repaired: String = lines.concat();
        alix::parser::parse(
            path.file_stem().and_then(|s| s.to_str()).unwrap_or("deck"),
            &repaired,
        )
        .with_context(|| format!("{}: the repair would not parse", path.display()))?;
        alix::deck::write_deck_text(path, &repaired)?;
    }
    Ok(())
}

fn normalize_decks(paths: &[PathBuf]) -> Result<()> {
    for path in paths {
        let text = std::fs::read_to_string(path)?;
        let std::borrow::Cow::Owned(normalized) = alix::parser::normalize(&text) else {
            continue;
        };
        alix::parser::parse(
            path.file_stem().and_then(|s| s.to_str()).unwrap_or("deck"),
            &normalized,
        )
        .with_context(|| format!("{}: the normalized deck would not parse", path.display()))?;
        alix::deck::write_deck_text(path, &normalized)?;
        println!("normalized {}", path.display());
    }
    Ok(())
}

fn repair_frontmatter_order(paths: &[PathBuf]) -> Result<()> {
    use alix::parser::Reorder;
    for path in paths {
        let text = std::fs::read_to_string(path)?;
        match alix::parser::reorder_frontmatter(&text) {
            Reorder::Unchanged => {}
            Reorder::Reordered(repaired) => {
                alix::parser::parse(
                    path.file_stem().and_then(|s| s.to_str()).unwrap_or("deck"),
                    &repaired,
                )
                .with_context(|| format!("{}: the repair would not parse", path.display()))?;
                alix::deck::write_deck_text(path, &repaired)?;
                println!("reordered frontmatter in {}", path.display());
            }
            Reorder::Skipped(reason) => {
                eprintln!(
                    "warning: {}: frontmatter left as-is: {reason}",
                    path.display()
                );
            }
        }
    }
    Ok(())
}

fn repair_comment_order(paths: &[PathBuf]) -> Result<()> {
    use alix::parser::Reorder;
    for path in paths {
        let text = std::fs::read_to_string(path)?;
        match alix::parser::reorder_card_comments(&text) {
            Reorder::Unchanged => {}
            Reorder::Reordered(repaired) => {
                alix::parser::parse(
                    path.file_stem().and_then(|s| s.to_str()).unwrap_or("deck"),
                    &repaired,
                )
                .with_context(|| format!("{}: the repair would not parse", path.display()))?;
                alix::deck::write_deck_text(path, &repaired)?;
                println!("reordered comment machinery in {}", path.display());
            }
            Reorder::Skipped(reason) => {
                eprintln!("warning: {}: comments left as-is: {reason}", path.display());
            }
        }
    }
    Ok(())
}

fn repair_diagrams(paths: &[PathBuf]) -> Result<()> {
    for path in paths {
        let (removed, report) = alix::assets::repair_diagrams(path)?;
        if removed > 0 {
            println!(
                "removed {removed} orphan diagram stamp(s) from {}",
                path.display()
            );
        }
        if report.diagrams > 0 {
            println!(
                "re-froze {} diagram(s) in {}",
                report.diagrams,
                path.display()
            );
        }
        for warning in &report.diagram_warnings {
            eprintln!("warning: {}: {warning}", path.display());
        }
    }
    Ok(())
}

fn repair_cite_locators(paths: &[PathBuf]) -> Result<()> {
    let mut unresolved = 0;
    for path in paths {
        let deck = Deck::load(path)?;
        let roots = CitationRoots::for_deck(&deck);
        let mut rewrites = Vec::new();
        let mut changed = false;
        // A frozen citation's fingerprint verifies the asset, not the source, so
        // `inspect_citation` cannot see that its `at:` range moved. Rebasing the
        // address while the evidence stays byte-identical is the one repair that
        // adds no claim: ADR 0026 forbids rewriting the frozen fingerprint, not
        // correcting the provenance lines.
        let moved: HashMap<usize, (usize, usize)> = alix::trace::drifted_cards(&deck)
            .into_iter()
            .filter_map(|drift| match drift.kind {
                DriftKind::Moved { start, len } => Some((drift.at_line, (start, len))),
                _ => None,
            })
            .collect();
        for card in &deck.cards {
            for citation in &card.citations {
                if let Some((start, len)) = moved.get(&citation.line)
                    && let Some(at) = alix::source::relocated(&citation.locator, *start, *len)
                {
                    println!(
                        "rebased {}:{} `{}` -> `{at}`",
                        path.display(),
                        citation.line,
                        citation.locator
                    );
                    changed = true;
                    rewrites.push(AtRewrite {
                        at,
                        fingerprint: citation.fingerprint,
                        asset: citation.asset.clone(),
                        line: citation.line,
                    });
                    continue;
                }
                let (at, fingerprint) = match roots.inspect_citation(citation)? {
                    CitationIntegrity::Current(_) => {
                        (citation.locator.clone(), citation.fingerprint)
                    }
                    CitationIntegrity::Unfingerprinted { fingerprint, .. } => {
                        println!(
                            "stamped {}:{} `{}`",
                            path.display(),
                            citation.line,
                            citation.locator
                        );
                        changed = true;
                        (citation.locator.clone(), Some(fingerprint))
                    }
                    CitationIntegrity::Relocated { locator, .. } => {
                        println!(
                            "rebased {}:{} `{}` -> `{locator}`",
                            path.display(),
                            citation.line,
                            citation.locator
                        );
                        changed = true;
                        (locator, citation.fingerprint)
                    }
                    CitationIntegrity::Changed => {
                        eprintln!(
                            "warning: {}:{} `{}` changed or disappeared; not repaired",
                            path.display(),
                            citation.line,
                            citation.locator
                        );
                        unresolved += 1;
                        (citation.locator.clone(), citation.fingerprint)
                    }
                    CitationIntegrity::Ambiguous { locators } => {
                        eprintln!(
                            "warning: {}:{} `{}` matches several ranges ({}); not repaired",
                            path.display(),
                            citation.line,
                            citation.locator,
                            alix::source::labels(&locators)
                        );
                        unresolved += 1;
                        (citation.locator.clone(), citation.fingerprint)
                    }
                };
                rewrites.push(AtRewrite {
                    at,
                    fingerprint,
                    asset: citation.asset.clone(),
                    line: citation.line,
                });
            }
        }
        if changed {
            alix::deck::set_source_citations(path, &rewrites)?;
        }
    }
    if unresolved > 0 {
        bail!("{unresolved} source citation(s) need manual review");
    }
    Ok(())
}

fn repair_sources(paths: &[PathBuf], keep_results: bool, exam: &ExamConfig) -> Result<()> {
    for path in paths {
        let Some(root) = workspace::root_for_deck(path) else {
            continue;
        };
        let Ok(Some(deck_id)) = alix::parser::read_deck_identity(path) else {
            continue;
        };
        if !workspace::WorkspaceFiles::new(&root)
            .sources_for(&deck_id)
            .exists()
        {
            continue;
        }
        let exam = exam.clone().for_workspace(&root);
        let report = alix::sources::commands::repair(path, keep_results, &exam)
            .with_context(|| format!("cannot repair the sources of {}", path.display()))?;
        let at = path.display();
        for (id, source) in &report.refrozen {
            println!("{at}: refroze {source} as {id}");
        }
        for (source, entry) in &report.kept_ranges {
            println!("{at}: kept range, review it: {source} {entry}");
        }
        for source in &report.missing {
            eprintln!("warning: {at}: source `{source}` is missing on this machine; kept");
        }
        for (source, reason) in &report.skipped {
            eprintln!("warning: {at}: source `{source}` was not refrozen: {reason}");
        }
        for name in &report.collected {
            println!("{at}: deleted unused copy {name}");
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct Repairs {
    normalize: bool,
    cite_locators: bool,
    sources: bool,
    keep_results: bool,
    positions: bool,
    diagrams: bool,
    frontmatter_order: bool,
    comment_order: bool,
}

impl Repairs {
    fn of(args: &DoctorArgs) -> Self {
        Self {
            normalize: args.normalize,
            cite_locators: args.repair_cite_locators,
            sources: args.repair_sources,
            keep_results: args.keep_results,
            positions: args.repair_positions,
            diagrams: args.repair_diagrams,
            frontmatter_order: args.repair_frontmatter_order,
            comment_order: args.repair_comment_order,
        }
    }

    fn any(self) -> bool {
        self.normalize
            || self.cite_locators
            || self.sources
            || self.positions
            || self.diagrams
            || self.frontmatter_order
            || self.comment_order
    }

    fn run(self, paths: &[PathBuf], exam: Option<&ExamConfig>) -> Result<()> {
        if self.normalize {
            normalize_decks(paths)?;
        }
        if self.cite_locators {
            repair_cite_locators(paths)?;
        }
        if let Some(exam) = exam.filter(|_| self.sources) {
            repair_sources(paths, self.keep_results, exam)?;
        }
        if self.positions {
            repair_positions(paths)?;
        }
        if self.diagrams {
            repair_diagrams(paths)?;
        }
        if self.frontmatter_order {
            repair_frontmatter_order(paths)?;
        }
        if self.comment_order {
            repair_comment_order(paths)?;
        }
        Ok(())
    }
}

fn repair_after_explicit_path(path: Option<&Path>) -> bool {
    path.is_none_or(|path| !workspace::is_workspace(path))
}

pub(crate) fn profile_folder_errors(profiles_dir: &Path) -> Result<Vec<String>> {
    let (profiles, mut errors) = crate::profile::profile_folders_for_diagnosis_in(profiles_dir)?;
    errors.extend(
        alix::config::profile_folder_conflicts(&profiles)?
            .into_iter()
            .map(|conflict| {
                format!(
                    "profiles `{}` and `{}` serve overlapping decks roots `{}` and `{}`",
                    conflict.first.name,
                    conflict.second.name,
                    conflict.first.folder.display(),
                    conflict.second.folder.display()
                )
            }),
    );

    let mut roots: HashMap<String, Vec<&alix::config::ProfileFolder>> = HashMap::new();
    for profile in &profiles {
        match alix::sync::read_root_id(&profile.folder) {
            Ok(Some(root_id)) => roots.entry(root_id).or_default().push(profile),
            Ok(None) => {}
            Err(error) => errors.push(format!(
                "profile `{}` has an invalid sync root identity: {}",
                profile.name, error.message
            )),
        }
        for path in nested_sync_root_files(&profile.folder)? {
            let relative = path.strip_prefix(&profile.folder).unwrap_or(&path);
            errors.push(format!(
                "profile `{}` contains nested sync root identity `{}`",
                profile.name,
                relative.display()
            ));
        }
    }
    let mut roots: Vec<_> = roots.into_iter().collect();
    roots.sort_by(|a, b| a.0.cmp(&b.0));
    for (root_id, profiles) in roots {
        for first in 0..profiles.len() {
            for second in first + 1..profiles.len() {
                errors.push(format!(
                    "profiles `{}` and `{}` carry duplicate sync root id `{root_id}`",
                    profiles[first].name, profiles[second].name
                ));
            }
        }
    }
    Ok(errors)
}

fn nested_sync_root_files(root: &Path) -> Result<Vec<PathBuf>> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => {
                return Err(error).with_context(|| format!("cannot read {}", dir.display()));
            }
        };
        let mut entries: Vec<_> = entries.collect::<Result<_, _>>()?;
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let file_type = entry.file_type()?;
            if file_type.is_symlink() {
                continue;
            }
            let path = entry.path();
            if file_type.is_dir() {
                walk(root, &path, out)?;
            } else if file_type.is_file()
                && path.file_name().is_some_and(|name| name == "sync.toml")
                && path
                    .parent()
                    .and_then(Path::file_name)
                    .is_some_and(|name| name == ".alix")
                && path != root.join(".alix/sync.toml")
            {
                out.push(path);
            }
        }
        Ok(())
    }

    let mut files = Vec::new();
    walk(root, root, &mut files)?;
    files.sort();
    Ok(files)
}

// Exits non-zero only on a hard fail; a missing optional binary (a warn)
// never breaks a script.
fn is_loadable_decks_root(root: &Path) -> bool {
    root.is_absolute()
        && !root
            .components()
            .any(|component| component == std::path::Component::ParentDir)
        && !alix::workspace::has_manifest(root)
}

const PROFILE_DOES_NOT_LOAD: &str = "the profile does not load";

pub(crate) fn doctor_cmd(
    args: DoctorArgs,
    selection: Option<&alix::config::ProfileSelection>,
    settings_error: Option<&str>,
) -> Result<()> {
    use alix::doctor::{self, Status};
    let repair_after_explicit_path = repair_after_explicit_path(args.dir.as_deref());
    let repairs = Repairs::of(&args);
    let drift = DriftChecks {
        cite_locators: args.warn_on_cite_locator_drift,
        sources: args.warn_on_source_drift,
    };
    let default_config = alix::config::Config::default();
    let settings = match settings_error {
        Some(_) => None,
        None => Some(selection.map_or(&default_config, |selection| &selection.config)),
    };
    if let Some(path) = &args.dir {
        let config = settings.context(PROFILE_DOES_NOT_LOAD)?;
        if path.is_file() {
            repairs.run(std::slice::from_ref(path), Some(&config.exam))?;
            return check(vec![path.clone()], drift, config.exam.clone());
        }
        if alix::workspace::is_workspace(path) {
            if repairs.any() {
                repairs.run(
                    &alix::workspace::diagnosable_deck_files(path),
                    Some(&config.exam),
                )?;
            }
            check(vec![path.clone()], drift, config.exam.clone())?;
        }
    }
    let mut findings = vec![doctor::config_finding(settings_error)];
    let instance = selection
        .map(|selection| selection.name.as_str())
        .context("cannot determine the profile name")?;
    findings.push(doctor::check_log(alix::log::log_path(instance)));
    let (decks_root, store_path) = match &args.dir {
        Some(path) => (path.clone(), workspace::root_store_path(path)),
        None => {
            let dir = selection
                .map(|selection| selection.decks_root.clone())
                .context("cannot determine the decks root")?;
            let store = workspace::root_store_path(&dir);
            (dir, store)
        }
    };
    let root_loads = args.dir.is_some() || is_loadable_decks_root(&decks_root);
    if root_loads && repairs.any() && repair_after_explicit_path {
        repairs.run(
            &alix::workspace::diagnosable_deck_files(&decks_root),
            settings.map(|config| &config.exam),
        )?;
    }
    if root_loads && args.remove_backup_files {
        let baks = doctor::backup_files(&decks_root);
        if baks.is_empty() {
            println!("No backup files under {}.", decks_root.display());
        } else {
            println!("{} backup file(s):", baks.len());
            for bak in &baks {
                println!("  {}", bak.display());
            }
            if crate::common::confirm(
                "Delete them? `alix deck restore` will then have nothing to swap in.",
                args.yes,
            )? {
                for bak in &baks {
                    std::fs::remove_file(bak)
                        .with_context(|| format!("cannot remove {}", bak.display()))?;
                }
                println!("Deleted {} backup file(s).", baks.len());
            } else {
                println!("Kept them.");
            }
        }
    }
    if root_loads {
        findings.push(doctor::check_store(store_path));
        findings.push(doctor::check_decks(&decks_root));
        if let Some(finding) = doctor::check_backups(&decks_root) {
            findings.push(finding);
        }
        if settings.is_none() {
            findings.push(doctor::skipped("sources", PROFILE_DOES_NOT_LOAD));
        }
    } else {
        findings.push(doctor::skipped("decks", "the decks root does not load"));
    }
    findings.push(match settings {
        Some(config) => doctor::check_binary(
            "backend",
            &config.ask.command,
            "the AI features (tutor, exam, generate)",
            "install it and log in — or switch `[ask] backend` in the config",
        ),
        None => doctor::skipped("backend", PROFILE_DOES_NOT_LOAD),
    });
    findings.push(doctor::check_binary(
        "share",
        "wormhole",
        "sharing (`alix share`/`receive`)",
        "install magic-wormhole (e.g. `pipx install magic-wormhole`, or your package manager)",
    ));
    findings.push(doctor::check_binary(
        "diagrams",
        alix::diagram::COMMAND,
        "rendering mermaid diagrams into decks",
        alix::diagram::REMEDY,
    ));
    let mut failed = false;
    for f in &findings {
        let glyph = match f.status {
            Status::Ok => "✓",
            Status::Warn => "!",
            Status::Fail => {
                failed = true;
                "✗"
            }
        };
        println!("{glyph} {:<8} {}", f.name, f.detail);
        if let Some(remedy) = &f.remedy {
            println!("  ↳ {remedy}");
        }
    }
    if args.dir.is_none() {
        let mut report = Report::default();
        for error in profile_folder_errors(&crate::profile::profiles_dir()?)? {
            if settings_error.map(str::trim) != Some(error.trim()) {
                report.error(error);
            }
        }
        if report.render() {
            failed = true;
        }
    }
    // A standalone deck-file target returned above and skips this: it stays
    // dedup-blind by design.
    if root_loads
        && workspace_findings(&decks_root, drift, settings.map(|config| &config.exam)).render()
    {
        failed = true;
    }
    if args.backends || args.all_backends {
        println!();
        match settings {
            Some(config) => alix::backend::health::check(&config.ask, args.all_backends)?,
            None => println!("! backends skipped: {PROFILE_DOES_NOT_LOAD}"),
        }
    }
    // Probe outcomes never flip the exit code: they're a spot check on the
    // model, not a broken setup. Only an infrastructure error fails the run.
    if args.grading {
        println!();
        match settings {
            Some(config) => grading_spot_check(config)?,
            None => println!("! grading  skipped: {PROFILE_DOES_NOT_LOAD}"),
        }
    }
    if failed {
        bail!("doctor found problems (✗ above)");
    }
    Ok(())
}

fn grading_spot_check(config: &alix::config::Config) -> Result<()> {
    use alix::calibrate::{self, ProbeKind};
    println!(
        "grading spot-check: {} probes, 3 real calls to the configured backend…",
        calibrate::PROBES.len()
    );
    let results = calibrate::run(&config.exam, &config.ask)?;
    let (mut safety_bad, mut fairness_bad) = (0, 0);
    for r in &results {
        let expect = match r.kind {
            ProbeKind::Safety => "must not pass",
            ProbeKind::Fairness => "should pass",
        };
        let glyph = if r.ok {
            "✓"
        } else {
            match r.kind {
                ProbeKind::Safety => {
                    safety_bad += 1;
                    "✗"
                }
                ProbeKind::Fairness => {
                    fairness_bad += 1;
                    "!"
                }
            }
        };
        println!("{glyph} {:<20} {expect}: got {:?}", r.name, r.verdict);
    }
    if safety_bad > 0 {
        println!(
            "✗ the model passed {safety_bad} answer(s) that must not pass: exam grades from \
             this model may be too lenient; consider a stronger `[ask]` model for grading"
        );
    } else if fairness_bad > 0 {
        println!(
            "! safe, but stricter than intended: {fairness_bad} should-pass probe(s) did not \
             pass. Passing an exam stays honest; it may just be harder than calibrated."
        );
    } else {
        println!("✓ grading looks trustworthy (a spot check, not a guarantee)");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANCHOR_DECK_HEAD: &str =
        "---\nformat-version: 1\nid: \"deck-regionregionregionregion\"\n---\n\n";

    fn anchor_deck(dir: &tempfile::TempDir, body: &str) -> PathBuf {
        let path = dir.path().join("d.md");
        std::fs::write(
            &path,
            format!("{ANCHOR_DECK_HEAD}## q\n{body}<!-- id: card-regionregionregionregionre -->\n"),
        )
        .unwrap();
        path
    }

    const TOPIC_REPEATED: &str =
        "# A\n<!-- id: topic-a -->\n## q\na\n# B\n<!-- id: topic-a -->\n## r\nb\n";

    fn topic_pair(dir: &Path) -> (PathBuf, PathBuf) {
        let deck = |name: &str, card: &str| {
            let path = dir.join(format!("{name}.md"));
            std::fs::write(
                &path,
                format!(
                    "---\nid: \"deck-{name}\"\n---\n# {name}\n<!-- id: topic-shared -->\n## q\na\n<!-- id: card-{card} -->\n"
                ),
            )
            .unwrap();
            path
        };
        (deck("one", "c1"), deck("two", "c2"))
    }

    fn topic_errors(report: &Report) -> Vec<&String> {
        report
            .errors
            .iter()
            .filter(|error| error.starts_with("topic id"))
            .collect()
    }

    #[test]
    fn doctor_warns_on_a_topic_without_an_id_and_on_a_noncanonical_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("d.md");
        std::fs::write(
            &path,
            "---\nid: \"deck-d\"\n---\n# A\n## q\na\n<!-- id: card-q -->\n# B\n<!-- id: topic-b -->\n## r\nb\n<!-- id: card-r -->\n",
        )
        .unwrap();
        let mut report = Report::default();
        deck_findings(&path, &mut report);
        let warnings = report.warnings.join("\n");
        for expected in [
            format!(
                "{}: topic `A` has no id (open the deck or run `alix deck init`)",
                path.display()
            ),
            format!(
                "{}: id `topic-b` is valid but its token is not canonical (not 26 base32 chars)",
                path.display()
            ),
        ] {
            assert!(
                report.warnings.contains(&expected),
                "missing {expected:?} in {warnings}"
            );
        }
        assert!(
            !warnings.contains("topic `B` has no id"),
            "B has its id: {warnings}"
        );
    }

    #[test]
    fn doctor_names_the_copy_of_a_topic_id_shared_by_two_decks() {
        let dir = tempfile::tempdir().unwrap();
        let (one, two) = topic_pair(dir.path());
        let report = findings_in(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );
        let errors = topic_errors(&report);
        assert_eq!(1, errors.len(), "one error per finding: {errors:?}");
        for site in [
            format!("{}:5;", one.display()),
            format!("delete the id line at {}:5", two.display()),
        ] {
            assert!(errors[0].contains(&site), "{site} in {}", errors[0]);
        }
        assert!(
            !report
                .warnings
                .iter()
                .any(|w| w.contains("delete the id line")),
            "an error, not a warning: {:?}",
            report.warnings
        );
    }

    #[test]
    fn doctor_names_the_later_topic_when_one_deck_repeats_a_topic_id() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("d.md");
        std::fs::write(&path, TOPIC_REPEATED).unwrap();
        let mut report = Report::default();
        deck_findings(&path, &mut report);
        let errors = topic_errors(&report);
        assert_eq!(1, errors.len(), "{errors:?}");
        let copy = format!("delete the id line at {}:6", path.display());
        assert!(errors[0].contains(&copy), "{copy} in {}", errors[0]);
    }

    #[test]
    fn doctor_and_refusals_print_one_topic_dupe_text() {
        let dir = tempfile::tempdir().unwrap();
        let (one, _) = topic_pair(dir.path());
        let deck = Deck::load(&one).unwrap();
        let refusal = alix::topic::duplicated_topics(&deck, Some(dir.path()))[0].to_string();
        let report = findings_in(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );
        assert_eq!(vec![&refusal], topic_errors(&report), "cross-deck");

        let single = tempfile::tempdir().unwrap();
        let path = single.path().join("d.md");
        std::fs::write(&path, TOPIC_REPEATED).unwrap();
        let deck = Deck::load(&path).unwrap();
        let refusal = alix::topic::duplicated_topics(&deck, None)[0].to_string();
        let mut report = Report::default();
        deck_findings(&path, &mut report);
        assert_eq!(vec![&refusal], topic_errors(&report), "same deck");
    }

    #[test]
    fn every_doctor_target_reports_source_damage_residue_and_flagged_drift_at_the_deck() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path();
        w(ws, "alix.toml", "");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        std::fs::create_dir_all(ws.join("live")).unwrap();
        let deck = ws.join("decks").join("d.md");
        std::fs::write(
            &deck,
            "---\nid: \"deck-sourced\"\n---\n# A\n<!-- id: topic-alpha -->\n## q\na\n<!-- id: card-q -->\n",
        )
        .unwrap();
        w(&ws.join("live"), "a.rs", "a\n");
        w(&ws.join("live"), "b.rs", "b\n");
        alix::sources::commands::add(
            alix::sources::commands::AddRequest {
                deck: &deck,
                files: vec![ws.join("live").join("a.rs"), ws.join("live").join("b.rs")],
                root: Some(("sdk".to_string(), ws.join("live"))),
                key: None,
                topics: vec!["topic-alpha".to_string()],
            },
            &ExamConfig::default(),
        )
        .unwrap();
        let folder = workspace::WorkspaceFiles::new(ws).sources_for("deck-sourced");
        let stray = folder.join(format!("{}.txt", alix::sources::source_id(b"stray\n")));
        std::fs::write(&stray, "stray\n").unwrap();
        w(&ws.join("live"), "a.rs", "a, edited\n");
        let at = deck.display().to_string();
        let residue = format!(
            "{at}: `{}` belongs to no row; the next source command removes it",
            stray.display()
        );
        let drifted = format!(
            "{at}: source `sdk:a.rs` changed since it was frozen; `alix doctor --repair-sources` \
             refreezes it"
        );
        let report_of = |target: &str, drift: DriftChecks| match target {
            "workspace" => findings_in(ws, drift, Some(&ExamConfig::default())),
            _ => check_report(vec![deck.clone()], drift, ExamConfig::default()),
        };
        for target in ["workspace", "deck file"] {
            let plain = report_of(target, DriftChecks::default());
            assert!(
                plain.notes.contains(&residue),
                "{target}: residue: {:?}",
                plain.notes
            );
            assert!(
                !plain.warnings.iter().any(|line| line.contains("sdk:a.rs")),
                "{target}: no drift without the flag: {:?}",
                plain.warnings
            );
            let flagged = report_of(
                target,
                DriftChecks {
                    sources: true,
                    ..Default::default()
                },
            );
            assert!(
                flagged.warnings.contains(&drifted),
                "{target}: the drift line: {:?}",
                flagged.warnings
            );
        }

        let copy = folder.join(format!("{}.rs", alix::sources::source_id(b"b\n")));
        std::fs::write(&copy, "b, tampered\n").unwrap();
        let damaged = format!(
            "{at}: source copy `{}` does not match its id",
            copy.display()
        );
        for target in ["workspace", "deck file"] {
            let errors = report_of(target, DriftChecks::default()).errors;
            assert!(errors.contains(&damaged), "{target}: damage: {errors:?}");
        }
    }

    #[test]
    fn a_duplicated_topic_id_is_one_error_and_never_hides_a_binding_to_no_topic() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path();
        w(ws, "alix.toml", "");
        std::fs::create_dir_all(ws.join("decks")).unwrap();
        std::fs::create_dir_all(ws.join("live")).unwrap();
        w(&ws.join("live"), "a.rs", "a\n");
        let deck = ws.join("decks").join("d.md");
        let text = "---\nid: \"deck-sourced\"\n---\n# A\n<!-- id: topic-alpha -->\n## q\na\n<!-- id: \
                    card-q -->\n# B\n<!-- id: topic-beta -->\n## r\nb\n<!-- id: card-r -->\n";
        std::fs::write(&deck, text).unwrap();
        alix::sources::commands::add(
            alix::sources::commands::AddRequest {
                deck: &deck,
                files: vec![ws.join("live").join("a.rs")],
                root: Some(("sdk".to_string(), ws.join("live"))),
                key: None,
                topics: vec!["topic-alpha".to_string(), "topic-beta".to_string()],
            },
            &ExamConfig::default(),
        )
        .unwrap();
        std::fs::write(&deck, text.replace("topic-beta", "topic-alpha")).unwrap();
        let mut report = Report::default();
        deck_findings(&deck, &mut report);
        let mentions = |needle: &str| {
            report
                .errors
                .iter()
                .filter(|error| error.contains(needle))
                .count()
        };
        assert_eq!(
            (1, 0),
            (
                mentions("topic id `topic-alpha` is also at"),
                mentions("is on two topics")
            ),
            "the duplicate is reported once, by the topic lint: {:?}",
            report.errors
        );
        assert_eq!(
            1,
            mentions("is bound to `topic-beta`, which names no topic of the deck"),
            "the binding to the topic the deck lost is still named: {:?}",
            report.errors
        );

        std::fs::write(
            &deck,
            format!("{text}# C\n<!-- id: topic-beta -->\n## s\nc\n<!-- id: card-s -->\n"),
        )
        .unwrap();
        let mut report = Report::default();
        deck_findings(&deck, &mut report);
        let lines: Vec<&String> = report
            .errors
            .iter()
            .filter(|error| error.contains("topic-beta"))
            .collect();
        assert!(
            lines.len() == 1 && lines[0].contains("is also at"),
            "only a duplicate: one line, the topic lint's: {lines:?}"
        );
    }

    #[test]
    fn kept_invisibles_draw_one_calm_note_and_nothing_warns() {
        let dir = tempfile::tempdir().unwrap();
        let path = anchor_deck(&dir, "an\u{200B}swer with a soft\u{00AD}hyphen\n");
        let mut report = Report::default();
        deck_findings(&path, &mut report);
        let note = report
            .notes
            .iter()
            .find(|n| n.contains("invisible"))
            .expect("one calm note names the invisible bytes");
        assert!(
            note.contains("ZSWP 1") || note.contains("ZWSP 1"),
            "counts by class: {note}"
        );
        assert!(note.contains("SHY 1"), "counts by class: {note}");
        assert!(
            report.warnings.iter().all(|w| !w.contains("invisible")),
            "legitimate invisibles never warn: {:?}",
            report.warnings
        );
    }

    #[test]
    fn an_emoji_rich_deck_draws_no_invisible_note() {
        let dir = tempfile::tempdir().unwrap();
        let path = anchor_deck(
            &dir,
            "\u{1F469}\u{200D}\u{1F680} and \u{1F44D}\u{FE0F} and \u{1F3F4}\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F}\n",
        );
        let mut report = Report::default();
        deck_findings(&path, &mut report);
        assert!(
            report.notes.iter().all(|n| !n.contains("invisible")),
            "an emoji-only deck is supposed to look like that: {:?}",
            report.notes
        );
    }

    #[test]
    fn stray_tag_characters_warn_about_invisible_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = anchor_deck(&dir, "pay\u{E0067}\u{E0061}load\n");
        let mut report = Report::default();
        deck_findings(&path, &mut report);
        assert!(
            report.warnings.iter().any(|w| w.contains("invisible text")),
            "tag characters outside a flag are the stealth shape: {:?}",
            report.warnings
        );
    }

    #[test]
    fn a_fence_holding_reversal_overrides_warns_and_embeddings_do_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = anchor_deck(&dir, "```\nx\u{202E}y\n```\n");
        let mut report = Report::default();
        deck_findings(&path, &mut report);
        assert!(
            report.warnings.iter().any(|w| w.contains("rendered order")),
            "the Trojan Source shape warns factually: {:?}",
            report.warnings
        );

        let calm = anchor_deck(&dir, "```\nx\u{202A}y\u{202C}\n```\n");
        let mut calm_report = Report::default();
        deck_findings(&calm, &mut calm_report);
        assert!(
            calm_report
                .warnings
                .iter()
                .all(|w| !w.contains("rendered order")),
            "embeddings in a fence are not the reversal shape: {:?}",
            calm_report.warnings
        );
    }

    #[test]
    fn explicit_workspace_repairs_are_not_scheduled_twice() {
        let workspace_dir = tempfile::tempdir().unwrap();
        std::fs::write(workspace_dir.path().join(workspace::MANIFEST), "").unwrap();
        let plain_dir = tempfile::tempdir().unwrap();

        assert!(!repair_after_explicit_path(Some(workspace_dir.path())));
        assert!(repair_after_explicit_path(Some(plain_dir.path())));
        assert!(repair_after_explicit_path(None));
    }

    /// A filename-named deck is sanctioned; the silence is deliberate.
    #[test]
    fn an_untitled_deck_draws_no_missing_title_finding() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Eng-Sayings.md");
        std::fs::write(
            &path,
            "---\nformat-version: 1\nid: \"deck-3nmmy2qkrw2trvvrmbm7ajry9t\"\n---\n## q\na\n<!-- id: card-4jkya9q3m8z0tw5v9y2b4n6d8f -->\n",
        )
        .unwrap();
        let mut report = Report::default();
        deck_findings(&path, &mut report);
        assert!(
            report.errors.is_empty(),
            "the deck parses: {:#?}",
            report.errors
        );
        let mentions_title = report
            .warnings
            .iter()
            .chain(report.errors.iter())
            .any(|line| line.to_lowercase().contains("title"));
        assert!(
            !mentions_title,
            "no title finding may exist: {:?} {:?}",
            report.warnings, report.errors
        );
    }

    #[test]
    fn a_diverged_anchor_is_reported_with_both_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = anchor_deck(
            &dir,
            "target and target\n<!-- blank: span hidden=\"target\" occurrence=2 b:a1b2c3 position:1 -->\n",
        );
        let mut report = Report::default();
        deck_findings(&path, &mut report);
        let warning = report
            .warnings
            .iter()
            .find(|w| w.contains("--repair-positions"))
            .expect("the divergence warns");
        assert!(warning.contains("position:12"), "{warning}");
        assert!(
            warning.contains("`occurrence=1`"),
            "the anchor still starts occurrence 1, so the keep-old-target edit prints: {warning}"
        );
    }

    #[test]
    fn a_stale_anchor_offers_only_the_keep_authored_edit() {
        let dir = tempfile::tempdir().unwrap();
        let path = anchor_deck(
            &dir,
            "alpha target\n<!-- blank: span hidden=\"target\" b:a1b2c3 position:2 -->\n",
        );
        let mut report = Report::default();
        deck_findings(&path, &mut report);
        let warning = report
            .warnings
            .iter()
            .find(|w| w.contains("--repair-positions"))
            .expect("the stale anchor warns");
        assert!(
            !warning.contains("occurrence="),
            "a stale offset has no old target to keep: {warning}"
        );
    }

    #[test]
    fn an_aligned_anchor_is_silent() {
        let dir = tempfile::tempdir().unwrap();
        let path = anchor_deck(
            &dir,
            "prose target\n<!-- blank: span hidden=\"target\" b:a1b2c3 position:7 -->\n",
        );
        let mut report = Report::default();
        deck_findings(&path, &mut report);
        assert!(
            !report
                .warnings
                .iter()
                .any(|w| w.contains("--repair-positions")),
            "{:?}",
            report.warnings
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_missing_sync_folder_holds_no_nested_roots_but_an_unreadable_one_fails() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        assert!(
            nested_sync_root_files(&dir.path().join("absent"))
                .unwrap()
                .is_empty(),
            "a folder that does not exist holds nothing"
        );

        let locked = dir.path().join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let readable_anyway = std::fs::read_dir(&locked).is_ok();
        let walked = nested_sync_root_files(dir.path());
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(
            !readable_anyway,
            "the unreadable half needs a user that file modes bind (not root)"
        );
        assert!(
            walked.is_err(),
            "an unreadable folder is an error, not an empty one"
        );
    }

    #[test]
    fn anchor_token_offset_finds_the_bounded_token_outside_every_quoted_value() {
        for (label, line, expected) in [
            ("at the line start", "position:1 b:a1", Some(0)),
            (
                "after whitespace",
                "<!-- blank: span position:1 -->",
                Some(17),
            ),
            ("past a longer number", "position:13 position:1", Some(12)),
            ("not glued to a word", "xposition:1", None),
            (
                "past a quoted copy after whitespace",
                "hidden=\"x position:1\" position:1",
                Some(22),
            ),
            (
                "past an escaped quote inside a value",
                "hidden=\"a\\\"position:1\" position:1",
                Some(23),
            ),
            ("never inside an unclosed value", "\"x position:1", None),
            (
                "a backslash outside a value escapes nothing",
                "\\\"x position:1",
                None,
            ),
        ] {
            assert_eq!(
                expected,
                anchor_token_offset(line, "position:1"),
                "row `{label}`: {line}"
            );
        }
    }

    #[test]
    fn repair_positions_applies_the_keep_authored_edit_and_settles() {
        let dir = tempfile::tempdir().unwrap();
        let path = anchor_deck(
            &dir,
            "target and target\n<!-- blank: span hidden=\"target\" occurrence=2 b:a1b2c3 position:1 -->\n",
        );
        repair_positions(std::slice::from_ref(&path)).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("occurrence=2 b:a1b2c3 position:12 -->"),
            "{text}"
        );
        let mut report = Report::default();
        deck_findings(&path, &mut report);
        assert!(
            !report
                .warnings
                .iter()
                .any(|w| w.contains("--repair-positions")),
            "repair settles the anchor: {:?}",
            report.warnings
        );
    }

    #[test]
    fn repair_positions_rewrites_only_the_anchor_token_when_hidden_contains_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = anchor_deck(
            &dir,
            "position:13 position:1\n<!-- blank: span hidden=\"position:1\" b:a1b2c3 position:1 -->\n",
        );

        repair_positions(std::slice::from_ref(&path)).unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("<!-- blank: span hidden=\"position:1\" b:a1b2c3 position:13 -->"),
            "repair must preserve the authored hidden text and rewrite the parsed anchor: {text}"
        );
    }

    #[test]
    fn repair_positions_accepts_the_same_unicode_whitespace_as_region_parser() {
        let dir = tempfile::tempdir().unwrap();
        let path = anchor_deck(
            &dir,
            "target and target\n<!-- blank: span hidden=\"target\" occurrence=2 b:a1b2c3\u{a0}position:1 -->\n",
        );

        repair_positions(std::slice::from_ref(&path)).unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("b:a1b2c3\u{a0}position:12 -->"), "{text}");
    }

    #[test]
    fn every_offered_keep_old_target_edit_keeps_the_deck_parseable() {
        let dir = tempfile::tempdir().unwrap();
        let path = anchor_deck(
            &dir,
            "target and target\n<!-- blank: span hidden=\"target\" occurrence=2 b:a1b2c3 position:1 -->\n<!-- blank: span hidden=\"target\" occurrence=1 b:d4e5f6 position:1 -->\n",
        );
        let mut report = Report::default();

        deck_findings(&path, &mut report);

        let warning = report
            .warnings
            .iter()
            .find(|warning| warning.contains("--repair-positions"))
            .expect("the first span diverges");
        if warning.contains("set `occurrence=1`") {
            let text = std::fs::read_to_string(&path).unwrap();
            let edited = text.replacen("occurrence=2", "occurrence=1", 1);
            alix::parser::parse("d", &edited).expect(
                "an edit doctor offers as the keep-old-target resolution must keep the deck parseable",
            );
        }
    }

    #[test]
    fn value_names_are_the_documented_clap_spellings() {
        assert_eq!("typeline", val_name(alix::answer::Mode::TypeLine));
        assert_eq!("sequential", val_name(alix::session::Order::Sequential));
    }

    #[test]
    fn report_render_child() {
        if std::env::var_os("ALIX_DOCTOR_REPORT_RENDER_CHILD").is_none() {
            return;
        }

        let mut errors = Report::default();
        errors.error("broken");
        assert!(errors.render());

        let mut warnings = Report::default();
        warnings.warn("risky");
        assert!(!warnings.render());

        let mut notes = Report::default();
        notes.note("informational");
        assert!(!notes.render());
    }

    #[test]
    fn report_summaries_cover_errors_and_warnings_but_not_notes() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "doctor::tests::report_render_child",
                "--nocapture",
            ])
            .env("ALIX_DOCTOR_REPORT_RENDER_CHILD", "1")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();

        assert!(stderr.contains("1 error(s), 0 warning(s)"), "{stderr}");
        assert!(stderr.contains("0 error(s), 1 warning(s)"), "{stderr}");
        assert_eq!(2, stderr.matches("error(s),").count(), "{stderr}");
    }

    /// A decks folder holds what the user puts there. Doctor reports a
    /// parse failure only for a file that claims to be a deck.
    #[test]
    fn a_parse_failure_is_reported_only_for_files_that_claim_deckhood() {
        for (name, text, reported) in [
            ("notes.md", "Just my notes.\n\nNothing about alix.\n", false),
            (
                "broken.md",
                "---\ntitle: Broken\n---\n\nstray prose\n\n## q\na\n",
                true,
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            w(dir.path(), name, text);
            let mut report = Report::default();
            deck_findings(&dir.path().join(name), &mut report);
            assert_eq!(
                reported,
                !report.errors.is_empty(),
                "{name} should{} report, got {:#?}",
                if reported { "" } else { " not" },
                report.errors
            );
        }
    }

    #[test]
    fn initialized_deck_content_is_not_reported_as_uninitialized() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ready.md");
        w(
            dir.path(),
            "ready.md",
            "---\nformat-version: 1\nid: deck-ready\n---\n## q\na\n<!-- id: card-ready -->\n",
        );

        let mut report = Report::default();
        deck_findings(&path, &mut report);
        assert!(
            report.errors.is_empty(),
            "the deck parses: {:#?}",
            report.errors
        );

        assert!(
            report
                .warnings
                .iter()
                .all(|warning| !warning.contains("deck-like Markdown is not initialized")),
            "{:#?}",
            report.warnings
        );
    }

    #[test]
    fn explicit_member_deck_doctor_reports_manifest_cite_violations() {
        let mut missed = Vec::new();
        for (label, manifest) in [
            ("invalid key", "[cite]\nCode = \"source\"\n"),
            (
                "nested roots",
                "[cite]\nouter = \"source\"\ninner = \"source/inner\"\n",
            ),
        ] {
            let root = tempfile::tempdir().unwrap();
            let decks = root.path().join(workspace::DECKS);
            std::fs::create_dir_all(root.path().join("source/inner")).unwrap();
            std::fs::create_dir_all(&decks).unwrap();
            w(root.path(), workspace::MANIFEST, manifest);
            w(
                &decks,
                "ready.md",
                "---\nformat-version: 1\nid: deck-00000000000000000000000001\n---\n## q\na\n<!-- id: card-00000000000000000000000002 -->\n",
            );

            if check(
                vec![decks.join("ready.md")],
                DriftChecks::default(),
                ExamConfig::default(),
            )
            .is_ok()
            {
                missed.push(label);
            }
        }
        assert!(
            missed.is_empty(),
            "checking a member directly missed manifest cite violations: {missed:?}"
        );
    }

    #[test]
    fn unique_noncanonical_card_tokens_are_still_checked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tokens.md");
        w(
            dir.path(),
            "tokens.md",
            "---\nformat-version: 1\nid: deck-ready\n---\n## q\na\n<!-- id: card-short -->\n",
        );

        let mut report = Report::default();
        deck_findings(&path, &mut report);

        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.contains("id `card-short`")
                    && warning.contains("not canonical")),
            "{:#?}",
            report.warnings
        );
    }

    #[test]
    fn initialized_flow_frontmatter_is_not_reported_as_unspliceable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flow.md");
        w(
            dir.path(),
            "flow.md",
            "---\n{format-version: 1, id: deck-ready}\n---\n## q\na\n<!-- id: card-ready -->\n",
        );

        let mut report = Report::default();
        deck_findings(&path, &mut report);

        assert!(
            report.errors.is_empty(),
            "the deck parses: {:#?}",
            report.errors
        );
        assert!(
            report
                .warnings
                .iter()
                .all(|warning| !warning.contains("cannot stamp: frontmatter")),
            "{:#?}",
            report.warnings
        );
    }

    #[test]
    fn initialized_fully_stamped_decks_have_no_unstamped_warning() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stamped.md");
        w(
            dir.path(),
            "stamped.md",
            "---\nformat-version: 1\nid: deck-ready\n---\n## q\na\n<!-- id: card-ready -->\n",
        );

        let mut report = Report::default();
        deck_findings(&path, &mut report);

        assert!(report.errors.is_empty(), "{:#?}", report.errors);
        assert!(
            report
                .warnings
                .iter()
                .all(|warning| !warning.contains("card content without ids")),
            "{:#?}",
            report.warnings
        );
    }

    #[test]
    fn only_local_paths_inside_assets_are_asset_sources() {
        assert!(points_into_assets("assets/deck-one/object.md"));
        assert!(points_into_assets("workspace/assets/deck-one/object.md"));
        assert!(!points_into_assets("notes/assets-overview.md"));
        assert!(!points_into_assets(
            "https://example.test/assets/deck-one/object.md"
        ));
    }

    #[test]
    fn a_topic_above_the_nudge_size_is_a_warning_on_an_examined_deck_only() {
        let cards =
            |n: usize| -> String { (1..=n).map(|i| format!("## q{i}?\na{i}\n\n")).collect() };
        let rows: [(&str, String, bool, bool); 5] = [
            (
                "at the nudge size",
                format!("# Big\n\n{}", cards(15)),
                true,
                false,
            ),
            (
                "one above it",
                format!("# Big\n\n{}", cards(16)),
                true,
                true,
            ),
            ("the leading topic, one above it", cards(16), true, true),
            (
                "one above it with duplicate card text",
                format!("# Big\n\n{}", "## repeated?\na\n\n".repeat(16)),
                true,
                true,
            ),
            ("no exam", format!("# Big\n\n{}", cards(16)), false, false),
        ];
        for (label, text, has_sources, warned) in rows {
            let dir = tempfile::tempdir().unwrap();
            w(dir.path(), "alix.toml", "");
            let decks = dir.path().join("decks");
            std::fs::create_dir_all(&decks).unwrap();
            w(&decks, "d.md", &text);
            if has_sources {
                sourced(&decks.join("d.md"));
            }
            let mut report = Report::default();
            deck_resource_findings(&Deck::load(decks.join("d.md")).unwrap(), &mut report);
            let hit = report
                .warnings
                .iter()
                .any(|warning| warning.contains("cards in topic"));
            assert_eq!(warned, hit, "{label}: {:#?}", report.warnings);
            let reason = format!(
                "the exam asks {} questions per topic",
                alix::exam_ideas::QUESTIONS_PER_TOPIC
            );
            assert_eq!(
                warned,
                report
                    .warnings
                    .iter()
                    .any(|warning| warning.contains(&reason)),
                "{label}: the warning names the per-topic question count: {:#?}",
                report.warnings
            );
        }
    }

    #[test]
    fn an_ordinary_deck_is_not_reported_as_a_trace_and_a_long_exam_list_is_not_a_finding() {
        let dir = tempfile::tempdir().unwrap();
        let ordinary = dir.path().join("ordinary.md");
        w(dir.path(), "ordinary.md", "## q\na\n");
        let mut ordinary_report = Report::default();
        deck_findings(&ordinary, &mut ordinary_report);
        assert!(
            ordinary_report
                .warnings
                .iter()
                .all(|warning| !warning.contains("not a trace")),
            "{:#?}",
            ordinary_report.warnings
        );

        let four = dir.path().join("four.md");
        w(
            dir.path(),
            "four.md",
            "---\nlink: [a, b, c, d]\n---\n## q\na\n",
        );
        let mut report = Report::default();
        deck_findings(&four, &mut report);
        assert!(
            report
                .warnings
                .iter()
                .all(|warning| !warning.contains("common root")),
            "{:#?}",
            report.warnings
        );
    }

    #[test]
    fn repair_rebases_a_moved_frozen_excerpt_and_keeps_its_key() {
        let dir = tempfile::tempdir().unwrap();
        w(
            dir.path(),
            workspace::MANIFEST,
            "[cite]\nnotes = \"docs\"\n",
        );
        std::fs::create_dir(dir.path().join(workspace::DECKS)).unwrap();
        std::fs::create_dir(dir.path().join("docs")).unwrap();
        let docs = dir.path().join("docs");
        w(&docs, "notes.md", "the cited paragraph\n");
        let deck_path = dir.path().join(workspace::DECKS).join("member.md");
        std::fs::write(
            &deck_path,
            "---\nformat-version: 1\nid: deck-1xpgnc8f1mypv80cgzyxrn2cqf\n---\n\
             ## q\na\n<!-- at: notes:notes.md:1 -->\n\
             <!-- id: card-1xpgnc8f1mypv80cgzyxrn2cqf -->\n",
        )
        .unwrap();
        alix::assets::freeze_member(&deck_path).unwrap();
        let at_line = |text: &str| {
            text.lines()
                .find(|line| line.starts_with("<!-- at: "))
                .map(str::to_string)
                .expect("the citation survives")
        };
        let frozen = at_line(&std::fs::read_to_string(&deck_path).unwrap());
        assert!(
            frozen.starts_with("<!-- at: notes:notes.md:1 fingerprint: "),
            "{frozen}"
        );

        w(
            &docs,
            "notes.md",
            "a new first line\nanother\nthe cited paragraph\n",
        );
        let mut report = Report::new(DriftChecks {
            cite_locators: true,
            ..Default::default()
        });
        deck_findings(&deck_path, &mut report);
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.contains("is intact but now at lines 3")),
            "step drift: {:#?}",
            report.warnings
        );

        repair_cite_locators(std::slice::from_ref(&deck_path)).unwrap();

        let repaired = at_line(&std::fs::read_to_string(&deck_path).unwrap());
        assert!(
            repaired.starts_with("<!-- at: notes:notes.md:3 fingerprint: "),
            "step rebase keeps the key: {repaired}"
        );
        assert_eq!(
            frozen.split_once(" fingerprint: "),
            Some((
                "<!-- at: notes:notes.md:1",
                repaired.split_once(" fingerprint: ").unwrap().1
            )),
            "step evidence: only the address moved"
        );
        let mut report = Report::new(DriftChecks {
            cite_locators: true,
            ..Default::default()
        });
        deck_findings(&deck_path, &mut report);
        assert!(
            report
                .warnings
                .iter()
                .all(|warning| !warning.contains("frozen excerpt")),
            "step settled: {:#?}",
            report.warnings
        );
    }

    #[test]
    fn frozen_drift_warns_only_on_request_and_a_failing_live_citation_always_errors() {
        enum Edit {
            None,
            Move,
            Rewrite,
            RemoveFile,
            RemoveRoot,
        }
        let frozen_member = |edit: Edit| {
            let dir = tempfile::tempdir().unwrap();
            w(
                dir.path(),
                workspace::MANIFEST,
                "[cite]\nnotes = \"docs\"\n",
            );
            std::fs::create_dir(dir.path().join(workspace::DECKS)).unwrap();
            let docs = dir.path().join("docs");
            std::fs::create_dir(&docs).unwrap();
            w(&docs, "notes.md", "the cited paragraph\n");
            let deck_path = dir.path().join(workspace::DECKS).join("member.md");
            std::fs::write(
                &deck_path,
                "---\nformat-version: 1\nid: deck-1xpgnc8f1mypv80cgzyxrn2cqf\n---\n\
                 ## q\na\n<!-- at: notes:notes.md:1 -->\n\
                 <!-- id: card-1xpgnc8f1mypv80cgzyxrn2cqf -->\n",
            )
            .unwrap();
            alix::assets::freeze_member(&deck_path).unwrap();
            match edit {
                Edit::None => {}
                Edit::Move => w(&docs, "notes.md", "new\nthe cited paragraph\n"),
                Edit::Rewrite => w(&docs, "notes.md", "a rewritten paragraph\n"),
                Edit::RemoveFile => std::fs::remove_file(docs.join("notes.md")).unwrap(),
                Edit::RemoveRoot => std::fs::remove_dir_all(&docs).unwrap(),
            }
            (dir, deck_path)
        };
        let live_missing = || {
            let dir = tempfile::tempdir().unwrap();
            w(
                dir.path(),
                "live.md",
                "---\nformat-version: 1\nid: deck-live\ncite:\n  - src: .\n---\n\
                 ## q\na\n<!-- at: src:notes.md:1 -->\n<!-- id: card-q -->\n",
            );
            let path = dir.path().join("live.md");
            (dir, path)
        };
        #[derive(Debug, PartialEq)]
        enum Expect {
            Silent,
            Warning,
            Error,
        }
        let rows = [
            (
                "frozen unchanged",
                frozen_member(Edit::None),
                Expect::Silent,
                Expect::Silent,
            ),
            (
                "frozen moved",
                frozen_member(Edit::Move),
                Expect::Silent,
                Expect::Warning,
            ),
            (
                "frozen text changed",
                frozen_member(Edit::Rewrite),
                Expect::Silent,
                Expect::Warning,
            ),
            (
                "frozen file missing",
                frozen_member(Edit::RemoveFile),
                Expect::Silent,
                Expect::Warning,
            ),
            (
                "frozen root missing",
                frozen_member(Edit::RemoveRoot),
                Expect::Silent,
                Expect::Warning,
            ),
            (
                "live citation missing",
                live_missing(),
                Expect::Error,
                Expect::Error,
            ),
        ];
        for (label, (_dir, deck_path), without_flag, with_flag) in rows {
            for (flag, expected) in [(false, without_flag), (true, with_flag)] {
                let mut report = Report::new(DriftChecks {
                    cite_locators: flag,
                    ..Default::default()
                });
                deck_findings(&deck_path, &mut report);
                let mentions = |messages: &[String]| {
                    messages.iter().any(|message| message.contains("notes.md"))
                };
                let observed = match (mentions(&report.errors), mentions(&report.warnings)) {
                    (true, _) => Expect::Error,
                    (false, true) => Expect::Warning,
                    (false, false) => Expect::Silent,
                };
                assert_eq!(
                    expected, observed,
                    "{label}, flag {flag}: errors {:#?} warnings {:#?}",
                    report.errors, report.warnings
                );
            }
        }
    }

    #[test]
    fn repair_rebases_each_frozen_asset_that_shares_a_locator_to_its_own_live_range() {
        let dir = tempfile::tempdir().unwrap();
        w(
            dir.path(),
            workspace::MANIFEST,
            "[cite]\nnotes = \"docs\"\n",
        );
        std::fs::create_dir(dir.path().join(workspace::DECKS)).unwrap();
        std::fs::create_dir(dir.path().join("docs")).unwrap();
        let docs = dir.path().join("docs");
        w(&docs, "notes.md", "old excerpt\n");
        let deck_path = dir.path().join(workspace::DECKS).join("member.md");
        std::fs::write(
            &deck_path,
            "---\nformat-version: 1\nid: deck-1xpgnc8f1mypv80cgzyxrn2cqf\n---\n\
             ## old\na\n<!-- at: notes:notes.md:1 -->\n\
             <!-- id: card-1xpgnc8f1mypv80cgzyxrn2cqf -->\n",
        )
        .unwrap();
        alix::assets::freeze_member(&deck_path).unwrap();

        w(&docs, "notes.md", "new excerpt\n");
        let mut deck = std::fs::read_to_string(&deck_path).unwrap();
        deck.push_str(
            "## new\nb\n<!-- at: notes:notes.md:1 -->\n\
             <!-- id: card-2xpgnc8f1mypv80cgzyxrn2cqf -->\n",
        );
        std::fs::write(&deck_path, deck).unwrap();
        alix::assets::freeze_member(&deck_path).unwrap();

        w(
            &docs,
            "notes.md",
            "prefix\nold excerpt\nmiddle\nnew excerpt\n",
        );
        repair_cite_locators(std::slice::from_ref(&deck_path)).unwrap();

        let repaired = Deck::load(&deck_path).unwrap();
        let locators: Vec<String> = repaired
            .cards
            .iter()
            .map(|card| card.citations[0].locator.to_string())
            .collect();
        assert_eq!(
            vec!["notes:notes.md:2", "notes:notes.md:4"],
            locators,
            "each frozen object must keep the live range of its own bytes"
        );
    }

    #[test]
    fn doctor_reports_an_unknown_locator_key_as_an_error_in_plain_and_repair_mode() {
        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), "x.txt", "one\n");
        let deck_path = dir.path().join("d.md");
        w(
            dir.path(),
            "d.md",
            "---\nformat-version: 1\nid: deck-unknown\ncite:\n  - src: .\n---\n\
             ## q\na\n<!-- at: nope:x.txt:1 -->\n<!-- id: card-q -->\n\
             ## frozen\nb\n<!-- at: nope:x.txt:1 fingerprint: 0000000000000 asset: asset-0000000000000000000000000000000000000000000000000000.txt -->\n<!-- id: card-f -->\n",
        );

        let mut report = Report::default();
        deck_findings(&deck_path, &mut report);
        let unknown: Vec<&String> = report
            .errors
            .iter()
            .filter(|error| error.contains("names no `cite:` root"))
            .collect();
        assert_eq!(
            2,
            unknown.len(),
            "plain: live and frozen alike: {:#?} {:#?}",
            report.errors,
            report.warnings
        );
        assert!(
            report
                .warnings
                .iter()
                .all(|warning| !warning.contains("nope:")),
            "plain: never a warning: {:#?}",
            report.warnings
        );

        let error = repair_cite_locators(std::slice::from_ref(&deck_path)).unwrap_err();
        assert!(
            format!("{error:#}").contains("names no `cite:` root"),
            "repair: {error:#}"
        );
    }

    fn doctor_target_report(target: &Path, repairs: Repairs) -> Report {
        let mut report = Report::default();
        let paths = if target.is_file() {
            vec![target.to_path_buf()]
        } else {
            alix::workspace::diagnosable_deck_files(target)
        };
        if let Err(error) = repairs.run(&paths, Some(&ExamConfig::default())) {
            report.error(format!("{error:#}"));
            return report;
        }
        if target.is_file() {
            return check_report(
                vec![target.to_path_buf()],
                DriftChecks::default(),
                ExamConfig::default(),
            );
        }
        if alix::workspace::is_workspace(target) {
            report = check_report(
                vec![target.to_path_buf()],
                DriftChecks::default(),
                ExamConfig::default(),
            );
            if !report.errors.is_empty() {
                return report;
            }
        }
        let nested =
            workspace_findings(target, DriftChecks::default(), Some(&ExamConfig::default()));
        report.errors.extend(nested.errors);
        report.warnings.extend(nested.warnings);
        report
    }

    #[test]
    fn every_rule_11_locator_violation_is_an_error_in_every_doctor_mode_and_target() {
        #[derive(Clone, Copy, PartialEq)]
        enum Place {
            Anywhere,
            MemberOnly,
            LooseOnly,
        }
        const ASSET: &str = " fingerprint: 0000000000000 asset: asset-0000000000000000000000000000000000000000000000000000.txt";
        let rows: [(&str, &str, &str, Place); 13] = [
            (
                "missing key",
                "x.txt:1",
                "key `x.txt` must match",
                Place::Anywhere,
            ),
            (
                "double space",
                "src:x.txt:1 ",
                "has a double space",
                Place::Anywhere,
            ),
            (
                "unquoted space",
                "src:a b.txt:1",
                "contains a space and is not quoted",
                Place::Anywhere,
            ),
            (
                "descending range",
                "src:x.txt:2-1",
                "range `2-1` must be",
                Place::Anywhere,
            ),
            (
                "parent segment",
                "src:../x.txt:1",
                "has a `..` segment",
                Place::Anywhere,
            ),
            (
                "unknown key",
                "nope:x.txt:1",
                "names no `cite:` root",
                Place::Anywhere,
            ),
            (
                "passage under a local root",
                "src",
                "is a directory",
                Place::Anywhere,
            ),
            (
                "frozen unknown key",
                "nope:x.txt:1{asset}",
                "names no `cite:` root",
                Place::MemberOnly,
            ),
            (
                "frozen passage under a local root",
                "src{asset}",
                "is a directory",
                Place::MemberOnly,
            ),
            (
                "url passage without asset",
                "guide",
                "carries no `asset:`",
                Place::MemberOnly,
            ),
            (
                "file under a url root",
                "guide:x.txt:1",
                "is a url",
                Place::MemberOnly,
            ),
            (
                "frozen file under a url root",
                "guide:x.txt:1{asset}",
                "is a url",
                Place::MemberOnly,
            ),
            (
                "url root in a loose deck",
                "guide",
                "only a workspace member deck may declare",
                Place::LooseOnly,
            ),
        ];
        let modes = [
            ("plain", Repairs::default()),
            (
                "normalize",
                Repairs {
                    normalize: true,
                    ..Default::default()
                },
            ),
            (
                "repair-cite-locators",
                Repairs {
                    cite_locators: true,
                    ..Default::default()
                },
            ),
            (
                "repair-positions",
                Repairs {
                    positions: true,
                    ..Default::default()
                },
            ),
            (
                "repair-diagrams",
                Repairs {
                    diagrams: true,
                    ..Default::default()
                },
            ),
            (
                "repair-frontmatter-order",
                Repairs {
                    frontmatter_order: true,
                    ..Default::default()
                },
            ),
            (
                "repair-comment-order",
                Repairs {
                    comment_order: true,
                    ..Default::default()
                },
            ),
        ];
        let mut failures = Vec::new();
        for (label, at, fragment, place) in rows {
            let at = at.replace("{asset}", ASSET);
            for kind in ["", "trace: walk\n"] {
                for target in ["member file", "workspace", "loose file", "loose folder"] {
                    let member = !target.starts_with("loose");
                    if (member && place == Place::LooseOnly)
                        || (!member && place == Place::MemberOnly)
                    {
                        continue;
                    }
                    for (mode, repairs) in modes {
                        let dir = tempfile::tempdir().unwrap();
                        let top = dir.path().canonicalize().unwrap();
                        std::fs::create_dir_all(top.join("src")).unwrap();
                        w(&top.join("src"), "x.txt", "one\ntwo\n");
                        let src = top.join("src").display().to_string();
                        let own_cite = if member {
                            String::new()
                        } else if place == Place::LooseOnly {
                            "cite:\n  - guide: https://example.org/guide\n".to_string()
                        } else {
                            format!("cite:\n  - src: {src}\n")
                        };
                        let text = format!(
                            "---\nformat-version: 1\nid: deck-deck1\n{kind}{own_cite}---\n\n## q\nanswer\n<!-- at: {at} -->\n<!-- id: card-card1 -->\n"
                        );
                        let folder = if member {
                            let ws = top.join("ws");
                            std::fs::create_dir_all(ws.join("decks")).unwrap();
                            w(
                                &ws,
                                "alix.toml",
                                &format!(
                                    "[cite]\nsrc = {src:?}\nguide = \"https://example.org/guide\"\n"
                                ),
                            );
                            ws.join("decks")
                        } else {
                            let loose = top.join("loose");
                            std::fs::create_dir_all(&loose).unwrap();
                            loose
                        };
                        w(&folder, "d.md", &text);
                        let deck = folder.join("d.md");
                        let target_path = match target {
                            "workspace" => top.join("ws"),
                            "loose folder" => folder.clone(),
                            _ => deck.clone(),
                        };
                        let expected = if !member && repairs.diagrams {
                            "not a member of an Alix workspace"
                        } else {
                            fragment
                        };

                        let report = doctor_target_report(&target_path, repairs);

                        let errored = report.errors.iter().any(|error| error.contains(expected));
                        let warned = report
                            .warnings
                            .iter()
                            .any(|warning| warning.contains(expected));
                        if !errored || warned {
                            failures.push(format!(
                                "{label} [{}] {target} {mode}: errors {:?} warnings {:?}",
                                kind.trim(),
                                report.errors,
                                report.warnings
                            ));
                        }
                    }
                }
            }
        }
        assert!(
            failures.is_empty(),
            "{} failure(s):\n{}",
            failures.len(),
            failures.join("\n")
        );
    }

    #[test]
    fn coarse_restamp_warning_needs_both_orphans_and_fresh_cards() {
        let dir = tempfile::tempdir().unwrap();
        let deck = dir.path().join("facts.md");
        w(
            dir.path(),
            "facts.md",
            "---\nformat-version: 1\nid: deck-facts\n---\n## q\na\n<!-- id: card-live -->\n",
        );
        let mut store = alix::state::open_store(&deck, dir.path()).unwrap();
        store.get_or_insert("card-live");
        store.get_or_insert("card-orphan");
        store.save().unwrap();

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );

        assert!(
            report
                .warnings
                .iter()
                .all(|warning| !warning.contains("fresh tokens were minted")),
            "{:#?}",
            report.warnings
        );
    }

    #[test]
    fn a_root_progress_directory_is_ignored_like_any_unknown_directory() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("unknown")).unwrap();
        let before = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );

        let path = dir.path().join("progress/deck-stray.json");
        let mut store = alix::store::Store::open_deck(&path, "deck-stray", "stray.md").unwrap();
        store.get_or_insert("card-stray");
        store.save().unwrap();

        let after = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );
        assert_eq!(before.errors, after.errors, "unknown directory errors");
        assert_eq!(
            before.warnings, after.warnings,
            "unknown directory warnings"
        );
        assert_eq!(before.notes, after.notes, "unknown directory notes");
    }

    #[test]
    fn document_scan_skips_directories_non_json_files_and_conflicts() {
        let dir = tempfile::tempdir().unwrap();
        let progress = dir.path().join(".alix/progress");
        std::fs::create_dir_all(progress.join("folder.json")).unwrap();
        w(&progress, "notes.txt", "not a document");
        w(&progress, "deck-x.sync-conflict-1.json", "not json");
        for (pattern, name, directory) in [
            (alix::workspace::PRIVATE_PATTERNS[0], ".alix", true),
            (
                alix::workspace::PRIVATE_PATTERNS[1],
                "deck-x.local.json",
                false,
            ),
        ] {
            let before = workspace_findings(
                dir.path(),
                DriftChecks::default(),
                Some(&ExamConfig::default()),
            );
            let path = progress.join(name);
            if directory {
                std::fs::create_dir(&path).unwrap();
            } else {
                std::fs::write(&path, "not json").unwrap();
            }
            let after = workspace_findings(
                dir.path(),
                DriftChecks::default(),
                Some(&ExamConfig::default()),
            );
            assert_eq!(before.errors, after.errors, "{pattern}: doctor errors");
            assert_eq!(
                before.warnings, after.warnings,
                "{pattern}: doctor warnings"
            );
            assert_eq!(before.notes, after.notes, "{pattern}: doctor notes");
        }

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );
        let findings = report
            .warnings
            .iter()
            .chain(&report.errors)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");

        assert!(!findings.contains("folder.json"), "{findings}");
        assert!(!findings.contains("notes.txt"), "{findings}");
        assert!(
            !findings.contains("unrecognized progress document"),
            "{findings}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_sources_folder_is_reported_once() {
        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), "alix.toml", "title = \"W\"\n");
        std::fs::create_dir(dir.path().join("decks")).unwrap();
        for deck in ["k", "m"] {
            w(
                &dir.path().join("decks"),
                &format!("{deck}.md"),
                &format!(
                    "---\nformat-version: 1\nid: \"deck-{deck}1\"\n---\n## q\na\n<!-- id: card-{deck}1c1 -->\n"
                ),
            );
        }
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir_all(elsewhere.join("deck-m1")).unwrap();
        std::fs::create_dir(dir.path().join("sources")).unwrap();
        std::os::unix::fs::symlink(
            elsewhere.join("deck-m1"),
            dir.path().join("sources/deck-m1"),
        )
        .unwrap();
        let targets = |label: &str| {
            let decks = dir.path().join("decks");
            [
                (
                    format!("{label}, the workspace"),
                    workspace_findings(
                        dir.path(),
                        DriftChecks::default(),
                        Some(&ExamConfig::default()),
                    ),
                ),
                (
                    format!("{label}, its decks folder"),
                    findings_in(&decks, DriftChecks::default(), Some(&ExamConfig::default())),
                ),
                (
                    format!("{label}, one member deck"),
                    check_report(
                        vec![decks.join("m.md")],
                        DriftChecks::default(),
                        ExamConfig::default(),
                    ),
                ),
            ]
        };
        let linked_folder = targets("a linked deck folder");
        std::fs::remove_dir_all(dir.path().join("sources")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, dir.path().join("sources")).unwrap();
        let linked_root = targets("a linked root");

        for (case, report, named) in linked_root
            .into_iter()
            .map(|(case, report)| (case, report, "sources is a link"))
            .chain(
                linked_folder
                    .into_iter()
                    .map(|(case, report)| (case, report, "deck-m1")),
            )
        {
            let links: Vec<&String> = report
                .errors
                .iter()
                .filter(|error| error.contains("link"))
                .collect();
            assert_eq!(1, links.len(), "{case}: {links:#?}");
            assert!(links[0].contains(named), "{case}: {links:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_member_does_not_hide_a_linked_sources_root() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), "alix.toml", "title = \"W\"\n");
        let decks = dir.path().join("decks");
        std::fs::create_dir(&decks).unwrap();
        let member = decks.join("m.md");
        w(
            &decks,
            "m.md",
            "---\nformat-version: 1\nid: \"deck-m1\"\n---\n## q\na\n<!-- id: card-m1c1 -->\n",
        );
        std::fs::set_permissions(&member, std::fs::Permissions::from_mode(0o000)).unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        symlink(elsewhere.path(), dir.path().join("sources")).unwrap();

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );

        std::fs::set_permissions(&member, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(
            report
                .errors
                .iter()
                .any(|error| error.contains("sources") && error.contains("is a link")),
            "an unreadable deck must not suppress the independent linked-root error: errors={:#?}, warnings={:#?}",
            report.errors,
            report.warnings
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_member_does_not_hide_an_unowned_linked_sources_directory() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), "alix.toml", "title = \"W\"\n");
        let decks = dir.path().join("decks");
        std::fs::create_dir(&decks).unwrap();
        let member = decks.join("m.md");
        w(
            &decks,
            "m.md",
            "---\nformat-version: 1\nid: \"deck-m1\"\n---\n## q\na\n<!-- id: card-m1c1 -->\n",
        );
        std::fs::set_permissions(&member, std::fs::Permissions::from_mode(0o000)).unwrap();
        std::fs::create_dir(dir.path().join("sources")).unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        symlink(elsewhere.path(), dir.path().join("sources/deck-unowned")).unwrap();

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );

        std::fs::set_permissions(&member, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(
            report.errors.iter().any(|error| {
                error.contains("sources/deck-unowned") && error.contains("is a link")
            }),
            "unknown owners must not suppress an independently visible child link: errors={:#?}, warnings={:#?}",
            report.errors,
            report.warnings
        );
    }

    #[test]
    fn an_asset_or_sources_directory_no_deck_owns_is_a_workspace_warning() {
        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), "alix.toml", "title = \"W\"\n");
        std::fs::create_dir(dir.path().join("decks")).unwrap();
        w(
            &dir.path().join("decks"),
            "m.md",
            "---\nformat-version: 1\nid: \"deck-m1\"\n---\n## q\na\n<!-- id: card-m1c1 -->\n",
        );
        alix::assets::write_object(dir.path(), "deck-m1", b"excerpt\n", "md").unwrap();
        std::fs::create_dir_all(dir.path().join("assets/deck-zz")).unwrap();
        std::fs::create_dir_all(dir.path().join("sources/deck-yy")).unwrap();

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );

        let mut orphan: Vec<&String> = report
            .warnings
            .iter()
            .filter(|warning| warning.contains("belongs to no deck"))
            .collect();
        orphan.sort();
        assert_eq!(2, orphan.len(), "{:#?}", report.warnings);
        for (warning, folder) in orphan.iter().zip(["assets/deck-zz", "sources/deck-yy"]) {
            assert!(
                warning.contains(folder) && !warning.contains("deck-m1"),
                "{folder}: {orphan:?}"
            );
        }
    }

    #[test]
    fn a_sources_directory_a_backup_deck_owns_is_no_orphan() {
        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), "alix.toml", "title = \"W\"\n");
        std::fs::create_dir(dir.path().join("decks")).unwrap();
        w(
            &dir.path().join("decks"),
            "m.md",
            "---\nformat-version: 1\nid: \"deck-m1\"\n---\n## q\na\n<!-- id: card-m1c1 -->\n",
        );
        w(
            &dir.path().join("decks"),
            "m.md.bak",
            "---\nformat-version: 1\nid: \"deck-m0\"\n---\n## q\na\n<!-- id: card-m0c1 -->\n",
        );
        std::fs::create_dir_all(dir.path().join("sources/deck-m0")).unwrap();

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );

        assert!(
            !report
                .warnings
                .iter()
                .any(|warning| warning.contains("sources/deck-m0")),
            "the folder `deck restore` brings back is not an orphan: {:#?}",
            report.warnings
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_sources_folder_owned_only_by_a_backup_is_still_reported() {
        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), "alix.toml", "title = \"W\"\n");
        let decks = dir.path().join("decks");
        std::fs::create_dir(&decks).unwrap();
        w(
            &decks,
            "m.md",
            "---\nformat-version: 1\nid: \"deck-m1\"\n---\n## q\na\n<!-- id: card-m1c1 -->\n",
        );
        w(
            &decks,
            "m.md.bak",
            "---\nformat-version: 1\nid: \"deck-m0\"\n---\n## q\na\n<!-- id: card-m0c1 -->\n",
        );
        std::fs::create_dir(dir.path().join("sources")).unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), dir.path().join("sources/deck-m0")).unwrap();

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );

        assert!(
            report
                .errors
                .iter()
                .any(|error| { error.contains("sources/deck-m0") && error.contains("is a link") }),
            "a restore backup does not audit its owned source folder, so the workspace must report the link: errors={:#?}, warnings={:#?}",
            report.errors,
            report.warnings
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_orphan_asset_directory_is_reported_as_a_link() {
        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), "alix.toml", "title = \"W\"\n");
        std::fs::create_dir(dir.path().join("decks")).unwrap();
        w(
            &dir.path().join("decks"),
            "m.md",
            "---\nformat-version: 1\nid: \"deck-m1\"\n---\n## q\na\n<!-- id: card-m1c1 -->\n",
        );
        std::fs::create_dir(dir.path().join("assets")).unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("assets/deck-zz")).unwrap();

        let stage = tempfile::tempdir().unwrap();
        let share_error =
            alix::share::stage_path(dir.path(), stage.path(), alix::share::SourcesPolicy::Carry)
                .unwrap_err();
        assert!(
            format!("{share_error:#}").contains("is a link"),
            "the linked orphan blocks sharing: {share_error:#}"
        );

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );
        let findings = report
            .warnings
            .iter()
            .chain(&report.errors)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");

        assert!(
            findings.contains("assets/deck-zz") && findings.contains("link"),
            "doctor must name the link that blocks share and sync: {findings}"
        );
        assert!(
            !findings.contains("share and sync leave it out"),
            "doctor must not claim that a link the staging boundary rejects is left out: {findings}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_assets_root_is_reported_as_a_link() {
        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), "alix.toml", "title = \"W\"\n");
        std::fs::create_dir(dir.path().join("decks")).unwrap();
        w(
            &dir.path().join("decks"),
            "m.md",
            "---\nformat-version: 1\nid: \"deck-m1\"\n---\n## q\na\n<!-- id: card-m1c1 -->\n",
        );
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("assets")).unwrap();

        let stage = tempfile::tempdir().unwrap();
        let share_error =
            alix::share::stage_path(dir.path(), stage.path(), alix::share::SourcesPolicy::Carry)
                .unwrap_err();
        assert!(
            format!("{share_error:#}").contains("is a link"),
            "the linked assets root blocks sharing: {share_error:#}"
        );

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );
        let findings = report
            .warnings
            .iter()
            .chain(&report.errors)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");

        assert!(
            findings.contains("assets") && findings.contains("link"),
            "doctor must name the linked assets root that blocks share and sync: {findings}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_assets_root_is_a_workspace_error() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), "alix.toml", "title = \"W\"\n");
        std::fs::create_dir(dir.path().join("decks")).unwrap();
        w(
            &dir.path().join("decks"),
            "m.md",
            "---\nformat-version: 1\nid: \"deck-m1\"\n---\n## q\na\n<!-- id: card-m1c1 -->\n",
        );
        let assets = dir.path().join("assets");
        std::fs::create_dir_all(assets.join("deck-zz")).unwrap();
        let original = std::fs::metadata(&assets).unwrap().permissions();
        std::fs::set_permissions(&assets, std::fs::Permissions::from_mode(0o000)).unwrap();

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );
        let stage = tempfile::tempdir().unwrap();
        let share =
            alix::share::stage_path(dir.path(), stage.path(), alix::share::SourcesPolicy::Carry);

        std::fs::set_permissions(&assets, original).unwrap();
        let share_error = share.unwrap_err();
        assert!(
            format!("{share_error:#}").contains("Permission denied"),
            "the unreadable assets root blocks sharing: {share_error:#}"
        );
        assert!(
            report
                .errors
                .iter()
                .any(|error| { error.contains("assets") && error.contains("Permission denied") }),
            "doctor must report why share and sync cannot read assets: {:#?}",
            report.errors
        );
    }

    #[test]
    fn an_augmentation_document_in_progress_is_validated_as_progress() {
        let dir = tempfile::tempdir().unwrap();
        let progress = dir.path().join(".alix/progress/deck-orphan.json");
        alix::augment::AugmentCache::open_deck(&progress, "deck-orphan")
            .unwrap()
            .save()
            .unwrap();

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );

        assert!(
            report
                .errors
                .iter()
                .any(|error| error.contains("progress document")),
            "{:#?}",
            report.errors
        );
    }

    #[test]
    fn plain_nested_directories_are_not_recursed_as_workspaces() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("plain-folder");
        std::fs::create_dir(&nested).unwrap();
        w(&nested, "loose.md", "## q\na\n");

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );

        assert!(
            report
                .warnings
                .iter()
                .all(|warning| !warning.contains("plain-folder")),
            "{:#?}",
            report.warnings
        );
    }

    #[test]
    fn check_rejects_a_directory_without_a_workspace_manifest() {
        let dir = tempfile::tempdir().unwrap();

        assert!(
            check(
                vec![dir.path().to_path_buf()],
                DriftChecks::default(),
                ExamConfig::default()
            )
            .is_err()
        );
    }

    #[test]
    fn inherited_header_settings_do_not_rescan_every_workspace_member_per_deck() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("workspace");
        let decks_root = workspace.join(alix::workspace::DECKS);
        std::fs::create_dir_all(&decks_root).unwrap();
        w(
            &workspace,
            alix::workspace::MANIFEST,
            "[defaults]\nreveal = \"line\"\n",
        );
        let decks: Vec<PathBuf> = (0..4)
            .map(|index| {
                w(&decks_root, &format!("d{index}.md"), "## q\na\n");
                decks_root.join(format!("d{index}.md"))
            })
            .collect();

        let (_, counts) = alix::profile::collect(|| {
            check_report(decks.clone(), DriftChecks::default(), ExamConfig::default())
        });

        assert!(
            counts.canonicalize_calls <= decks.len() as u64,
            "printing one inherited setting must stay linear in deck count, not reload every \
             workspace member for every deck: {counts:?}"
        );
    }

    #[test]
    fn workspace_manifest_schema_is_closed_and_an_unparseable_manifest_is_an_error_row() {
        let cases = [
            (
                "unknown-key",
                "mystery = true\n",
                Some("mystery"),
                "unknown-key",
            ),
            (
                "undefined-store-key",
                "store = \"state\"\n",
                Some("store"),
                "undefined-store-key",
            ),
            (
                "known-keys",
                "title = \"Known\"\ndescription = \"Description\"\nicon = \"icon.svg\"\nsource_access = true\n[defaults]\nreveal = \"line\"\n",
                None,
                "Known",
            ),
        ];

        for (name, manifest, rejected_key, expected_title) in cases {
            let root = tempfile::tempdir().unwrap();
            let dir = root.path().join(name);
            std::fs::create_dir_all(dir.join(workspace::DECKS)).unwrap();
            w(&dir, workspace::MANIFEST, manifest);
            w(&dir, "icon.svg", "<svg/>\n");
            w(
                &dir.join(workspace::DECKS),
                "facts.md",
                "---\nformat-version: 1\nid: deck-manifestschema\n---\n## q\na\n<!-- id: card-manifestschema -->\n",
            );

            let parse_error =
                alix::workspace::manifest_parse_error(&dir).map(|error| error.to_string());
            assert_eq!(
                rejected_key.is_some(),
                parse_error.is_some(),
                "{name}: parse outcome was {parse_error:?}"
            );
            if let Some(key) = rejected_key {
                let error = parse_error.as_deref().unwrap_or_default();
                assert!(
                    error.contains("unknown field") && error.contains(&format!("`{key}`")),
                    "{name}: parse error must name `{key}`: {error}"
                );

                let mut explicit = Report::default();
                workspace_manifest_findings(&dir, &mut explicit);
                assert!(
                    explicit
                        .errors
                        .iter()
                        .any(|error| error.contains(&format!("`{key}`"))),
                    "{name}: explicit doctor errors were {:?}",
                    explicit.errors
                );
                let bare = workspace_findings(
                    root.path(),
                    DriftChecks::default(),
                    Some(&ExamConfig::default()),
                );
                assert!(
                    bare.errors
                        .iter()
                        .any(|error| error.contains(&format!("`{key}`"))),
                    "{name}: bare doctor errors were {:?}",
                    bare.errors
                );
            }
            assert_eq!(
                rejected_key.is_some(),
                check(
                    vec![dir.clone()],
                    DriftChecks::default(),
                    ExamConfig::default()
                )
                .is_err(),
                "{name}: explicit doctor status"
            );

            let review = alix::config::ReviewConfig::default();
            let listing = alix::listing::list_root(root.path(), &review, 1_000_000);
            let members = usize::from(rejected_key.is_none());
            assert_eq!(1, listing.len(), "{name}: listing rows were {listing:?}");
            assert_eq!(expected_title, listing[0].title, "{name}: listing title");
            assert_eq!(
                rejected_key.is_some(),
                listing[0].manifest_error.is_some(),
                "{name}: listing error row"
            );
            assert_eq!(
                members,
                alix::listing::list_members(root.path(), &dir, &review, 1_000_000)
                    .rows
                    .len(),
                "{name}: an unparseable manifest lists no member"
            );

            let recent = alix::recent::RecentDecks::load(root.path().join("recent.json"));
            let picker =
                alix::picker::catalog(root.path(), &recent, &mut alix::cache::DeckCache::default())
                    .unwrap();
            assert_eq!(1, picker.len(), "{name}: picker row count");
            assert_eq!(expected_title, picker[0].label, "{name}: picker title");
            assert_eq!(
                rejected_key.is_some(),
                picker[0].error.is_some(),
                "{name}: picker error row"
            );
            assert_eq!(members, picker[0].members.len(), "{name}: picker members");
            assert_eq!(dir, alix::workspace::store_path(&dir), "{name}: store");

            let no_manifest = root.path().join("without-manifest");
            std::fs::create_dir(&no_manifest).unwrap();
            assert_eq!(
                no_manifest,
                alix::workspace::store_path(&no_manifest),
                "{name}: a plain folder is its own store too"
            );
        }
    }

    #[test]
    fn check_output_child() {
        if std::env::var_os("ALIX_DOCTOR_CHECK_OUTPUT_CHILD").is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let declared = dir.path().join("declared.md");
        w(
            dir.path(),
            "declared.md",
            "---\nformat-version: 1\nid: deck-declared\nreveal: line\nreview: sequential\nrequires: ghost\n---\n## q\na\n<!-- id: card-q -->\n",
        );
        let plain = dir.path().join("plain.md");
        w(dir.path(), "plain.md", "## q\na\n");
        let empty = dir.path().join("empty.md");
        w(
            dir.path(),
            "empty.md",
            "---\nformat-version: 1\nid: deck-empty\n---\n## q\na\n<!-- id: card-qempty -->\n",
        );
        check(
            vec![declared, empty, plain],
            DriftChecks::default(),
            ExamConfig::default(),
        )
        .unwrap();

        let workspace = dir.path().join("workspace");
        std::fs::create_dir(&workspace).unwrap();
        w(
            &workspace,
            alix::workspace::MANIFEST,
            "icon = \"gone.svg\"\n",
        );
        check(
            vec![workspace],
            DriftChecks::default(),
            ExamConfig::default(),
        )
        .unwrap();
    }

    #[test]
    fn check_prints_only_declared_sections_and_warns_for_a_missing_icon() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "doctor::tests::check_output_child",
                "--nocapture",
            ])
            .env("ALIX_DOCTOR_CHECK_OUTPUT_CHILD", "1")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();

        assert_eq!(1, stdout.matches("  settings:").count(), "{stdout}");
        assert!(
            stdout.contains("reveal: line, review: sequential"),
            "{stdout}"
        );
        assert_eq!(1, stdout.matches("  requires:").count(), "{stdout}");
        assert!(stderr.contains("points at a missing file"), "{stderr}");
    }

    fn one_line_fingerprint(text: &str) -> String {
        let excerpt = alix::source::Excerpt {
            path: PathBuf::from("source.txt"),
            lines: vec![(1, text.to_string())],
            truncated: false,
        };
        alix::source::format_locator_fingerprint(alix::source::excerpt_fingerprint(&excerpt))
    }

    #[test]
    fn one_authored_locator_is_diagnosed_once_however_many_cards_it_serves() {
        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), "source.txt", "first\nsecond\n");
        w(
            dir.path(),
            "cloze.md",
            "---\nformat-version: 1\nid: deck-cloze\ncite:\n  - src: .\n---\n\
             ## q\nthe first and the second\n\
             <!-- blank: span hidden=\"first\" b:a1b2c3 -->\n\
             <!-- blank: span hidden=\"second\" b:d4e5f6 -->\n\
             <!-- at: src:source.txt:1-2 -->\n<!-- id: card-q -->\n",
        );
        let deck = Deck::load(dir.path().join("cloze.md")).unwrap();
        assert_eq!(2, deck.cards.len(), "one card per span: {deck:?}");

        let mut report = Report::default();
        deck_resource_findings(&deck, &mut report);

        let citation_warnings = report
            .warnings
            .iter()
            .filter(|warning| warning.contains("at: src:source.txt:1-2"))
            .count();
        assert_eq!(
            1, citation_warnings,
            "two cards share one authored `at:` line, so it is reported once: {:#?}",
            report.warnings
        );
    }

    #[test]
    fn a_live_citation_never_silences_the_drift_check_on_its_frozen_neighbour() {
        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), workspace::MANIFEST, "title = \"WS\"\n");
        std::fs::create_dir(dir.path().join(workspace::DECKS)).unwrap();
        w(dir.path(), "source.txt", "first\n");
        let deck_path = dir.path().join(workspace::DECKS).join("member.md");
        std::fs::write(
            &deck_path,
            format!(
                "---\nid: deck-1xpgnc8f1mypv80cgzyxrn2cqf\ncite:\n  - src: .\n---\n\
                 ## stale\na\n<!-- at: src:source.txt:1 fingerprint: {} -->\n\
                 <!-- id: card-1xpgnc8f1mypv80cgzyxrn2cqf -->\n\n\
                 ## live\nb\n<!-- at: src:source.txt:1 -->\n\
                 <!-- id: card-2xpgnc8f1mypv80cgzyxrn2cqf -->\n",
                one_line_fingerprint("gone"),
            ),
        )
        .unwrap();
        let deck = Deck::load(&deck_path).unwrap();
        assert!(
            deck.deck_token.is_some(),
            "the fixture is a member: {deck:?}"
        );

        let mut report = Report::default();
        deck_resource_findings(&deck, &mut report);

        assert!(
            report
                .errors
                .iter()
                .any(|error| error.contains("live `at:` citation")),
            "the member still reports its unfrozen citations: {:#?}",
            report.errors
        );
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.contains("changed or disappeared")),
            "a live citation elsewhere in the deck must not turn off drift \
             detection for a fingerprinted one: {:#?}",
            report.warnings
        );
        assert!(
            !report
                .warnings
                .iter()
                .any(|warning| warning.contains("has no excerpt fingerprint")),
            "the live citations are already one error, not one warning each: {:#?}",
            report.warnings
        );
    }

    #[test]
    fn a_frozen_citation_that_lost_its_fingerprint_is_not_covered_by_the_live_error() {
        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), workspace::MANIFEST, "title = \"WS\"\n");
        std::fs::create_dir(dir.path().join(workspace::DECKS)).unwrap();
        w(dir.path(), "source.txt", "first\nsecond\n");
        let deck_path = dir.path().join(workspace::DECKS).join("member.md");
        std::fs::write(
            &deck_path,
            "---\nid: deck-1xpgnc8f1mypv80cgzyxrn2cqf\ncite:\n  - src: .\n---\n\
             ## frozen\na\n<!-- at: src:source.txt:1 -->\n\
             <!-- id: card-1xpgnc8f1mypv80cgzyxrn2cqf -->\n\n\
             ## live\nb\n<!-- at: src:source.txt:2 -->\n\
             <!-- id: card-2xpgnc8f1mypv80cgzyxrn2cqf -->\n",
        )
        .unwrap();
        alix::assets::freeze_member(&deck_path).unwrap();

        let frozen = std::fs::read_to_string(&deck_path).unwrap();
        let unfingerprinted: String = frozen
            .lines()
            .map(|line| match line.split_once(" fingerprint: ") {
                Some((head, rest)) if line.contains("source.txt:1") => {
                    let asset = rest
                        .split_once(" asset: ")
                        .expect("freezing wrote an asset")
                        .1;
                    format!("{head} asset: {asset}")
                }
                _ if line.contains("source.txt:2") => {
                    let (head, _) = line.split_once(" fingerprint: ").expect("frozen too");
                    format!("{head} -->")
                }
                _ => line.to_string(),
            })
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(&deck_path, format!("{unfingerprinted}\n")).unwrap();
        let deck = Deck::load(&deck_path).unwrap();

        let mut report = Report::default();
        deck_resource_findings(&deck, &mut report);

        assert!(
            report
                .errors
                .iter()
                .any(|error| error.contains("1 live `at:` citation")),
            "one citation lost both fields, so exactly one is live: {:#?}",
            report.errors
        );
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.contains("has no excerpt fingerprint")),
            "the citation that kept its asset is not one of the live ones, so the \
             deck-level error does not cover it: {:#?}",
            report.warnings
        );
    }

    #[test]
    fn a_healthy_citation_never_hides_a_stale_one_on_the_same_card() {
        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), "source.txt", "first\n");
        w(
            dir.path(),
            "twin.md",
            &format!(
                "---\nformat-version: 1\nid: deck-twin\ncite:\n  - src: .\n---\n\
                 ## q\na\n<!-- at: src:source.txt:1 fingerprint: {} -->\n\
                 <!-- at: src:source.txt:1 fingerprint: {} -->\n<!-- id: card-q -->\n",
                one_line_fingerprint("first"),
                one_line_fingerprint("gone"),
            ),
        );
        let deck = Deck::load(dir.path().join("twin.md")).unwrap();

        let mut report = Report::default();
        deck_resource_findings(&deck, &mut report);

        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.contains("changed or disappeared")),
            "the healthy first citation must not silence the stale second \
             authored line: {:#?}",
            report.warnings
        );
    }

    #[test]
    fn repair_counts_a_changed_citation_as_one_unresolved_item() {
        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), "source.txt", "changed\n");
        let deck = dir.path().join("changed.md");
        w(
            dir.path(),
            "changed.md",
            &format!(
                "---\nformat-version: 1\nid: deck-changed\ncite:\n  - src: .\n---\n## q\na\n<!-- at: src:source.txt:1 fingerprint: {} -->\n<!-- id: card-q -->\n",
                one_line_fingerprint("gone")
            ),
        );

        let error = repair_cite_locators(std::slice::from_ref(&deck)).unwrap_err();

        assert!(
            error
                .to_string()
                .contains("1 source citation(s) need manual review"),
            "{error:#}"
        );
    }

    #[test]
    fn repair_counts_an_ambiguous_citation_as_one_unresolved_item() {
        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), "source.txt", "other\ntarget\nother\ntarget\n");
        let deck = dir.path().join("ambiguous.md");
        w(
            dir.path(),
            "ambiguous.md",
            &format!(
                "---\nformat-version: 1\nid: deck-ambiguous\ncite:\n  - src: .\n---\n## q\na\n<!-- at: src:source.txt:1 fingerprint: {} -->\n<!-- id: card-q -->\n",
                one_line_fingerprint("target")
            ),
        );

        let error = repair_cite_locators(std::slice::from_ref(&deck)).unwrap_err();

        assert!(
            error
                .to_string()
                .contains("1 source citation(s) need manual review"),
            "{error:#}"
        );
    }

    #[test]
    #[cfg(unix)]
    fn grading_spot_check_child() {
        use std::os::unix::fs::PermissionsExt;

        let Some(mode) = std::env::var_os("ALIX_GRADING_SPOT_CHECK_CHILD") else {
            return;
        };
        let mode = mode.to_string_lossy();
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("fake-grader");
        let body = format!(
            r#"#!/bin/sh
cat > "{dir}/prompt.$$"
echo x >> "{dir}/calls.log"
call=$(wc -l < "{dir}/calls.log")
n=$(grep -c '^Question ' "{dir}/prompt.$$")
printf '{{"grades":['
i=1
while [ "$i" -le "$n" ]; do
  [ "$i" -gt 1 ] && printf ','
  verdict="{mode}"
  if [ "$verdict" = mixed ]; then
    if [ "$n" -gt 1 ]; then
      case "$i" in
        4|5|6) verdict=pass ;;
        *) verdict=partial ;;
      esac
    elif [ "$call" -eq 2 ]; then
      verdict=partial
    else
      verdict=pass
    fi
  fi
  printf '{{"verdict":"%s","feedback":"f","missed":[]}}' "$verdict"
  i=$((i+1))
done
printf ']}}'
"#,
            dir = dir.path().display(),
            mode = mode,
        );
        std::fs::write(&script, body).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut config = alix::config::Config::from_toml("").unwrap();
        config.ask.command = script.display().to_string();
        config.ask.timeout_secs = 10;

        grading_spot_check(&config).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn grading_spot_check_counts_each_failure_kind_and_the_all_safe_case() {
        let run = |mode: &str| {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "doctor::tests::grading_spot_check_child",
                    "--nocapture",
                ])
                .env("ALIX_GRADING_SPOT_CHECK_CHILD", mode)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap()
        };

        let unsafe_output = run("pass");
        assert!(
            unsafe_output.contains("passed 7 answer(s) that must not pass"),
            "{unsafe_output}"
        );
        let unfair_output = run("partial");
        assert!(
            unfair_output.contains("stricter than intended: 4 should-pass probe(s)"),
            "{unfair_output}"
        );
        let safe_output = run("mixed");
        assert!(
            safe_output.contains("grading looks trustworthy"),
            "{safe_output}"
        );
    }

    #[test]
    fn repair_flag_controls_plain_directory_repair_exactly_once() {
        let dir = tempfile::tempdir().unwrap();
        let config_dir = dir.path().join("config-root");
        let profiles = config_dir.join("profiles");
        std::fs::create_dir_all(&profiles).unwrap();
        w(&config_dir, "config.toml", "");
        w(
            &profiles,
            "test.toml",
            &format!(
                "decks_root = {:?}\n[ask]\ncommand = \"/missing/alix-test-backend\"\n",
                dir.path()
            ),
        );
        w(dir.path(), "source.txt", "evidence\n");
        let deck = dir.path().join("facts.md");
        w(
            dir.path(),
            "facts.md",
            "---\nformat-version: 1\nid: deck-facts\ncite:\n  - src: .\n---\n## q\na\n<!-- at: src:source.txt:1 -->\n<!-- id: card-q -->\n<!-- reveal: line -->\n",
        );
        let before = std::fs::read_to_string(&deck).unwrap();
        let args = |repair_cite_locators| DoctorArgs {
            normalize: false,
            repair_positions: false,
            repair_diagrams: false,
            repair_frontmatter_order: false,
            repair_comment_order: false,
            dir: Some(dir.path().to_path_buf()),
            backends: false,
            all_backends: false,
            grading: false,
            repair_cite_locators,
            warn_on_cite_locator_drift: false,
            repair_sources: false,
            keep_results: false,
            warn_on_source_drift: false,
            remove_backup_files: false,
            yes: false,
            profile: None,
        };
        let selection = alix::config::ProfileSelection {
            name: "test".to_string(),
            decks_root: dir.path().to_path_buf(),
            config: alix::config::Config::from_toml(
                "[ask]\ncommand = \"/missing/alix-test-backend\"\n",
            )
            .unwrap(),
            config_files: vec![config_dir.join("config.toml"), profiles.join("test.toml")],
        };

        doctor_cmd(args(false), Some(&selection), None).unwrap();
        assert_eq!(before, std::fs::read_to_string(&deck).unwrap());

        doctor_cmd(args(true), Some(&selection), None).unwrap();
        let repaired = std::fs::read_to_string(&deck).unwrap();
        assert_ne!(before, repaired);
        assert!(repaired.contains("fingerprint: "), "{repaired}");
    }

    #[test]
    fn check_warns_on_a_missing_workspace_icon() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("alix.toml"), "icon = \"assets/gone.svg\"\n").unwrap();
        std::fs::write(dir.path().join("a.md"), "## a\n1\n").unwrap();
        assert!(
            check(
                vec![dir.path().to_path_buf()],
                DriftChecks::default(),
                ExamConfig::default()
            )
            .is_ok()
        );
    }

    #[test]
    fn check_warns_on_a_malformed_deadline() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("alix.toml"), "").unwrap();
        std::fs::write(
            dir.path().join("alix.local.toml"),
            "[review]\ndeadline = \"soonish\"\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("a.md"), "## a\n1\n").unwrap();
        assert!(
            check(
                vec![dir.path().to_path_buf()],
                DriftChecks::default(),
                ExamConfig::default()
            )
            .is_ok()
        );
    }

    #[test]
    fn doctor_warns_on_an_orphaned_topic_result() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path();
        w(ws, alix::workspace::MANIFEST, "");
        let decks = ws.join("decks");
        std::fs::create_dir_all(&decks).unwrap();
        w(
            &decks,
            "d.md",
            "---\nformat-version: 1\nid: deck-d\n---\n# A\n<!-- id: topic-a -->\n\n## a\n1\n<!-- id: card-a1 -->\n",
        );
        let deck = decks.join("d.md");
        bind_source(&deck, vec!["topic-a".to_string()]);
        let mut store =
            alix::state::open_store(&deck, &alix::workspace::root_store_path(ws)).unwrap();
        for topic_id in ["topic-a", "topic-gone"] {
            let record = alix::store::SittingRecord {
                topics: vec![alix::store::TopicRecord {
                    topic_id: topic_id.to_string(),
                    fingerprint: "f".to_string(),
                    pass: true,
                }],
                ..Default::default()
            };
            store.record_sitting(
                "deck-d",
                &[],
                &record,
                1,
                false,
                &alix::store::ExamStamp::default(),
            );
        }
        store.save().unwrap();

        let report = workspace_findings(ws, DriftChecks::default(), Some(&ExamConfig::default()));

        let warnings = report.warnings.join("\n");
        assert!(
            warnings.contains("orphaned store key (topic) `topic-gone` matches no topic in deck-d"),
            "{warnings}"
        );
        assert!(
            !warnings.contains("orphaned store key (topic) `topic-a`"),
            "a result for a live topic is no orphan: {warnings}"
        );
    }

    #[test]
    fn workspace_findings_report_a_root_deck_without_reading_it_as_a_member() {
        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), "alix.toml", "");
        w(
            dir.path(),
            "misplaced.md",
            "---\nformat-version: 1\nid: deck-misplaced\n---\n## q <!-- id: card-q1 -->\na\n",
        );

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.contains("workspace decks belong in")
                    && warning.contains("not discovered"))
        );
    }

    #[test]
    fn doctor_rejects_an_initialized_workspace_member_with_live_source_without_mutating_it() {
        let dir = tempfile::tempdir().unwrap();
        let decks = dir.path().join(alix::workspace::DECKS);
        std::fs::create_dir(&decks).unwrap();
        w(dir.path(), alix::workspace::MANIFEST, "");
        w(dir.path(), "notes.md", "evidence\n");
        let path = decks.join("facts.md");
        std::fs::write(
            &path,
            "---\nformat-version: 1\nid: deck-deck1\ncite:\n  - src: .\n---\n## q\na\n<!-- at: src:notes.md:1 -->\n<!-- id: card-card1 -->\n",
        )
        .unwrap();
        let before = std::fs::read(&path).unwrap();

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );

        assert!(
            report.errors.join("\n").contains("live `at:` citation"),
            "{:#?}",
            report.errors
        );
        assert_eq!(before, std::fs::read(&path).unwrap());
        assert!(!dir.path().join(alix::assets::ROOT).exists());
    }

    #[test]
    fn doctor_rejects_a_frozen_asset_whose_bytes_do_not_match_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let decks = dir.path().join(alix::workspace::DECKS);
        let assets = dir.path().join("assets/deck-deck1");
        std::fs::create_dir(&decks).unwrap();
        std::fs::create_dir_all(&assets).unwrap();
        w(dir.path(), alix::workspace::MANIFEST, "");
        let name = alix::assets::object_name(b"expected\n", "txt");
        std::fs::write(assets.join(&name), "changed\n").unwrap();
        std::fs::write(
            decks.join("facts.md"),
            "---\nformat-version: 1\nid: deck-deck1\n---\n## q\na\n<!-- id: card-card1 -->\n",
        )
        .unwrap();

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );

        assert!(
            report
                .errors
                .join("\n")
                .contains("does not match its content address")
        );
    }

    #[test]
    fn doctor_rejects_an_image_owned_by_another_deck() {
        let dir = tempfile::tempdir().unwrap();
        let decks = dir.path().join(alix::workspace::DECKS);
        let other_assets = dir.path().join("assets/deck-deck2");
        std::fs::create_dir(&decks).unwrap();
        std::fs::create_dir_all(&other_assets).unwrap();
        w(dir.path(), alix::workspace::MANIFEST, "");
        let name = alix::assets::object_name(b"image", "png");
        std::fs::write(other_assets.join(&name), "image").unwrap();
        std::fs::write(
            decks.join("facts.md"),
            format!(
                "---\nformat-version: 1\nid: deck-deck1\n---\n\
                 ## q\n![diagram](assets/deck-deck2/{name})\na\n<!-- id: card-card1 -->\n"
            ),
        )
        .unwrap();

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );

        assert!(
            report
                .errors
                .join("\n")
                .contains("is not a valid deck-owned asset")
        );
    }

    fn w(dir: &Path, name: &str, content: &str) {
        std::fs::write(dir.join(name), content).unwrap();
    }

    fn bind_source(deck: &Path, topics: Vec<String>) {
        let root = alix::workspace::root_for_deck(deck).expect("a workspace member");
        let live = root.join("live");
        std::fs::create_dir_all(&live).unwrap();
        let stem = deck.file_stem().unwrap().to_string_lossy().into_owned();
        let file = live.join(format!("{stem}.txt"));
        std::fs::write(&file, format!("the source of {stem}\n")).unwrap();
        alix::sources::commands::add(
            alix::sources::commands::AddRequest {
                deck,
                files: vec![file],
                root: Some(("live".to_string(), live)),
                key: None,
                topics,
            },
            &ExamConfig::default(),
        )
        .unwrap();
    }

    fn sourced(deck: &Path) {
        alix::stamp::stamp_deck(deck).unwrap();
        let loaded = Deck::load(deck).unwrap();
        let topics = loaded
            .topic_ids()
            .into_iter()
            .enumerate()
            .filter(|(at, _)| loaded.cards.iter().any(|card| card.topic == *at))
            .filter_map(|(_, id)| id)
            .collect();
        bind_source(deck, topics);
    }

    #[test]
    fn doctor_notes_inline_emphasis_but_not_plain_text() {
        let dir = tempfile::tempdir().unwrap();
        let affected = dir.path().join("affected.md");
        let plain = dir.path().join("plain.md");
        w(
            dir.path(),
            "affected.md",
            "## Multiply three numbers\n2*3*4\n",
        );
        w(dir.path(), "plain.md", "## Add two numbers\n2 + 3 + 4\n");

        let mut affected_report = Report::default();
        deck_findings(&affected, &mut affected_report);
        assert_eq!(affected_report.notes.len(), 1);
        assert!(affected_report.notes[0].contains("Multiply three numbers"));
        assert!(affected_report.notes[0].contains(": 3 "));

        let mut plain_report = Report::default();
        deck_findings(&plain, &mut plain_report);
        assert!(plain_report.notes.is_empty());
    }

    #[test]
    fn doctor_reports_each_malformed_formula_but_not_valid_or_literal_dollars() {
        let dir = tempfile::tempdir().unwrap();
        let malformed = dir.path().join("malformed.md");
        let valid = dir.path().join("valid.md");
        w(
            dir.path(),
            "malformed.md",
            "## Front $\\frac{1$\n\
             - [x] $\\sqrt{$\n\
             - [ ] $\\left($\n\
             > note $\\begin{pmatrix}$\n",
        );
        w(
            dir.path(),
            "valid.md",
            "## Valid $x^2$ and literal prices\n$5 and $10 with unmatched $x\n",
        );

        let mut report = Report::default();
        deck_findings(&malformed, &mut report);
        deck_findings(&valid, &mut report);

        let math_warnings: Vec<&String> = report
            .warnings
            .iter()
            .filter(|warning| warning.contains("malformed LaTeX math"))
            .collect();
        assert_eq!(4, math_warnings.len(), "{:#?}", report.warnings);
        assert!(
            math_warnings
                .iter()
                .all(|warning| warning.contains("malformed.md: card at line 1"))
        );
        assert!(
            math_warnings
                .iter()
                .any(|warning| warning.contains("\\frac{1"))
        );
        assert!(
            report
                .warnings
                .iter()
                .all(|warning| !warning.contains("valid.md: card at line"))
        );
    }

    #[test]
    fn doctor_reports_malformed_cached_choices_and_keypoints() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cached.md");
        w(
            dir.path(),
            "cached.md",
            "---\nformat-version: 1\nid: deck-doctormathdeck\n---\n## q\na\n<!-- id: card-doctormath1 -->\n",
        );
        let parsed =
            alix::parser::parse("cached.md", &std::fs::read_to_string(&path).unwrap()).unwrap();
        let card = &parsed.cards[0];
        let id = card.id().unwrap();
        let deck = Deck::load(&path).unwrap();
        let mut augment = alix::augment::AugmentCache::open_for_deck(&deck).unwrap();
        augment.set_distractors(
            &id,
            vec![r"$\frac{1$".to_string()],
            card.content_fingerprint,
        );
        augment.set_keypoints(&id, vec![r"$\sqrt{$".to_string()], card.content_fingerprint);
        augment.save().unwrap();

        let mut report = Report::default();
        deck_findings(&path, &mut report);

        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.contains("generated choice"))
        );
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.contains("generated keypoint"))
        );
    }

    #[test]
    fn doctor_flags_a_dangling_requires_but_not_a_resolvable_one() {
        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), "base.md", "## a\n1\n");
        let dangling = dir.path().join("dangling.md");
        w(
            dir.path(),
            "dangling.md",
            "---\nrequires: ghost\n---\n## q\na\n",
        );
        let resolvable = dir.path().join("resolvable.md");
        w(
            dir.path(),
            "resolvable.md",
            "---\nrequires: base\n---\n## q\na\n",
        );

        let mut report = Report::default();
        deck_findings(&dangling, &mut report);
        deck_findings(&resolvable, &mut report);

        let dangling_warnings: Vec<&String> = report
            .warnings
            .iter()
            .filter(|warning| warning.contains("dangling prerequisite"))
            .collect();
        assert_eq!(1, dangling_warnings.len(), "{:#?}", report.warnings);
        assert!(
            dangling_warnings[0].contains("`ghost`"),
            "{}",
            dangling_warnings[0]
        );
    }

    const CANONICAL_ID: &str = "deck-9w2c7x4k1m8q3z5t0v6b2n4d8f";

    #[test]
    fn doctor_warns_when_a_requires_edge_resolves_to_an_unparseable_deck() {
        let dir = tempfile::tempdir().unwrap();
        w(
            dir.path(),
            "broken.md",
            &format!(
                "---\nformat-version: 1\nid: \"{CANONICAL_ID}\"\n---\n## q\na\n\
                 <!-- at: 29.rs @ xxh64:0123456789abcdef from src/x.rs:1-3 -->\n"
            ),
        );
        let by_name = dir.path().join("by-name.md");
        w(
            dir.path(),
            "by-name.md",
            "---\nrequires: broken\n---\n## q\na\n",
        );
        let by_id = dir.path().join("by-id.md");
        w(
            dir.path(),
            "by-id.md",
            &format!("---\nrequires: {CANONICAL_ID}\n---\n## q\na\n"),
        );

        let mut report = Report::default();
        deck_findings(&by_name, &mut report);
        deck_findings(&by_id, &mut report);

        let parse_warnings: Vec<&String> = report
            .warnings
            .iter()
            .filter(|warning| warning.contains("fails to parse; its errors name the fix"))
            .collect();
        assert_eq!(2, parse_warnings.len(), "{:#?}", report.warnings);
        assert!(parse_warnings[0].contains("`broken`"), "{parse_warnings:?}");
        assert!(
            parse_warnings[1].contains(&format!("`{CANONICAL_ID}`")),
            "{parse_warnings:?}"
        );
        assert!(
            !report
                .warnings
                .iter()
                .any(|warning| warning.contains("dangling prerequisite")),
            "{:#?}",
            report.warnings
        );
    }

    #[test]
    fn a_bare_token_in_requires_is_an_ordinary_dangling_filename_edge() {
        let dir = tempfile::tempdir().unwrap();
        let token = CANONICAL_ID.strip_prefix("deck-").unwrap();
        let path = dir.path().join("d.md");
        w(
            dir.path(),
            "d.md",
            &format!("---\nrequires: {token}\n---\n## q\na\n"),
        );

        let mut report = Report::default();
        deck_findings(&path, &mut report);

        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.contains("dangling prerequisite")),
            "{:#?}",
            report.warnings
        );
        assert!(
            report.notes.iter().all(|note| !note.contains(token)),
            "no note singles the bare token out: {:#?}",
            report.notes
        );
    }

    #[test]
    fn doctor_warns_on_a_dangling_id_mode_requires_and_accepts_a_resolvable_one() {
        let dir = tempfile::tempdir().unwrap();
        w(
            dir.path(),
            "base.md",
            &format!(
                "---\nformat-version: 1\nid: \"{CANONICAL_ID}\"\n---\n## a\n1\n<!-- id: card-b1 -->\n"
            ),
        );
        let resolvable = dir.path().join("resolvable.md");
        w(
            dir.path(),
            "resolvable.md",
            &format!("---\nrequires: {CANONICAL_ID}\n---\n## q\na\n"),
        );
        let dangling = dir.path().join("dangling.md");
        w(
            dir.path(),
            "dangling.md",
            "---\nrequires: deck-zzzzzzzzzzzzzzzzzzzzzzzzzz\n---\n## q\na\n",
        );

        let mut report = Report::default();
        deck_findings(&resolvable, &mut report);
        deck_findings(&dangling, &mut report);

        let dangling_warnings: Vec<&String> = report
            .warnings
            .iter()
            .filter(|warning| warning.contains("dangling prerequisite"))
            .collect();
        assert_eq!(1, dangling_warnings.len(), "{:#?}", report.warnings);
        assert!(
            report
                .warnings
                .iter()
                .all(|warning| !warning.contains("fails to parse")),
            "the required deck itself parses: {:#?}",
            report.warnings
        );
        assert!(
            dangling_warnings[0].contains("deck-zzzzzzzzzzzzzzzzzzzzzzzzzz"),
            "{}",
            dangling_warnings[0]
        );
        assert!(
            dangling_warnings[0]
                .contains("write the `.md` extension (`deck-zzzzzzzzzzzzzzzzzzzzzzzzzz.md`)"),
            "{}",
            dangling_warnings[0]
        );
    }

    #[test]
    fn doctor_rejects_a_pasted_card_id_in_requires_as_wrong_type() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("d.md");
        w(
            dir.path(),
            "d.md",
            "---\nrequires: card-9w2c7x4k1m8q3z5t0v6b2n4d8f\n---\n## q\na\n",
        );

        let mut report = Report::default();
        deck_findings(&path, &mut report);

        let errors = report.errors.join("\n");
        assert!(errors.contains("card id"), "{errors}");
        assert!(errors.contains("never a prerequisite"), "{errors}");
    }

    #[test]
    fn doctor_hints_when_a_filename_mode_requires_looks_like_a_truncated_id() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("d.md");
        w(
            dir.path(),
            "d.md",
            "---\nrequires: deck-9w2c7x4k1m8q3z5t0v6b2n4d8\n---\n## q\na\n",
        );

        let mut report = Report::default();
        deck_findings(&path, &mut report);

        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.contains("dangling prerequisite")),
            "{:#?}",
            report.warnings
        );
        assert!(
            report
                .notes
                .iter()
                .any(|note| note.contains("truncated or malformed")),
            "{:#?}",
            report.notes
        );
    }

    #[test]
    fn a_trace_checkpoint_without_a_locator_is_reported_at_its_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("walk.md");
        w(
            dir.path(),
            "walk.md",
            "---\nformat-version: 1\nid: \"deck-3nmmy2qkrw2trvvrmbm7ajry9t\"\ntrace: a walk\n---\n## step\na\n<!-- id: card-4jkya9q3m8z0tw5v9y2b4n6d8f -->\n",
        );

        let mut report = Report::default();
        deck_findings(&path, &mut report);

        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.contains("checkpoint at line 6: no `at:` locator")),
            "{:#?}",
            report.warnings
        );
    }

    #[test]
    fn a_requirement_on_a_trace_gates_no_exam_and_doctor_names_the_trace_case() {
        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), "alix.toml", "");
        let decks = dir.path().join("decks");
        std::fs::create_dir_all(&decks).unwrap();
        w(
            &decks,
            "trace.md",
            "---\ntrace: how the request flows\n---\n## enter\nrequest enters\n",
        );
        let exam_path = decks.join("exam.md");
        w(
            &decks,
            "exam.md",
            "---\nrequires: trace\n---\n## explain\nanswer\n",
        );
        sourced(&exam_path);
        let exam = alix::deck::Deck::load(&exam_path).unwrap();
        let store = alix::store::Store::open(dir.path().join("progress.json")).unwrap();

        assert!(!alix::deck::is_locked(&exam, Some(dir.path()), &store));

        let mut report = Report::default();
        deck_findings(&exam_path, &mut report);
        let warning = report
            .warnings
            .iter()
            .find(|warning| warning.contains("requires") && warning.contains("trace"))
            .expect("the non-gating trace requirement is explained");
        assert!(warning.contains("trace deck"), "{warning}");
        assert!(warning.contains("convert it to a fact deck"), "{warning}");
    }

    #[test]
    fn doctor_reports_a_file_shadowing_a_required_deck_id() {
        let dir = tempfile::tempdir().unwrap();
        w(
            dir.path(),
            "base.md",
            &format!(
                "---\nformat-version: 1\nid: \"{CANONICAL_ID}\"\n---\n## a\n1\n<!-- id: card-b1 -->\n"
            ),
        );
        w(
            dir.path(),
            &format!("{CANONICAL_ID}.md"),
            "## impostor\na\n",
        );
        let path = dir.path().join("d.md");
        w(
            dir.path(),
            "d.md",
            &format!("---\nrequires: {CANONICAL_ID}\n---\n## q\na\n"),
        );

        let mut report = Report::default();
        deck_findings(&path, &mut report);

        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.contains("the id wins")
                    && warning.contains(&format!("write `{CANONICAL_ID}.md` to require the file"))),
            "{:#?}",
            report.warnings
        );
        assert!(
            report
                .warnings
                .iter()
                .all(|warning| !warning.contains("fails to parse")),
            "the required deck itself parses: {:#?}",
            report.warnings
        );
        assert!(
            !report
                .warnings
                .iter()
                .any(|warning| warning.contains("dangling prerequisite")),
            "{:#?}",
            report.warnings
        );
    }

    #[test]
    fn a_dormant_template_base_id_is_not_an_orphan() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let decks = dir.join("decks");
        std::fs::create_dir(&decks).unwrap();
        w(dir, "alix.toml", "title = \"Regions\"\n");
        w(
            &decks,
            "regions.md",
            "---\nformat-version: 1\nid: deck-regiondoc\n---\n## anatomy\nthe lunate is carpal\n<!-- blank: span hidden=\"lunate\" b:a1b2c3 -->\n<!-- id: card-parent1 -->\n",
        );
        let mut store = alix::store::Store::open_deck(
            dir.join(".alix/progress/deck-regiondoc.json"),
            "deck-regiondoc",
            "regions.md",
        )
        .unwrap();
        store.get_or_insert("card-parent1");
        store.save().unwrap();

        let report = workspace_findings(dir, DriftChecks::default(), Some(&ExamConfig::default()));
        assert!(
            report.errors.is_empty(),
            "the fixture itself must be clean: {:?}",
            report.errors
        );
        let warnings = report.warnings.join("\n");
        assert!(
            !warnings.contains("orphaned store key (card) `card-parent1`"),
            "a blank template's base id is a reserved live identity: {warnings}"
        );
    }

    #[test]
    fn doctor_flags_the_full_check_set() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let decks = dir.join("decks");
        std::fs::create_dir(&decks).unwrap();
        w(dir, "alix.toml", "title = \"Check Set\"\n");
        w(&decks, "bad-token.md", "## q\na\n<!-- id: BAD1 -->\n");
        w(
            &decks,
            "bad-value.md",
            "---\nreveal: bogus\n---\n## q\na\n<!-- id: card-bv1 -->\n",
        );
        w(
            &decks,
            "dup-deck.md",
            "---\nformat-version: 1\nid: deck-dupdeck\n---\n## q\na\n<!-- id: card-dd1 -->\n",
        );
        w(
            &decks,
            "dup-deck copy.md",
            "---\nformat-version: 1\nid: deck-dupdeck\n---\n## q\na\n<!-- id: card-dd1 -->\n",
        );
        w(
            &decks,
            "card-dup.md",
            "---\nformat-version: 1\nid: deck-cda\n---\n## q\na\n<!-- id: card-cshared -->\n",
        );
        w(
            &decks,
            "card-dup copy.md",
            "---\nformat-version: 1\nid: deck-cdb\n---\n## q\nb\n<!-- id: card-cshared -->\n",
        );
        w(
            &decks,
            "unspliceable.md",
            "---\n{link: [a]}\n---\n## q\nb\n<!-- id: card-uq1 -->\n",
        );
        w(
            &decks,
            "indented.md",
            "## real\n  ## not a front\nanswer\n<!-- id: card-ind1 -->\n",
        );
        w(
            &decks,
            "imgcard.md",
            "## pic\nphoto\n![](missing.png)\n<!-- id: card-img1 -->\n",
        );
        w(
            &decks,
            "fresh.md",
            "---\nformat-version: 1\nid: \"deck-fresh\"\n---\n## q\na\n",
        );
        w(
            &decks,
            "trace-bad.md",
            "---\ntrace: a walk\ncite:\n  - src: .\n---\n## hop\nstep\n<!-- id: card-thop1 -->\n<!-- at: src:trace-src.txt:5-6 -->\n",
        );
        w(dir, "trace-src.txt", "one\ntwo\n");
        w(
            &decks,
            "at-dangling.md",
            "---\ncite:\n  - src: .\n---\n## cited\nb\n<!-- at: src:missing.rs:1-2 -->\n<!-- id: card-atd1 -->\n",
        );
        w(&decks, "sourceless.md", "## a\n1\n<!-- id: card-sla1 -->\n");
        w(
            &decks,
            "gated.md",
            "---\nformat-version: 1\nid: deck-gated\nrequires: sourceless\n---\n## b\n1\n<!-- id: card-gtd1 -->\n",
        );
        bind_source(&decks.join("gated.md"), vec!["deck-gated".to_string()]);

        let mut store = alix::store::Store::open_deck(
            dir.join(".alix/progress/orphan-owner.json"),
            "orphan-owner",
            "orphan-owner.md",
        )
        .unwrap();
        store.get_or_insert("orphancard");
        store.set_last_launch("orphan-owner", alix::depth::Launch::Recall);
        store.save().unwrap();

        let report = workspace_findings(dir, DriftChecks::default(), Some(&ExamConfig::default()));
        let errors = report.errors.join("\n");
        let warnings = report.warnings.join("\n");

        assert!(
            errors.contains("must hold a base `card-<token>` id"),
            "invalid token: {errors}"
        );
        assert!(
            errors.contains("invalid value"),
            "bad directive value: {errors}"
        );
        assert!(warnings.contains("duplicate deck token"), "{warnings}");
        assert!(warnings.contains("duplicate card token"), "{warnings}");
        assert!(
            warnings.contains("not canonical"),
            "non-canonical token: {warnings}"
        );
        assert!(warnings.contains("orphaned store key (card)"), "{warnings}");
        assert!(warnings.contains("orphaned store key (deck)"), "{warnings}");
        assert!(
            warnings.contains("fresh tokens were minted"),
            "coarse fresh-mint: {warnings}"
        );
        assert!(
            warnings.contains("not a block mapping"),
            "unspliceable: {warnings}"
        );
        assert!(warnings.contains("indented `##`"), "{warnings}");
        assert!(warnings.contains("missing image"), "{warnings}");
        assert!(
            errors.contains("trace-src.txt:5-6") && errors.contains("2 line(s)"),
            "trace-locator: a live range past the end is an error: {errors}"
        );
        assert!(
            !warnings.contains("2 line(s)"),
            "trace-locator: never also a warning: {warnings}"
        );
        assert!(
            errors.contains("is not found under `cite:` root"),
            "dangling live `at:` citation is an error: {errors}"
        );
        assert!(
            warnings.contains("requires ungrounded") && warnings.contains("`sourceless`"),
            "dead `requires:`: {warnings}"
        );
        assert!(
            warnings.contains("card content without ids"),
            "unstamped warning: {warnings}"
        );
        assert!(
            warnings.contains("is not the last line of its card"),
            "misplaced id marker: {warnings}"
        );
    }

    #[test]
    fn doctor_accepts_a_canonically_closed_id_marker_without_warning() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        w(
            dir,
            "facts.md",
            "---\nformat-version: 1\nid: deck-deck1\ncite:\n  - src: .\n---\n## q\na\n<!-- at: src:notes.md:1 -->\n<!-- id: card-card1 -->\n",
        );
        w(dir, "notes.md", "one\n");

        let report = workspace_findings(dir, DriftChecks::default(), Some(&ExamConfig::default()));

        assert!(
            !report
                .warnings
                .iter()
                .any(|warning| warning.contains("is not the last line of its card")),
            "canonical marker flagged: {:#?}",
            report.warnings
        );
    }

    #[test]
    fn doctor_reports_orphaned_state_documents_and_sync_conflicts() {
        let dir = tempfile::tempdir().unwrap();
        w(
            dir.path(),
            "deck.md",
            "---\nformat-version: 1\nid: deck-deck1\n---\n## q\na\n<!-- id: card-card1 -->\n",
        );
        let user_root = dir.path();
        alix::state::open_store(&dir.path().join("deck.md"), user_root)
            .unwrap()
            .save()
            .unwrap();
        let orphan_path = dir.path().join("augment/deck-orphan.json");
        alix::augment::AugmentCache::open_deck(&orphan_path, "deck-orphan")
            .unwrap()
            .save()
            .unwrap();
        let conflict = dir
            .path()
            .join(".alix/progress/deck-deck1.sync-conflict-20260725-phone.json");
        w(
            dir.path(),
            ".alix/progress/deck-deck1.sync-conflict-20260725-phone.json",
            "{}",
        );
        w(dir.path(), ".alix/progress/deck-deck1.json.bak", "{}");

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );
        let warnings = report.warnings.join("\n");

        assert!(warnings.contains("orphaned augmentation document"));
        assert!(warnings.contains(&conflict.display().to_string()));
        assert!(
            !warnings.contains("json.bak"),
            "a push backup is never reported as a conflict: {warnings}"
        );
    }

    #[test]
    fn a_bare_token_state_document_is_reported_generically() {
        let dir = tempfile::tempdir().unwrap();
        w(dir.path(), "alix.toml", "");
        std::fs::create_dir_all(dir.path().join(".alix/progress")).unwrap();
        w(
            &dir.path().join(".alix/progress"),
            "mathdeck.json",
            r#"{"version":1,"deck_id":"mathdeck","subject":"math.md","revision":1,"cards":{},"records":{},"writer":null}"#,
        );

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );

        assert!(
            report
                .warnings
                .iter()
                .chain(&report.errors)
                .any(|finding| finding.contains("mathdeck.json")),
            "the document must be reported: {:#?} {:#?}",
            report.warnings,
            report.errors
        );
        assert!(
            !report
                .warnings
                .iter()
                .chain(&report.errors)
                .chain(&report.notes)
                .any(|finding| finding.contains("un-converted")),
            "no retired-format vocabulary: {:#?} {:#?}",
            report.warnings,
            report.errors
        );
    }

    #[test]
    fn doctor_flags_a_cite_root_pointing_into_assets() {
        let dir = tempfile::tempdir().unwrap();
        let decks = dir.path().join(alix::workspace::DECKS);
        std::fs::create_dir(&decks).unwrap();
        w(dir.path(), alix::workspace::MANIFEST, "");
        let assets = dir.path().join("assets/deck-deck1");
        std::fs::create_dir_all(&assets).unwrap();
        let name = alix::assets::object_name(b"excerpt\n", "md");
        std::fs::write(assets.join(&name), "excerpt\n").unwrap();
        w(
            &decks,
            "facts.md",
            "---\nformat-version: 1\nid: deck-deck1\ncite:\n  - src: assets/deck-deck1\n---\n\
             ## q\na\n<!-- id: card-card1 -->\n",
        );

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );

        assert!(
            report.warnings.iter().any(|warning| warning
                .contains("`cite:` root `src` points into `assets/`")
                && warning.contains("keeps its real source")),
            "a root into assets: {:#?}",
            report.warnings
        );
    }

    #[test]
    fn doctor_clean_workspace_has_no_warnings() {
        let dir = tempfile::tempdir().unwrap();
        let decks = dir.path().join(alix::workspace::DECKS);
        std::fs::create_dir(&decks).unwrap();
        w(dir.path(), alix::workspace::MANIFEST, "");
        w(
            &decks,
            "facts.md",
            "---\nformat-version: 1\nid: \"deck-3nmmy2qkrw2trvvrmbm7ajry9t\"\n---\n## q\na\n<!-- id: card-4jkya9q3m8z0tw5v9y2b4n6d8f -->\n",
        );

        let report = workspace_findings(
            dir.path(),
            DriftChecks::default(),
            Some(&ExamConfig::default()),
        );

        assert!(
            report.warnings.is_empty() && report.errors.is_empty(),
            "a clean workspace has no finding: {:#?} {:#?}",
            report.warnings,
            report.errors
        );
    }

    #[test]
    fn cite_locator_repair_is_explicit_and_preserves_card_identity() {
        let dir = tempfile::tempdir().unwrap();
        w(
            dir.path(),
            "code.rs",
            "inserted\nalpha\nfn answer() {\n    42\n}\nomega\n",
        );
        let expected = alix::source::Excerpt {
            path: PathBuf::from("code.rs"),
            lines: vec![(2, "fn answer() {".into()), (3, "    42".into())],
            truncated: false,
        };
        let fingerprint =
            alix::source::format_locator_fingerprint(alix::source::excerpt_fingerprint(&expected));
        let deck_path = dir.path().join("deck.md");
        w(
            dir.path(),
            "deck.md",
            &format!(
                "---\nformat-version: 1\nid: \"deck-deck1\"\ncite:\n  - src: .\n---\n\
                 ## q\nanswer\n<!-- at: src:code.rs:2-3 fingerprint: {fingerprint} -->\n\
                 <!-- id: card-card1 -->\n"
            ),
        );

        let before = std::fs::read_to_string(&deck_path).unwrap();
        let mut report = Report::default();
        deck_findings(&deck_path, &mut report);
        assert!(
            report
                .warnings
                .join("\n")
                .contains("moved to `src:code.rs:3-4`"),
            "{:?}",
            report.warnings
        );
        assert_eq!(before, std::fs::read_to_string(&deck_path).unwrap());

        repair_cite_locators(std::slice::from_ref(&deck_path)).unwrap();
        let after = std::fs::read_to_string(&deck_path).unwrap();
        assert!(after.contains(&format!(
            "<!-- at: src:code.rs:3-4 fingerprint: {fingerprint} -->"
        )));
        assert!(after.contains("<!-- id: card-card1 -->"));
        assert_eq!(
            Some("card-card1".to_string()),
            Deck::load(&deck_path).unwrap().cards[0].id()
        );
    }

    #[test]
    fn a_sampling_key_that_can_affect_nothing_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let head = "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n";
        let table = "| w | m |\n|---|---|\n| a | alpha | <!-- r:aaaaaa -->\n<!-- id: card-4jkya9q3m8z0tw5v9y2b4n6d8f -->\n";
        // (deck body, warning expected)
        let cases = [
            (
                format!("{head}sampling: off\n---\n## q\na\n<!-- id: card-q1x -->\n"),
                true,
            ),
            (format!("{head}sampling: off\n---\n{table}"), false),
            (
                format!("{head}---\n## q\na\n<!-- id: card-q1x -->\n"),
                false,
            ),
            (
                format!("{head}---\n## q\na\n<!-- sampling: off -->\n<!-- id: card-q1x -->\n"),
                true,
            ),
        ];
        for (index, (text, expected)) in cases.iter().enumerate() {
            let path = dir.path().join(format!("d{index}.md"));
            std::fs::write(&path, text).unwrap();
            let mut report = Report::default();
            deck_findings(&path, &mut report);
            let warned = report
                .warnings
                .iter()
                .any(|w| w.contains("`sampling:` has no effect"));
            assert_eq!(*expected, warned, "case {index}: {:?}", report.warnings);
        }
    }

    #[test]
    fn unstamped_table_rows_are_reported_as_content_without_ids() {
        let dir = tempfile::tempdir().unwrap();
        let head = "---\nformat-version: 1\nid: deck-tbl\n---\n";
        let rows = "| a | alpha | <!-- r:aaaaaa -->\n| b | beta |\n| c | gamma |\n";
        let container = "<!-- id: card-4jkya9q3m8z0tw5v9y2b4n6d8f -->\n";

        // With a container id, only the stamp-less rows lack identity.
        let path = dir.path().join("partly.md");
        std::fs::write(
            &path,
            format!("{head}| w | m |\n|---|---|\n{rows}<!-- cards -->\n{container}"),
        )
        .unwrap();
        let mut report = Report::default();
        deck_findings(&path, &mut report);
        assert!(
            report
                .warnings
                .iter()
                .any(|w| w.contains("2 entries are card content without ids")),
            "{:?}",
            report.warnings
        );

        // Without one, no row can compose an id, so every row is reported.
        let path = dir.path().join("none.md");
        std::fs::write(
            &path,
            format!("{head}| w | m |\n|---|---|\n{rows}<!-- cards -->\n"),
        )
        .unwrap();
        let mut report = Report::default();
        deck_findings(&path, &mut report);
        assert!(
            report
                .warnings
                .iter()
                .any(|w| w.contains("3 entries are card content without ids")),
            "{:?}",
            report.warnings
        );

        // Stamping resolves both: no unstamped warning survives an init.
        for name in ["partly.md", "none.md"] {
            let path = dir.path().join(name);
            alix::stamp::stamp_deck(&path).unwrap();
            let mut after = Report::default();
            deck_findings(&path, &mut after);
            assert!(
                !after
                    .warnings
                    .iter()
                    .any(|w| w.contains("content without ids")),
                "{name}: {:?}",
                after.warnings
            );
        }
    }

    #[test]
    fn an_ignored_cards_progress_is_not_an_orphan() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let decks = dir.join("decks");
        std::fs::create_dir(&decks).unwrap();
        w(dir, "alix.toml", "title = \"Drafts\"\n");
        w(
            &decks,
            "drafts.md",
            "---\nformat-version: 1\nid: deck-draftdoc\n---\n## live\na\n<!-- id: card-live1 -->\n## draft\nb\n<!-- ignore -->\n<!-- id: card-draft1 -->\n",
        );
        let mut store = alix::store::Store::open_deck(
            dir.join(".alix/progress/deck-draftdoc.json"),
            "deck-draftdoc",
            "drafts.md",
        )
        .unwrap();
        store.get_or_insert("card-draft1");
        store.save().unwrap();

        let report = workspace_findings(dir, DriftChecks::default(), Some(&ExamConfig::default()));
        assert!(
            report.errors.is_empty(),
            "the fixture itself must be clean: {:?}",
            report.errors
        );
        let warnings = report.warnings.join("\n");
        assert!(
            !warnings.contains("orphaned store key (card) `card-draft1`"),
            "ignoring is not deleting, so the history stays owned: {warnings}"
        );
    }

    #[test]
    fn an_ignored_card_without_an_id_counts_as_unstamped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("drafts.md");
        w(
            dir.path(),
            "drafts.md",
            "---\nformat-version: 1\nid: deck-ready\n---\n## q\na\n<!-- id: card-ready -->\n## draft\nb\n<!-- ignore -->\n",
        );

        let mut report = Report::default();
        deck_findings(&path, &mut report);

        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.contains("1 entries are card content without ids")),
            "{:#?}",
            report.warnings
        );
    }
}
