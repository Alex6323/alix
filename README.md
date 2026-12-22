# `alix`

[![CI](https://github.com/Alex6323/alix/actions/workflows/ci.yml/badge.svg)](https://github.com/Alex6323/alix/actions/workflows/ci.yml)
[![codecov](https://codecov.io/gh/Alex6323/alix/branch/main/graph/badge.svg)](https://codecov.io/gh/Alex6323/alix)
[![crates.io](https://img.shields.io/crates/v/alix)](https://crates.io/crates/alix)
[![docs.rs](https://img.shields.io/docsrs/alix)](https://docs.rs/alix)
[![License: MIT OR Apache-2.0](https://img.shields.io/crates/l/alix)](https://crates.io/crates/alix)

> **Early WIP.** Deck and persisted-state formats still change before 1.0,
> without runtime compatibility paths. Expect resets between commits and keep
> an independent backup for study history you care about.

`alix` is a plain-text spaced-repetition learning tool that turns your own
material into decks you study, then has you prove you actually grasped it, not
just memorized it. It uses AI only where that helps: generating decks from a
source you bring (an article, a paper, a codebase), a tutor on any card, and an
exam that grades your written answers against that source. Reviewing runs fully
offline; you work through several **degrees of depth**, from recognizing an
answer to reconstructing it from memory, and only passing that exam marks a deck
as understood.

![A revealed card in the alix web app: a formula, its explanation and a note, with the three grades below](https://alix.study/img/readme-web-card.webp)

<p align="center">
  <img src="https://alix.study/img/readme-phone-question.webp" alt="A card with a picture in the Alix phone app, before the answer is revealed" width="300">
  <img src="https://alix.study/img/readme-phone-launch.webp" alt="A deck's launch sheet in the Alix phone app: Recognize, Recall, Reconstruct and Walk" width="300">
</p>

**Manual → [alix.study/book](https://alix.study/book/)  ·  Slides → [alix.study/slides.html](https://alix.study/slides.html)  ·  Site → [alix.study](https://alix.study)**

**Feedback → bugs via the [issue form](https://github.com/Alex6323/alix/issues/new/choose), security reports via [`SECURITY.md`](SECURITY.md), ideas at [contact@alix.study](mailto:contact@alix.study)**

## Install

```sh
cargo install alix
# or a prebuilt binary:
curl -sSf https://alix.study/install.sh | sh
```

The prebuilt installer resolves one release tag, downloads that release's
archive and SHA-256 record, and verifies the archive before extracting it.
Pin a particular release with
`curl -sSf https://alix.study/install.sh | ALIX_VERSION=v0.9.0 sh`.

The core needs nothing else. The AI features (the `generate` subcommands, `deck
augment`, the
exam, and the tutor) shell out to a model CLI you
install and log in to yourself: [Claude Code](https://www.anthropic.com/claude-code)
by default, or Gemini, Codex, or Copilot via `[ask] backend`. Each backend gets
read-only tools only, and `alix` stores no API keys. See
[Getting started](docs/book/src/02-getting-started.md) and
[Configuration](docs/book/src/16-configuration.md).

## Quick start

```sh
# make decks and workspaces from your own material
alix deck generate <url-or-file>       # -> one deck, in your decks root
alix workspace generate <repo> --goal "how X works"   # -> a workspace, in your decks root

# then study, always in the web app (pick a deck or workspace, then a depth)
alix
```

alix keeps your decks in one folder, the decks root, owned by a named
profile. Bare `alix`, or the first command run without a path, asks in the terminal where
that folder should be (Enter accepts `~/decks`) and creates the profile
`main` for it; without a terminal it asks nothing and fails, naming
`alix profile add`. The source you generate from can be anywhere. `alix`
then serves that profile and prints an address to open in a browser, on this
computer or on another device on your network; `alix --local` keeps it to
this machine. It keeps running in that terminal until Ctrl-C, so run further
commands in a second terminal. More:
[configuration](docs/book/src/16-configuration.md).

## A deck is a text file

```text
## What does a String own?
A `Vec<u8>`, its bytes on the heap.
> [!NOTE]
> Capacity can exceed its length.

## Fill in the blank
let mut x = 0;
<!-- blank: span hidden="mut" -->
```

The front is the `## ` line; the plain lines below are the answer. A `> [!NOTE]`
line opens a note shown after you answer (a blockquote without one of GitHub's
five alert badges is a quotation, and belongs to the answer), and a `<!-- -->`
directive on a card tunes it
(here the `blank:` directive hides `mut` in the line directly above it, making
the card a fill-in-the-blank with no answer lines). Save a hand-written deck inside your decks root (a file elsewhere can
only be linted, with `alix doctor <file>`) and run `alix deck init <file>` once on it: it mints the
stable deck and card ids that make the file appear in the picker and carry
review history. Full format and every directive:
[the deck format](docs/book/src/03-the-deck-format.md),
[directives](docs/book/src/07-directives.md).

Math stays editable LaTeX in the deck: write `$a^2 + b^2 = c^2$` inline, or put
`$$\int_0^1 x\,dx = \frac{1}{2}$$` on a whole line for a centered equation.
The web and mobile review clients render the same self-contained formula, while
grading and card identity keep using the source text.

## Commands

| Command | What it does |
|---|---|
| `alix` | Serve the default profile's web app (open the printed URL) to pick a deck or workspace |
| `alix profile add\|list\|default\|remove` · `alix profile <name>` | Manage profiles (a decks root, port, and kids/adult frontend each) · serve one |
| `alix deck generate <source>` | Draft one deck from a page, a file, or a folder (`--trace` for a trace) |
| `alix workspace generate <dir>` | Explore a folder for a learning plan and build a workspace |
| `alix deck init <deck>` | Initialize a hand-written deck once (mints its stable ids) |
| `alix deck guide` | Print the deck-authoring guide to hand to another AI |
| `alix deck augment <deck> --target …` | Add distractors, notes, or key points |
| `alix deck source add\|list\|… <deck>` | Freeze local text files as a workspace deck's exam material, bound to topics |
| `alix deck copy\|move <deck> <workspace>` | Transfer one deck and its owned files between workspaces |
| `alix deck remove <deck>` | Delete a deck and everything that is its alone (cannot be undone) |
| `alix deck restore <deck>` | Swap a deck with its `.bak` backups, undoing the last overwrite |
| `alix workspace init <dir>` | Scaffold an empty workspace to grow into |
| `alix workspace augment <dir> --target …` | Warm every deck in a workspace at once (plus the workspace `icon`) |
| `alix workspace update <dir>` | Stage a source-aware card update; inspect it, then `--apply` |
| `alix workspace deadline <dir> [<date>\|clear]` | Show, set, or clear a workspace's "ready by" date |
| `alix deck import <file.tsv>` | Import an Anki TSV export (`--workspace` places it) |
| `alix stats <path>` · `alix list <path>` | Progress · schedules (deck, folder, or workspace) |
| `alix reset <path>` | Clear stored progress (deck, folder, or workspace) |
| `alix share <path>` · `alix receive <code>` | Send/get decks over [magic-wormhole](https://magic-wormhole.readthedocs.io) |
| `alix bug-report [--out <dir>] [--include-deck <path>]` | Write a private diagnostics archive for you to review and attach |
| `alix config` | Show a profile's settings (`--init` writes a starter shared settings file) |
| `alix doctor [path]` | Check the setup, or lint a deck; `--backends` probes the AI |

Every flag and option: [command reference](docs/book/src/17-command-reference.md).

## What's inside

Each links to its chapter in the manual:

- **Reveal methods and session depths** (Recognize / Recall / Reconstruct),
  picked per session. → [Reveal & session depths](docs/book/src/04-review-modes.md)
- **Image occlusion and stored text blanks**: mask a region of a picture or a
  span of text from a directive comment and be asked what's under it.
  → [Cloze, direction & images](docs/book/src/06-cloze-direction-images.md)
- **Mermaid diagrams, rendered and maskable**: a ```` ```mermaid ```` fence
  freezes into an image at deck init (via the optional sekien renderer), and
  a span over a label masks it on the rendered diagram.
  → [Mermaid diagrams](docs/book/src/06-cloze-direction-images.md)
- **FSRS scheduling**, with card retirement and per-deck completion states.
  → [Scheduling](docs/book/src/05-scheduling.md)
- **A tutor** you can ask "why is that the answer?" without leaving review.
  → [The tutor](docs/book/src/10-tutor.md)
- **Deck generation and augmentation** from a URL or a local source (distractors,
  notes, key points). → [Generating decks](docs/book/src/11-generating-decks.md)
- **An AI exam** that grades open questions against the frozen sources bound to each
  topic, and gates unlocks.
  → [The AI exam](docs/book/src/12-the-ai-exam.md)
- **Traces**: predict-and-verify traces along one path through real source.
  → [Trace decks](docs/book/src/13-trace-decks.md)
- **Workspaces and generated curricula**: group decks with shared settings, or
  turn a source (including a repo) into an ordered workspace of decks and traces.
  → [Workspaces](docs/book/src/08-workspaces.md), [Explore](docs/book/src/14-explore.md)
- **A local web app** for review and the exam, LAN-shareable, no accounts or
  database. → [The web app](docs/book/src/15-the-web-app.md)
- **Self-contained, portable decks.** Decks, frozen assets, and generated
  augmentation travel together. Progress lives in `.alix/` beside the decks, so
  a cloud drive or Syncthing folder carries it; no accounts.
  → [Configuration](docs/book/src/16-configuration.md)
- **A personal deadline on a workspace**, with scheduling that leans toward it
  and a readiness readout. → [Workspaces](docs/book/src/08-workspaces.md)
- **A paired phone** can borrow your desktop's AI for the tutor and the exam,
  over your LAN. → [Pairing a device](docs/book/src/19-pairing.md)

## Development

```sh
make check   # clippy + tests, the gate before a change is done
make fmt     # format (nightly rustfmt, not plain cargo fmt)
make web     # run the web frontend
```

Building a client? The web JSON API is a documented contract:
[docs/API.md](docs/API.md). See [CONTRIBUTING.md](CONTRIBUTING.md).

## Support

alix is free and open source. Telling someone who studies is the best
support; if you want to support the project financially, you can do so
[here](https://github.com/sponsors/Alex6323).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or
  <http://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or
  <http://opensource.org/licenses/MIT>)

at your option.

Bundled third-party assets (fonts) are separately licensed; see
[NOTICE](NOTICE).

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.
