# Unified dev commands for alix. Run `make <target>`.
#
# Formatting goes through the NIGHTLY toolchain on purpose: this repo's
# rustfmt.toml uses nightly-only options, so plain `cargo fmt` (stable) can't
# apply the config and reformats by different rules. (A cargo alias can't pick a
# toolchain — `+nightly` is handled by rustup before cargo sees it — which is
# why these live in a Makefile rather than .cargo/config.toml.)

RUST_TOOLCHAIN := $(shell sed -n 's/^channel = "\([^"]*\)"$$/\1/p' rust-toolchain.toml)
RUST_NIGHTLY := $(shell cat .rust-nightly-version)

.PHONY: build build-core lean-check mobile-analyze mobile-unit mobile-test-one windows-check test parser-hostility-test locator-hostility-test zip-receive-fault-test store-fault-test test-inventory tooling-test lint lint-js unit-js deps-check audit docs-audit docs-audit-manifest-check pre-1-0-check old-format-audit toolchain-check fmt fmt-check fmt-roadmap fmt-changelog changelog-check adr-check roadmap risk-matrix-check check ci preflight package-check coverage coverage-lcov calibrate exam-probes shape-eval run web web-debug phone tablet desktop frb-check push-decks mobile-test apk aab book site site-media-check example-media-check example-shots slides install clean sdd-clean heartbeat check-backends check-mail e2e shots stats gate gate-guard mutants mutants-pins fuzz-stamp bump-rust gfm-measure package-verify publish

# Compile the workspace.
build:
	cargo build

# Compile the lean core only: no AI backends, no web server. This is the guard
# that keeps the lib buildable AI/server-free for the native mobile client (see
# CONTRIBUTING.md).
build-core:
	cargo build --no-default-features --lib

# Compile the lib and its tests for the Windows target when it is installed
# (`rustup target add x86_64-pc-windows-msvc`, no linker needed for check);
# CI's Windows job is otherwise the first place a unix-only call in test
# code fails. Part of preflight.
WINDOWS_TARGET := x86_64-pc-windows-msvc
windows-check:
	@if rustup target list --installed | grep -qx $(WINDOWS_TARGET); then \
		echo "windows-check: cargo check --tests --target $(WINDOWS_TARGET)"; \
		cargo check --tests --target $(WINDOWS_TARGET); \
	else \
		echo "windows-check: $(WINDOWS_TARGET) not installed, skipped (rustup target add $(WINDOWS_TARGET))"; \
	fi

# Deny warnings on the lean feature shape the mobile core builds with: a
# serve-only helper left ungated compiles clean under `make check`'s full
# features and still fails this exact CI job shape.
lean-check:
	cargo rustc --no-default-features --lib -- -Dwarnings

# Run the test suite — the primary gate. `alix-test-support` is a path
# dependency rather than a workspace member, so a bare `cargo test` compiles it
# and never runs its own tests; `make gate-coverage` is what caught that.
test:
	cargo test
	cargo test --locked --manifest-path test-support/Cargo.toml

# Derive the live host-side Rust test inventory instead of copying a count into
# prose, where normal suite growth makes it stale immediately.
test-inventory:
	@sh scripts/test-inventory.sh

# Unit-test dependency-free build and CI tooling.
tooling-test:
	@python3 -m unittest discover -s scripts -p 'test_*.py'

# Every crate and suite in the tree is reachable from a local gate or named
# CI-only with the workflow marker that proves CI runs it. Pure file reading,
# so it costs nothing in the inner loop.
gate-coverage:
	@python3 scripts/check-gate-coverage.py

risk-matrix-check:
	@python3 scripts/check-risk-matrix.py

# Regenerate the committed GFM/CommonMark corpus baselines
# (tools/gfm-harness/baseline/*.jsonl) against the current parser, then show
# what drifted; review the git diff and commit intentional changes.
gfm-measure:
	TMPDIR=$(HOME)/tmp cargo run --locked --manifest-path tools/gfm-harness/Cargo.toml -- --digest commonmark-0.31.2 tools/gfm-harness/corpora/commonmark-0.31.2.json tools/gfm-harness/baseline/commonmark-0.31.2.jsonl
	TMPDIR=$(HOME)/tmp cargo run --locked --manifest-path tools/gfm-harness/Cargo.toml -- --digest gfm-499789b tools/gfm-harness/corpora/gfm-499789b49373bfa045d0e7547e5ee63444c77bca-spec.txt tools/gfm-harness/baseline/gfm-499789b.jsonl
	@git status --short tools/gfm-harness/baseline

# Lint, including tests and examples.
lint:
	cargo clippy --all-targets -- -D warnings

# Enforce the published root Cargo license allowlist and reviewed
# duplicate-version exceptions, then check every Cargo, npm, pub, and uv root. Requires
# cargo-deny 0.20.2.
deps-check:
	@sh scripts/deps-check.sh

# RustSec advisory scan over both lockfiles (the crate's and the mobile
# bridge's). A blocking step at release time (RELEASING.md); the nightly
# advisory-drift workflow backstops it between releases.
audit:
	@if command -v cargo-audit >/dev/null 2>&1; then \
		cargo audit --deny unsound --deny yanked && \
		cargo audit --file mobile/alix/rust/Cargo.lock --deny unsound --deny yanked; \
	else \
		echo "audit: cargo-audit not found; install with: cargo install cargo-audit --locked"; exit 1; \
	fi

# Syntax-check inline scripts, standalone adult modules, and the exact composed
# module served to the browser. Needs node; a no-op when node isn't installed,
# so it does not block a cargo-only contributor. CI installs Node in its
# blocking `web-lint` job. Keep this out of `check` so the normal Rust gate does
# not acquire a Node prerequisite.
lint-js:
	@if command -v node >/dev/null 2>&1; then \
		node scripts/lint-js.js; \
	else \
		echo "lint-js: node not found — skipping JS asset check"; \
	fi

# Run the dependency-free adult workflow and state unit suite. Like lint-js,
# this stays outside make check so a cargo-only contributor does not need Node.
unit-js:
	@if command -v node >/dev/null 2>&1; then \
		npm --prefix e2e run unit; \
	else \
		echo "unit-js: node not found - skipping JS unit tests"; \
	fi

# Semantic release audit over every public text and visual surface. This makes a
# real, read-only Claude call and writes target/docs-audit.md. Deliberately
# manual and non-deterministic: required by RELEASING.md, never part of CI.
docs-audit:
	@sh scripts/docs-audit.sh

# Deterministic guard for the manual semantic audit's input. This cannot decide
# whether prose is stale; it proves every tracked Markdown file will be handed
# to the release-time LLM instead of silently falling outside a maintained list.
docs-audit-manifest-check:
	@tracked=$$(mktemp); manifest=$$(mktemp); \
	trap 'rm -f "$$tracked" "$$manifest"' EXIT HUP INT TERM; \
	git ls-files -- '*.md' | sort -u >"$$tracked"; \
	DOCS_AUDIT_MANIFEST_ONLY=text sh scripts/docs-audit.sh >"$$manifest"; \
	missing=$$(comm -23 "$$tracked" "$$manifest"); \
	if [ -n "$$missing" ]; then \
		printf 'docs-audit: tracked Markdown missing from semantic audit:\\n%s\\n' "$$missing" >&2; \
		exit 1; \
	fi; \
	echo 'docs-audit: every tracked Markdown file is in the semantic audit manifest'

# Pre-1.0 production code must contain only the current design. Vocabulary
# associated with backwards-compatibility machinery is a hard stop, not an
# invitation to rename the mechanism.
pre-1-0-check:
	@sh scripts/pre-1-0-check.sh

# TEMPORARY release gate (Alex, 2026-08-02): a costed, read-only LLM audit
# that hunts OLD-FORMAT handling in production code, which the vocabulary
# grep above cannot judge semantically. At version 1.0 it blocks and demands
# its own removal.
old-format-audit:
	@sh scripts/old-format-audit.sh

# Deterministic supply-chain guard: production CI and release paths use exact
# toolchains, every external Action is immutable, and only named drift jobs may
# follow current stable/nightly versions.
toolchain-check:
	@sh scripts/toolchain-check.sh

# Format with the nightly toolchain (NOT stable `cargo fmt`).
fmt:
	cargo +$(RUST_NIGHTLY) fmt

# Verify formatting without writing.
fmt-check:
	cargo +$(RUST_NIGHTLY) fmt --check

# Wrap over-long lines in ROADMAP.md (or files passed via ARGS) onto the
# roadmap's 13-space continuation indent. Wrap-only: lines already within
# width are never touched, so hand-made breaks don't churn. Stdlib python3.
fmt-roadmap:
	python3 scripts/fmt-roadmap.py $(ARGS)

# Normalize CHANGELOG.md: wrap over-long lines at the ~80-column house width
# and separate entries with one blank line; then run the structural guard.
fmt-changelog:
	python3 scripts/fmt-changelog.py $(ARGS)
	@sh scripts/changelog-check.sh

# Structural CHANGELOG guard: exactly one Unreleased heading first, no
# duplicate release headings, only Keep-a-Changelog subsection names under
# Unreleased, and the heading count never decreases vs HEAD (a decrease is
# a truncation, which nothing else gates).
changelog-check:
	@sh scripts/changelog-check.sh

# An Accepted ADR asserts a constraint that is in force, so every marker such a
# record names must exist in the tree. Catches a status drifting ahead of the
# code, which ADR 0028 did for months until a costed docs audit noticed.
adr-check:
	@sh scripts/adr-check.sh

# Roadmap stats, read-only: items by state (done/partial/open) and the open
# items split by priority. The deterministic half of a roadmap audit; whether
# an "open" item is secretly already shipped still needs a reader (see
# CLAUDE.md's roadmap-drift note). Run from a checkout that has ROADMAP.md.
roadmap:
	@python3 scripts/fmt-roadmap.py --stats $(ARGS)

# The gates that must stay green before work is done. (fmt is intentionally
# separate — formatting uses nightly and is run deliberately, not as a gate.)
check: fmt-check pre-1-0-check deps-check changelog-check adr-check risk-matrix-check gate-coverage mutants-pins lint lean-check test site-media-check example-media-check docs-audit-manifest-check toolchain-check tooling-test

# Bump the Rust toolchain across the repo
bump-rust:
	@sh scripts/bump-rust.sh

# Mutation-tests a diff with cargo-mutants' default cargo-test runner. The CI
# workflows own this; the default of one job keeps an accidental local run from
# taking the machine, and CI raises it explicitly.
GATE_JOBS ?= 1

gate: gate-guard check mutants

MUTANTS_BASE ?=

# Shards are 0-indexed: `0/6` through `5/6`. `6/6` selects nothing and exits 0.
MUTANTS_SHARD ?=

# MUTANTS_ALL=1 mutates the whole tree instead of a diff: the rotation sweep
# uses it with a shard, so each night covers one slice of everything rather
# than only what changed.
MUTANTS_ALL ?=

# A source-only list pass (no build, about a second): a line-pinned allowlist
# entry whose code moved fails here, before a push, instead of killing every
# nightly rotation shard at its precheck. Skipped where cargo-mutants is not
# installed, which is CI's check job; the mutation workflows check the pins.
mutants-pins:
	@if command -v cargo-mutants > /dev/null; then \
		mkdir -p target; \
		mutants_list=$$(mktemp target/mutants-list.XXXXXX); \
		trap 'rm -f "$$mutants_list"' EXIT HUP INT TERM; \
		cargo mutants --list --colors never >"$$mutants_list" && \
		python3 scripts/mutants_allowed.py --check-pins "$$mutants_list" scripts/mutants-allowlist.txt; \
	else \
		echo "mutants-pins: cargo-mutants not installed, skipped (cargo install cargo-mutants)"; \
	fi

mutants: gate-guard mutants-pins
	@if [ -z "$$TMPDIR" ] && [ -d "$$HOME/tmp" ]; then TMPDIR="$$HOME/tmp"; export TMPDIR; fi; \
	shard=""; [ -z "$(MUTANTS_SHARD)" ] || shard="--shard $(MUTANTS_SHARD)"; \
	if [ -n "$(MUTANTS_ALL)" ]; then \
		echo "mutants: whole tree (TMPDIR=$${TMPDIR:-system default})$${shard:+ $$shard}"; \
		cargo mutants $$shard --jobs $(GATE_JOBS) --timeout-multiplier 12; \
	else \
		base="$(MUTANTS_BASE)"; [ -n "$$base" ] || base=$$(git merge-base main HEAD); \
		echo "mutants: diffing against $$base (TMPDIR=$${TMPDIR:-system default})$${shard:+ $$shard}"; \
		mkdir -p target; \
		git diff "$$base" > target/review.diff; \
		cargo mutants --in-diff target/review.diff $$shard --jobs $(GATE_JOBS) --timeout-multiplier 12; \
	fi; status=$$?; \
	if [ $$status -eq 0 ] || [ $$status -eq 2 ] || [ $$status -eq 3 ]; then \
		python3 scripts/mutants_timeout_retry.py mutants.out || exit $$?; \
	fi; \
	if [ $$status -eq 2 ] || [ $$status -eq 3 ]; then \
		python3 scripts/mutants_allowed.py mutants.out scripts/mutants-allowlist.txt || exit $$status; \
	elif [ $$status -ne 0 ]; then \
		exit $$status; \
	fi

# Expensive discovery probe, intentionally absent from check, gate, and ci.
# The weekly workflow raises the one-minute local default to ten minutes.
FUZZ_SECONDS ?= 60
FUZZ_TMPDIR ?= $(HOME)/tmp/alix-stamp-fuzz
FUZZ_TARGET_DIR ?= $(HOME)/tmp/alix-stamp-fuzz-target
FUZZ_TRIPLE ?= x86_64-unknown-linux-gnu

fuzz-stamp:
	@mkdir -p "$(FUZZ_TMPDIR)" "$(FUZZ_TARGET_DIR)" fuzz/corpus/stamp_deck
	TMPDIR="$(FUZZ_TMPDIR)" cargo +$(RUST_NIGHTLY) fuzz run \
		--target "$(FUZZ_TRIPLE)" --target-dir "$(FUZZ_TARGET_DIR)" \
		--jobs 1 stamp_deck fuzz/corpus/stamp_deck fuzz/seeds/stamp_deck -- \
		-max_total_time=$(FUZZ_SECONDS) -max_len=65536 -timeout=5 \
		-rss_limit_mb=2048 -print_final_stats=1

gate-guard:
	@! pgrep -x cargo-mutants > /dev/null || { echo "a cargo-mutants run is already active on this machine; wait for it or stop it first"; exit 1; }

# The Rust CI bundle: nightly formatting, clippy + tests under `-Dwarnings`, the
# lean core, and coverage with the warnings gate cleared (coverage instruments
# its own flags). GitHub also has separate blocking bridge, Flutter, JavaScript,
# and Playwright jobs, so a green `make ci` predicts the Rust jobs rather than
# complete workflow parity. It is heavier than `make check` because formatting,
# coverage, and the RUSTFLAGS changes force additional work.
ci:
	$(MAKE) fmt-check
	RUSTFLAGS="-Dwarnings" $(MAKE) check
	RUSTFLAGS="-Dwarnings" $(MAKE) build-core
	RUSTFLAGS= $(MAKE) coverage

# The local "am I ready to push or tag" gate. Runs strict Rust checks (fmt,
# clippy + tests, the lean core, the mobile bridge, and the GFM corpus
# harness -- the last two are separate crates `make check` never compiles,
# each with its own blocking CI job), then frb-check and
# package-check before asserting the working tree is clean. GitHub separately
# enforces Flutter analysis, JavaScript syntax, and Playwright tests. This gate
# catches warnings plus regenerated-but-unstaged files that can slip past a
# hand-picked `git add`, and prevents untracked files from leaking into the
# crate package. Run it before every push and tag; let CI verify the platform
# jobs. The clean-tree assertion runs last, so commit or stash first.
preflight:
	$(MAKE) fmt-check
	RUSTFLAGS="-Dwarnings" $(MAKE) check
	$(MAKE) lint-js unit-js
	RUSTFLAGS="-Dwarnings" $(MAKE) build-core
	$(MAKE) windows-check
	RUSTFLAGS="-Dwarnings" cargo test --manifest-path mobile/alix/rust/Cargo.toml
	RUSTFLAGS="-Dwarnings" cargo test --locked --manifest-path tools/gfm-harness/Cargo.toml
	$(MAKE) gfm-measure
	$(MAKE) mobile-analyze
	$(MAKE) mobile-unit
	$(MAKE) frb-check
	$(MAKE) package-check
	@test -z "$$(git status --porcelain)" || { \
		printf '\npreflight: working tree not clean; commit or stash before pushing/tagging:\n'; \
		git status --short; exit 1; }
	@echo 'preflight: OK'

# Guard the crate package. Cargo.toml uses an `include` allowlist, which makes
# cargo walk the filesystem rather than list files via git -- so it does NOT
# honor .gitignore. A stray build artifact or a forgotten untracked file under
# an included path (src/**, web/**) would ship to crates.io. This asserts
# every file `cargo package` would publish is git-tracked (cargo's two
# synthesized entries, Cargo.toml.orig and .cargo_vcs_info.json, excepted). Runs
# inside `preflight`, so it fires before every push/tag; run it standalone
# before a manual `cargo publish` too. Paths in the package list never contain
# spaces (source + assets), so the unquoted word-split loop is safe.
package-check:
	@leak=''; \
	for f in $$(cargo package --list --allow-dirty 2>/dev/null); do \
		case "$$f" in Cargo.toml.orig|.cargo_vcs_info.json) continue;; esac; \
		git ls-files --error-unmatch "$$f" >/dev/null 2>&1 || leak="$$leak $$f"; \
	done; \
	if [ -n "$$leak" ]; then \
		printf '\npackage-check: these files would be PUBLISHED to crates.io but are not\ngit-tracked (git-ignored or untracked -- the Cargo.toml `include` allowlist\ndoes not honor .gitignore):\n'; \
		for f in $$leak; do echo "  $$f"; done; \
		exit 1; \
	fi; \
	echo 'package-check: OK (every published file is git-tracked)'

# The other half of package-check: build the crate from its own tarball, as
# crates.io will. A path the code `include_*!`s but the allowlist omits fails
# here and nowhere else (0.8.0's card-shape guide did). A full release build,
# so it is a release step (RELEASING.md step 9), not part of preflight.
package-verify:
	cargo package --locked --allow-dirty --target-dir target/package-verify
	@echo 'package-verify: OK (the tarball builds on its own)'

# Publish to crates.io from the tag the manifest version names, and nowhere
# else. `cargo publish` packages whatever tree it runs in, so the gate first
# proves `v<version>` exists, sits in HEAD's history, matches origin's tag,
# and that the tree is clean; the recipe then checks that tag out, publishes,
# and returns to the previous checkout whether or not cargo succeeded, exiting
# with cargo's status. PUBLISH_DRY_RUN=1 (any non-empty value) builds the
# tarball at the tag and uploads nothing. Irreversible without it.
# Verify builds get their own target dir: in the shared `target/` the
# tarball's binary uplifts over target/debug/alix and `cargo build` then
# reports the crate fresh against the tarball's copy, so `cargo run` serves
# the tarball's embedded web assets instead of the tree's.
PUBLISH_FLAGS = $(if $(PUBLISH_DRY_RUN),--dry-run,) --target-dir target/package-verify
publish:
	@sh scripts/publish-check.sh
	@tag=v$$(sed -n 's/^version = "\(.*\)"$$/\1/p' Cargo.toml | head -n 1); \
	git checkout -q --detach "refs/tags/$$tag" || exit 1; \
	echo "publish: checked out $$tag at $$(git rev-parse --short HEAD)"; \
	cargo publish --locked $(PUBLISH_FLAGS); status=$$?; \
	if git checkout -q -; then \
		echo "publish: back on the previous checkout"; \
	else \
		echo "publish: cargo exited $$status but HEAD is still detached at $$tag; return by hand" >&2; \
		[ $$status -ne 0 ] || status=1; \
	fi; \
	exit $$status

# Test coverage (needs cargo-llvm-cov: `cargo install cargo-llvm-cov`). Prints a
# per-file summary and writes a browsable report to target/llvm-cov/html/. A
# flashlight for untested branches — especially the AI plumbing's error paths —
# not a gate to chase a number. Nightly toolchain (matching coverage-lcov
# below): a few genuinely-untestable arms are marked
# `#[cfg_attr(coverage_nightly, coverage(off))]` (see `src/lib.rs`), which only
# takes effect under nightly — running this on stable would silently count
# those lines as missed instead of excluded.
coverage:
	cargo +$(RUST_NIGHTLY) llvm-cov --workspace --html
	@echo "HTML report -> target/llvm-cov/html/index.html"

# Coverage in lcov format for the Codecov upload (see .github/workflows/ci.yml
# and codecov.yml). Same nightly toolchain as `coverage` above. Writes
# lcov.info at the repo root (gitignored).
coverage-lcov:
	cargo +$(RUST_NIGHTLY) llvm-cov --workspace --lcov --output-path lcov.info

# Grader calibration (tests/calibrate.rs): the REAL grade prompt vs labeled
# adversarial answers, to catch a lenient grader. Needs the claude, codex, and
# copilot CLIs logged in (the calibrated-backend matrix lives in the test);
# makes real, costed calls. Off the normal gate: run before every desktop/mobile
# release and after changing grade_prompt.
calibrate:
	cargo test --test calibrate -- --ignored --nocapture --test-threads=1

# Exam generation probes (src/exam_probes.rs): real, costed examiner and judge
# calls over the decks in ALIX_EXAM_PROBE_DECKS (colon-separated paths of
# initialized decks with `exam:` files). A release-style gate, never CI.
exam-probes:
	cargo test --lib exam_probes -- --ignored --nocapture --test-threads=1

# Does the shape rule actually STEER the generator? A deterministic test can
# prove docs/include/deck-authoring-guide.md reached the prompt; only a real call proves a
# prompt that reads well does not steer badly. Costed and non-deterministic,
# so it is a release gate beside calibrate, never CI. The census tests write
# their decks under a folder named by SHAPE_CENSUS_ARM and refuse a folder
# that already holds a run.
shape-eval:
	SHAPE_CENSUS_ARM=$${SHAPE_CENSUS_ARM:-gate} cargo test --test shape_eval -- --ignored --nocapture --test-threads=1

# Run the binary, e.g. `make run ARGS="stats mydeck.md"`.
run:
	cargo run -- $(ARGS)

# Run the web frontend: the in-browser deck picker. WEB_PROFILE selects a
# named profile; empty means the default, e.g. `WEB_PROFILE=study make web`.
WEB_PROFILE_ARGS = $(if $(WEB_PROFILE),profile $(WEB_PROFILE),)
web:
	cargo run -- --port 7780 --local $(WEB_PROFILE_ARGS)

# `web` with per-request timings mirrored to stderr, the diagnostic net for
# {#server-subresource-stall}: when a page load hangs, the timing decides
# whether the stuck request ever left tiny_http's connection reader.
web-debug:
	cargo run -- --port 7780 --local --log http $(WEB_PROFILE_ARGS)

# The mobile siblings of `web`: run the alix mobile app (mobile/alix) on a
# phone or tablet emulator (booting that AVD first if needed; the script
# resolves AVDs by name, so both can run side by side), or as a native Linux
# desktop window (fastest loop: hot reload, no emulator). flutter compiles the
# embedded Rust core through cargokit either way. Needs the frb toolchain and,
# for the emulators, ANDROID_HOME (see docs/dev/frb-bridge-setup.md).
# PROFILE=1 adds --dart-define=ALIX_PROFILE=true: the picker prints one
# `alix-profile` line per listing call (docs/release-records/*workspace-open-timing*).
ALIX_COMMIT = $(shell c=$$(git rev-parse --short=12 HEAD 2>/dev/null) && { git diff --quiet HEAD || c=$$c-dirty; echo $$c; })
FLUTTER_DEFINES = $(if $(PROFILE),--dart-define=ALIX_PROFILE=true,) --dart-define=ALIX_COMMIT=$(ALIX_COMMIT)
phone:
	@ALIX_FLUTTER_ARGS="$(FLUTTER_DEFINES)" sh scripts/mobile-run.sh alix_phone
tablet:
	@ALIX_FLUTTER_ARGS="$(FLUTTER_DEFINES)" sh scripts/mobile-run.sh alix_tablet
desktop:
	cd mobile/alix && flutter run -d linux $(FLUTTER_DEFINES)

# Assert the frb toolchain-alignment invariants (codegen/Dart/Rust version
# pins, the two template patches, the NDK the build uses) and fail on drift.
# Cheap and local; the mobile CI runs it before building.
frb-check:
	@sh scripts/frb-check.sh

# One-way copy of a host decks folder into the running emulator's alix app
# (dev-only, debug build). Restart the app to re-list. Progress made on the
# emulator never syncs back.
push-decks:
	@sh scripts/push-decks.sh $(DIR)

# The mobile test suite against the REAL embedded core, no emulator: builds
# the bridge dylib (frb's test loader reads rust/target/release/), runs the
# Dart unit + widget tests, then the full-app integration test in a Linux
# window. Time is injected through the bridge, so nothing sleeps. The
# on-Android tier of the same suite is the weekly mobile-drift workflow's
# to grow.
mobile-test:
	cargo build --release --manifest-path mobile/alix/rust/Cargo.toml
	cargo build
	cd mobile/alix && TZ=UTC flutter test
	cd mobile/alix && for f in integration_test/*_test.dart; do TZ=UTC flutter test "$$f" -d linux || exit 1; done

# The Dart unit/widget half of mobile-test alone: host dylib + `flutter test
# test/`, no emulator and no integration window. Part of preflight, so a
# mobile-visible lib change cannot pass the pre-push gate with a red Dart
# suite again (it did once: a stale line-number pin sat red on main unnoticed).
mobile-analyze:
	cd mobile/alix && flutter analyze --fatal-infos

mobile-unit:
	cargo build --release --manifest-path mobile/alix/rust/Cargo.toml
	cd mobile/alix && TZ=UTC flutter test test/

# One Dart test file on the host dylib, optionally one test by name, under
# the CI runner's UTC clock like mobile-unit:
# `make mobile-test-one TEST=test/sync_sheet_test.dart NAME='drain'`.
mobile-test-one:
	@test -n "$(TEST)" || { echo 'usage: make mobile-test-one TEST=test/<file>_test.dart [NAME=<pattern>]'; exit 2; }
	cargo build --release --manifest-path mobile/alix/rust/Cargo.toml
	cd mobile/alix && TZ=UTC flutter test --concurrency=1 $(TEST) $(if $(NAME),--name "$(NAME)",)

# The release APK (one arm64 artifact, matching the mobile-release workflow);
# debug-signed unless android/key.properties exists. Smoke-install this on a
# real phone before tagging mobile-vX.Y.Z (see RELEASING.md).
apk:
	cd mobile/alix && flutter build apk --release --target-platform android-arm64 $(FLUTTER_DEFINES)
	@echo "APK: mobile/alix/build/app/outputs/flutter-apk/app-release.apk"

# The arm64 Android App Bundle for Google Play. Play generates device-specific
# APKs from this upload; keep `make apk` for GitHub releases and phone smoke tests.
aab:
	cd mobile/alix && flutter build appbundle --release --target-platform android-arm64 $(FLUTTER_DEFINES)
	@echo "AAB: mobile/alix/build/app/outputs/bundle/release/app-release.aab"

# Serve the user manual (docs/book) with live reload and open it in the browser.
# Requires mdBook: `cargo install mdbook`.
book:
	mdbook serve docs/book --open

# Preview the presentation slides (site/slides.html) locally. Same server as
# `make site`, pointed at the slides URL.
slides:
	@echo "Slides -> http://localhost:8000/slides.html  (Ctrl-C to stop)"
	python3 -m http.server -b 127.0.0.1 -d site 8000

# Serve the alix.study landing page locally for a quick preview (static files from
# site/). Needs python3. The /book/ link only resolves on the deployed Pages
# site — use `make book` to preview the manual itself.
#
# The "What's new" page (whatsnew.html) and the landing-page teaser are
# generated from CHANGELOG.md at build time (scripts/site-changelog.py; see
# the pages workflow for the real deploy-time run), so a local preview needs
# a generated copy too. Rather than write into the tracked site/ directory,
# this copies it into gitignored _site/ first (the same scratch directory
# name and pattern the pages workflow uses) and serves that.
site: site-media-check
	@echo "Landing page -> http://localhost:8000  (Ctrl-C to stop)"
	rm -rf _site
	mkdir -p _site
	cp -r site/. _site/
	python3 scripts/site-changelog.py _site
	python3 -m http.server -b 127.0.0.1 -d _site 8000

# Install `alix` from this checkout.
install:
	cargo +$(RUST_TOOLCHAIN) install --locked --path .

# Remove build artifacts.
clean:
	cargo clean

# Remove spent subagent-driven-development scratch (task briefs/reports, review
# packages, the ledger) but keep the dir + its .gitignore. The artifacts are
# gitignored and recoverable from git log, so this is safe to run anytime — it's
# how an SDD run cleans up after its branch lands (see CLAUDE.md).
sdd-clean:
	@find .superpowers/sdd -mindepth 1 -maxdepth 1 ! -name .gitignore -exec rm -rf {} + 2>/dev/null; \
		echo "cleaned .superpowers/sdd/ (kept the dir + .gitignore)"

# Release heartbeat: report whether shipped work has piled up unreleased (entries
# under CHANGELOG's [Unreleased] + days since the last vX.Y.Z tag) and flag when a
# release looks due. Informational; run at the start of a session (see CLAUDE.md).
# The policy it backstops is in RELEASING.md.
heartbeat:
	@sh scripts/heartbeat.sh

# Probe all four backends end-to-end (real tiny request through each installed
# CLI). Needs each CLI installed and the maintainer's own logins configured.
check-backends:
	cargo run --quiet -- doctor --all-backends

# Triage mail forwarded from contact@alix.study (read-only IMAP; credentials
# in ~/.config/alix-mail/credentials, never in the repo). Maintainer-only.
check-mail:
	python3 scripts/check-mail.py

# Playwright end-to-end smoke suite for the alix web clients (e2e/): drives
# real `alix` servers (Chromium only) and asserts a click reaches the server —
# request, response, and screen, with zero uncaught page errors. Deliberately
# NOT part of `check` (needs Node + a browser download, and is slower) — run
# it deliberately, like `calibrate`. See e2e/README.md.
e2e:
	npm --prefix e2e ci
# `--with-deps` shells out to `sudo apt-get`, so on a host without apt-get it is
# a failed sudo auth, not a no-op, and three of those trip pam_faillock's lockout.
	if command -v apt-get >/dev/null 2>&1; then \
		npx --prefix e2e playwright install --with-deps chromium \
			|| npx --prefix e2e playwright install chromium; \
	else \
		npx --prefix e2e playwright install chromium; \
	fi
	npx --prefix e2e playwright test --config=e2e/playwright.config.ts

# Regenerate the landing-page carousel screenshots (site/img/shot-*.webp) from
# a fresh copy of ~/alix-demo and ~/alix-kids — never the originals directly
# (see e2e/shots/capture.cjs's own header). Makes real Claude calls (deck
# augmentation, the tutor, the exam): a few minutes, and needs the `claude`
# CLI logged in plus `cwebp` installed. Not part of `make e2e`/CI — run it
# deliberately, around a release, when the app's look has changed enough that
# the carousel is stale. `make shots ONLY=6` re-shoots one slide
# (comma-separated for several); ARGS="--fresh" forces a clean re-copy of the
# demo/kids dirs.
shots:
	@command -v cwebp >/dev/null 2>&1 || { echo "shots: cwebp required (apt install webp / brew install webp)"; exit 1; }
	npm --prefix e2e ci
	npx --prefix e2e playwright install chromium
	node e2e/shots/capture.cjs $(if $(ONLY),--only=$(ONLY)) $(ARGS)
	$(MAKE) site-media-check

# Keep generated landing-page media small enough that routine refreshes do not
# quietly turn Git history into an image archive.
site-media-check:
	@python3 scripts/check-site-media.py

# Every example deck has an image and every image belongs to one. This is
# COMPLETENESS, not freshness: proving an image still matches what alix
# renders needs a browser and cwebp, so that is `example-shots` and its diff.
example-media-check:
	@python3 scripts/check-example-media.py

# Re-photograph the example decks. Manual, like `shots`: needs a browser and
# cwebp. A clean `git diff` afterwards is what proves the images are current.
example-shots:
	@command -v cwebp >/dev/null 2>&1 || { echo "example-shots: cwebp required (apt install webp / brew install webp)"; exit 1; }
	npm --prefix e2e ci
	npx --prefix e2e playwright install chromium
	node e2e/shots/examples.cjs $(if $(ONLY),--only=$(ONLY))
	$(MAKE) example-media-check

# Download numbers: GitHub release assets + crates.io, in a terminal table.
# Read-only, no auth needed, stdlib python3. Run deliberately (network call),
# like heartbeat.
stats:
	@python3 scripts/stats.py

# Local, gitignored maintainer-only targets (e.g. wish-triage). The leading `-`
# makes this a silent no-op for anyone whose tree doesn't have the file.
-include docs/product/local.mk

parser-hostility-test:
	cargo test --lib parser::tests::one_authored_base_id_remains_legal_for_every_derived_or_inert_shape

locator-hostility-test:
	cargo test --lib locator::tests::

zip-receive-fault-test:
	cargo test --test cli receive_a_zip_folder_refuses_to_clobber_an_existing_dest -- --exact

store-fault-test:
	cargo test --lib store::tests::every_partial_aggregate_save_is_valid_and_retryable
