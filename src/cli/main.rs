// A separate bin crate from the lib needs its own crate-root attr for
// `#[coverage(off)]` under nightly llvm-cov (see src/lib.rs for the lib's).
#![cfg_attr(coverage_nightly, feature(coverage_attribute))]

mod bug_report;
mod common;
mod deck;
mod doctor;
mod generate;
mod launch;
mod profile;
mod progress;
mod share;
mod source;

use std::{
    io::{IsTerminal, Write},
    path::{Path, PathBuf},
};

use alix::config;
use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};

/// A learning tool built for understanding, not just remembering.
///
/// Without a subcommand, alix serves its default profile.
/// Manual: https://alix.study/book
#[derive(Parser)]
#[command(version = alix::long_version(), about)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    #[command(flatten)]
    launch: LaunchArgs,
}

/// The launch flags shared by the default and named-profile forms.
#[derive(Args)]
struct LaunchArgs {
    /// Port to listen on (default: the `[serve]` config port, 7777).
    #[arg(long)]
    port: Option<u16>,

    /// Bind only to loopback instead of the LAN.
    #[arg(long)]
    local: bool,

    /// Pairing token required on `/api/*`. Defaults to a value auto-generated
    /// (and printed) for a LAN launch.
    #[arg(long)]
    token: Option<String>,

    /// Cards a single sitting serves (default: the `[review] max_session`
    /// config key, else 10). Its new-card share is `[review]
    /// new_cards_percent`.
    #[arg(long)]
    session: Option<usize>,

    /// Mirror comma-separated log targets to stderr and record verbose targets.
    #[arg(long, value_delimiter = ',', value_name = "TARGETS")]
    log: Vec<alix::log::Target>,

    /// Launch every profile at once, each on its own port and bound to the LAN.
    /// Runs in the foreground; Ctrl-C (or closing the window) stops them all.
    #[arg(long)]
    launch_all: bool,
}

#[derive(Subcommand)]
enum Command {
    /// Define and launch named per-person instances (their decks, port, adult/kids flavor).
    #[command(subcommand)]
    Profile(ProfileCommand),
    /// Check this setup's health, with a one-line fix per problem.
    ///
    /// Covers the config, the progress store, the decks root, and the
    /// optional external CLIs. Add `--backends` to also probe the configured
    /// AI backend end to end (one real, tiny request).
    Doctor(DoctorArgs),
    /// Show progress statistics for a deck, a folder, or a workspace.
    ///
    /// The target is a path: a single deck file reports that deck; a folder
    /// or workspace reports every deck inside it, each against the store it
    /// actually uses. E.g. `alix stats spanish.md` or `alix stats
    /// ~/decks/flutter`.
    Stats(DeckArgs),
    /// List all cards with their state and due time (deck, folder, or workspace).
    ///
    /// The target is a path: a single deck file lists its cards; a folder or
    /// workspace lists every member deck's, grouped per deck.
    List(DeckArgs),
    /// Clear stored progress for a deck, a folder/workspace, a card, or everything.
    ///
    /// The target is a path: a single deck file clears that deck; a folder
    /// or workspace clears every deck inside it (cards, remediation cards,
    /// and mastered flags) after one confirmation. `--card` narrows to one
    /// card; `--all` wipes the whole store instead of a path.
    Reset(ResetArgs),
    /// Initialize, augment, or import decks.
    #[command(subcommand)]
    Deck(DeckAction),
    /// Create and grow workspaces.
    #[command(subcommand)]
    Workspace(WorkspaceAction),
    /// Share a deck, folder, or workspace: over magic-wormhole, or as a .zip.
    ///
    /// Either way, what travels is a staged copy without your personal state
    /// (progress, recent list, local pacing). The default sends through the
    /// `wormhole` binary. Tell the receiver the code it prints; `--zip`
    /// writes an archive to pass along however you like instead.
    Share(ShareArgs),
    /// Receive a shared deck, folder, or workspace: by wormhole code, or from a .zip.
    ///
    /// A received deck lands in the decks root (or `--workspace <dir>`);
    /// a received folder lands beside your other decks under its own name.
    /// Leaked personal files are stripped either way.
    Receive(ReceiveArgs),
    /// Write a private, reviewable diagnostics archive to attach to a bug report.
    BugReport(BugReportArgs),
    /// Show the configuration (key bindings) or create the config file.
    Config(ConfigArgs),
}

#[derive(Args)]
struct ConfigArgs {
    /// Write the shared config file with the default bindings to edit.
    #[arg(long)]
    init: bool,
    /// Profile whose effective settings to show.
    #[arg(long)]
    profile: Option<String>,
}

#[derive(Args)]
struct BugReportArgs {
    /// Directory to write the archive into (default: current directory).
    #[arg(long, default_value = ".")]
    out: PathBuf,
    /// Include one deck verbatim after reviewing its private contents.
    #[arg(long)]
    include_deck: Option<PathBuf>,
    /// Profile whose settings and decks root to inspect.
    #[arg(long)]
    profile: Option<String>,
}

#[derive(Subcommand)]
enum ProfileCommand {
    /// Create a profile: a named config for one person's instance.
    Add(ProfileAddArgs),
    /// List profiles (name, flavor, port, decks).
    List,
    /// Rename a profile and its tutorial progress.
    Rename(ProfileRenameArgs),
    /// Delete a profile's config.
    Remove(ProfileNameArgs),
    /// Set, show (no name), or clear (--clear) the default profile that bare `alix` launches.
    Default(ProfileDefaultArgs),
    /// Launch the named profile (bound to the LAN with its stored token).
    #[command(external_subcommand)]
    Launch(Vec<String>),
}

#[derive(Args)]
struct ProfileAddArgs {
    /// The profile name (also the config filename). Not add/list/rename/remove/default.
    name: Option<String>,
    /// The decks root this profile owns.
    #[arg(long)]
    decks_root: Option<PathBuf>,
    /// The port this profile's server listens on. Default: the lowest port no other profile holds,
    /// starting at 7777.
    #[arg(long)]
    port: Option<u16>,
    /// Serve the kids frontend for this profile (default: the adult frontend).
    #[arg(long)]
    kids: bool,
}

#[derive(Args)]
struct ProfileRenameArgs {
    /// Existing profile name.
    old: String,
    /// New profile name.
    new: String,
}

#[derive(Args)]
struct ProfileNameArgs {
    name: String,
    /// Skip the confirmation prompt.
    #[arg(short = 'y', long)]
    yes: bool,
}

#[derive(Args)]
struct ProfileDefaultArgs {
    /// The profile to make default. Omit to print the current default.
    name: Option<String>,
    /// Clear the default (bare `alix` then asks you to choose one again).
    #[arg(long, conflicts_with = "name")]
    clear: bool,
}

#[derive(Args)]
struct DoctorArgs {
    /// What to check instead of the configured setup: a decks folder or
    /// workspace root owned by the selected profile, or a single deck file
    /// to lint in depth (even when no profile owns it).
    dir: Option<PathBuf>,

    /// Also probe the configured AI backend end to end. This sends one real
    /// (tiny) request, the only reliable way to confirm login + reachability.
    #[arg(long)]
    backends: bool,

    /// Probe all four supported backends (one real request each).
    #[arg(long, conflicts_with = "backends")]
    all_backends: bool,

    /// Spot-check the configured model's exam grading against the hand-labeled
    /// calibration probes (a few real, costed calls, batched by strictness):
    /// does a wrong answer fail, does a correct one pass? A spot check, not a
    /// certification.
    #[arg(long)]
    grading: bool,

    /// Rewrite each checked deck into its canonical bytes: no leading BOM, LF
    /// line endings, and no trailing blanks outside a code fence except the
    /// two spaces of a hard line break.
    #[arg(long)]
    normalize: bool,

    /// Stamp reviewed cited excerpts and rebase exact excerpts that moved
    /// uniquely within their current file.
    #[arg(long)]
    repair_cite_locators: bool,

    /// Warn where a frozen cited excerpt no longer matches its live file
    /// (file gone, text changed, moved, or ambiguous). Off by default: a
    /// frozen copy going stale is normal.
    #[arg(long)]
    warn_on_cite_locator_drift: bool,

    /// Refreeze each deck source whose live file changed, keeping its
    /// bindings; a live file that is gone is reported, never removed.
    #[arg(long)]
    repair_sources: bool,

    /// With `--repair-sources`: declare that each refrozen file keeps its
    /// meaning, so a result of a topic it grounds stays current unless it
    /// already was stale.
    #[arg(long, requires = "repair_sources")]
    keep_results: bool,

    /// Warn where a deck source's live file changed or is gone, and name
    /// each key with no usable root on this machine.
    #[arg(long)]
    warn_on_source_drift: bool,

    /// Rewrite each diverged span `position:` anchor to where the span's
    /// authored occurrence binds today (the keep-authored-occurrence edit).
    #[arg(long)]
    repair_positions: bool,

    /// Remove diagram stamps whose fence is gone, then re-freeze any stale
    /// or unfrozen mermaid fences. Workspace members only: standalone decks
    /// never freeze diagrams.
    #[arg(long)]
    repair_diagrams: bool,

    /// Rewrite each checked deck's frontmatter into the canonical key order:
    /// authored keys first, machine lines last. Opt-in only; an author's own
    /// order is never diagnosed against it.
    #[arg(long)]
    repair_frontmatter_order: bool,

    /// Rewrite each checked deck's trailing comment machinery into the
    /// canonical order (invocation, directives, regions, locator, id last).
    /// Opt-in only; an author's own order is never diagnosed against it.
    #[arg(long)]
    repair_comment_order: bool,

    /// Delete every backup (`*.bak`) file under the checked folder, after one
    /// confirmation. The backups are what `alix deck restore` swaps in.
    #[arg(long)]
    remove_backup_files: bool,

    /// Skip the backup-removal confirmation.
    #[arg(long, requires = "remove_backup_files")]
    yes: bool,

    /// Profile to use when no checked path selects one.
    #[arg(long)]
    profile: Option<String>,
}

/// The `alix workspace` subcommands: create and grow workspaces.
#[derive(Subcommand)]
enum WorkspaceAction {
    /// Explore a directory for a learning plan and build a workspace from it
    /// with AI.
    ///
    /// You get a workspace, never a single deck, whatever the plan turns out
    /// to be. Say `alix deck generate` for the other one.
    Generate(GenerateWorkspaceArgs),
    /// Initialize an empty workspace: a folder with an `alix.toml` and an
    /// `assets/` dir, no decks yet. Grow it with `alix deck generate … --into
    /// <dir>` or `alix deck import … --workspace <dir>`.
    Init(WorkspaceInitArgs),
    /// Reconcile frozen source-backed decks with their live sources. The first
    /// run stages an exact proposal; inspect it, then rerun with `--apply`.
    Update(WorkspaceUpdateArgs),
    /// Precompute AI augmentations for every deck in the workspace at once,
    /// plus the workspace's own emblem.
    ///
    /// The card targets run as one batched call over all member cards, not one
    /// call per deck, and land in the workspace's shared augmentation
    /// document. Say `alix deck augment` to warm a single deck, which is also
    /// where `--target order` lives: a review order is built per deck.
    Augment(WorkspaceAugmentArgs),
    /// Show, set, or clear this workspace's personal "ready by" deadline.
    Deadline(WorkspaceDeadlineArgs),
}

#[derive(Args)]
struct WorkspaceAugmentArgs {
    /// The workspace directory.
    workspace: PathBuf,

    /// What to augment. Each value describes itself below.
    #[arg(long, value_enum)]
    target: WorkspaceAugmentTarget,

    /// Free-text guidance for *how* to augment, woven into the prompt (e.g.
    /// "use common misconceptions", "draw something calm and geometric").
    #[arg(long)]
    with: Option<String>,
}

/// What `alix workspace augment` generates. The card targets mirror
/// `alix deck augment`; `icon` is the one only a workspace has.
#[derive(Clone, Copy, Debug, clap::ValueEnum)]
enum WorkspaceAugmentTarget {
    /// Multiple-choice distractors, for every card in the workspace.
    Choices,
    /// Trivia / mnemonic notes, for every card in the workspace.
    Notes,
    /// Reworded question variants. Plain (non-cloze) cards only.
    Questions,
    /// Key points: the load-bearing claims a card's answer makes, so Explain
    /// mode can grade a reconstruction against them.
    Keypoints,
    /// A display-only reshape of a badly-shaped card, applied at review
    /// without touching the deck. Plain (non-cloze) cards only.
    Format,
    /// The workspace's emblem, drawn from its title, description, and members.
    /// A fresh draw replaces the old one.
    Icon,
}

#[derive(Args)]
struct WorkspaceInitArgs {
    /// The folder to create (or to convert, when it exists without an alix.toml).
    dir: PathBuf,

    /// The workspace's display title (default: the folder name).
    #[arg(long)]
    title: Option<String>,
}

#[derive(Args)]
struct WorkspaceUpdateArgs {
    /// The workspace directory.
    dir: PathBuf,

    /// Publish the exact existing staged proposal without another AI call.
    #[arg(long, conflicts_with = "discard")]
    apply: bool,

    /// Delete the existing staged proposal without changing the workspace.
    #[arg(long, conflicts_with = "apply")]
    discard: bool,
}

#[derive(Args)]
struct WorkspaceDeadlineArgs {
    /// The workspace directory.
    dir: PathBuf,
    /// A date (YYYY-MM-DD) to set, `clear` to remove; omit to show.
    date: Option<String>,
}

#[derive(Args)]
struct ShareArgs {
    /// What to send: a deck file, a plain decks folder, or a workspace.
    path: PathBuf,

    /// Write a .zip archive instead of sending over wormhole: the offline
    /// fallback (mail it, put it on a stick).
    #[arg(long)]
    zip: bool,

    /// With `--zip`, where to write the archive: a file name, or a directory
    /// to put `<name>.zip` in (default: the current directory).
    #[arg(long, requires = "zip")]
    output: Option<PathBuf>,

    /// Include each deck's frozen exam sources (`sources/deck-<token>/`), so
    /// the receiver can take the exam. Left out by default: they are copies
    /// of your own files.
    #[arg(long)]
    with_sources: bool,
}

#[derive(Args)]
struct ReceiveArgs {
    /// A wormhole code the sender read to you (e.g. `7-crossover-clockwork`),
    /// or a path to a `.zip` made by `alix share --zip`.
    #[arg(value_name = "CODE|ZIP")]
    code: String,

    /// Put a received DECK into this workspace instead of the decks root.
    #[arg(long)]
    workspace: Option<PathBuf>,

    /// Overwrite an existing deck file of the same name (folders never
    /// overwrite; move the old one aside first).
    #[arg(long)]
    force: bool,
    /// Profile to receive into when `--workspace` is absent.
    #[arg(long)]
    profile: Option<String>,
}

/// The options both kinds of generation take.
#[derive(Args)]
struct GenerateCommonArgs {
    /// A reference URL recorded as a `link:` entry (the workspace `link`
    /// for a generated workspace); repeat the flag for more than one.
    #[arg(long = "link", value_name = "URL")]
    links: Vec<String>,

    /// The learning goal that scopes what is generated (default: understand
    /// the whole source).
    #[arg(long)]
    goal: Option<String>,

    /// Language for generated fronts, answers, choices, and notes.
    #[arg(long, value_name = "LANGUAGE")]
    language: Option<String>,

    /// Intended learner, used to set vocabulary, assumed knowledge, examples,
    /// and difficulty.
    #[arg(long, value_name = "AUDIENCE")]
    audience: Option<String>,

    /// Card shape for generated facts decks. Workspace trace items retain
    /// their predict-and-verify checkpoint shape.
    #[arg(long, value_enum)]
    card_style: Option<config::GenerateCardStyle>,

    /// Overwrite existing output (a deck file, or a non-empty workspace dir).
    #[arg(long)]
    force: bool,

    /// Skip confirmations: the large-source pre-flight, and any build
    /// go-ahead.
    #[arg(short, long)]
    yes: bool,

    /// Profile to use when no output path selects one.
    #[arg(long)]
    profile: Option<String>,
}

#[derive(Args)]
struct GenerateDeckArgs {
    /// What to turn into a deck: a web page URL, a local file, a directory,
    /// or a deck that declares `trace:` in its frontmatter.
    source: String,

    /// An existing workspace to write the deck into, rather than the decks
    /// dir (`alix workspace init <dir>` creates one).
    #[arg(long, value_name = "DIR")]
    into: Option<PathBuf>,

    /// Author a trace over the source instead of facts cards: a short
    /// predict-and-verify trace over its shape, written as a trace deck.
    #[arg(long)]
    trace: bool,

    /// Print the trace suggestions and stop: generate nothing.
    #[arg(long, requires = "trace")]
    plan: bool,

    /// Output name (default: derived from the source). A `.md` extension is
    /// added if missing.
    #[arg(short, long)]
    output: Option<String>,

    /// Maximum number of cards (overrides the configured default).
    #[arg(long)]
    cards: Option<usize>,

    /// Run a second AI pass that reviews the draft and removes redundant
    /// cards (an extra call; also `generate.review` in the config).
    #[arg(long)]
    review: bool,

    /// Print the deck to stdout instead of writing a file.
    #[arg(long)]
    print: bool,

    #[command(flatten)]
    common: GenerateCommonArgs,
}

#[derive(Args)]
struct GenerateWorkspaceArgs {
    /// The directory to explore for a learning plan.
    source: String,

    /// Where to build the workspace (default: a folder named after the
    /// source, under the decks root). It is created if it does not exist.
    #[arg(long, value_name = "DIR")]
    into: Option<PathBuf>,

    /// Print the plan and stop: build nothing.
    #[arg(long)]
    plan: bool,

    /// The workspace's display title (default: the folder name).
    #[arg(long)]
    title: Option<String>,

    /// Use this image as the workspace icon instead of letting the model draw
    /// one. Copied into `assets/`.
    #[arg(long)]
    icon: Option<PathBuf>,

    #[command(flatten)]
    common: GenerateCommonArgs,
}

#[derive(Subcommand)]
enum DeckAction {
    /// Turn one source into one deck with AI: a web page, a file, or a
    /// directory read as a whole.
    ///
    /// You get a deck, never a workspace, whatever the source turns out to
    /// hold. Say `alix workspace generate` for the other one.
    Generate(GenerateDeckArgs),
    /// Initialize a hand-authored Markdown file as an Alix deck.
    Init(DeckInitArgs),
    /// Print the deck-authoring guide this alix validates against, to hand to
    /// another AI with your source.
    Guide,
    /// Copy a workspace deck and its shareable files into another workspace.
    Copy(DeckTransferArgs),
    /// Move a workspace deck, its shareable files, and its progress.
    Move(DeckMoveArgs),
    /// Augment an existing deck with AI: multiple-choice distractors, or
    /// trivia notes. Augmentations are deliberate and persisted, so review stays
    /// instant and fully offline.
    Augment(AugmentArgs),
    /// Import an Anki TSV export into an alix deck.
    ///
    /// Expects tab-separated `front<TAB>back` lines.
    Import(ImportArgs),
    /// Remove a deck and everything that is its alone: the file, its review
    /// history, its frozen assets, its augmentations, and any backups.
    ///
    /// Total by design: nothing is backed up and this cannot be undone.
    Remove(DeckRemoveArgs),
    /// Swap a deck with its `.bak` backups (file, review history,
    /// augmentations), undoing the last overwrite.
    ///
    /// Nothing is destroyed: the swapped-away state becomes the new backup,
    /// so running it again swaps back.
    Restore(DeckRestoreArgs),
    /// Manage a workspace deck's frozen exam material: copies of local text
    /// files, each bound to the topics it grounds.
    Source(SourceArgs),
}

#[derive(Args)]
struct SourceArgs {
    #[command(subcommand)]
    action: source::SourceAction,
    /// Profile to use when a deck id does not select one by path.
    #[arg(long, global = true)]
    profile: Option<String>,
}

#[derive(Args)]
struct DeckRemoveArgs {
    /// The deck file to remove.
    deck: PathBuf,

    /// Skip the confirmation prompt.
    #[arg(short, long)]
    yes: bool,
}

#[derive(Args)]
struct DeckRestoreArgs {
    /// The deck file (or its former path) whose backups to swap in.
    deck: PathBuf,
}

#[derive(Args)]
struct DeckInitArgs {
    /// The Markdown file to initialize with stable deck and card IDs.
    deck: PathBuf,
}

#[derive(Args)]
struct DeckTransferArgs {
    /// An initialized direct member of an Alix workspace.
    deck: PathBuf,
    /// The destination Alix workspace.
    workspace: PathBuf,
}

#[derive(Args)]
struct DeckMoveArgs {
    /// An initialized direct member of an Alix workspace.
    deck: PathBuf,
    /// The destination Alix workspace.
    workspace: PathBuf,
    /// Skip the confirmation prompt.
    #[arg(short = 'y', long)]
    yes: bool,
}

#[derive(Args)]
struct AugmentArgs {
    /// The deck file to augment.
    deck: PathBuf,

    /// What to augment, mirroring the review concepts. Each value describes
    /// itself below. All are cached in the workspace's augmentation document,
    /// never written into the deck; review reads them.
    #[arg(long, value_enum)]
    target: AugmentTarget,

    /// Free-text guidance for *how* to augment, woven into the prompt (e.g.
    /// "use common misconceptions", "add a surprising historical fact").
    #[arg(long)]
    with: Option<String>,
}

/// What `alix deck augment` generates, named after the review concept it feeds.
#[derive(Clone, Copy, Debug, clap::ValueEnum)]
enum AugmentTarget {
    /// Multiple-choice distractors.
    Choices,
    /// Trivia / mnemonic notes, shown with the card's deck note on reveal.
    Notes,
    /// Reworded question variants, rotated at review time so the card can't be
    /// answered by recognizing one fixed wording. Plain (non-cloze) cards only.
    Questions,
    /// Key points: the load-bearing claims a card's answer makes, so Explain mode
    /// can check a reconstruction against them and derive the grade. Atomic
    /// answers (nothing to decompose) are skipped.
    Keypoints,
    /// A deck-level review order: a graph of how the cards relate plus a
    /// suggested walk, so review presents the cards foundations-first.
    /// `--with` steers the organizing principle (e.g. "by module and type
    /// dependency").
    #[value(name = "order")]
    Topology,
    /// A display-only reshape of a badly-shaped card: restructured front/answer/
    /// note and a suggested mode, applied at review without touching the deck.
    /// Plain (non-cloze) cards only.
    Format,
}

#[derive(Args)]
struct ImportArgs {
    /// The Anki TSV file to import (tab-separated `front<TAB>back` lines).
    file: PathBuf,

    /// Output deck name (default: a slug from the file name). Written into the
    /// decks root; a `.md` extension is added if missing.
    #[arg(short, long)]
    output: Option<String>,

    /// The workspace folder to import the deck into (default: the decks root).
    #[arg(long)]
    workspace: Option<PathBuf>,

    /// Print the deck to stdout instead of writing a file.
    #[arg(long)]
    print: bool,

    /// Overwrite the output file if it already exists.
    #[arg(long)]
    force: bool,

    /// Profile to use when `--workspace` is absent.
    #[arg(long)]
    profile: Option<String>,
}

#[derive(Args)]
struct DeckArgs {
    /// A path: one deck file (just that deck), or a folder/workspace
    /// (every deck inside it), e.g. `spanish.md` or `~/decks/flutter`.
    #[arg(value_name = "DECK|FOLDER|WORKSPACE")]
    target: PathBuf,
}

#[derive(Args)]
struct ResetArgs {
    /// What to clear, as a path: one deck file, or a folder/workspace
    /// (every deck inside it), e.g. `spanish.md` or `~/decks/flutter`.
    #[arg(value_name = "DECK|FOLDER|WORKSPACE")]
    target: Option<PathBuf>,

    /// Reset one card: its numeric id, or text matching its front (searched
    /// within the target's decks).
    #[arg(long)]
    card: Option<String>,

    /// Clear progress for every card in the store.
    #[arg(long, conflicts_with_all = ["target", "card"])]
    all: bool,

    /// Clear only ORPHANED progress: store keys matching no card or deck in the
    /// scanned decks (a stripped `<!-- id: -->` comment, a hand-deleted deck, a
    /// double-mint). Orphans are never auto-pruned (they are evidence), so this
    /// is the explicit opt-in. Scopes to a named folder/workspace, else the
    /// decks root's store.
    #[arg(long, conflicts_with_all = ["card", "all"])]
    orphans: bool,

    /// Clear only exam state (each card's exam result, the deck's passed and
    /// mastered instants, its last full count); drilling progress stays.
    /// Lists the decks whose exams this locks before asking.
    #[arg(long, conflicts_with_all = ["card", "orphans"])]
    exam: bool,

    /// Skip the confirmation prompt (for scripts / test loops).
    #[arg(short = 'y', long)]
    yes: bool,

    /// Profile to use when no target path selects one.
    #[arg(long)]
    profile: Option<String>,
}

fn main() -> Result<()> {
    let Cli {
        command,
        launch: launch_args,
    } = Cli::parse();
    let named_launch = matches!(&command, Some(Command::Profile(ProfileCommand::Launch(_))));
    if command.is_some() && (!named_launch || launch_args.launch_all) {
        reject_launch_flags(&launch_args)?;
    }
    match command {
        None => {
            if launch_args.launch_all {
                if launch_args.port.is_some()
                    || launch_args.session.is_some()
                    || launch_args.token.is_some()
                {
                    bail!("per-server launch flags cannot be used with `--launch-all`");
                }
                profile::launch_all(launch_args.local, &launch_args.log)
            } else {
                let selection = select_or_create_profile(None, None)?;
                launch::launch(launch_args, selection)
            }
        }
        Some(Command::Profile(cmd)) => profile::run(cmd, launch_args),
        Some(Command::Stats(args)) => {
            let selection = select_or_create_profile(None, Some(&args.target))?;
            progress::stats(args, &selection.config)
        }
        Some(Command::List(args)) => {
            let selection = select_or_create_profile(None, Some(&args.target))?;
            progress::list(args, &selection.config)
        }
        Some(Command::Reset(args)) => {
            let selection =
                select_or_create_profile(args.profile.as_deref(), args.target.as_deref())?;
            progress::reset(args, &selection)
        }
        Some(Command::Deck(action)) => match action {
            DeckAction::Generate(args) => {
                let path = deck_generate_path(&args)?;
                let selection =
                    select_or_create_profile(args.common.profile.as_deref(), path.as_deref())?;
                generate::deck_cmd(args, &selection)
            }
            DeckAction::Init(args) => {
                select_or_create_profile(None, Some(&args.deck))?;
                deck::init_cmd(args)
            }
            DeckAction::Guide => {
                let guide = alix::authoring_guide::part(alix::authoring_guide::Part::Guide);
                Ok(std::io::stdout().lock().write_all(guide.as_bytes())?)
            }
            DeckAction::Copy(args) => {
                select_profiles_for_paths(&[&args.deck, &args.workspace])?;
                deck::copy_cmd(args)
            }
            DeckAction::Move(args) => {
                select_profiles_for_paths(&[&args.deck, &args.workspace])?;
                deck::move_cmd(args)
            }
            DeckAction::Augment(args) => {
                let selection = select_or_create_profile(None, Some(&args.deck))?;
                deck::augment_cmd(args, &selection.config)
            }
            DeckAction::Import(args) if args.print => deck::import_cmd(args, None),
            DeckAction::Import(args) => {
                let selection =
                    select_or_create_profile(args.profile.as_deref(), args.workspace.as_deref())?;
                deck::import_cmd(args, Some(&selection))
            }
            DeckAction::Remove(args) => {
                select_or_create_profile(None, Some(&args.deck))?;
                deck::remove_cmd(args)
            }
            DeckAction::Restore(args) => {
                select_or_create_profile(None, Some(&args.deck))?;
                deck::restore_cmd(args)
            }
            DeckAction::Source(args) => source::run(args.action, args.profile.as_deref()),
        },
        Some(Command::Workspace(action)) => match action {
            WorkspaceAction::Generate(args) => {
                let selection =
                    select_or_create_profile(args.common.profile.as_deref(), args.into.as_deref())?;
                if let Some(into) = &args.into {
                    config::refuse_decks_root_as_workspace(&selection.decks_root, into)?;
                }
                generate::workspace_cmd(args, &selection)
            }
            WorkspaceAction::Init(args) => {
                let selection = select_or_create_profile(None, Some(&args.dir))?;
                config::refuse_decks_root_as_workspace(&selection.decks_root, &args.dir)?;
                deck::workspace_init_cmd(args)
            }
            WorkspaceAction::Update(args) => {
                let selection = select_or_create_profile(None, Some(&args.dir))?;
                deck::workspace_update_cmd(args, &selection.config)
            }
            WorkspaceAction::Augment(args) => {
                let selection = select_or_create_profile(None, Some(&args.workspace))?;
                deck::workspace_augment_cmd(args, &selection.config)
            }
            WorkspaceAction::Deadline(args) => {
                let selection = select_or_create_profile(None, Some(&args.dir))?;
                deck::workspace_deadline_cmd(args, &selection.config)
            }
        },
        Some(Command::Share(args)) => {
            select_or_create_profile(None, Some(&args.path))?;
            share::share_cmd(args)
        }
        Some(Command::Receive(args)) => {
            let selection =
                select_or_create_profile(args.profile.as_deref(), args.workspace.as_deref())?;
            share::receive_cmd(args, &selection)
        }
        Some(Command::BugReport(args)) => {
            let selection = select_or_create_profile(args.profile.as_deref(), None)?;
            bug_report::bug_report_cmd(args, &selection)
        }
        Some(Command::Config(args)) if args.init => config_cmd(args, None),
        Some(Command::Config(args)) => {
            let selection = select_or_create_profile(args.profile.as_deref(), None)?;
            config_cmd(args, Some(&selection))
        }
        Some(Command::Doctor(args)) => doctor_command(args),
    }
}

fn reject_launch_flags(launch: &LaunchArgs) -> Result<()> {
    let flag = if launch.port.is_some() {
        Some("--port")
    } else if launch.local {
        Some("--local")
    } else if launch.session.is_some() {
        Some("--session")
    } else if launch.token.is_some() {
        Some("--token")
    } else if !launch.log.is_empty() {
        Some("--log")
    } else if launch.launch_all {
        Some("--launch-all")
    } else {
        None
    };
    if let Some(flag) = flag {
        bail!("`{flag}` applies only when starting a server");
    }
    Ok(())
}

fn config_folder() -> Result<PathBuf> {
    config::default_config_path()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .context("cannot determine the config directory")
}

fn select_or_create_profile(
    flag: Option<&str>,
    path: Option<&Path>,
) -> Result<config::ProfileSelection> {
    let folder = config_folder()?;
    if let Some(name) = flag
        && !config::profile_file_in(&folder, name).exists()
    {
        return config::select_profile_in(&folder, flag, path);
    }
    if path.is_none() {
        create_first_profile_if_needed(&folder)?;
    }
    config::select_profile_in(&folder, flag, path)
}

fn select_profiles_for_paths(paths: &[&Path]) -> Result<Vec<config::ProfileSelection>> {
    config::select_profiles_for_paths_in(&config_folder()?, paths)
}

fn create_first_profile_if_needed(folder: &Path) -> Result<()> {
    if config::profiles_exist_in(folder)? {
        return Ok(());
    }
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        bail!("no profile yet; create one with `alix profile add`");
    }
    let offered = config::default_decks_root();
    let mut input = std::io::BufReader::new(std::io::stdin().lock());
    let mut output = std::io::stderr().lock();
    let decks_root = common::ask_decks_root(&mut input, &mut output, offered.as_deref())?;
    profile::create_profile_in(folder, "main", &decks_root, false, None)?;
    writeln!(
        output,
        "created profile `main` for `{}`",
        decks_root.display()
    )?;
    Ok(())
}

fn deck_generate_path(args: &GenerateDeckArgs) -> Result<Option<PathBuf>> {
    let source = PathBuf::from(&args.source);
    if generate::existing_trace_deck(&source) {
        return Ok(Some(source));
    }
    if let Some(path) = &args.into {
        return Ok(Some(path.clone()));
    }
    if args.trace {
        return Ok(Some(std::env::current_dir()?));
    }
    Ok(None)
}

fn doctor_command(args: DoctorArgs) -> Result<()> {
    if let Some(path) = args.dir.as_deref().filter(|path| path.is_file()) {
        let folder = config_folder()?;
        let selection =
            config::select_profile_for_doctor_file_in(&folder, args.profile.as_deref(), path)?;
        return doctor::doctor_cmd(args, selection.as_ref(), None);
    }
    let (selection, settings_error) =
        match select_or_create_profile(args.profile.as_deref(), args.dir.as_deref()) {
            Ok(selection) => (selection, None),
            Err(error) if args.dir.is_none() => {
                match config::select_profile_for_diagnosis_in(
                    &config_folder()?,
                    args.profile.as_deref(),
                ) {
                    Ok(selection) => (selection, Some(format!("{error:#}"))),
                    Err(_) => return Err(error),
                }
            }
            Err(error) => return Err(error),
        };
    doctor::doctor_cmd(args, Some(&selection), settings_error.as_deref())
}

fn config_cmd(args: ConfigArgs, selection: Option<&config::ProfileSelection>) -> Result<()> {
    let path = config::default_config_path().context("cannot determine the config directory")?;

    if args.init {
        if path.exists() {
            bail!("{} already exists; edit it directly", path.display());
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("cannot create {}", dir.display()))?;
        }
        std::fs::write(&path, config::default_config_toml())
            .with_context(|| format!("cannot write {}", path.display()))?;
        println!("wrote {}", path.display());
        return Ok(());
    }

    let selection = selection.context("a profile is required")?;
    println!("profile: {}", selection.name);
    for path in &selection.config_files {
        println!("config file: {}", path.display());
    }
    println!("decks root: {}", selection.decks_root.display());
    let config = &selection.config;
    let keys = &config.keys;
    let show = |action: &str, list: &[config::KeyPattern]| {
        let keys: Vec<String> = list.iter().map(|p| p.to_string()).collect();
        println!("  {action:<9} {}", keys.join(", "));
    };
    println!("key bindings:");
    show("failed", &keys.failed);
    show("partly", &keys.partly);
    show("passed", &keys.passed);
    show("reveal", &keys.reveal);
    show("submit", &keys.submit);
    show("skip", &keys.skip);
    show("remove", &keys.remove);
    show("continue", &keys.cont);
    show("restart", &keys.restart);
    show("ask", &keys.ask);
    show("make_note", &keys.make_note);
    show("make_card", &keys.make_card);
    show("quit", &keys.quit);
    println!("browse bindings (first/last fixed: g/G/Home/End):");
    show("next", &config.browse.next);
    show("prev", &config.browse.prev);
    show("quit", &config.browse.quit);
    println!("ask:");
    println!("  command     {}", config.ask.command);
    println!(
        "  model       {}",
        config.ask.model.as_deref().unwrap_or("(CLI default)")
    );
    println!("  timeout     {}s", config.ask.timeout_secs);
    println!("  permission  {}", config.ask.permission_mode);
    println!("  tools       {}", config.ask.allowed_tools.join(", "));
    println!("generate:");
    println!(
        "  model       {}",
        config
            .generate
            .model
            .as_deref()
            .unwrap_or("(ask / CLI default)")
    );
    println!("  timeout     {}s", config.generate.timeout_secs);
    println!("  idle        {}s", config.generate.idle_timeout_secs);
    println!("  max_cards   {}", config.generate.max_cards);
    println!(
        "  language    {}",
        config.generate.language.as_deref().unwrap_or("(source)")
    );
    println!(
        "  audience    {}",
        config.generate.audience.as_deref().unwrap_or("(general)")
    );
    println!("  card_style  {}", config.generate.card_style.as_str());
    println!("  review      {}", config.generate.review);
    Ok(())
}
