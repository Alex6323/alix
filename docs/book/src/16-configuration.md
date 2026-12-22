# 16 · Configuration

`alix` keeps its settings in plain TOML files in the platform's config
directory (on Linux `~/.config/alix/`): one file per **profile**, and one
optional file for the settings every profile shares. This chapter explains
profiles first, since every other setting belongs to one, then each group of
settings: key bindings, review pacing, the AI features, and storage.

## Profiles and the decks root

A **profile** is a named alix setup: one folder of decks, the port its server
listens on, and whether that server shows the adult or the kids frontend.
Every server alix starts is a profile, and every command that works on a deck
runs with the settings of the profile the deck belongs to. One profile is
enough for one person. Further profiles give, say, each member of a household
their own decks, port, and progress.

The folder a profile owns is its **decks root**. The profile's workspaces and
loose decks sit below it, and the picker lists what it finds there. A deck has
to live inside some profile's decks root to be reviewed, generated into,
shared, or reported on. The decks roots of two profiles must be separate: one
may not equal, contain, or sit inside another. A decks root is never itself a
workspace: `alix profile add` and the first-run question refuse a folder that
holds an `alix.toml`, a profile whose root has become one does not load, and
`alix workspace init` and `alix workspace generate --into` refuse the decks
root as their target. To give a profile one workspace, make the folder above
it the decks root.

A profile is the file `profiles/<name>.toml` in the config directory:

```toml
# ~/.config/alix/profiles/main.toml
decks_root = "~/decks"

[serve]
port = 7777
audience = "adult"   # or "kids": which frontend `/` serves, and the tutor's voice (see 15 · The web app)
token = "..."        # pairing token required on /api/*; 16+ characters
```

`decks_root` is required and must be an absolute path. A leading `~` or `~/`
stands for your home folder; `~name/` for another user's home is not
supported, and a path containing `..` is refused. `[serve]` is optional: without `port` the server listens on 7777,
without `audience` it serves the adult frontend, and without `token` a launch
that is reachable from the network mints a fresh token at every start (see
[Pairing a device](19-pairing.md)). You rarely write this file by hand:
[`alix profile add`](17-command-reference.md#profiles) creates it, token
included. A profile name cannot be empty, contain `/`, `\`, `.`, or `:`, or be
one of `add`, `list`, `rename`, `remove`, and `default`.

One profile is the **default**: the one bare `alix` serves and the one a
command falls back to when nothing else selects a profile. The first profile
created becomes the default; `alix profile default <name>` changes it.

## The two settings files

Settings come from two files, layered:

- The **shared file**, `config.toml` in the config directory, holds what every
  profile has in common: the key bindings and the `[review]`, `[ask]`,
  `[generate]`, `[exam]`, `[trace]`, `[ai]`, and `[log]` sections described
  below. It is optional. `alix config --init` writes one with every option
  commented out at its default. It may not hold `decks_root` or `[serve]`:
  those belong to one profile, and a shared file that sets either fails to
  load.
- A **profile file** holds `decks_root`, optionally `[serve]`, and any of the
  shared file's sections, with only the settings that differ for this
  profile.

Where both files set the same key, the profile file wins, key by key. A list
in the profile file replaces the whole list from the shared file; the two are
not joined. With this shared file:

```toml
# ~/.config/alix/config.toml
[ask]
backend = "claude"
allowed_tools = ["Read", "Grep"]
```

and this profile file:

```toml
# ~/.config/alix/profiles/rust.toml
decks_root = "~/decks-rust"

[ask]
allowed_tools = ["Read"]
```

the profile `rust` runs with the backend `claude` (from the shared file),
`allowed_tools = ["Read"]` (the profile's list, replacing the shared one), and
the port 7777 (the built-in default, since neither file sets one).

The full order, strongest first: a workspace's `alix.local.toml` (for
`[review]` and `[exam] effort`, see [Workspaces](08-workspaces.md)), the
profile file, the shared file, the built-in defaults.

Each file is checked on its own first, so an error names the file that holds
the bad value. An error that only the two files together produce (two actions
bound to one key across them) names both. An unknown key in either file is an
error, never ignored.

`alix config` prints the selected profile's name, the files it read, its decks
root, and the effective review and browse key bindings and `[ask]` and
`[generate]` settings. It does not say which file set a value. It shows the
default profile unless `--profile <name>` names another.

## How a command finds its profile

Starting a server names its profile directly: bare `alix` is the default
profile, `alix profile <name>` is that one. Every other command picks its
profile like this:

The rule turns on **the path a command works on**: the deck, folder, or
workspace it changes or reports on. That is different from a file a command
only reads: the source `deck generate` or `workspace generate` reads, a TSV
file to import, a `.zip` to receive, a deck attached with
`bug-report --include-deck`. Files that are only read may lie anywhere and
select no profile.

1. **A command run with a path to work on** uses the profile whose decks
   root contains that path. Symbolic links are resolved on both sides before
   comparing. A path inside no decks root is refused, with a message saying
   it is not inside any profile's decks root; the default profile is not
   used in its place, and `--profile` does not change that. The message
   names the two ways out: create a profile over the path's folder with
   `alix profile add`, or move the file into a decks root that exists
   (`alix profile list` shows them). The refusal is the same on a machine
   with no profile yet, where only the first way is offered.
2. **A command run without one** uses `--profile <name>` when given, else
   the default profile.
3. With profiles but no default set, a command at step 2 without
   `--profile` fails and names `alix profile default <name>`.

`--profile` exists on the commands that can run without a path to work on:
`reset` (with `--all`, or `--orphans` alone), `doctor` (with no argument),
`deck generate` and `workspace generate` (without `--into`; the result then
lands in the profile's decks root), `deck import` and `receive` (without
`--workspace`, likewise), `deck source` (see below), `bug-report`, and
`config`. When such a command is given a path to work on as well, the path
decides, and naming a profile other than its owner is refused.

Two commands take the current folder as the path they work on:

- `alix deck generate --trace` without `--into` writes into the current
  folder, so that folder must lie inside a decks root.
- `alix deck source` given a deck id in place of a deck file uses the profile
  that owns the current folder. When no profile owns it, step 2 applies.
  Given a deck file, the file is the path, as in step 1.

One command is exempt: `alix doctor <deck file>` lints a deck file wherever
it lies, with every flag. For a file no profile owns it uses the built-in
default settings, or those of `--profile <name>`. So a deck kept outside
every decks root (in a code repository, in a download folder) can be linted
and can serve as an input, and nothing else, until it is moved into a decks
root or a profile is added over its folder.

`alix deck guide`, `alix deck import --print`, and `alix config --init` use no
profile at all.

## The first run

alix creates no profile on its own and assumes no folder. While no profile
exists, bare `alix` and every command run without a path to work on ask one
question in the terminal: the decks root, offering `decks` in your home folder
(`~/decks`) as the answer on Enter. alix then creates the profile `main` over
that folder, exactly as `alix profile add main --decks-root <answer>` would
(the folder is created if missing, and `main` becomes the default), prints
a line naming the new profile and its folder, and carries on with the
command.

Without a terminal on both standard input and standard error (a script, a
pipe) nothing is asked: the command fails and names `alix profile add`.
`alix profile <name>` asks nothing either, and fails because no such profile
exists. `alix doctor <deck file>` needs no profile and creates none.

A command run with a path to work on asks nothing and creates no profile:
with no profile on the machine its path lies in no decks root, so it is
refused as rule 1 above says.

## Key bindings

All keybindings live under `[keys]`, one subtable per surface: `[keys.review]`
(the review screen), `[keys.picker]` (the deck picker), and `[keys.browse]`
(the browse overlay). Every action takes a list of keys (the first is shown in the
footer). To grade self-graded cards with `j`/`k`/`l`:

```toml
[keys.review]
failed = ["j"]
partly = ["k"]
passed = ["l"]
```

Keys are a single character (`"j"`), a special name (`"space"`, `"enter"`, `"tab"`,
`"esc"`, `"backspace"`), or either with a `ctrl-` prefix (`"ctrl-s"`). An
empty list (`make_note = []`) leaves an action without a key; its button still
works. The rebindable `[keys.review]` actions are `failed`, `partly`, `passed`,
`reveal`, `submit` (default `enter`, submits a typed answer, a line, or a multiple-choice selection; an answer typed into several fields submits on Shift+Enter instead, and Enter moves to the next field), `skip`
(no default key), `remove` (no default key, deletes the card from the deck file),
`ask` (default `a`), `context` (default `c`, open the card's topic drawer), `hint`
(default `i`, show the card's next hint while you answer), `continue`
(default `space`/`enter`, moves on from an answered card or after a pick in a walk, and is the key of **Next** once a grade is picked),
`restart` (default `r`), `quit` (default `esc`, leaves the session, the walk, or
the trace), `up`/`down` (defaults `k`/`j`) to move within a multiple-choice or
key-point list (the arrow keys always work too), and the tutor's distill
actions `make_note` (default `ctrl-s`) and `make_card` (default `ctrl-d`). Each
button shows the first key bound to its action, and no key hint when the action
has none. While you're typing an answer
(a reconstruct check), plain-character bindings are ignored so they can't
shadow your input: use `ctrl-`/special keys for `skip` and `quit` there.

Two bindings fail at load with an error naming the key. `submit` may not be a
plain character (a letter, digit, symbol, or `space`), since an answer field
would type it as text. And two actions may not share a key when both are live
at the same moment of a review: `skip` and `reveal` both act on an unanswered
question, so binding both to `s` is rejected. Actions that are never live
together may share a key, which is how `reveal` (before the answer) and
`continue` (after it) both default to `space`/`enter`. The same rule covers the
three `[keys.browse]` actions, which are all live together.

No default claims a shortcut the browser or the system reserves (`ctrl-n`,
`ctrl-t`, `ctrl-w`, `ctrl-c`, `ctrl-v`); binding one yourself may not reach
alix.

The picker's navigation is `[keys.picker]` (`up`, `down`, `open`, `back`,
`filter`, plus `depth` to open the depth menu,
`recognize`/`recall`/`reconstruct` to pick within it, and `cram`,
`confidence` and `skip_introduction` to toggle its tick-boxes, defaults `v`,
`1`/`2`/`3`, `c`, `f`, and `s`), and the browse overlay has its own
`[keys.browse]` bindings. The server log is tuned in `[log]`:

```toml
[keys.browse]
next = ["l", "n", "space"]
prev = ["h", "p"]
quit = ["q", "esc"]   # Backspace always leaves too

[log]
max_bytes = 5242880   # cap for each of the current and rolled files
verbose = false       # also record verbose targets such as HTTP timings
```

(Jump-to-first/last stays fixed at `g`/`G`, and the arrow keys always move.)

The server log is always on. `[log] max_bytes` bounds each of its two files and
must be positive. Card selection and content-free panic, AI, parser, and HTTP
failure records are written by default. `[log] verbose = true` adds HTTP
timings. For live debugging, the launch flag `--log http,select`
([command reference](17-command-reference.md#reviewing)) also
mirrors the named targets to stderr and enables verbose file records for that
run. It does not add card content, deck names, or request paths. Each profile's
server writes its own log file.

## Review pacing

The `[review]` section tunes the FSRS scheduler shared by all three review
depths:

```toml
[review]
retention = 0.9          # FSRS target recall probability (0.70–0.99); higher = shorter intervals
recognize_retention = 0.85  # same, for the Recognize depth alone; recognition decays slower
retire_after = "1y"      # a graduated card rests at this positive Recall interval ("2w", "6m", "30d", or "never")
introduction_cooldown = "5m"  # settle gap before a new card's first quiz ("90s", "10m", "1h"; "0" = none)
short_term = true        # FSRS's same-day learning steps; false graduates a card on its first pass
max_session = 10         # cards a single sitting serves (default 10)
new_cards_percent = 30   # new-card share of max_session; the rest are due cards (default 30)
```

`retention` is the recall probability FSRS schedules for; `recognize_retention`
is the same knob for the Recognize depth alone, laxer by default (0.85) because
recognition holds far longer than production. `retire_after` is the positive
Recall interval at which a graduated card retires (rests until `alix reset`);
`"never"` keeps it in rotation forever.
`introduction_cooldown` is the settle gap between seeing a new card and its first
graded quiz, and the same floor keeps *any* just-seen card (a miss, a wrong
pick) from returning immediately, so one knob paces both. A bare number is
minutes; `"0"` disables the gap. `short_term` switches FSRS's same-day learning
steps; off, one correct recall graduates a card (see
[Scheduling](05-scheduling.md#fsrs)).

`max_session` is how many cards one sitting serves; `new_cards_percent` is the
new-card slice of that cap (so at the defaults, three new and seven due out of
ten). Whichever pool comes up short, the other fills the cap, so a fresh deck
serves ten new and a deck with nothing new serves ten due; a big backlog just
slows introductions proportionally. A workspace can override any of these keys
for its own decks in an `alix.local.toml` (see [Workspaces](08-workspaces.md)).
The precedence for the cap is `--session N` on the launch > `max_session` > the
built-in 10; `new_cards_percent` has no launch flag.

### Ready by a deadline

Two more `[review]` keys exist only in a workspace's `alix.local.toml`, never
in the shared file or a profile file (which reject both outright):

```toml
[review]
deadline = "2026-09-01"   # a personal "ready by" date; the day itself counts
deadline_ramp = "14d"     # how early the pre-deadline ramp starts ("2w"; "0" = cap only)
```

`deadline` is an ISO date (`YYYY-MM-DD`). `deadline_ramp` takes a bare number
of days, `"<n>d"`, or `"<n>w"`; `"0"` caps intervals at the days left without
ramping retention early. Inside the window the target retention climbs
linearly toward a fixed **0.95** by the deadline day (deliberately not a
config key); see [Scheduling](05-scheduling.md) for the full mechanics.

These keys are **workspace-only**: they take effect only in a directory with
an `alix.toml`. In a plain decks folder, or on a loose deck, they parse but do
nothing (no ramp, no picker readout, no doctor warning). `alix workspace
deadline` refuses a non-workspace directory and points at `alix workspace
init`.

The picker's ready percent counts a deadline's member decks as ready once
their exam has passed, or finished when they have no exam grounding. Passing
itself rests on the [AI exam](12-the-ai-exam.md)'s sampled questions, not a
check of every card. Treat ready% as evidence toward readiness, not proof of it.

How deeply you drill is never configuration: it's the **session depth** you
pick per review (the picker's Depth… menu). See
[Reveal & session depths](04-review-modes.md). The old `[review] depth` config
key (and the per-deck `[review.deck."<file>"]` override), a *dial* that fixed
the drilling depth from config, is gone, not renamed; a config that still
sets either now fails to load.

## Backends

By default all AI calls go through the [Claude Code](https://www.anthropic.com/claude-code)
CLI. You can switch to one of the other supported CLIs with `backend` in `[ask]`:

```toml
[ask]
backend = "claude"   # default, Claude Code CLI
# backend = "gemini"  # Google Gemini CLI
# backend = "codex"   # OpenAI Codex CLI
# backend = "copilot" # GitHub Copilot CLI
```

Auth is each CLI's own login: alix stores no API keys. Install whichever CLI
you want to use and run its login command once.

Each backend is granted **read-only tools only** (file reading; web fetch where
the backend supports it). Codex runs under a network-blocking sandbox rather
than a tool allowlist, so it can read local source files but can't fetch URLs:
a `generate` subcommand over a URL will refuse and tell you to use a local
file instead, or switch backends.

Run `alix doctor --backends` to send a quick test request to the configured
backend and confirm it's installed, signed in, and responding. `--all-backends`
probes all four.

The multi-turn tutor works on every backend: Claude uses its native session
flags (`--session-id` / `--resume`) for efficient continuation; other backends
re-inline the accumulated Q&A transcript into each follow-up so the context
carries over (the prompt grows with the conversation rather than being resumed
efficiently).

## The AI sections

Each AI feature has its own section, all reusing the `[ask]` command and permission
settings:

- **`[ask]`**: the tutor: `command` (how to invoke the CLI), `backend`,
  `permission_mode`, the tool allowlist, a `model` override, `timeout_secs`,
  an `effort`, `source_access` (local source grounding; a workspace manifest
  may override it, see [the tutor](10-tutor.md)), and `preflight_threshold`
  (warn and confirm before spending a large model call on a local source tree
  bigger than this many bytes; `0` proceeds silently).
- **`[generate]`**: `alix deck generate`'s drafting: `model`, the absolute
  `timeout_secs` (3600), and `idle_timeout_secs` (300, or `0` to disable).
  The latter is a resetting inactivity limit for structured-event backends and
  a nonrenewing absolute fallback for unstructured backends. Other controls are
  `max_cards` (100, a soft ceiling: exceeding warns, never truncates), default `language` and `audience`, `card_style` (`mixed`,
  `plain`, `cloze`, or `authored-choices`), `extra`, a `prompt` override, and
  `review`. Per-run flags override the language, audience, and style defaults.
  The terminal shows calm live progress, but partial generated cards remain
  hidden until the result passes validation.
- **`[exam]`**: the AI exam: `model`, `effort` (unset: `[ask] effort`;
  a workspace's `alix.local.toml` may set its own), `timeout_secs` (3600),
  `pass_threshold` (1.0), `strictness` (`balanced`), and `extra`.
- **`[trace]`**: the `deck generate --trace` and `workspace generate` planning
  passes: `model` defaults to
  unset, which resolves to the backend's strong model where it defines one
  (Claude: `opus`), and `effort` defaults to `"high"` (the build is
  correctness-critical and amortized); also `timeout_secs` and `extra`
  (extra guidance appended to the build prompt).
- **`[ai]`**: [`alix deck augment`](15-the-web-app.md#augmenting-a-deck-from-the-picker)'s
  generation targets: a `model` override, `distractor_count` (3),
  `variant_count` (4), `keypoint_count` (5), and `timeout_secs` (300, sized
  for a whole-deck batch).

## The decks root and storage

A profile's `decks_root` names the folder its decks live below. alix keeps
no state elsewhere for a deck: shareable material and private user files sit
at the deck's **content root**, one document per initialized deck. For a deck
in a workspace the content root is the workspace root (see
[Workspaces](08-workspaces.md#its-own-files)); for a loose deck it is the
folder that holds the deck file. For a loose deck directly in the decks
root:

```text
<decks root>/
├── <deck>.md
├── augment/deck-<token>.json
└── .alix/
    ├── progress/deck-<token>.json
    ├── recent.json
    └── sync.toml
```

`.alix/progress/` is private, indispensable learning state: schedules, review
history, exam state, and the last writer. `augment/` is
regenerable, shareable material: generated choices, notes, key points,
variants, and topologies. It stays beside the deck so sharing the deck can
carry its generated study material without carrying personal history. The
stable deck id (`deck-<token>`), not the Markdown filename, selects both
documents, so renaming a deck keeps their ownership stable.

`.alix/sync.toml` holds the decks root's paired-sync identity. Alix mints
its `root_id` the first time that folder is served and preserves it on later
starts and moves. The folder must be writable for that, or the launch fails. Copying the whole folder deliberately copies that identity.
If the copy is meant to become an independent library, delete only the copy's
`.alix/sync.toml` before serving it; the first serve then mints a new identity.
Do not delete the file from an existing paired library merely to fix a phone:
the root check exists to stop progress from landing in a different library.

`decks_root` chooses what a profile's server lists; it does not gather
progress at the root. Progress sits in `.alix/` at the workspace root for a
deck in a workspace, else beside the deck. The server,
`stats`, `list`, and `reset` therefore resolve the same colocated
`.alix/` documents. Shareable `augment/` and `assets/` stay beside the decks.

A running server keeps the decks root it started with. After editing a
profile's `decks_root`, restart that profile's server.

Each document carries its owner ID, format version, and revision. Saves write a
sibling `.json.tmp` and atomically rename it into place. A process that can see
that its loaded revision is stale refuses to overwrite the newer document.
If the replacement commits but the final directory flush fails, Alix reports
the failure while retaining the committed revision in memory, so a later save
can retry instead of remaining stale forever.
This protects local overlapping writers; it cannot turn disconnected folder
synchronization into a transaction.

Alix is pre-1.0 and reads only the current version-1 per-deck documents. A
persisted-state format break is handled before installing that build: back up
the affected files, perform any one-time conversion outside production Alix, and
verify the result with `alix doctor <folder>`. Production does not contain
runtime compatibility branches or converters for superseded pre-1.0 layouts.

### Backing up

Everything Alix stores is plain files in one folder, so a backup is a copy of
that folder. Use whatever you already use for folders: a cloud drive, `git`,
`rsync`, Time Machine, or `cp -r`. Alix manages no backup archives or
generations of its own: a general backup could only reproduce what those tools
already do, losslessly, over the same plain files. What it does keep is one
`.bak` safety net per overwrite: [`alix deck
restore`](17-command-reference.md) swaps a deck (file, review history,
augmentations) with the backups the last overwrite left behind. Keep an
independent copy of any study history you care about.

What Alix does guarantee is that its **own** writes cannot corrupt your files.
Every state, deck, and manifest write goes to a sibling temporary file that is
flushed to disk, atomically renamed over the target, and (on Linux and macOS)
has its directory entry flushed. An interrupted save leaves the previous file
intact, never a half-written one; a kill-point fault-injection suite checks that
at every filesystem operation, including partial multi-document saves and the
deck/progress promotion boundary. Surviving a hard power loss additionally
relies on flushing before the rename, which the code does but a test cannot
simulate. That protects
against Alix; your own folder backup protects against disk failure and
accidental deletion.

### Multi-device via your cloud drive

A profile's decks, augmentation, assets, and progress all live below one
folder, its decks root. Put that folder in a cloud drive you already use (Dropbox, iCloud,
OneDrive, Syncthing) and it follows you across devices. Alix stays unaware that
the folder is synced and uploads nothing itself.

To share only the workspace's authored and regenerable material while keeping
private files on each person's device, add this `.stignore` to the shared
folder:

```text
.alix/
*.local.*
```

For a free, no-account option that fits alix's local-first grain,
[Syncthing](https://syncthing.net) works well: install it on each machine, pair
the devices, and share your decks folder between them. It syncs the folder
peer-to-peer over your own network, with no cloud company in the middle. Add
`*.json.tmp` to the folder's `.stignore` too, since alix writes documents
through a temporary file before the atomic rename above.

The writer boundary is now **one deck**, not the whole workspace. Different
devices may review different decks in the same synchronized folder: their
progress documents do not compete. For the same deck, use one active writer and
let synchronization settle before switching devices. Alix does not merge
concurrent same-deck reviews or decide which schedule is semantically correct.
A disconnected collision therefore remains a Syncthing conflict copy. If a
running web session's own deck is replaced under it, that session can no longer
save; the review screen shows a persistent banner and the fix is to reopen the
deck (grades made after the collision are not kept).

Run `alix doctor <folder>` before recovery. For a progress conflict, stop both
writers and synchronization, back up the folder, compare the canonical
`.alix/progress/deck-<token>.json` with its
`deck-<token>.sync-conflict-….json` copies, and deliberately keep the complete
history you trust at the canonical path. Do not combine schedules by hand.
Augmentation conflicts are regenerable: keep one complete
`augment/deck-<token>.json` or move all conflicting copies aside and regenerate
that deck's augmentation. Resume synchronization and rerun doctor only after
the canonical files are settled.

A card's identity is a minted token alix writes into the file as an
`<!-- id: ... -->` line, not a hash over its content. Editing any text,
including the answer, preserves a card's history; only deliberately replacing
a card starts it over. (That's the "editing is safe" rule from
[chapter 3](03-the-deck-format.md), stated precisely.)

`alix reset <target>` clears progress so cards go "new" again: a whole deck, a
folder or workspace (every member deck, plus a workspace's mastered flags and
personal-card schedules), a single card (`--card <id-or-front>`), or the entire store
(`--all`); it confirms once unless you pass `-y`.
