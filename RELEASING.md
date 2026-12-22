# Releasing alix

alix is solo-built and pre-1.0. Releases are **driven by what's ready, not by a
calendar** — there is no fixed release train. The pipeline is automated, so
cutting a release is cheap; a version communicates *what changed*, not *when*.

**Releases are cut from a release branch, not from main's tip** (user
decision 2026-08-01): when a cut is decided, branch `release/vX.Y.Z` at the
chosen candidate commit and keep working on main freely. The branch is a pin,
not a development line: it receives only cherry-picked fixes for defects the
release gates find, the costed gates (`make docs-audit`, `make calibrate`,
`make old-format-audit`, `make audit`) run against its checkout, and the
version tag is pushed on the
branch. Delete the branch after tagging; the tag preserves the commit and
its whole ancestry, cherry-picks included. (Reaffirmed 2026-08-02: projects
that keep release branches keep them as live maintenance lines for
backports and point releases, a workflow pre-1.0 alix deliberately does not
run; a dead branch is misleading state. Revisit at the first real point
release: `git branch release/vX.Y.x vX.Y.0` resurrects one from its tag.) The
nightly mutation jobs base on main, so a cherry-pick that exists only on a
release branch is never mutated there — keep fixes on main first,
cherry-pick second, so nothing ships mutation-blind. Cherry-pick with
`git cherry-pick -x <commit>`: the copied commit then records its main-side
original in its own message, so the released history carries the
provenance after the branch is deleted, instead of leaving it to
patch-equivalence archaeology.

Every desktop release archive uploads with an `alix-<target>.sha256` record
beside it. Download both files into one directory, then verify manually with
`sha256sum -c alix-<target>.sha256` on Linux or
`shasum -a 256 -c alix-<target>.sha256` on macOS. The normal installer
performs the same check before extraction.

Each published archive and the APK also carry a build-provenance attestation,
signed during the release run against the workflow identity that produced the
file. A checksum shows a download was not corrupted; it cannot help when the
archive and its checksum are replaced together, which the attestation is for.
Verify one with
`gh attestation verify alix-<target>.tar.gz --repo Alex6323/alix`
(the Windows archive is a `.zip`, and mobile publishes the `.apk`), which needs
the GitHub CLI. The installer does not check attestations, so a `curl`-to-shell
install still rests on the checksum alone.

Before tagging, `make audit` must
pass clean: it scans both lockfiles against the RustSec advisory database (the
nightly advisory-drift workflow backstops this between releases, but the
tag-time run is the blocking one).

## Pinned build environment

Production CI and releases use the exact Rust version in
`rust-toolchain.toml`, nightly in `.rust-nightly-version`, Flutter version in
`mobile/alix/.fvmrc`, and Android NDK in
`mobile/alix/android/app/build.gradle.kts`. Workflow inputs also pin Java,
Node, FRB codegen, mdBook, and coverage tooling. Every external GitHub Action
is referenced by a full commit SHA.

`make toolchain-check` enforces those constraints and runs inside `make check`.
Dependabot proposes grouped Action-SHA updates monthly; review them as executable
dependency changes and do not auto-merge them.

The scheduled backend and mobile drift workflows intentionally follow current
tool versions, but their Action code remains immutable and they never publish
release artifacts. When a drift job reveals a compatible upgrade, update all
coupled pins and generated files in one reviewed change, then run the complete
desktop and mobile gates before releasing.

## When to release

- **Per milestone (default).** When a coherent batch of work has landed on `main`
  — a feature theme, or a set of fixes worth updating for — cut a release. The
  themed sections in `PLAN.md`'s gantt are the natural milestones.
- **Monthly heartbeat (backstop, not a train).** If a month passes and
  `## [Unreleased]` in `CHANGELOG.md` has accumulated user-facing work, cut a
  release anyway. Don't let shipped work sit unreleased — it stays out of users'
  reach, and the changelog and roadmap drift out of sync with `main`.
  - *What reminds you:* **`make heartbeat`** (run at the start of a session, per
    `CLAUDE.md`) prints the unreleased-entry count + days since the last tag and
    flags when a release looks due (≥ 28 days with unreleased work). There's no CI
    cron — this session-start check is the reminder, chosen because the work flows
    through Claude sessions, so it nudges exactly when you're in context to act.
- **At once, for a serious fix.** Cut a release as soon as the fix is on `main`,
  desktop or mobile, when waiting would do damage a later release cannot undo or
  would lock the learner out: a security hole; loss or silent corruption of the
  learner's data on an ordinary path; alix unusable for reviewing with no
  workaround. Every other fix, including a feature that fails visibly while the
  rest works, waits for the next regular release.
- Internal-only changes (refactors, tests, tooling) don't justify a release on
  their own; they ride along with the next user-facing one.

Revisit a fixed cadence only once there are real users who benefit from
predictable dates, or contributors to coordinate — likely after a 1.0.

## Versioning (pre-1.0)

`0.MINOR.PATCH`, following SemVer's 0.x convention (anything may change in 0.x):

- **MINOR** (`0.1 → 0.2`) — any feature batch, and any **breaking** change
  (renamed/removed flags, directives, commands, config keys). Breaking changes are
  free pre-1.0 — we carry no compat shims — and are recorded under
  `## [Unreleased]` → Changed as a **Breaking** note (see `CLAUDE.md`).
- **PATCH** (`0.2.0 → 0.2.1`) — bug fixes / docs only, no new surface.
- A `1.0` waits for real adoption and a surface worth stabilizing.

## How to cut a release

The GitHub Actions `release` workflow fires on a **`v*` tag**: it creates the
GitHub Release (notes pulled from the changelog) and cross-builds + uploads the
four binaries — `alix-aarch64-apple-darwin.tar.gz`,
`alix-x86_64-apple-darwin.tar.gz`, `alix-x86_64-unknown-linux-gnu.tar.gz`,
`alix-x86_64-pc-windows-msvc.zip` — that `alix.study` and `site/install.sh` point
at. **crates.io is not automated.**

1. **Green gate.** `make fmt`, then `make preflight` (the strict gate: CI's
   blocking jobs under `-Dwarnings` plus a clean-tree check). Do NOT rely on
   `make check` here: it is lenient (no `-Dwarnings`), so it passes on warnings
   that CI rejects. README, `docs/book`, and `CHANGELOG.md` in sync with the work
   being shipped. Move any mobile-app-only entries out of the crate `CHANGELOG.md`
   into `mobile/alix/CHANGELOG.md` (they ship on `mobile-v*` tags, not here). (The
   README coverage badge is live Codecov since 0.4.0, tracking `main` by itself,
   no per-release refresh.) Re-read the tutorial deck
   (`assets/decks/tutorial.md`) against what shipped this release: a card
   that teaches something that is no longer true must be fixed before the
   tag (an outdated tutorial is worse than none). The tutorial ships stamped
   (ADR 0062): keep its id lines, since every install's tutorial progress
   hangs on them. After adding a card, run
   `alix deck init assets/decks/tutorial.md`. After changing
   `assets/decks/tutorial-sample.py`, run
   `cargo test --lib -- --ignored stamp_the_shipped_tutorial`, which strips
   the old citation fingerprint and stamps the new one. Then `make test`.
   When a pre-1.0 release changes persisted state, state the clean break
   explicitly and verify that production contains no accidental
   compatibility branch.
2. **Bump the version.** Set `version = "X.Y.Z"` in `Cargo.toml`, then refresh
   every lockfile that carries the crate's version: the root `Cargo.lock`
   (`cargo build`), `mobile/alix/rust/Cargo.lock` (`make mobile-unit`), and an
   unlocked resolve for `tools/gfm-harness` and `fuzz` (`cargo metadata
   --manifest-path <dir>/Cargo.toml`; an `--offline` update can downgrade
   unrelated crates). Then `git grep` the old version: the README and book
   install pins, the `docs/API.md` version example, and the bug-report
   archive-name test carry it by hand, and only historical mentions may remain.
3. **Finalize the changelog.** Rename `## [Unreleased]` → `## [X.Y.Z] - YYYY-MM-DD`,
   then add a fresh empty `## [Unreleased]` (Added / Changed / Fixed) above it.
   The release notes come from this section, so its heading must match the tag.
   `scripts/release_notes.py` writes the release body: the section's entries
   marked `Breaking:` are repeated first under "Breaking changes", then the
   section follows unchanged. Mark an entry that breaks a user of the previous
   release, or it will be missing from that block. A GitHub Release body
   takes at most 125,000 characters: `make changelog-check` renders both
   `[Unreleased]` sections and fails when one would not fit, and the release
   workflow renders the body before it creates the release.
4. **Live grader calibration.** Run `make calibrate` even when no grading prompt
   changed: the live models can drift independently of this repository. Each
   probe grades on every calibrated backend CLI (the list and any per-backend
   floor row, a weakest model or a weakest reasoning effort, live in
   `tests/calibrate.rs`), so those CLIs must be installed
   and logged in. These are the ignored, real-model grader tests, so this gate
   is costed, non-deterministic, authenticated, and deliberately manual rather
   than CI.
   Treat a failure as evidence to investigate and resolve before tagging. A
   diagnostic rerun is fine, but do not discard a failure and release merely
   because a later run got lucky. Keep the run's log and store its matrix as
   `docs/release-records/<date>-calibrate-<version>.md` via
   `python3 scripts/calibrate_matrix.py <log> --tree <candidate> --run <when>`,
   so the per-backend verdicts stay comparable release over release.
4b. **Card-shape evaluation.** Run `make shape-eval` when the deck generator,
   its prompt, or `docs/include/deck-authoring-guide.md` changed. Deterministic tests prove the
   rule reaches the prompt; only this proves the rule still steers a real
   model, which is the failure a prompt that reads well can hide. Costed,
   non-deterministic, authenticated, manual, and judged under the same rule as
   calibration: a failure is evidence, not noise to rerun away.
5. **Semantic documentation audit.** Run `make docs-audit` on this exact release
   candidate. This makes a real read-only Claude call over every tracked public
   text and visual surface: root guides, API, the complete book, committed
   examples, site, slides, tutorials, images, and screenshots. It writes
   `target/docs-audit.md`. Resolve every finding and rerun until the report
   begins `DOCS AUDIT: PASS`; this is a deliberate release check, not CI.
   The audit is a single-shot sampler, so it may keep finding one or two
   real items per round without converging. The termination rule (user
   decision 2026-09-02): at most fifteen rounds per candidate. The last
   round's findings are fixed and verified against the code without a rerun
   (a P0 or P1 in that round buys one more), and the changelog's release
   section records the gate as sampled, findings fixed, no clean sample,
   naming any later edit to an audited surface the audit did not see.
6. **Old-format recognition audit.** Run `make old-format-audit` on this exact
   release candidate: a costed read-only LLM sweep of production code for
   anything that recognizes, names, or special-cases an old format (temporary
   gate, user decision 2026-08-02). Resolve every finding and rerun until the
   report begins `OLD-FORMAT AUDIT: PASS`. At version 1.0 the command blocks
   and demands its own removal.
7. **Recovery drill, only for a release that changes how progress, sync
   documents, or the workspace layout are written, and once for the 1.0
   candidate** (user decision 2026-09-13: a manual gate, no scheduled
   destructive jobs). On Linux, macOS, and Windows, by hand, against this
   exact candidate: take an external copy of a workspace folder that has
   review history; force-kill the process during a multi-document write;
   repeat a write with the disk full (a small loop device or a quota
   holding the workspace); do an OS restart between a write and the
   reopen where the machine allows it; remove a progress document's read
   permission; corrupt one progress document; leave a workspace update
   half done; then restore from the external copy, run `alix doctor`, and
   confirm the next review serves the expected card with its progress
   intact. Record the dated result per system in the changelog's release
   section, as the audits are, naming any injection that could not be run
   on that system and any filesystem limitation left open. A drill that
   fails because the harness itself rotted rather than the product is the
   signal to add a scheduled Linux run.
8. **Stage everything the bump touched, then commit.** The version bump
   regenerates files beyond `Cargo.toml`: the `tests/contracts/VersionDto.json`
   snapshot (the `mod contract` test writes it) and the four lockfiles from
   step 2 all pick up the new version once the suite runs. Run `make preflight` again: its clean-tree step lists anything
   still unstaged. Then `git add -A` (stage ALL of it, never a hand-picked
   list), commit `Release vX.Y.Z`, and confirm a final `make preflight` is green
   with a clean tree.
9. **Tag & push:** push `main` first and let CI go green, then
   `git tag vX.Y.Z && git push origin vX.Y.Z`. The release workflow re-runs
   every blocking CI job on the tag's exact SHA (`exact-tag-ci`) before any
   publishing job runs, so green checks on other bytes cannot authorize a
   release. Then it creates the GitHub Release and attaches the binaries.
10. **Publish to crates.io (manual):** first `make package-verify`, which builds
   the crate from its own tarball the way crates.io will; a file the code
   `include_*!`s but the allowlist omits fails there and nowhere earlier
   (0.8.0's card-shape guide did). Then `make publish` from the branch that
   carries the release (`main`, unless a release branch was cut): it takes
   the version from `Cargo.toml`, refuses unless the tag `vX.Y.Z` exists,
   sits in HEAD's history, and is the same commit origin carries (the one
   the release workflow built), and unless the tree is clean; then it checks
   that tag out, runs `cargo publish --locked`, and returns to `main` whether
   or not cargo succeeded. The crate is therefore the tree the GitHub Release
   was built from, not whatever `main` has moved to since; `cargo publish`
   alone would package any tree under the manifest version.
   `make publish PUBLISH_DRY_RUN=1` runs the whole sequence and uploads
   nothing, which is the rehearsal to do first. The package
   stays lean via `Cargo.toml`'s `include` allowlist (`src/**`, `web/**`,
   `assets/decks/**`, `assets/licenses/**`, the card-shape guide, and the
   root README, CHANGELOG, the two license files, and NOTICE ship).
   `make package-check` (also run inside `preflight`) asserts nothing
   untracked leaks into the tarball; eyeball `cargo package --list` too if
   unsure. Publish is irreversible.
11. **Verify reach.** The `pages` workflow redeploys `alix.study` + the mdBook on
   the `main` push automatically — confirm the site, the download buttons, and
   `install.sh` resolve the new asset names.

## The mobile app (mobile/alix)

The Android app releases on its **own version stream**: pubspec `version:
X.Y.Z+N` and a **`mobile-vX.Y.Z` tag** (disjoint from the crate's `v*`
pattern, so neither track ever triggers the other). The `mobile-release`
workflow builds one signed arm64 APK (`alix-arm64-v8a.apk`) and attaches it
with its `.sha256` to a GitHub Release, notes written by
`scripts/release_notes.py` from `mobile/alix/CHANGELOG.md`'s matching section
(its `**Breaking:**` entries first).

Rules:

- **`+N` (the Android versionCode) is monotonic forever**: bump it by one
  every release, never reset it. Android orders installs by it, and a
  lower-or-equal N refuses to update.
- `X.Y.Z` follows the same pre-1.0 semver spirit as the crate, on the app's
  own clock. The About screen shows both the app and the embedded core
  version.

To cut one:

1. **Green gate:** `make check && make frb-check && make mobile-test &&
   make apk`, then install the APK on a real phone
   (`adb install -r mobile/alix/build/app/outputs/flutter-apk/app-release.apk`)
   and run one review.
2. **Finalize** `mobile/alix/CHANGELOG.md` (rename `## [Unreleased]` to
   `## [X.Y.Z] - date`, fresh empty Unreleased above), bump pubspec's
   `version:` to `X.Y.Z+N`, and write the matching store-listing summary
   `mobile/alix/fastlane/metadata/android/en-US/changelogs/<N>.txt` (a few
   plain sentences condensed from the release's section; every `+N` bump
   gets its file).
3. **Live grader calibration:** run `make calibrate` under the same failure rule
   as the desktop release: investigate any failure rather than rerunning until
   chance produces green.
4. **Workspace-open timing:** re-run the device session recorded in
   `docs/release-records/2026-09-09-workspace-open-timing.md` (which names the
   switch as it was called then, `PROFILE=1`): `make apk TIMING=1`,
   install that build on a real phone
   (`adb install -r mobile/alix/build/app/outputs/flutter-apk/app-release.apk`,
   which keeps the phone's decks and progress), collect the `members` rows
   on a big workspace from `adb logcat -s flutter`, then run `make apk`
   again (the profiled build overwrote the same output path) and install
   that so the phone is back on the candidate. Compare the rows with the
   last note. A slower row at equal counters is a slowdown the counter
   laws cannot see; investigate it before tagging.
5. **Semantic documentation audit:** run `make docs-audit` on this exact mobile
   release candidate and resolve every finding until it reports `PASS`.
6. **Old-format recognition audit:** run `make old-format-audit`, same
   resolve-and-rerun rule as the desktop gate.
7. **Commit** as `Release mobile-vX.Y.Z`, then
   `git tag mobile-vX.Y.Z && git push origin main --tags`.
8. The workflow **fails loud** on: tag/pubspec mismatch, a debug-signed APK
   (missing secrets), non-16KB-aligned native libs, or a missing changelog
   section.

**One-time keystore setup** (the release signature; losing the keystore
orphans every installed app, so back it up privately):

```sh
keytool -genkeypair -v -keystore ~/keys/alix-release.jks -alias alix \
        -keyalg RSA -keysize 4096 -validity 10950
base64 -w0 ~/keys/alix-release.jks | gh secret set ANDROID_KEYSTORE_BASE64
gh secret set ANDROID_KEYSTORE_PASSWORD   # the -storepass you chose
gh secret set ANDROID_KEY_ALIAS --body alix
gh secret set ANDROID_KEY_PASSWORD        # the -keypass (often = storepass)
```

Local `make apk` builds are debug-signed while `android/key.properties` is
absent; that file (gitignored) can point at the keystore for local signed
builds if ever needed.

For Google Play, run `make aab` and upload
`mobile/alix/build/app/outputs/bundle/release/app-release.aab`. Keep `make apk`
for GitHub releases and real-phone smoke tests.

## After a release

Resync the local (gitignored) planning files: strike shipped items in `ROADMAP.md`
and update `PLAN.md` (re-audit, set the next milestone).
