# `alix` — project guide

`alix` is an **AI-augmented** spaced-repetition learning tool in Rust,
web-first (bare `alix` opens its web frontend). On top of a plain-text
flashcard core, an AI backend is woven in: an in-session tutor on any card, AI
deck/workspace generation (`alix deck generate`, `alix workspace generate`),
and the **AI exam** that gates
progression on verified understanding. The AI backend is pluggable (`[ask]
backend` — Claude by default; Gemini, Codex, and Copilot also supported). The
tool is increasingly AI-centric — weight that when prioritizing. The **library
crate is the single source of logic**; the web server and the CLI are
thin consumers. Put behavior in the lib (`src/`), not in the frontend, so both
share it.

The native Android client embeds the lean Rust core for offline review; when
paired, it consumes the same web endpoints for server-backed capabilities. An
iOS client is anticipated. Treat the web JSON API as a **client-agnostic
contract**: review flow and session state live in the lib behind
presentation-agnostic endpoints, never in page JS (another client can't reuse
logic trapped in the page). The contract is written down in `docs/API.md`,
pinned by the `mod contract` snapshot tests in `src/serve/contract.rs` (which
also emit the `tests/contracts/*.json` codegen corpus) — change code, doc, and
CHANGELOG together. alix itself stays a plain bind-to-interface HTTP server —
reaching it beyond the LAN is an operator deployment choice (VPN/reverse proxy),
not a TLS/auth/accounts subsystem to grow here.

## Scope & focus

`alix` aims to do a few things well rather than many adequately.
Focus is a feature, and it survives only if the discipline is written down. New
capability here originates mostly in conversation with Claude, so this is the
gate that actually fires — apply it *while building* and push back on scope
creep rather than quietly saying yes.

**North star** (a fixed reference, not a destination — you don't "complete" it,
it keeps you on heading): *alix aims to turn the things you read into verified
understanding — spaced repetition for retention, AI that checks you actually
understand, not just remember.* Measure every feature call against this.

**What `alix` is NOT** — negative space defines the focus; propose additions,
don't silently rewrite it:

- not a full migration/compat layer for other SR tools — `import` is cards-only
  TSV, not a scheduling/lock-in importer.
- not a SaaS with accounts — local-first, your plaintext files.
- not an open-ended chat wrapper — the tutor, exam, and generator each serve a
  card/deck/source; the AI never floats free of the learning loop.
- not a notes app / second brain — decks are for drilling, not for storing
  everything you know.
- not a gamified study suite — no streaks/XP/leaderboards for their own sake.
- not a content marketplace — you bring or generate decks from *your* sources.

**Fit gate — apply these before code is written.** A feature that can't clear
them probably shouldn't be built:

- **Default is no.** The feature carries the burden of proof; a rejection never
  needs justifying.
- **Name the core-loop step it deepens** — review → understand → verify →
  retain. If you can't name one, it's out. Expansion that deepens the one job
  still counts (sharper exam grading deepens *verify*); breadth that sits beside
  the loop doesn't (a calendar, a habit tracker).
- **Reach counts too, but reach is not scope.** Work that widens access to the
  same one job — install and onboarding, the web surface, backends,
  performance, reliability — is admissible even though it deepens no step of
  the loop; it lets more people reach the one job. The guard: widen reach
  *without* adding scope the NOT-list rules out, and never let "it'll bring
  users" substitute for clearing this gate — almost anything can claim that.
- **Conceptual surface area is the real cost, not lines of code.** Prefer
  extending an existing concept (a directive, a mode) over adding a
  subsystem the user must learn. A new concept must beat *merging into* or
  *replacing* an existing one.
- **Subtraction test, both directions.** Would removing it make `alix`
  meaningfully worse at its one job? And periodically: is anything already in
  `alix` failing that test and worth retiring or merging?
- **Settle it in plan mode.** For any non-trivial feature, state these answers
  and get an explicit go/no-go before implementing — once it's built, sunk cost
  quietly biases toward merging.

The **craft gate** is the rest of this guide (`make check`, test-first for the
lib/AI error paths, behavior in the lib, README + book + CHANGELOG synced, no new
dependency without a one-line reason). The fit gate decides *whether*; the craft
gate decides *how*.

**UI noise is a gate too — clean, no-distraction surfaces.** The web frontend
must stay calm: only what the user needs *right now*, nothing competing
for attention. Every pixel/char earns its place — chrome that's always on but
rarely useful (status ladders, persistent counters, decorative readouts) is
noise, not information. When you add UI, the default is *less*: prefer one
primary action, tuck secondary/rare controls behind a menu, and cut a readout
before adding one. A long or hand-crafted label **truncates** (ellipsis) — it
never wraps or reflows the layout; headers and bars hold a fixed size regardless
of content. When in doubt, remove it; if it's genuinely useful but rare, hide it
behind a `⋮`/`m`/`?`-style affordance rather than leaving it on screen. Treat a
noisy diff the way you'd treat a failing test: not done yet.

**Funding tone: subtle hints only, never begging.** Sponsoring the development
is mentioned quietly where it fits (a Support link), and the copy always leads
with the free alternative (telling someone about alix). Never print concrete
cost figures (they go stale and are never quite true). No banners, no nags, no
guilt. In-app, exactly one quiet Support touchpoint (free alternative first,
then the sponsors link), never on a study surface: on mobile it is the
"Support Alix" entry in the main list's menu (user decision 2026-12-01, moved
there from the Settings page). If a sentence reads like an ask for money, cut
it.

## Dev commands — use the Makefile

| Command | What it does |
| --- | --- |
| `make build` | Compile. |
| `make test` | Run the test suite (the primary gate). |
| `make test-inventory` | Derive current default, ignored, and total Rust test counts from Cargo; never copy the output into evergreen prose. |
| `make gate-coverage` | Assert every crate and test suite in the tree is reachable from `check`/`preflight`, or named CI-only in `scripts/check-gate-coverage.py` with the workflow marker proving CI runs it. Part of `make check`. |
| `make risk-matrix-check` | Validate every required class and critical path in `scripts/testing-risk-matrix.json`, including explicit gaps and named Make commands. Part of `make check`. |
| `make lint` | `cargo clippy --all-targets -- -D warnings` (denies warnings, matching CI, so a warning fails locally instead of on the pushed main). |
| `make deps-check` | With cargo-deny 0.20.2, enforce the published root Rust license and duplicate-version policy, then reject unreviewed dependency roots, sources, and missing integrity data across Cargo, npm, pub, and uv; run before and after dependency changes. |
| `make pre-1-0-check` | Reject backwards-compatibility vocabulary in production code while the package is `0.x`. |
| `make old-format-audit` | TEMPORARY costed LLM release gate: semantic sweep of production code for old-format recognition; blocks at 1.0 demanding its own removal. |
| `make docs-audit` | Live, read-only semantic audit of every public text and visual surface; mandatory before desktop or mobile release, never CI. |
| `make toolchain-check` | Enforce exact production toolchains, full-SHA Action references pinned to one SHA repo-wide, and named drift-only exceptions. |
| `make bump-rust RUST=… NIGHTLY=…` | Bump the Rust pins: rewrites `rust-toolchain.toml`, `.rust-nightly-version`, and every `toolchain:` literal in the three production workflows, then runs `toolchain-check`. Either variable alone works (`RUST=X.Y.Z`, `NIGHTLY=nightly-YYYY-MM-DD`); other shapes are rejected. Drift workflows keep their floating pins. |
| `make fmt` | Format — **nightly** rustfmt (see below). |
| `make fmt-check` | Verify formatting without writing. |
| `make fmt-changelog` | Normalize `CHANGELOG.md` (~80-column wrap, one blank line between entries; idempotent), then run `changelog-check`. |
| `make changelog-check` | Structural CHANGELOG guard (one Unreleased first, no duplicate headings, standard subsection names under Unreleased, count never decreases vs HEAD); part of `make check`. |
| `make mutants-pins` | Source-only `cargo mutants --list` plus the allowlist pin check (about a second, no build): a line-pinned entry whose code moved fails here instead of killing every nightly rotation shard. Part of `make check`; prints a skip where cargo-mutants is not installed (CI's check job). |
| `make check` | The inner-loop gate bundle (`fmt-check`, `pre-1-0-check`, `deps-check`, `changelog-check`, `adr-check`, `gate-coverage`, `mutants-pins`, `lint`, `lean-check`, `test`, `site-media-check`, `example-media-check`, `docs-audit-manifest-check`, `toolchain-check`, `tooling-test`), cheap checks first; run before considering work done. `lean-check` denies warnings on the no-default-features lib, the mobile core's build shape. Lenient on rustc warnings (no `-Dwarnings`); `make ci` / `make preflight` reproduce CI's strict gate. |
| `make mutants` | What the CI mutation workflows invoke (`GATE_JOBS` parallelism, `MUTANTS_BASE` diff base, `MUTANTS_SHARD` one 0-indexed shard such as `0/6`). A source-only list pass rejects stale line-pinned allowlist entries before any build. Each timeout gets one exact-mutant retry at twice its original test timeout; a one-line diff scopes structural mutants and a list precheck must name only the target before any build. Both runtimes are reported, and misses plus still-open retries reconcile against `scripts/mutants-allowlist.txt`. Refuses to start while another cargo-mutants runs anywhere on the machine. **Not for local use**: it saturates the machine for hours. |
| `make ci` | The Rust CI bundle: `fmt-check` + `check` and lean-core build under `-Dwarnings` + `coverage`. GitHub separately gates the bridge, Flutter, JavaScript, and Playwright jobs. |
| `make coverage` | Coverage report via `cargo-llvm-cov` (HTML). |
| `make shape-eval` | Costed LLM release gate: does `docs/include/deck-authoring-guide.md` actually steer the deck generator? Deterministic tests prove the rule reaches the prompt; only this proves it steers. Never CI. |
| `make calibrate` | Real-backend grader calibration (claude, codex, copilot; `tests/calibrate.rs`, costed): before every desktop/mobile release and after touching `grade_*`. |
| `make run ARGS="stats mydeck.md"` | Run the binary with args. |
| `make web` | Web frontend: the default profile on port 7780, this machine only; `PROFILE=<name> make web` serves a named profile. |
| `make web-debug` | `web` + `--log http`: per-request timings are recorded and mirrored to stderr. `at=` is when the request reached the server (ms since start) and `took=` how long until its response head was built, body read and any wait for a handler thread included. A large `took=` means the handler was slow or had to wait. The `{#server-subresource-stall}` net. |
| `make phone` / `make tablet` / `make desktop` | Run the alix mobile app on the phone/tablet emulator (boots the AVD if needed) or as a native Linux window (fastest loop). |
| `make frb-check` | Assert the frb toolchain-alignment invariants (version pins, template patches, NDK); fails on drift. |
| `make push-decks DIR=~/decks` | One-way copy of a host decks folder into the running emulator's app (dev-only; restart the app to re-list). |
| `make mobile-test` | Mobile suite vs the real core, no emulator: Dart unit/widget tests on the host dylib + the full-app integration test in a Linux window. |
| `make mobile-unit` | The Dart unit/widget half alone (host dylib + `flutter test test/`), no integration window; part of `make preflight`. Run it after any lib change a mobile surface consumes (listing, review state, bridge API). |
| `make windows-check` | `cargo check --tests` for `x86_64-pc-windows-msvc` when that target is installed, else a printed skip; part of `make preflight`, since CI's Windows job is otherwise the first place a unix-only call in test code fails. |
| `make mobile-test-one TEST=<file> [NAME=<pattern>]` | One Dart test file (optionally one test by name) on the host dylib under `TZ=UTC`, the CI runner's clock, which `mobile-unit` now also uses. |
| `make apk` | The arm64 release APK (debug-signed while `android/key.properties` is absent); smoke-install it before a `mobile-vX.Y.Z` tag (RELEASING.md). |
| `make book` | Serve the mdBook manual (`docs/book`), live reload. |
| `make site` | Preview the `alix.study` landing page locally (`site/`). |
| `make install` | Install from this checkout with the exact Rust pin and lockfile. |
| `make clean` | `cargo clean`. |
| `make heartbeat` | Release heartbeat — is shipped work piling up unreleased? (see below). |
| `make check-backends` | `alix doctor --all-backends` (real tiny request per backend; needs logins). Maintainer-only. |
| `make check-mail` | Read-only IMAP triage of mail forwarded from contact@alix.study into SPAM / MARKETING / USEFUL by header evidence; credentials live in `~/.config/alix-mail/credentials`, never the repo. Maintainer-only. |

**Release heartbeat — run `make heartbeat` at the start of a session.** It reports
the `CHANGELOG.md [Unreleased]` entry count and days since the last `vX.Y.Z` tag;
if it prints *"a release looks due"*, surface that to the user before other work.
This is the reminder that backstops the release policy in `RELEASING.md`
(milestone-driven + a ~monthly heartbeat, no fixed train) — there's no CI cron, so
this session-start check is what keeps releases from drifting.

**Release documentation audit — run `make docs-audit` before every desktop or
mobile release.** It makes a real read-only LLM call over the root guides, API,
complete book, committed examples, site, slides, tutorials, and published
images/screenshots. Resolve every finding and rerun until it reports `PASS`.
Because it is semantic, non-deterministic, and costed, it is a deliberate
release gate rather than part of `make check` or CI.

**Release grader calibration — run `make calibrate` before every desktop or
mobile release, even without a prompt change.** The live model can drift while
the repository stands still. This is an authenticated, costed, non-deterministic
manual gate, never CI. A failed probe is evidence to investigate; a rerun may
diagnose variance but must not erase the failure or turn a lucky pass into
release approval.

## Formatting is nightly-only

`rustfmt.toml` uses nightly-only options, so **formatting must go through the
date-pinned nightly toolchain** (`make fmt`; version in
`.rust-nightly-version`). Do **not** run plain
`cargo fmt` (stable): it can't apply the config and reformats by different rules,
producing a large bogus diff. The tree also has some pre-existing rustfmt drift,
so don't reformat unrelated files as part of a change — keep your diff to what
you touched.

## Code style (Rust)

These are `alix`'s house idioms — the things clippy and rustfmt *don't* catch and
that a change should match. The global rules (simple, readable, small focused
functions, meaningful names) still apply on top; this section is what's specific
to this codebase. When in doubt, mirror the surrounding code.

- **Type names are spelled out.** No `Cfg`/`Mgr`/`Ctx`-style abbreviations on structs,
  enums, or traits — `AssembleConfig`, not `Cfg`. Established domain acronyms (`Dto`,
  `Api`, `Id`) and *variable/field* shorthand (`cfg`, `opts`) stay fine; an abbreviated
  type name needs a stated reason, not habit (user rule, 2026-07-11).

- **Errors come in two layers.** Domain modules (`deck`, `store`, `parser`)
  expose a `thiserror` enum for typed failures; workflow code (`exam`, `ask`,
  `generate`) returns `anyhow::Result` and uses `bail!` + `.context(...)` at call
  boundaries. Message style is **lowercase, no trailing period**, e.g.
  ``bail!("the deck declares no `source:` to examine against")``. Add
  `.context(...)` where it helps the user locate the failure, not at every `?`.

- **No `unwrap` / `expect` / `panic!` in library paths.** Reach for `?`, `.or(…)`,
  `unwrap_or_default()`, or `unwrap_or_else(…)` instead. `.expect("…")` is allowed
  only when the line directly above guarantees the invariant (e.g.
  `child.stdin.take().expect("stdin was piped")`). In `#[cfg(test)]` code,
  `.unwrap()` on tempfiles and fixtures is fine.

- **Comments: default is NO** (user rule, 2026-07-19; replaces the old prose-doc style).
  ONE trigger for the exception, as short as possible: the code cannot (easily) express it
  (a frozen literal's provenance, a deliberate exclusion that would otherwise read as a bug,
  a name/signature that would otherwise mislead). Public-ness raises care, grants nothing.
  NEVER narrate reasoning in code (reasoning lives in commit messages; decisions in the
  design docs). NEVER write a comment that can go stale easily; the test: does it restate a
  fact with a second source of truth (code, type, test) that can move independently? Never
  cite external or gitignored documents (no "spec X"/section numbers in code). Lint
  suppressions keep their one-line reason; guarded `.expect` keeps its invariant note.
  Reviewers flag unnecessary comments, never missing docs.

- **Tests live inline; integration tests in `tests/`.** Unit tests go in a
  `#[cfg(test)] mod tests` at the bottom of the module they cover. `tests/` holds
  the end-to-end suites: `tests/cli.rs` drives the built binary as a subprocess
  (deterministic — temp decks in a temporary folder whose `.alix/` is their store, no real Claude — so it runs in CI),
  and `tests/calibrate.rs` is the `#[ignore]`d real-backend grader-calibration harness
  (`make calibrate`). Name tests as full snake_case sentences stating condition +
  expectation (`passing_the_exam_masters_an_undrilled_deck`). Anything that shells
  out to Claude uses the shared harness in `src/testutil.rs`: `fake_reply` (drains
  stdin then emits a canned reply — use it for fixed outputs to avoid the EPIPE
  race), `fake_cli`, `ask_config`, and wrap the call in `exec_lock()` (serializes
  fork/exec; poison-tolerant).

- **Keep threading in the lib.** Background work follows the `ask::spawn` shape: a
  function that spawns a thread and returns a `Receiver`; the frontend only
  `try_recv`/poll. Don't spawn threads from the web server.

- **Promote load-bearing decisions to tracked ADRs.** Local specs and plans may
  stay private, but a decision constraining persistence, identity, security,
  public client boundaries, cross-cutting structure, or a hard-to-remove
  dependency belongs in `docs/adrs/` before or alongside implementation. Follow
  `docs/adrs/README.md`; supersede an accepted record instead of rewriting it.

- **Use the design workflow in proportion to the change.** Substantial product
  work proceeds from a spec (what users need and how acceptance is judged), to
  an ADR when the choice is load-bearing (why this architecture), to an
  implementation plan (how and in what order), and then code. Small features
  may need a spec and plan but no ADR; routine bug fixes may go directly from a
  focused issue or plan to a tested implementation. Never create an ADR merely
  to satisfy the sequence.

- **Small idioms.** Chain `Option` precedence with `.or(…)`
  (`card.mode.or(deck.mode)`), not `match`. Write deck/store files atomically
  (write a `.tmp`, then `rename`). For repeated I/O errors, define a local
  `io_err` closure and `.map_err(io_err)`. Construct structs with
  `Struct { field, ..Default::default() }` rather than adding a builder — at
  these struct sizes the update syntax already covers "set some, default the
  rest" (a builder only earns its boilerplate with many optional fields plus
  validation).

- **CI denies warnings** (`RUSTFLAGS: -Dwarnings`), so the build must stay clean.
  Fix the cause rather than silence it — never suppress a real `dead_code` /
  `unused` / correctness lint just to get past CI. When a lint is a genuine false
  positive or the refactor it would force is worse than the lint (e.g.
  `clippy::too_many_arguments` on a server/picker entry point), suppress it
  **item-scoped with a one-line reason**, and prefer **`#[expect(…)]` over
  `#[allow(…)]`**: an `#[expect]` is self-cleaning — once the lint stops firing,
  the compiler flags it (`unfulfilled_lint_expectations`, an error under
  `-Dwarnings`), so a stale suppression can't linger. Keep `#[allow]` only for
  broad module-/crate-level or conditionally-firing cases, where an expectation
  would be spuriously unfulfilled.

## Conventions

- **KISS: edge cases default to the roadmap, not the build** (user rule, 2026-07-19). Build
  the main flow. When design or review surfaces an edge case, the default disposition is a
  named roadmap item or registry residual, not inline handling. Inline handling must clear
  one of two bars: silence would corrupt data or break an invariant on a normal path, or the
  corner sits on a frozen surface (id grammar, file format) where silence today becomes
  permanent (decide those now, even if the decision is "reject"). Deferral is loud, never
  silent: keep the cheap detection (a doctor line, an error) where silence would mislead.
  Enumerate every edge case somewhere durable; build almost none of them. Reviewers flag
  inline edge-case machinery as over-engineering.
- **Performance is a core value; an inefficiency is never glossed over** (user rule,
  2026-07-19). This is a Rust project: high performance is expected, it is part of what a
  Rust tool represents, and marginal gains are still wanted. A known inefficiency (a
  full-file rewrite for an O(1) change, re-parsing unchanged data, per-item work a cache
  or batch removes) has exactly two dispositions: fixed now, or a NAMED roadmap item;
  silent acceptance is not one of them. "Fast enough" claims must survive the 10x scale
  counterfactual on real data, not fixtures; recurring offenders get an invariant-style
  regression test (counters and scaling ratios, never wall-clock thresholds).
- **Test-first for library logic.** Write the test before (or alongside) new
  `src/` behavior — above all the AI plumbing's error paths, where bugs hide and
  local runs can mask races (the `testutil` fake-CLI tests exist because one such
  race slipped through). Thin frontend glue (`serve` wiring) is the
  exception — a follow-up or manual check is enough there. This is the
  deterministic half of the quality story (CONTRIBUTING.md's two layers); the
  grader calibration (`make calibrate`) is the AI half, run deliberately
  before every release and after touching `grade_*`.
- **Prefer law-shaped tests over example piles** (user rule, 2026-07-30). When coverage
  can be phrased as "for every X, Y holds" (all gated routes, every session transition,
  each DTO snapshot), write one sweep/invariant test that iterates the set and grows by
  adding a row; a point example is for a single rule with trivial setup. When a
  scenario's setup dominates (a server plus fake-CLI flow), append labeled assertion
  blocks to that scenario instead of duplicating the setup. Guardrails: every assert
  message names its step and values; a fixture that would need branching means two
  tests. The mutation gate measures this: misses cluster where a law went unstated.
- **Formatting, tests, and clippy must be green** before a change is done
  (`make check`, which verifies formatting first: 0.6s, and fails on drift
  rather than rewriting your tree). Fix drift with `make fmt`, never by hand.
- **Implementations and drafted specs/ADRs get sourced alix study decks**
  (user rule, clarified 2026-07-26). Do not create decks for questions,
  investigations, plans, roadmap notes, or other simple requests. When runtime,
  tooling, or product behavior is implemented, or a spec or ADR is drafted,
  create or update the issue-named Markdown deck at
  `<study-workspace>/decks/<issue-slug>.md` (the concrete workspace path
  lives in the private memory, not this tracked file; `decks/` is the
  workspace's fixed member directory); do not create a separate
  workspace per issue. For an implementation, teach the exact patch: name the
  edited functions/types, contrast old and new behavior, identify the tests,
  and explain the chosen mechanism. A decision-only card is not a substitute
  for teaching the code that implements it. For a spec or ADR, teach its
  relevant design, safety, and tradeoff decisions. Use authored choice cards for
  discriminating between plausible alternatives; use plain, often multi-line
  Recall cards for implementation walkthroughs that need enough room to explain
  the patch. When the implementation is best understood as a multi-step control
  flow, data flow, lifecycle, or failure path, add a trace deck whose checkpoints
  walk that path through the actual code. Do not force every card into choice
  format. **Every deck carries section context** (user rule, 2026-08-28; sharpened by
  Alex 2026-09-03): its cards sit under `#` headings, never in a flat list.
  A section is a heading PLUS prose, and the prose is the point: it assumes
  no prior knowledge and leads the reader toward the questions below it, the
  way a textbook paragraph precedes its exercises (what the thing is, why it
  exists, the words the cards will use, what problem the cards resolve). A
  bare heading is not context, and a list of the topics the cards touch is
  not context either; both are rejected. A section title is a short orienting
  phrase naming what its cards cover, not the deck's own name and not a
  restatement of one card's question; a deck of a few cards takes one section,
  a long deck takes one per group of related cards, and a trace deck takes a
  single section over the whole walk. A sidecar has no sections at all.
  The deck declares the live project root as `source:`, and every card
  carries a contiguous
  `<!-- at: <root>:<file>:<lines> fingerprint: <13 base32> -->` locator directly below its
  answer and above its note, as the deck-authoring guide places every comment
  line; its regularly stamped `<!-- id: card-<token> -->` closes the card;
  `alix doctor` on the shared workspace must resolve and fingerprint every locator. A locator
  never names `ROADMAP.md`, `PLAN.md`, or any other gitignored file (Alex,
  2026-09-02): their lines move under every edit and a fresh checkout cannot
  see them. A decision that no spec, ADR, doc, or code carries yet leaves its
  card without a locator until one does. For decision
  cards, prefer authored task-list
  answers (exactly one `[x]`, plausible `[ ]` distractors) so they are useful at
  Recognize depth without an AI augmentation pass. A task list is a choice
  card only when mapped by a trailing `<!-- choices: single -->` or a
  frontmatter `choices: single`; a bare task list is a checklist. Authored distractors must
  meet the same bar as the choices augmentation prompt
  (`src/augment_ai.rs::distractors_prompt`): tempting to someone who half-knows
  the material, matched to the correct answer's form and length, clearly
  incorrect, and distinct. Reject giveaway options: conspicuous absolutes such
  as "Only...", "always", or "never", hedges and minimizers such as
  "cosmetic", "sufficient", "merely", "just", absurd claims, mismatched
  specificity, and simple negations of the answer all test option-reading
  rather than understanding. Every authored choice card also includes a short
  post-answer note naming the mistaken premise behind each distractor; do not
  merely label an option wrong or repeat the correct answer. **Every authored
  deck gets a devil's-advocate pass before `alix deck init`** (Alex,
  2026-09-03, after reading decks whose sections were bare headings and whose
  distractors gave themselves away): a fresh agent reads the deck ALONE and,
  for every choice card, picks the answer without the source and names what
  gave the wrong options away; for every section, lists what a reader with
  no prior knowledge needs before the first question that the prose does not
  say. Fix every finding before init. A mechanical scan of `- [ ]` lines for
  the giveaway vocabulary runs first and is a floor, not the bar. Numeric locators can still
  resolve after line insertions while pointing at unrelated code: whenever a
  source file changes, search the whole shared workspace for every `at:` naming
  that file and semantically review all matches, including decks from earlier
  issues. `alix doctor` proves resolution, not relevance. Refresh affected
  ranges after final edits so the source view and tutor explain the code that
  actually ships.
- **A source-code review deck contains source code, not design prose.** Every
  card in a deck presented for implementation review must cite implementation
  or regression-test files (`src/`, `mobile/`, `tests/`, or the local equivalent).
  Put ADR, spec, plan, book, and other explanatory prose in a separately named
  architecture or context deck. Before recommending a code-review deck, inspect
  every `at:` locator and reject the deck if any locator points to prose.
- Don't commit unless asked; never push without permission.
- **Two docs, two jobs; keep both in sync.** `docs/book/` (mdBook; `make book`)
  is the **reference and manual**: the deck format, every frontmatter key and card directive,
  every flag, all features, chapter by chapter. It is updated on **every**
  user-facing change. `README.md` is the **landing page** for both GitHub *and
  crates.io* (pitch, install, quickstart, a small inline deck example, a
  top-level command table, a capability list, links). It is deliberately
  **self-contained** — a crates.io or offline reader must see what alix is
  without leaving the page — but **not** a reference. Sync test: the README
  changes only when a *slot* does — a **new or renamed top-level command** (the
  command table) or a **headline capability** (the capability list / deck
  example); finer detail (new directives, flags, per-feature behavior) is
  **book-only**. README book-links are **relative** (`docs/book/src/NN-*.md`) so
  they render on GitHub, survive offline, and version with the checkout; only the
  top Manual/Slides/Site banner uses hosted `alix.study` URLs (relative links do
  not resolve on crates.io, which is why the example + command table carry the
  substance there). Internal refactors touch neither doc.
- **User-facing changes get a `CHANGELOG.md` entry** under `## [Unreleased]`
  (Keep a Changelog format: Added / Changed / Fixed). Internal refactors and
  test-only changes don't.
- **Security boundaries have tracked documentation.** Any change affecting
  networking, authentication, persistence, sharing/receive, AI execution,
  source access, untrusted rendering, mobile capability, or release provenance
  must update its regression evidence and `docs/security/README.md`. Update
  `SECURITY.md` when the public support or reporting contract changes; record an
  ADR when a load-bearing security decision changes.
- **Keep release inputs pinned and drift probes separate.** Production CI and
  releases use the exact native version files and full-SHA Action references
  enforced by `make toolchain-check`. The workflows repeat the version as a
  literal because `dtolnay/rust-toolchain` requires the input and cannot read
  `rust-toolchain.toml`; bump with `make bump-rust`, never by hand. An action
  uses **one SHA repo-wide**: a 40-hex ref is well-formed whether or not it
  exists, so reusing a pin already proven to resolve is the offline half of
  "this commit is real" (a fabricated SHA passed the form check once). Only
  named scheduled drift workflows may follow current tool versions, and they
  never publish artifacts. Review Dependabot Action-pin updates as executable
  code; never auto-merge them.

- **Mutation testing belongs in CI and is LOW PRIORITY** (Alex,
  2026-08-06, after local runs pinned all 32 cores twice). It never
  blocks a branch, a merge, or a release, and it is never the reason to
  make Alex wait. Three workflows own it: `mutants-branch` on every push
  to a non-main branch, `mutants-nightly` for the day's merges, and
  `mutants-rotation` for the standing tree. **`make gate` and
  `make mutants` are allowed locally again (Alex, 2026-08-07), at
  `GATE_JOBS=1` and only at 1: the jobs number is not yours to raise, for
  any reason, however briefly.** Prefer hand-applying a mutant and
  running its one test over a sweep; a whole-tree shard is hours at one
  job. A full sweep is 5,466 mutants, so it is diff-scoped
  or sharded always. The
  `mutants-nightly` workflow mutates one day of merges (`MUTANTS_BASE` set to
  the newest commit older than 24h) across six `MUTANTS_SHARD` jobs, since one
  day already exceeds GitHub's 6h ceiling in a single job. A second workflow,
  `mutants-rotation`, sweeps the whole tree (`MUTANTS_ALL=1`) across four
  parallel thirty-sixth shards per night, picked from a monotonic UTC day
  index so no state is kept and New Year cannot reset the cycle; it covers
  what predates the nightly and re-covers
  everything on a rolling nine-night cycle. A timeout is retried once as an
  exact one-mutant run with twice the original test timeout. The helper first
  combines the exact-name regex with a synthetic diff admitting only the
  target's source line, then requires `cargo mutants --list` to return exactly
  that one name before it starts the run. Zero or multiple names record an open
  error without building. The summary keeps both runtimes; a focused miss or
  repeated timeout remains open. It fails on misses, open retries, and
  overruns; the summary and artifact upload either way, and red stays red until
  the backlog drains shard by shard.
  Retune the shard count from the SLOWEST slice,
  never the average, since slices are contiguous file ranges and a
  server-heavy one costs far more per mutant than a pure-function one.

- **Keep the living docs lean — this file, `CHANGELOG.md`, commit/PR text.** Condense each
  rule/change to its shortest form that still carries the information — cut filler, war-stories,
  and rationale-at-length (those go in the spec or memory), never the substance. If it can't be
  shorter without losing something relevant, long is fine. The measure is information-per-word,
  not line count.
- **Pre-1.0 has no backwards compatibility. This is a hard rule.** The installed
  base is the maintainer plus testers who can rerun a command; hypothetical
  upgrade continuity is not a constraint. A format or layout change has exactly
  one sanctioned shape: production code contains only the new design; disposable
  tooling outside the production repository backs up, converts, verifies, and
  deletes old artifacts. **Old formats are never recognized** (user ruling
  2026-08-02, tightening the earlier doctor-may-detect allowance): production
  and diagnostic code, `alix doctor` included, never matches on, names, or
  special-cases a retired key, grammar, or vocabulary; an old artifact fails as
  ordinary invalid input (unknown key, invalid id, unreadable document), with
  no dedicated message and no suggested remedy. No dual
  readers, old-data version fences, markers, old-path-derived addressing,
  aliases, or defenses for older clients. `make pre-1-0-check` rejects the
  vocabulary that usually signals such machinery; the temporary
  `make old-format-audit` (costed LLM release gate) hunts old-format
  handling semantically and, at 1.0, blocks demanding its own removal. If a diff introduces
  `legacy`, `compat`, `shim`, `deprecated`, `sentinel`, `adopt`, `coexist`,
  `migrate`, `older clients`, or `graceful upgrade` in a production identifier,
  filename, or comment, stop and ask rather than renaming around the gate. No
  ADR, spec, review, durability argument, or other document overrides this rule.
  Only the user may change this rule or its gate; an agent-authored edit without
  explicit user direction is invalid. Record user-visible breaks under
  `## [Unreleased]` → Changed. Persisted format versions for replacement
  designs restart at `1`. Migration policy begins only after 1.0.
  **No silent soft breaks:** every persisted document struct carries
  `#[serde(deny_unknown_fields)]`, so an old document with a renamed or removed
  field fails to parse (loud) instead of silently ignoring it and dropping that
  data on the next save. Change a field's meaning by renaming it (old data then
  fails loud) and rewrite old data with external tooling; never repurpose a
  field name in place, and never rely on `#[serde(default)]` to absorb a
  removed field.
- **No new dependency without a one-line reason.** Each crate added is permanent
  maintenance and supply-chain surface; reach for std or an existing dep first.
  Run `make deps-check` before editing dependency requirements and again after
  resolving the lockfile. Align with an already compiled compatible version when
  possible; a `deny.toml` exception requires explicit maintainer review. When a new
  dependency genuinely earns its place, say why in the commit. The Cargo.toml
  comment states only what the dep is *for* (its purpose, one line); the
  justification against these rules goes in the commit message, never into the
  file.
- **Counterweight to the above: don't hand-roll a correctness-critical commodity.** A standard,
  well-specified algorithm (scheduler, standard-format parser, crypto) should come from a
  maintained crate — re-implementing it from a spec is the *higher*-risk choice. Separate a
  heavy *full package* (e.g. an ML optimizer) from its light *core* before rejecting a dep on
  weight.
- **Don't break card identity.** A card's id is a minted 128-bit token, rendered as 26
  lowercase Crockford base32 chars and written into the deck file as an
  `<!-- id: card-<token> -->` line closing the card; `Card::id` returns the prefixed id
  (sub-ids: `card-<token>-b<stamp>` per blank span, `card-<token>-g<hash>` per blank
  group, `card-<token>-r` for the reversed half of a both-directions card). See `Card::id`
  (`src/card.rs`) and `src/parser/`. The token is minted once (on review-open,
  augment-open, or card creation) and never changes, so editing a card's front, back, or
  notes preserves its review history: that permanence is the point of the token model (it
  replaced a content hash that reset progress on every edit). Preserve it whenever you touch
  the parser, stamping, or deck rewriting: dropping or altering an id line severs a card
  from its progress (doctor flags unstamped content and orphaned ids). Separately,
  `content_fingerprint` (`src/parser/canonical.rs`) is a content hash used only for
  tutor/remediation dedup, never for identity.
- Roadmap and design rationale live in `ROADMAP.md` (gitignored, local) — the raw
  idea dump, items tagged `* [ ] -- <P0–P3|--> - (Category) <text>` (`--`/`[x]` =
  done). `PLAN.md` (also gitignored, local) is the **plan at a glance**: a
  roadmap-vs-code audit (which items are secretly already shipped), the assigned
  priorities, and a **mermaid gantt** of the actionable P0–P2 work. The roadmap
  drifts from the code — items get built without being struck — so re-verify any
  "open" item against the code before treating it as todo (recent audit found
  ~7 already shipped); keep both files in sync when you finish or reprioritize work.
  **Strike shipped items in the same session the work merges** — flip `[ ]`→`[x]`,
  priority →`--`, and append `— SHIPPED (<commit>, <date>): <one line>` (match the
  existing struck items' shape; sweep the launch-checklist duplicates too). This
  is the step that historically gets forgotten — treat "merged but not struck"
  as an unfinished task, same as a failing test.
- **SDD specs and plans live locally in `docs/specs/` and `docs/plans/`** (gitignored,
  date-named, e.g. `docs/specs/<date>-<topic>-spec.md`). Before building a spec'd feature,
  read its spec/plan there; the **memory index** and `PLAN.md` track what's currently in
  flight — these design docs aren't in the repo, so a fresh session won't see them otherwise.
- **When a newer spec overrules an older one, stamp the old spec** — a header blockquote,
  first thing in the file: `**SUPERSEDED <date> by \`<newer-spec-file>\`**` (or
  DEPRECATED/REPLACED-BY), one line on what still survives, and "do not build from this
  spec". Do it in the same session the newer spec lands — a fresh session must never
  build from a stale spec (e.g. the session-levels spec superseding the difficulty-ladder
  spec). Partial supersession names the surviving sections explicitly.
- **Devil's-advocate a spec before sign-off.** Before a design spec is approved/locked,
  run an explicit adversarial pass — argue *against* the design, hardest objections first,
  on the project's own gates (fit gate, north star, the NOT-list, soundness); then prosecute
  the rebuttals back (steelman the alternative). A spec isn't "locked" until it has survived
  one. Cheap, and it catches mis-founded designs before a build pays for them.
- **Every spec, ADR, and plan says whether the orchestrator applies** (user rule,
  2026-12-22). Each carries its own section naming, per task, whether the dual-agent
  orchestrator (`orchestrator/`, see its README) builds it, in which mode, and why or
  why not. Asymmetric mode (one agent implements, the other writes the property tests
  without seeing the code) is the default wherever it fits: it needs an exact compilable
  Rust contract in the spec, so it suits library logic with a frozen interface and not
  transport moves, UI, wiring, docs, or refactors. "Not used" is a stated decision with
  its reason, never an omission. A run fast-forwards its base branch when it lands:
  point it at a scratch base, never at `main`.
- **A doc for fresh readers gets a context-free read before it's called delivered** (user
  rule, 2026-07-19). Hand the doc ALONE to a fresh agent with one question: "list every
  term or claim you cannot resolve from this document alone"; fix what it lists. The target
  is session-born shorthand (codenames, `{#anchors}`, arc names) that reads as the thing's
  real name from inside the session, so the writer cannot self-detect it; only a reader who
  lacks the context can. Applies to `docs/bugs/`, `docs/product/`, `docs/release-records/`, the
  book, README; a codename grep is the cheap first pass, the fresh read is the gate.
- **An assumption is verified only when a command failed to refute it.** In specs/plans
  write `Assumption — falsification command · expected output · fallback`; never a bare
  "verify X". A step satisfiable by *reading* is not verification. Docs (including
  `docs/API.md`) are hypotheses about the code, not evidence of its behavior — only an
  execution closes an assumption. When a trace agrees with you, keep going: stop on
  contradiction, not on agreement. A second reader is a correlated sensor — independence
  means a different *method* (run it), not another pair of eyes. Weigh the asymmetry: the
  experiment costs seconds, being wrong costs the build. (Worked example: `docs/API.md`
  promised `DeckItemDto.name` was always selectable; two agents "verified" it by reading,
  and the kids client shipped a dead button. One `curl` returned 400.)
- **Always prove: reproduce the reported symptom itself, not a proxy, before claiming a
  fix** (user rule, 2026-07-19). A reproduction using a *different mechanism or client* than
  the report is a correlated sensor: green teaches nothing about the real fault, and
  agreement with your hypothesis should raise suspicion, not end it. Match the tool to the
  report (a browser bug to a browser, a device bug to the device, a specific-collection bug
  to that collection); the fix is proven only when THAT reproduction goes red before the
  change and green after. Reach for the faithful tool even when a cheaper proxy is at hand.
- **When blocked, stop — never build around the obstacle.** A wall the plan didn't anticipate
  (a cooldown, an unreachable fixture, an id you can't compute) means *report*, not improvise;
  a rule here won't survive one. Briefs must name the wall and the sanctioned route, or say
  "stop and ask".
- **A test must be able to fail, and must not sleep.** Mutation-test a new test: reintroduce
  the bug, watch it fail, restore. Never wait on wall-clock — wait on a condition, or record
  the gap as a skipped test carrying its reason. **Fixtures are content; state is generated:**
  never commit a progress store (a frozen timestamp is a time bomb), and never compute a
  `Card::id` outside the lib — a wrong id fails *silently*.
- **A fix must be shown to fix.** Reproduce the failure first, then confirm it disappears
  *because of* the change, not alongside it. A red build plus a plausible story is the most
  expensive thing you can believe.
- **A code-review finding is not reportable without a deterministic red repro.** Pin the
  exact reviewed commit, add the smallest executable regression, and run that test by itself.
  Discard a finding that cannot be made deterministically red. For every surviving finding,
  explain the ordinary user action or supported concurrency/filesystem path that triggers it
  and the concrete user-visible consequence. Be candid when a path is lower-frequency; do not
  present an architectural preference or a purely adversarial edge as a user defect. Provide
  one ready-to-apply test-only patch, verify that it applies cleanly, and include its checksum,
  exact commands, observed failures, explicit retractions, and final worktree state. A repro
  owns its temporary processes and files and cleans them before asserting, so the expected
  failure cannot leak or wedge the suite. Use this handoff format:

  ```text
  Review target: <exact commit>
  Repro patch: <path or link>
  SHA-256: <checksum>
  Apply check: <command and result>

  1. <finding title>

  Test: <exact test name>

  Observed:
  - <minimal failure evidence>

  Real-user path: <ordinary trigger, why it is not fringe, and concrete impact>

  [Repeat for every finding.]

  Apply and run:
  <exact commands>

  Not submitted:
  - <retracted or unproven concern and why>

  Worktree state: <production edits, scratch cleanup, and status>
  ```
- **A subagent inherits nothing.** Restate every binding constraint per brief; never assert
  what a file contains (tell it to read). Scope a dispatch to minutes, ask for a plan before
  it builds, keep expensive verification with the controller, and poll it —
  don't dispatch and block.
- **A rule that changes an `/api/*` response lives in the lib.** If the CLI hands it to
  the server as a closure, the server can't enforce it, the DTO can't express it, and
  `tests/api.rs` — which injects its own — can't test it. The tell: a test harness that
  must reimplement production behavior to boot a server.
- **Subagent-driven development cleans up after itself.** When an SDD run
  finishes — its branch merged or abandoned — clear its scratch with
  **`make sdd-clean`** (removes everything under `.superpowers/sdd/`, per-plan
  folders included, and keeps the dir + `.gitignore`), so a spent ledger doesn't
  linger in the working tree and get mistaken for active work. The ledger is a
  live recovery map *during* a run; once the work lands it has done its job.
