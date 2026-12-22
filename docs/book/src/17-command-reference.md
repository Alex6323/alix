# 17 · Command reference

A quick index of the `alix` commands. Each links to the chapter that covers it in
depth, where there is one. Run any command with `--help` for its full flags.

## Reviewing

- `alix`: serve the default [profile](16-configuration.md#profiles-and-the-decks-root):
  the deck [picker](02-getting-started.md) over that profile's decks root,
  printing its URL.
- `alix profile <name>`: serve the named profile the same way.

Each of these two forms starts one server, which runs in the terminal until
Ctrl-C. `alix --launch-all` starts one per profile
([Profiles](#profiles)); it cannot be combined with `profile <name>`.
Every review starts from the picker. There's no direct deck launch. Browsing a
deck read-only, sitting the AI exam, and tracing a [trace deck](13-trace-decks.md)
are all reached from the web picker rather than as their own commands (see
[the web app](15-the-web-app.md)).

The launch flags override the profile for one launch: `--port`, `--local`
(bind this machine only, [the web app](15-the-web-app.md)),
`--session N` (cards per sitting, overriding the `[review] max_session`
setting; unrelated to the AI backend's own `--session-id`), and
`--log http,select` (enable verbose file records and mirror the named targets
to stderr; the targets are `error`, `http`, and `select`, comma-separated).
They apply to both forms and are written before the subcommand, here for a
profile named `rust`:

```sh
alix profile add rust --decks-root ~/decks-rust
alix --port 7780 --local
alix --port 7780 profile rust
```

The two `--port` flags differ: before the subcommand, `--port` overrides the
port for that one launch and changes no file; on `alix profile add`, it is
the port written into the new profile's file.

Written after the profile name, a flag is read as part of the name and the
command fails. Given with any command that does not start a server
(`alix --port 7780 stats …`, `alix --local profile list`), a launch flag is an
error rather than being ignored.

Every launch is reachable from the local network unless `--local` is given.
No setting stores that choice, so a profile kept off the network needs
`--local` on every launch.

The session depth is
picked in the picker's split Depth… menu, an order or region in its focus
drawer ([scheduling](05-scheduling.md)), and the card order is the deck's
`review:` directive.
How each card is checked comes from its `reveal:` combined with the
session's depth ([reveal & session depths](04-review-modes.md)), not a flag.

## Profiles

A profile is a named setup with its own decks root, port, and adult or kids
frontend; [Configuration](16-configuration.md#profiles-and-the-decks-root)
explains what it is, the file behind it, and what happens on a first run
with no profile yet. These commands manage them:

```sh
alix profile add                                        # asks for the name and the decks root
alix profile add timmy --decks-root ~/decks-timmy --kids
alix profile list
alix profile timmy
alix profile pair timmy
alix profile default timmy
alix --launch-all
alix profile rename timmy tim
alix profile remove tim
```

- `alix profile add [<name>] [--decks-root <folder>] [--port <n>] [--kids]`:
  create a profile. A missing name or decks root is asked for in the
  terminal; without a terminal both must be given. The decks root is created
  if it does not exist, and the profile file is written with that folder, a
  port, and the audience (`--kids` for the kids frontend, adult without it);
  the pairing token is minted at the profile's first start. Without `--port` the profile gets the lowest port
  from 7777 that no other profile holds; a `--port` another profile holds is
  refused. The first profile added becomes the default. A name cannot be
  empty, contain `/`, `\`, `.`, or `:`, be one of `add`, `list`, `rename`,
  `remove`, `pair`, and `default`, or belong to an existing profile.
- `alix profile list`: each profile's name, audience, port, state, decks
  root, and file, with a `*` on the default. The state is `running` when the
  profile's port on this machine answers `GET /health` naming alix and that
  profile, and `stopped` otherwise, including when another program holds the
  port. The check sends no token, and the listing prints none. All profiles
  are checked at once. A check gives up after 300 ms without a connection,
  or after 300 ms without new bytes from the port, so a port that holds the
  connection open and stays silent costs about 300 ms more.
- `alix profile <name>`: launch that profile. Its first start mints the
  profile's pairing token into a token file; every later start reuses it, so
  a phone's pairing and a bookmarked URL survive restarts (see
  [Pairing a device](19-pairing.md#the-pairing-token)).
- `alix profile pair <name>`: print the profile's pairing block again, the
  one its start prints: the pairing URL with this machine's LAN address,
  the profile's port and its token, a QR code of that URL, and the line for
  pairing the app by hand. When this machine has no LAN address to offer,
  the block shows `<this-machine's-IP>` in its place and no QR code. It reads the token file and never creates one: on
  a profile that was never started it fails with
  ``profile `<name>` has no token yet; start it once``. The server does not
  have to run; when it does not, a last line says so. The port is the one in
  the profile file.
- `alix profile default [<name>]`: show the default, or set it to `<name>`;
  `--clear` unsets it. With profiles but no default, bare `alix` fails and
  names this command.
- `alix --launch-all`: start every profile in the foreground, each on its
  own port. Ctrl-C or closing the terminal stops them together. `--local`
  and `--log` apply to every server; `--port` and `--session` name one
  server's value and are refused here.
- `alix profile rename <old> <new>`: rename the profile file, move the
  profile's tutorial progress with it, keep it the default when it was,
  and move its token file last, so a paired device stays paired. The decks
  root is not touched. Refused, with nothing changed, when `<new>` exists,
  when a token file for `<new>` exists, or when either name is not a valid
  profile name. If the token file cannot be moved, the profile is already
  renamed and the error names both token file paths: move it by hand, or
  start the renamed profile to mint a new token and pair again. Stop the
  profile's server before renaming it.
- `alix profile remove <name>`: after one confirmation (`-y` skips it),
  delete the profile file, its tutorial progress and its token file (a profile
  that was never started has none), and unset the default when it named this
  profile. The decks root and everything in it stay.

Each profile's decks root must be separate: it cannot equal, contain, or sit
inside another profile's. `alix profile add` refuses an overlap, and
bare `alix doctor` reports every existing pair without rewriting either
profile. Paths are resolved before comparison, so symlink aliases count as the
same folder. To give a second profile a subfolder of the first one's decks
root, first edit the first profile's `decks_root` to a sibling or a deeper
folder. Ports are checked only by `alix profile add`: two hand-edited profile
files can still name the same port, and the second server then fails to
start.

Each profile keeps its own [tutorial](15-the-web-app.md#the-tutorial)
progress, and `alix profile remove` also deletes that profile's tutorial
folder.

## Which profile a command uses

The path a command works on is the deck, folder, or workspace it changes or
reports on, as opposed to a file it only reads (a source to generate from, a
TSV file, a received `.zip`). A command uses the profile whose decks root
contains the path it works on, and refuses one that lies inside no decks
root. A command run without such a path uses `--profile <name>` where it
takes that flag, else the default profile. `alix doctor <deck file>` is the
one command that accepts a deck anywhere. The full rule is in
[Configuration](16-configuration.md#how-a-command-finds-its-profile).

## Progress

`alix stats`, `alix list`, and `alix reset` each take a **deck file, a plain
folder, or a [workspace](08-workspaces.md)**: a folder or workspace expands to
its member decks, and each deck resolves exactly as the launcher does: a
workspace member uses the workspace root and a loose deck uses its containing
folder. Inside that boundary, progress is loaded from
`.alix/progress/deck-<token>.json`; folder-wide commands aggregate the
relevant documents in memory without creating an authoritative combined file.

- `alix stats <target>`: progress overview, completion state, and a
  per-depth due count.
- `alix list <target>`: every card with three per-depth cells, shallow to
  deep (Recognize | Recall | Reconstruct), each carrying that depth's state
  and due time; a retired card reads `resting` instead.
- `alix reset <target>`: clear progress (`--card`, `--all`; `-y` to
  skip the prompt). `--all` takes no target and clears the store of the
  selected profile's decks root (`--profile <name>`, else the default
  profile). On a workspace it also clears each deck's exam state and
  personal-card schedules in the workspace's own store, after one confirmation.
- `alix reset <target> --exam` (or `--exam --all`): clear only exam state, per
  deck: each topic's exam result, the deck's passed and mastered instants, its
  last full count, and the record of the material that standing was earned on.
  Drilling progress stays. Before asking, it names the
  decks whose exams this will lock: dependents in the same folder or workspace
  that have never sat their own exam. Not combinable with `--card`.
  A target progress document that does not parse is removed with the rest,
  and the prompt says so first; documents outside the target are never
  opened, and an I/O failure stops the reset before anything is erased.
- `alix reset --orphans [target]` clears only **orphaned** progress: store
  keys that match no card or deck in the scanned decks (a stripped
  `<!-- id: … -->` comment, a hand-deleted deck, a double-mint).
  Orphans are never removed automatically (they are evidence), so this is the
  explicit opt-in. It scopes to a named folder/workspace
  store, else the selected profile's decks root, and reads every progress document
  under its `.alix/` directory (the same documents `alix doctor` reports on).
  A single deck file scopes
  to that deck's own document instead. A folder whose last deck was deleted is
  still a valid target. Every deck-like file in a folder is scanned for live
  ids, including one still awaiting its `id:` line, and any of them failing to
  parse aborts the sweep, since its cards cannot be told apart from orphans.
  Run `alix doctor` first to see what it would clear.

Deck [dependencies](09-dependencies.md) (`requires:`) are edited by hand in
the deck file. There's no separate command for it.

## The AI features

AI authoring lives under the noun it produces, so the command names what you
get: **`alix deck generate`** always writes one deck, **`alix workspace
generate`** always builds a workspace.

Both take the same steering options. `--link <URL>` (repeatable, http or
https only) records a tutor reference: the deck's `link:` list for `deck
generate`, the workspace `alix.toml` `link` key for `workspace generate`. `--goal <TEXT>` scopes what the new
deck or workspace teaches. `--language <LANGUAGE>` controls learner-facing
output, and `--audience <TEXT>` controls assumed knowledge and difficulty.
`--card-style mixed|plain|cloze|authored-choices` selects the facts-card shape;
workspace trace items retain their checkpoint shape. For `deck`, `--force`
overwrites an existing deck file; `workspace` takes no `--force`. Each subcommand takes `--into <dir>`, with the meaning its
own result needs: for `deck` an existing workspace to write into, for
`workspace` the folder to build. `--into` must lie inside a profile's decks
root, and that profile's settings apply. Without `--into` the result lands in
the decks root of `--profile <name>`, else of the default profile. The source
itself may lie anywhere. An output name (`-o/--output`, here and in `deck
import`) that is a symbolic link is refused, with or without `--force`: a
deck is written to a regular file.

- **`alix deck generate <source>`** → one deck from a web page URL, a local
  file, or a directory taken whole, with no planning pass
  ([facts decks](11-generating-decks.md); `-o/--output`, `--cards`,
  `--review`, `--print`; `--into <workspace>` writes it into that workspace's
  `decks/` instead of the decks root, and the workspace must already exist).
  - with **`--trace`** → that deck is a [trace](13-trace-decks.md) authored
    over the source (`-o/--output` defaults to `explore.md`, written relative
    to the current directory unless `--into` is given, so without `--into`
    the current directory must lie inside a decks root).
    `--trace --plan` prints a ranked menu of suggested traces instead.
  - given an existing **`trace:` stub deck** → builds its checkpoints in place.
- **`alix workspace generate <dir>`** → the directory is explored for an
  [ordered learning plan](14-explore.md), which is confirmed and then built as
  a workspace, whatever its size (`--title`/`--icon` name and brand it;
  `--into <dir>` is the folder to build, which must be absent or empty,
  defaulting to one named after the source under the decks root). `--plan` prints the plan and
  stops. A source that is not a directory is
  refused, naming `deck generate` instead.

The rest of the AI-and-deck surface:

- `alix deck init <file>`: explicitly initialize a hand-authored Markdown deck
  with stable deck and card IDs. The file must already lie inside a profile's
  decks root. Uninitialized `.md` files are ignored by
  discovery and never stamped merely because they contain `##` headings, and a
  `<deck>.local.md` is refused outright: it belongs to the deck beside it
  and never gets an `id:` of its own.
- `alix deck guide`: print the deck-authoring guide that matches this alix, to hand to another AI with a source ([chapter 11](11-generating-decks.md#writing-decks-with-another-ai)).
- `alix deck augment <deck> --target <...>`: precompute AI augmentations
  (choices, notes, questions, keypoints, format, order). The augmentation
  document stays beside the deck; private progress is read from the deck's
  colocated `.alix/` directory when `format` considers personal cards.
- `alix deck source <subcommand>`: manage a workspace deck's frozen exam
  material, kept in `sources/<deck-id>/` at the workspace root
  ([sources](12-the-ai-exam.md#sources)). `<deck>` is the deck file or a
  unique prefix of its `deck-` id, searched in the current workspace and the
  decks root of the profile in use. A deck file selects the profile that
  owns it; a deck id selects the profile that owns the current folder, and
  when no profile owns that folder, `--profile <name>`, else the default
  profile. An id held by two decks is refused, naming both;
  `<source>` is a unique prefix of a
  `source-` id; a topic is a unique prefix of a `topic-` id or the deck id,
  written `[<ranges>|]<topic>` where it binds.
  - `add <deck> <file>... [--root <key>=<dir>] [--key <key>] --topic
    <topic>...`: freeze local, non-empty UTF-8 text files and bind them.
    `--root` saves `<dir>` as the folder of `<key>` (refused when `<key>` is
    already saved to another folder); `--key` picks the root when several
    hold a file. `--topic` may be left out only on a deck without `#`
    topics, which binds the deck id. Warns, and never refuses, when a bound
    topic's exam prompt exceeds a backend's limit
    ([how big a topic may be](12-the-ai-exam.md#how-big-a-topic-may-be)).
  - `remove <deck> <source>...`: drop sources and delete their copies.
  - `update <deck> <source> <file> [--key <key>] [--keep-results]`: refreeze
    a source from a file, keeping its bindings and their ranges; prints each
    kept range for review. `--keep-results` declares that the new bytes keep
    the meaning: a result of a topic the source grounds moves to the new
    material unless it already was stale, and the standing stays solid if it
    was solid before ([sources](12-the-ai-exam.md#sources)). Warns like
    `add` on a topic over a backend's limit.
  - `bind <deck> <source> <topic>...`: add a topic's entry, or replace it
    when the topic is already bound. Warns like `add` on a topic over a
    backend's limit.
  - `unbind <deck> <source> <topic>...`: drop topics, named without ranges;
    the last topic of a source cannot be unbound (remove the source
    instead).
  - `root set <deck> <key> <dir>` and `root unset <deck> <key>`: save or
    forget where a key's live files are on this machine, printing
    `old -> new`.
  - `list <deck>`: each topic with its source count and bytes, then one
    line per backend with the topic's exam prompt measured against that
    backend's limit (`copilot  133649 of 128000 estimated tokens  exceeds
    the limit`; [how big a topic may be](12-the-ai-exam.md#how-big-a-topic-may-be)),
    and each
    source with its id, bytes, display path, drift (`same`, `changed`,
    `missing`, `unreadable`, `linked` for a live path that is a symbolic
    link or leaves its root, which is never followed, or `unchecked` for a
    key without a usable root, followed by the reason: no root on this
    machine, or a saved root that is not an absolute existing folder), and
    bindings.
- `alix deck copy <deck> <workspace>`: copy one initialized workspace member,
  its owned frozen assets, its frozen exam sources with their
  `manifest.local.toml` (the roots it names are this machine's), and its
  augmentation into another workspace. Stable
  deck and card IDs are preserved; progress is not copied. The deck and the
  destination must each lie inside a decks root; the two may belong to
  different profiles, here and for `move`.
- `alix deck move <deck> <workspace> [--yes]`: move the same public bundle,
  carry progress when the workspaces use different user roots, then remove the
  source. Refuses missing prerequisites and source dependents. Copy and move
  both refuse when a `cite:` key the deck's locators use would resolve to a
  different root in the destination, or when a destination member already carries one of the deck's topic ids.
  Neither rewrites the deck.
- `alix deck import <file.tsv>`: import an Anki TSV export (no model CLI
  needed). The deck lands in the decks root of `--profile <name>`, else of
  the default profile; `--workspace <dir>` imports into a workspace instead.
  `--print` writes the deck to stdout and needs no profile.
- `alix deck remove <deck> [--yes]`: remove a deck and everything that is
  its alone: the file, its review history, its frozen assets, its frozen exam
  sources, its augmentations, and any `.bak` backups. Total by design: nothing is backed
  up and it cannot be undone, which the confirmation states along with the
  stakes (cards with progress, reviewed-since date, the exact file list).
  A deck that others `require:` warns and names them; they unlock rather
  than break.
- `alix deck restore <deck>`: swap every available `.bak` side for that deck
  (deck file, `.alix/progress` history, augmentations). This undoes a forced
  import, a trace or workspace regeneration, and also the progress backup an
  accepted paired-phone push leaves when the deck text itself has no backup.
  The command reports which of the three sides swapped. A forced
  import or regeneration keeps the replaced deck's frozen exam sources
  (`sources/<deck-id>/`) for as long as its backup exists, so a restored deck
  has its exam again; the next forced replace of the same deck overwrites that
  backup and removes those sources. Nothing is destroyed:
  the swapped-away state becomes the new backup, so running it again swaps
  back. There is nothing to restore after `deck remove`, which deletes the
  backups too.
- `alix workspace init <dir>`: scaffold an empty
  [workspace](08-workspaces.md) at a path inside a profile's decks root (a
  folder below the root, never the root itself): an
  `alix.toml` (`--title` names it), an
  `alix.local.toml` (personal pacing: deadline, retention), and an empty
  `decks/` plus `assets/`. Grow it with `alix deck generate … --into <dir>` or
  `alix deck import … --workspace <dir>`.
- `alix workspace update <dir>`: reconcile frozen source-backed members with
  their recorded local sources. The first run stages an exact sibling
  workspace for review; `--apply` publishes it without another model call and
  `--discard` removes it. Changed or obsolete learning propositions retire
  their old card IDs; replacements receive fresh IDs.
- `alix workspace augment <dir> --target <...>`: precompute AI augmentations
  for every member deck at once (choices, notes, questions, keypoints, format),
  plus `icon`, the workspace's own emblem. The card targets run as **one
  batched call over every member's cards**, not one call per deck, and each
  card's result is filed back under its own deck in the workspace's
  augmentation folder. `--target order` is deliberately absent: a review order
  is built per deck, so it lives on `alix deck augment`. `icon` redraws
  unconditionally, replacing the old emblem.
- `alix workspace deadline <dir> [<date>|clear]`: show, set, or clear a
  workspace's personal "ready by" date; no argument prints
  the current one. Workspace-only, see [Workspaces](08-workspaces.md).
- Tutor: the Ask button (or `a`) in a session, **Make this a note** to save a
  note ([the tutor](10-tutor.md)).

The agentic `generate` runs measure the source size before running and prompt
for confirmation when it's large. Pass `--yes` to skip the prompts in
non-interactive scripts. The [AI exam](12-the-ai-exam.md) runs unattended in
the browser instead, so it can't prompt: it refuses to start on a topic whose
prompt exceeds the backend's limit, naming the topic, the backend, the size
and the limit ([how big a topic may be](12-the-ai-exam.md#how-big-a-topic-may-be)).

## Sharing

- `alix share <path>`: send a deck file, a plain folder, or a workspace to
  someone over [magic-wormhole](https://magic-wormhole.readthedocs.io) (the
  `wormhole` binary must be installed, `alix doctor` checks). The path must
  lie inside a profile's decks root. A folder is
  staged first so your personal state stays home: `.alix/`, `*.local.*`,
  temporary files, and conflict or backup files never travel. From a
  workspace only its alix files go: the manifest, `decks/`, owned `assets/`,
  and augmentation; source trees and other files at its root stay home.
  Frozen exam sources (`sources/deck-<token>/`) stay home too unless you pass
  `--with-sources`, since they are copies of your own files; the receiver
  cannot take the exam without them, and the command says how many source
  files it left out. The machine-local `sources/deck-<token>/manifest.local.toml`
  never travels either way.
  Matching `augment/deck-<token>.json` documents do travel, including when sharing
  one deck. A single frozen deck also carries its complete
  `assets/deck-<token>/` directory. A symbolic link inside what you share is
  refused by name rather than followed, since the copy carries files and the
  folder you picked is the boundary of what leaves the machine: replace the link
  with what it points to, or remove it. Tell the receiver the code wormhole
  prints. No wormhole around?
  `--zip [--output <path>]` writes the same staged copy as a `.zip` to mail or
  hand over instead.
- `alix receive <code-or-zip>`: fetch what someone shared, by wormhole code
  or by a `.zip` path (the `--zip` fallback's output, same landing either
  way). A deck lands in the
  decks root of `--profile <name>`, else of the default profile
  (`--workspace <dir>` puts it inside a workspace; `--force`
  overwrites a same-named deck); a folder lands under its own name beside
  your other decks and is never overwritten. Personal files that leaked from
  the sender's side are stripped on arrival, and an archive carrying a symbolic
  link is refused before anything lands, so the sender cannot decide what
  appears in your decks root: ask them for one that carries the file itself.
  A lone `alix.toml` is refused as well; a workspace arrives as its folder.

## Config & health

- `alix config [--profile <name>]`: show a profile's name, the settings
  files it read, its decks root, and its effective review and browse key
  bindings and `[ask]` and `[generate]` settings (the default profile unless
  `--profile` names one). `alix config --init` writes the shared file,
  `config.toml`, with every option commented out at its default; it refuses
  to overwrite an existing one and needs no profile.
  See [Configuration](16-configuration.md#the-two-settings-files).
- `alix bug-report [--out <dir>] [--include-deck <path>] [--profile <name>]`: write a local ZIP
  containing the bounded diagnostic logs, platform, version, and build
  commit details, the profile's settings files without AI prompt guidance (the shared
  file as `config.toml`, the profile's own as `config.profile.toml`, so the
  profile's name is not in the file list), and hashed
  deck identities with aggregate counts. Every included file is plain
  text. Every file except an included deck has the value of every token
  file, the home path, and the home folder's user name redacted; a token
  file that does not read stops the report, naming the file. No deck
  content is included by default. `--include-deck` adds exactly the named
  deck verbatim, unredacted, including its card text and authored notes,
  and names it in `report.md`. Personal sidecars, prompts, and responses
  always stay out. The command never uploads or sends the archive; review it before
  attaching it yourself. It reports on the profile `--profile` names, else
  the default profile; the deck `--include-deck` names may lie anywhere.
- `alix doctor [dir-or-deck]`: with no argument or a directory, environment
  health checks, a one-line remedy per problem: the settings files parse, the
  profile's local log path is named, the progress store is readable,
  the decks root scans, and the backend CLI, the `share` helper (`wormhole`),
  and the `diagrams` renderer (`sekien`) are on your PATH. When the
  profile's settings files do not load, bare `alix doctor` still runs: it
  reports the file and its error once, and every check that would read a
  setting (the backend, the workspace source checks, `--repair-sources`,
  `--backends`, `--grading`) is skipped with a `skipped: the profile does not
  load` line instead of running on built-in defaults; with a decks root that
  does not load, the checks of the decks folder are skipped the same way.
  Name a **deck
  file** instead to lint it in depth (syntax and named-field `at:` locators);
  that form runs the
  deck lint only, none of the environment rows, and is the one command that
  accepts a deck outside every decks root (repair flags included), using the
  built-in default settings there unless `--profile <name>` is given. With no
  argument doctor checks `--profile <name>`, else the default profile; a
  directory must lie inside a profile's decks root. It withholds stale excerpts and reports
  a unique exact relocation, changed content, ambiguity, or a missing
  fingerprint. alix does not recognize or rewrite old deck formats; a deck
  written in one fails as ordinary invalid input (an unknown key, an id or
  locator that fails the current grammar). Over a
  **folder or workspace** it also
  reports identity problems across the decks as a set: duplicate deck or card
  tokens (naming which copy keeps the earned progress), store keys matching no
  live card or deck (orphans, clear them with `alix reset --orphans`), a
  non-canonical token, a frontmatter that can't be stamped, an id marker away
  from its card's closing line (the position stamping mints at), and cards
  and topics still awaiting a token. A topic ID held by two topics, in one
  deck or in two, is an error naming the copy and the line to delete before
  running `alix deck init`. For `requires:` it separates a dangling filename edge
  from a dangling deck-id edge, a `card-…` id pasted where a deck belongs, and
  a file that only shares a required id's name (the id wins, so add the `.md`
  extension to mean the file). It flags a `cite:` root pointing into `assets/`
  (a deck keeps its real source, never its frozen excerpt fragments). It
  warns when a sourced topic's exam prompt exceeds a backend's limit, with
  the line the exam would refuse with
  ([how big a topic may be](12-the-ai-exam.md#how-big-a-topic-may-be)). It also
  names deck-like Markdown ignored until explicitly
  initialized, invalid or orphaned per-deck progress or augmentation documents,
  and synchronization conflict copies. Workspace checks also reject live source
  evidence, missing or cross-deck assets, local images outside the owning deck
  directory, and SHA-256 filenames that do not match their bytes. They warn
  about a frozen object the deck no longer references and about any non-deck
  entry in `decks/` (hidden files, personal `.local.md` files, `README`/`LICENSE`,
  backups and conflict copies excepted). A live `at:` citation that does not
  resolve is an error. A locator whose key is missing or names no `cite:` root,
  that breaks the locator grammar, or that does not fit its root (a file under
  a URL root, a bare key under a directory root, a URL passage without an
  `asset:`) is an error in every mode, repair flags included, frozen or live,
  trace decks included. In `alix.toml` it warns about each unknown key or
  invalid value in `[defaults]`, which alix ignores, and reports `cite`
  inside `[defaults]` as an error naming where the key belongs. An
  `alix.toml` that does not parse is an error. `--backends` additionally
  probes the configured AI backend end to end (one real, tiny request);
  `--all-backends` probes all four. `--grading` spot-checks the configured
  model's exam grading against the hand-labeled calibration probes (a few
  real, costed calls, batched by strictness): answers that must not pass
  (wrong, empty, off-topic, incomplete at strict, flawed math derivations)
  and answers that should (correct ones, including full proofs). A failed must-not-pass probe
  is the serious direction (exam grades may be too lenient), while a missed
  should-pass probe only means the grader is harsher than intended. It's a
  spot check, not a certification. Without an explicit repair flag, doctor is
  report-only and fixes nothing.
  With no argument it also checks every profile's root identity. Two
  profiles carrying the same `.alix/sync.toml` `root_id` are an error naming
  both profiles. A malformed root id names its profile and file, and a nested
  `.alix/sync.toml` below a profile's decks root names the profile and relative path.
  A missing file or key is clean and doctor never mints one.
- `alix doctor [dir-or-deck] --normalize`: rewrite each checked deck into its
  canonical bytes, dropping a leading byte-order mark, turning CRLF endings
  into LF, and removing trailing spaces and tabs. A hard line break (two or
  more trailing spaces) is kept as exactly two, and a code fence keeps the
  trailing blanks on every line it owns, opener and closer included. alix normalizes every deck it writes anyway, so this is for
  a deck an editor changed after it was initialized. A rewrite that would stop
  the deck parsing is refused.
- `alix doctor [dir-or-deck] --warn-on-cite-locator-drift`: also warn where
  a frozen excerpt no longer matches its live source: the root or file is
  gone, the text changed, it occurs more than once, or it moved to other
  lines. Frozen evidence going stale is normal (a shared frozen deck works
  without its sources), so without this flag doctor says nothing about it,
  and with it the finding is a warning, never an error. A live citation that
  does not resolve is an error either way.
- `alix doctor [dir-or-deck] --repair-cite-locators`: after you review the
  reported citations, stamp fingerprints on currently addressed excerpts and
  rebase any whose lines moved while their content stayed identical, frozen
  excerpts included (it finds moved frozen excerpts itself, with or without
  `--warn-on-cite-locator-drift`). A whole-file citation is never narrowed
  to a range. A rebase corrects the `at:` line numbers only; the frozen
  evidence and its fingerprint are never rewritten. Changed or multiply
  matching excerpts remain untouched and make the command fail, because whether
  such a card still teaches the truth is a reader's call. Deck and card IDs are
  preserved.
- `alix doctor [dir-or-deck] --warn-on-source-drift`: also warn where a
  deck source's live file changed, is gone, is a symbolic link, or cannot be
  read, and name each key that has sources but no usable root on this
  machine, with the `alix deck source root set` command that saves one
  ([sources](12-the-ai-exam.md#sources)). Damage to a sources folder is an
  error with or without the flag.
- `alix doctor [dir-or-deck] --repair-sources [--keep-results]`: refreeze
  each deck source whose live file changed, keeping its bindings and
  printing each kept range for review. Refused as a whole when two sources
  would hold the same bytes or a range would lie beyond a new copy's last
  line. A live file that is gone is reported and its source kept; a key
  without a usable root is never read, and the warning names why with the
  `alix deck source root set` command that fixes it. Copies no row names
  are deleted. A topic over a backend's limit never stops a repair; the
  doctor findings printed afterwards warn about it as they always do.
  `--keep-results` (only beside `--repair-sources`) keeps each
  refrozen topic's result and the standing, as
  `alix deck source update --keep-results` does.
- `alix doctor [dir-or-deck] --repair-diagrams`: after you review the
  reported [diagram findings](06-cloze-direction-images.md), delete stamps
  attached to no fence and re-freeze every stale or unfrozen fence
  (workspace members only; needs the renderer on PATH). Orphan removal is
  whole-line and atomic; a second run has nothing to do.
- `alix doctor [dir-or-deck] --repair-positions`: after you review the
  reported [span anchor divergences](06-cloze-direction-images.md), rewrite
  each diverged `position:` anchor to where its span binds today (the
  keep-what-you-authored resolution). To keep an anchor's old target
  instead, set `occurrence=` yourself; doctor never retargets a span on its
  own.
- `alix doctor [dir-or-deck] --repair-frontmatter-order`: rewrite each
  checked deck's frontmatter into the
  [canonical key order](03-the-deck-format.md) (authored keys first, machine
  lines like `id` last). Opt-in only: doctor never diagnoses your own order,
  and frontmatter it cannot safely permute (a blank line or comment inside
  the block) is left as-is with a note. Card and deck IDs are preserved.
- `alix doctor [dir-or-deck] --repair-comment-order`: rewrite each checked
  deck's trailing comment machinery into the canonical order (invocation,
  directives, region comments, `at:` locator, `id` last). Opt-in only:
  any order parses, an editorial comment or content bounds what may move,
  and IDs are preserved.
- Folder and workspace runs also count accumulated `.bak` backup files
  (overwrite leftovers, including the progress backup an accepted
  paired-phone push leaves under `.alix/progress`) with their total size,
  naming both remedies:
  `alix deck restore <deck>` swaps one back,
  `alix doctor <dir> --remove-backup-files` lists and deletes them all after
  one confirmation (`--yes` skips it). Backups warn, they never fail the
  run.
- `--profile <name>`: on `reset`, `doctor`, `deck generate`,
  `workspace generate`, `deck import`, `deck source`, `receive`, `bug-report`,
  and `config`, use that profile when no given path selects one
  ([how a command finds its profile](16-configuration.md#how-a-command-finds-its-profile)).
