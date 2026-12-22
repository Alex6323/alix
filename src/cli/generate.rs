use std::path::{Path, PathBuf};

use alix::{
    config::{Config, ProfileSelection},
    deck::Deck,
    generate, library, math, parser,
};
use anyhow::{Context, Result, bail};

use crate::{
    GenerateCommonArgs, GenerateDeckArgs, GenerateWorkspaceArgs,
    common::{
        confirm, deck_out_dir, deck_output_target, deck_output_target_in_root, preflight_source,
        store_for,
    },
};

fn prepare(
    common: &GenerateCommonArgs,
    selected: &Config,
) -> Result<(Config, generate::GenerationSpec)> {
    let mut config = selected.clone();
    config.ask.progress = true;
    config.ask.idle_timeout_secs = config.generate.idle_timeout();
    if let Some(link) = common.links.iter().find(|link| !alix::deck::is_url(link)) {
        bail!("`--link` must be an http or https URL: `{link}`");
    }
    let goal = common.goal.as_deref().unwrap_or(generate::DEFAULT_GOAL);
    let mut spec = generate::GenerationSpec::from_config(goal, &config.generate);
    if let Some(language) = common.language.as_deref() {
        let language = language.trim();
        if language.is_empty() {
            bail!("`--language` cannot be empty");
        }
        spec.language = Some(language.to_string());
    }
    if let Some(audience) = common.audience.as_deref() {
        let audience = audience.trim();
        if audience.is_empty() {
            bail!("`--audience` cannot be empty");
        }
        spec.audience = Some(audience.to_string());
    }
    if let Some(style) = common.card_style {
        spec.card_style = style;
    }
    Ok((config, spec))
}

pub(crate) fn deck_cmd(args: GenerateDeckArgs, selection: &ProfileSelection) -> Result<()> {
    let (config, spec) = prepare(&args.common, &selection.config)?;
    let src_path = PathBuf::from(&args.source);

    if existing_trace_deck(&src_path) {
        let deck = Deck::load(&src_path)?;
        return trace_build(
            &src_path,
            &deck,
            args.common.yes,
            args.force,
            &config,
            &selection.name,
        );
    }

    if args.trace {
        if args.plan {
            return trace_suggest(&args.source, args.common.yes, &config);
        }
        return generate_trace(
            &args,
            &config,
            &spec,
            &selection.decks_root,
            &selection.name,
        );
    }

    generate_single_deck(&args, &config, &spec, &selection.decks_root)
}

pub(crate) fn existing_trace_deck(path: &Path) -> bool {
    path.is_file()
        && path.extension().is_some_and(|e| e == "md")
        && std::fs::read_to_string(path).is_ok_and(|t| {
            alix::parser::parse("stub.md", &t).is_ok_and(|d| d.frontmatter.trace.is_some())
        })
}

pub(crate) fn workspace_cmd(
    args: GenerateWorkspaceArgs,
    selection: &ProfileSelection,
) -> Result<()> {
    let (config, spec) = prepare(&args.common, &selection.config)?;
    if !Path::new(&args.source).is_dir() {
        bail!(
            "a workspace is built from a directory of sources; for a single page or file run \
             `alix deck generate {}`",
            args.source
        );
    }
    let source = canonical_source(&args.source);
    // Confirm before any exploration call, so a decline never spends a
    // paid backend request.
    if !args.plan {
        let dest = workspace_dest(args.into.as_deref(), &selection.decks_root, &source)?;
        alix::explore::refuse_occupied_destination(&dest)?;
        let staging = staging_dir_for(&dest);
        if !confirm_stale_staging(&staging, args.common.yes)? {
            println!("Cancelled.");
            return Ok(());
        }
        let _ = std::fs::remove_dir_all(&staging);
    }
    preflight_source(&source, config.ask.preflight_threshold, args.common.yes)?;
    eprintln!(
        "Exploring {source} for a learning plan toward \"{}\" (one pass — \
         this can take a minute)…",
        spec.goal
    );
    let plan = alix::explore::explore(&source, &spec, &config.trace, &config.ask)?;
    let items = alix::explore::parse_plan(&plan).len();
    println!("{plan}");
    if args.plan {
        return Ok(());
    }
    build_workspace(
        &args,
        &config,
        &selection.name,
        &selection.decks_root,
        &source,
        &spec,
        items,
    )
}

// Resolved before any backend call so a missing workspace or an existing deck
// fails in milliseconds instead of after a paid generation.
fn resolve_destination(
    into: Option<&Path>,
    force: bool,
    decks_root: &Path,
    name: &str,
) -> Result<(PathBuf, PathBuf)> {
    let dir = deck_out_dir(into, decks_root)?;
    let target = deck_output_target(&dir, name)?;
    if target.exists() && !force {
        bail!(
            "{} already exists; pass --force to overwrite",
            target.display()
        );
    }
    Ok((dir, target))
}

fn canonical_source(source: &str) -> String {
    let path = Path::new(source);
    if path.exists() {
        std::fs::canonicalize(path)
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| source.to_string())
    } else {
        source.to_string()
    }
}

fn workspace_dest(into: Option<&Path>, decks_root: &Path, source: &str) -> Result<PathBuf> {
    Ok(match into {
        Some(dir) => {
            let dir = std::path::absolute(dir)
                .with_context(|| format!("cannot resolve `{}`", dir.display()))?;
            if dir.file_name().is_none() {
                bail!(
                    "`{}` names no folder; give the workspace folder by name",
                    dir.display()
                );
            }
            dir
        }
        None => {
            let name = Path::new(source)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("workspace");
            decks_root.join(name)
        }
    })
}

/// Dot-prefixed so `picker::dir_candidates` skips it.
fn staging_dir_for(dir: &Path) -> PathBuf {
    let staging_name = format!(
        ".{}.building",
        dir.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("workspace")
    );
    dir.with_file_name(staging_name)
}

fn confirm_stale_staging(staging: &Path, yes: bool) -> Result<bool> {
    let has_files = std::fs::read_dir(staging).is_ok_and(|mut entries| entries.next().is_some());
    if !has_files {
        return Ok(true);
    }
    confirm(
        &format!(
            "{} holds files from a previous build — wipe them and rebuild?",
            staging.display()
        ),
        yes,
    )
}

fn build_workspace(
    args: &GenerateWorkspaceArgs,
    config: &Config,
    profile: &str,
    decks_root: &Path,
    source: &str,
    spec: &generate::GenerationSpec,
    items: usize,
) -> Result<()> {
    let dir = workspace_dest(args.into.as_deref(), decks_root, source)?;
    if !confirm(
        &format!(
            "Build {items} items into {} (several AI calls, a few minutes)?",
            dir.display()
        ),
        args.common.yes,
    )? {
        println!("Cancelled. `--plan` prints the plan without building.");
        return Ok(());
    }
    eprintln!(
        "Exploring {source} and filling the workspace toward \"{}\" (explore \
         + fill in one session; this can take a few minutes)…",
        spec.goal
    );
    let (plan, filled) = alix::explore::explore_and_fill(source, spec, &config.trace, &config.ask)?;
    println!("{plan}");

    let staging = staging_dir_for(&dir);
    let _ = std::fs::remove_dir_all(&staging);
    let materialized = alix::explore::materialize(
        &plan,
        &staging,
        &spec.goal,
        args.title.as_deref(),
        source,
        &args.common.links,
        Some(&filled),
        &config.exam,
    )?;
    let frozen = alix::explore::freeze_workspace(&staging)?;
    if !frozen.failed.is_empty() {
        bail!(
            "the generated workspace was not published because its evidence could not be frozen:\n{}",
            frozen.failed.join("\n")
        );
    }
    alix::explore::publish_built(&staging, &dir)?;

    let total = materialized.traces + materialized.decks;
    let stubs = total - materialized.filled;
    println!(
        "\n{BOLD}Built {total} files{RESET} in {} — {} filled, {stubs} stub(s) \
         ({} traces, {} decks).",
        dir.display(),
        materialized.filled,
        materialized.traces,
        materialized.decks,
    );
    if materialized.sources > 0 {
        println!(
            "{DIM}Froze {} source file(s) for the exam.{RESET}",
            materialized.sources
        );
    }
    for line in &materialized.over_limit {
        eprintln!("warning: {line}");
    }
    if frozen.files > 0 {
        println!(
            "{DIM}Froze {} source and image asset(s) for {} deck(s) into {}/assets.{RESET}",
            frozen.files,
            frozen.decks,
            dir.display(),
        );
    }
    match args.icon.as_deref() {
        Some(src) => match alix::icon::install(&dir, src) {
            Ok(_) => println!(
                "{DIM}Installed the workspace icon into {}/assets.{RESET}",
                dir.display()
            ),
            Err(e) => eprintln!("warning: could not install the workspace icon: {e:#}"),
        },
        None => match alix::icon::generate(&dir, None, &config.ask) {
            Ok(_) => println!(
                "{DIM}Drew a workspace icon into {}/assets.{RESET}",
                dir.display()
            ),
            Err(e) => eprintln!("warning: could not draw a workspace icon: {e:#}"),
        },
    }
    println!("{DIM}Open it:  alix profile {profile}{RESET}");
    Ok(())
}

fn generate_single_deck(
    args: &GenerateDeckArgs,
    config: &Config,
    spec: &generate::GenerationSpec,
    decks_root: &Path,
) -> Result<()> {
    let mut gen_cfg = config.generate.clone();
    if let Some(cards) = args.cards {
        gen_cfg.max_cards = cards;
    }

    let source = if std::path::Path::new(&args.source).exists() {
        std::fs::canonicalize(&args.source)
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| args.source.clone())
    } else {
        args.source.clone()
    };

    let name = match &args.output {
        Some(name) => name.clone(),
        None => generate::deck_name(&source),
    };
    let name = if name.ends_with(".md") {
        name
    } else {
        format!("{name}.md")
    };
    let destination = if args.print {
        None
    } else {
        Some(resolve_destination(
            args.into.as_deref(),
            args.force,
            decks_root,
            &name,
        )?)
    };

    let root = if alix::deck::is_url(&source) {
        None
    } else {
        let deck_path = destination
            .as_ref()
            .map_or_else(|| PathBuf::from(&name), |(_, target)| target.clone());
        Some(facts_root(&deck_path, &source)?)
    };

    let spec = &generate::GenerationSpec {
        diagrams: destination
            .as_ref()
            .is_some_and(|(dir, _)| generate::diagrams_drawn_in(dir)),
        ..spec.clone()
    };

    preflight_source(&source, config.ask.preflight_threshold, args.common.yes)?;
    eprintln!("Generating a deck from {source} (this can take a minute)…");
    let mut reply = generate::generate_deck(&source, root.as_ref(), &gen_cfg, &config.ask, spec)?;
    if !args.common.links.is_empty() {
        reply.text = alix::deck::with_added_links(&reply.text, &args.common.links)?;
    }

    if args.review || gen_cfg.review {
        eprintln!("Reviewing the deck to remove redundant cards…");
        reply = generate::review_deck(
            &reply.text,
            reply.sources.as_deref(),
            &gen_cfg,
            &config.ask,
            spec,
        )?;
    }
    let mut text = reply.text.clone();
    if let Some(root) = &root {
        text = generate::declare_root(&text, root)?;
    }

    let parsed = parser::parse(&name, &text);

    if args.print {
        print!("{text}");
        if !text.ends_with('\n') {
            println!();
        }
        match parser::parse_str(&name, &text) {
            Ok(cards) => {
                warn_over_max(cards.len(), gen_cfg.max_cards);
                eprintln!("({} cards, not written; --print)", cards.len());
            }
            Err(e) => eprintln!("(warning: does not parse yet: {e})"),
        }
        if let Ok(deck) = &parsed
            && let Err(diagnostic) = math::validate_generated(&deck.cards)
        {
            eprintln!("(warning: generated deck has invalid LaTeX math: {diagnostic})");
        }
        return Ok(());
    }

    if let Ok(deck) = &parsed
        && let Err(diagnostic) = math::validate_generated(&deck.cards)
    {
        bail!("generated deck `{name}` has invalid LaTeX math: {diagnostic}");
    }

    let (dir, target) = destination.expect("resolved above unless --print returned early");
    let sourced = match &root {
        Some(root) if alix::workspace::root_for_member_dir(&dir).is_some() => {
            Some(generate::generated_sources(&source, root, &reply, &text)?)
        }
        Some(_) => {
            eprintln!(
                "note: {} is not in a workspace, so the files it was generated from were not \
                 frozen as its sources and it has no exam",
                target.display()
            );
            None
        }
        None => None,
    };
    let exam = config
        .exam
        .clone()
        .for_workspace(&alix::workspace::content_root(&target));
    if target.exists() {
        let mut store = store_for(std::slice::from_ref(&target))?;
        let report = match sourced {
            Some((deck, root)) => {
                let (report, added) = library::replace_sourced_deck(
                    &dir,
                    &name,
                    &deck.text,
                    &deck.topic_sources,
                    root,
                    &exam,
                    &mut store,
                )?;
                warn_sources(&added);
                report
            }
            None => library::replace_deck(&dir, &name, &text, &mut store)?,
        };
        if Path::new(&source).exists() {
            alix::source::stamp_citations(&target)?;
        }
        warn_over_max(report.minted, gen_cfg.max_cards);
        println!(
            "Replaced {}: {} cards, wiped progress for {} card(s).",
            target.display(),
            report.minted,
            report.wiped_cards
        );
        return Ok(());
    }
    let placed = match sourced {
        Some((deck, root)) => {
            let (placed, added) = library::place_sourced_deck(
                &dir,
                &name,
                &deck.text,
                &deck.topic_sources,
                root,
                &exam,
            )?;
            warn_sources(&added);
            placed
        }
        None => library::place_deck(&dir, &name, &text)?,
    };
    match placed.parse_error {
        None => {
            if Path::new(&source).exists() {
                alix::source::stamp_citations(&placed.path)?;
            }
            warn_over_max(placed.cards, gen_cfg.max_cards);
            println!("Wrote {} cards to {}", placed.cards, placed.path.display());
            Ok(())
        }
        Some(e) => bail!(
            "Saved the generated deck to {}, but it does not parse yet:\n  {e}\n\
             Fix that line and run `alix doctor {}`.",
            placed.path.display(),
            placed.path.display()
        ),
    }
}

fn facts_root(deck_path: &Path, source: &str) -> Result<alix::cite::GeneratedRoot> {
    let input = Path::new(source);
    let input_dir = if input.is_file() {
        input.parent().unwrap_or(input)
    } else {
        input
    };
    Ok(alix::cite::generated_root_for_deck(
        deck_path,
        &[],
        input_dir,
        &input_dir.display().to_string(),
    )?)
}

const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";
const RESET: &str = "\x1b[0m";

fn warn_sources(added: &alix::sources::commands::AddReport) {
    println!(
        "{DIM}Froze {} source file(s) for the exam.{RESET}",
        added.added.len()
    );
    for line in &added.over_limit {
        eprintln!("warning: {line}");
    }
}

/// max_cards is a soft ceiling: an overshoot is kept and reported, never cut.
fn warn_over_max(cards: usize, max_cards: usize) {
    if cards > max_cards {
        eprintln!(
            "warning: generated {cards} cards, above the configured max_cards = {max_cards} \
             (a soft ceiling; all cards kept)"
        );
    }
}

fn trace_build(
    deck_path: &Path,
    deck: &Deck,
    yes: bool,
    force: bool,
    config: &Config,
    profile: &str,
) -> Result<()> {
    if !deck.is_trace() {
        bail!(
            "{} declares no `trace:` — add the path you want to understand \
             (e.g. a frontmatter `trace: how X becomes Y`), then build it",
            deck.subject
        );
    }
    let roots = alix::cite::CitationRoots::for_deck(deck);
    let Some(first) = roots.first()? else {
        bail!(
            "{} declares no `cite:` root to trace; add the directory or url to trace \
             as one (e.g. `cite:` with `- src: .`)",
            deck.subject
        );
    };
    let source = match &first.root {
        alix::cite::Root::Local(dir) => dir.display().to_string(),
        alix::cite::Root::Url(url) => url.clone(),
    };
    let rebuild = !deck.cards.is_empty();
    if rebuild && !force {
        bail!(
            "{} already has checkpoints; pass --force to rebuild (this wipes their progress)",
            deck.subject
        );
    }
    preflight_source(&source, config.ask.preflight_threshold, yes)?;
    eprintln!(
        "Tracing a path through {source} (exploring the source — this can take a \
         few minutes)…"
    );
    let built = alix::trace_ai::build(deck, &config.trace, &config.ask)?;
    let existing = std::fs::read_to_string(deck_path)
        .with_context(|| format!("cannot read {}", deck_path.display()))?;
    let new_text = built.deck_text(deck_path, &existing)?;

    if rebuild {
        let dir = deck_path.parent().unwrap_or_else(|| Path::new("."));
        let name = deck_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("trace.md");
        let mut store = store_for(std::slice::from_ref(&deck_path.to_path_buf()))?;
        let report = library::replace_deck(dir, name, &new_text, &mut store)?;
        built.write_passages(deck_path)?;
        println!(
            "Rebuilt {}: {} checkpoints, wiped progress for {} card(s). Review them \
             and their `at:` locators, then trace it from the picker.",
            deck_path.display(),
            report.minted,
            report.wiped_cards
        );
        return Ok(());
    }

    alix::deck::write_deck_text(deck_path, &new_text)?;
    let initialized = alix::assets::initialize(deck_path)?;
    built.write_passages(deck_path)?;
    if initialized.freeze.is_none() {
        alix::source::stamp_citations(deck_path)?;
    }

    let n = alix::parser::parse_str(&deck.subject, &built.cards)
        .map(|c| c.len())
        .unwrap_or(0);
    println!(
        "Wrote {n} checkpoints to {}. Review them and their `at:` locators, \
         then trace it from the picker: run `alix profile {profile}` and pick it.",
        deck_path.display()
    );
    Ok(())
}

fn trace_suggest(source: &str, yes: bool, config: &Config) -> Result<()> {
    preflight_source(source, config.ask.preflight_threshold, yes)?;
    eprintln!(
        "Reconning {source} for traces worth tracing (one exploration pass — this \
         can take a minute)…"
    );
    let menu = alix::trace_ai::suggest(source, &config.trace, &config.ask)?;
    println!("{menu}");
    println!(
        "\n{DIM}Paste a suggestion into a new deck's frontmatter (its `trace:` key, \
         with its source as a `cite:` root), then build it:  alix deck generate <deck>{RESET}"
    );
    Ok(())
}

fn generate_trace(
    args: &GenerateDeckArgs,
    config: &Config,
    spec: &generate::GenerationSpec,
    decks_root: &Path,
    profile: &str,
) -> Result<()> {
    let source = canonical_source(&args.source);
    let (dir, output_root) = if args.into.is_some() {
        let dir = deck_out_dir(args.into.as_deref(), decks_root)?;
        (dir.clone(), dir)
    } else {
        (std::env::current_dir()?, decks_root.to_path_buf())
    };
    let name = args.output.as_deref().unwrap_or("explore.md");
    let out = deck_output_target_in_root(&dir, name, &output_root)?;
    if out.exists() && !args.force {
        bail!(
            "{} already exists; pass --force to overwrite",
            out.display()
        );
    }

    preflight_source(&source, config.ask.preflight_threshold, args.common.yes)?;
    eprintln!(
        "Exploring {source} to build an explore trace (one pass — this can take a \
         minute)…"
    );
    let built = alix::explore::trace(&source, &out, spec, &config.trace, &config.ask)?;

    let name = Path::new(&source)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(source.as_str());
    // Quote through the L1 quoter: a name/source with `"`/`\` or `:` would
    // otherwise break the YAML mapping.
    let trace = parser::yaml_quote(&format!(
        "exploring {name} — what it is, its parts, and its spine"
    ));
    let cite = built
        .cite
        .as_ref()
        .map(|(key, value)| format!("cite:\n  - {key}: {}\n", parser::yaml_quote(value)))
        .unwrap_or_default();
    let mut deck_text = format!("---\ntrace: {trace}\n{cite}\n---\n\n{}\n", built.cards);
    if !args.common.links.is_empty() {
        deck_text = alix::deck::with_added_links(&deck_text, &args.common.links)?;
    }
    let out_dir = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let name = out
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("explore.md")
        .to_string();
    if out.exists() {
        let mut store = store_for(std::slice::from_ref(&out))?;
        let report = library::replace_deck(&out_dir, &name, &deck_text, &mut store)?;
        built.write_passages(&out)?;
        println!(
            "Rebuilt the explore trace at {}: {} checkpoints, wiped progress for {} card(s).",
            out.display(),
            report.minted,
            report.wiped_cards
        );
        return Ok(());
    }
    let placed = library::place_deck(&out_dir, &name, &deck_text)?;
    if let Some(e) = &placed.parse_error {
        eprintln!("warning: the explore trace does not parse yet: {e}");
    } else {
        built.write_passages(&placed.path)?;
    }
    println!(
        "Wrote the explore trace to {} — trace it from the picker: run `alix profile {profile}` and \
         pick it.",
        placed.path.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn a_workspace_destination_is_absolute_and_its_staging_sits_beside_it() {
        let root = Path::new("/decks");
        for into in [".", "./", "course", "course/"] {
            let dest = workspace_dest(Some(Path::new(into)), root, "/src/lib").unwrap();
            assert!(dest.is_absolute(), "{into}: {}", dest.display());
            assert_eq!(
                dest.parent(),
                staging_dir_for(&dest).parent(),
                "{into}: the staging folder must not lie inside {}",
                dest.display()
            );
        }
        let error = workspace_dest(Some(Path::new("..")), root, "/src/lib").unwrap_err();
        assert!(
            format!("{error:#}").contains("names no folder"),
            "{error:#}"
        );
        assert_eq!(
            root.join("lib"),
            workspace_dest(None, root, "/src/lib").unwrap()
        );
    }

    #[test]
    fn a_fresh_destination_resolves_and_an_existing_one_demands_force() {
        let dir = TempDir::new().unwrap();

        let (out_dir, target) = resolve_destination(None, false, dir.path(), "d.md").unwrap();
        assert_eq!(dir.path(), out_dir, "the decks dir is the destination");
        assert_eq!(dir.path().join("d.md"), target);

        std::fs::write(&target, "existing deck").unwrap();
        let err = resolve_destination(None, false, dir.path(), "d.md").unwrap_err();
        assert!(
            format!("{err:#}").contains("already exists"),
            "an existing target without --force must refuse: {err:#}"
        );

        assert!(
            resolve_destination(None, true, dir.path(), "d.md").is_ok(),
            "--force must allow overwriting the existing target"
        );

        let error = resolve_destination(None, false, dir.path(), "../outside.md").unwrap_err();
        assert!(
            error.to_string().contains("escapes"),
            "a relative output must not escape the selected decks root: {error:#}"
        );
    }
}
