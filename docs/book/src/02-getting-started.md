# 2 · Getting started

## Install

`alix` is a single Rust binary. The shipped paths, no Rust toolchain
required for the first:

```sh
curl -sSf https://alix.study/install.sh | sh   # prebuilt release binary
cargo install alix                             # from crates.io (needs rustup.rs)
```

The installer first resolves one release tag, then fetches that release's
archive and SHA-256 record and verifies the archive before extracting it. To
pin the install to a particular release, use:

```sh
curl -sSf https://alix.study/install.sh | ALIX_VERSION=v0.9.0 sh
```

Verification uses `sha256sum` on Linux or `shasum -a 256` on macOS. The
installer stops if neither exists. `ALIX_INSTALL_UNVERIFIED=1` is an explicit
emergency override, but it disables the corruption and asset-mix-up check and
is not the recommended install path. Building from a checkout works too (`git
clone`, then `make install`).

`cargo install` and `make install` put `alix` in Cargo's bin directory. The
installer puts it in `~/.local/bin` (or `ALIX_BIN_DIR`) and, when that folder
is not on your `PATH`, prints the line that adds it. Check it:

```sh
alix --help
```

The flashcard **core** (reviewing, scheduling, every answer mode, browse, and the
web app) runs with nothing else installed: no accounts, no network. The **AI
features** (deck generation, the exam, traces, workspace generation, and the
in-session tutor) shell out to a supported model CLI, [Claude Code](https://www.anthropic.com/claude-code)
by default; the Gemini, Codex, and Copilot CLIs are also supported. Install at
least one and authenticate with it. See
[chapter 16](16-configuration.md#backends) for how to switch backends. You can use
the entire core without ever touching the AI layer.

## Your first deck

On a first run (no decks directory yet), `alix` creates it, empty. The web
app's **Tutorial** (in the ☰ menu on the deck picker, and as a button when the
picker finds no decks) opens a short tutorial: nine cards, walked one at a
time, each teaching one thing by having you do it, from grading an answer to
showing a cited source. The tutorial is never listed among your decks and
never copied into your decks directory; it and its progress live in a folder
of their own (see [The tutorial](15-the-web-app.md#the-tutorial)), and
opening it again continues where you stopped.

A deck is a plain `.md` file. A card is a `##` line (the question) with its answer
on the plain lines beneath it:

```
## What does SRS stand for?
Spaced repetition system.
> [!NOTE]
> It schedules each card just before you'd forget it.

## Which scheduler does alix use?
FSRS, which predicts when you're about to forget each card.
```

Save it as `srs.md` in your decks directory (`~/decks` by default). A
blockquote whose first line is an alert badge (`> [!NOTE]`) is a **note**,
shown after you answer; any other blockquote is a quotation that belongs to
the answer. Initialize a file you wrote by hand once:

```sh
alix deck init ~/decks/srs.md
```

Initialization assigns the stable deck and card IDs that preserve review
history. It also tells alix that this Markdown file is a deck; other `.md`
documents in the same folder remain ordinary files.

## Review it

```sh
alix
```

`alix` serves the web app and prints its URL; open that in your browser, pick
`srs.md` there and **Learn** it.
A card you have never seen is introduced first: you reveal it and press
**Seen**, ungraded, and its first quiz comes after a settle gap (5 minutes by
default).
From then on the question shows in the browser; you recall the answer, press a
key to reveal it, then grade yourself: pick **Missed it**, **Partly** (got the
gist but stumbled), or **Got it**, and **Next** stores the grade. Your grade moves the card along its schedule, so cards
you know come back rarely and cards you miss come back soon. That self-graded
reveal is **flip mode**, the default; later chapters cover the modes that make you
*type* the answer, pick from choices, or reveal it line by line.

When nothing is due, there's nothing to review; come back when cards mature.

## The deck picker

The page `alix` serves is the **picker**, over your decks directory (`~/decks` by
default; change it with `decks_dir` in the config). It groups your decks into
Workspaces, Decks, and Folders and is driven by Vim-style keys (`j`/`k` to move,
`Enter` to open, `/` to filter by name). Every review starts here; there's no
direct deck launch. This is what the desktop launcher opens. Focus a deck and
press **Browse** to read through its cards with no grading or scheduling.

## The everyday commands

```sh
alix stats ~/decks/srs.md     # a progress overview
alix list ~/decks/srs.md      # every card with its per-depth schedule and due time
alix doctor ~/decks/srs.md    # lint the deck (syntax errors, duplicate cards)
alix reset ~/decks/srs.md     # clear stored progress (also --card / --all)
```

The deck is named by its path, here the file saved in `~/decks` above.

A session is one deck; review them one at a time. From here the book goes deep:
the next chapter is the [deck format](03-the-deck-format.md) in full, then
[reveal & session depths](04-review-modes.md) and scheduling.
