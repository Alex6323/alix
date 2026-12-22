# 14 · Generate a workspace — goals & curricula

[`alix deck generate --trace --plan`](13-trace-decks.md) lists central *traces*.
**`alix workspace generate`** goes a layer up: give it a directory and a goal
and it explores the source first — one AI planning pass — and prints an ordered
**learning plan**: the facts decks *and* traces worth authoring to reach that
goal, dependency-ordered.

```sh
alix workspace generate . --plan                                      # a plan to understand the whole source
alix workspace generate . --plan --goal "how review scheduling works" # a narrow goal → a focused subset
```

Each item is tagged `[trace]` or `[deck]`, chosen by the **shape of the
knowledge**: a *path* you predict hop by hop becomes a trace; a *table of facts* —
a config's knobs, a store's on-disk format — becomes a facts deck. Each carries its
`requires:` prerequisites (the list is a valid dependency order, foundations
first). The `--goal` scopes coverage: a broad goal spans
every subsystem; a narrow one collapses to its slice and traces it in more detail.
`--plan` is read-only — it prints the plan and stops, so you can author the items
yourself (`alix deck generate` [a trace](13-trace-decks.md) or
[a facts deck](11-generating-decks.md) per item).

## Building the workspace

```sh
alix workspace generate . --goal "how review scheduling works" --into ~/decks/scheduling/
alix workspace generate . --link https://example.com/project --into ~/decks/project/
```

Without `--plan`, you always get a workspace, whatever the plan's size: a
one-item plan still writes the manifest, the assets, and that one deck, ready to
grow. (For one deck from a directory taken whole, with no planning pass at all,
run [`alix deck generate <dir>`](11-generating-decks.md).) A **workspace build**
goes like this: the plan prints, `alix` confirms
(`Build N items into <dir>? [y/N]` — `-y` skips it), then goes all the way — it
explores the source **once** and reuses that single session to fill every item —
predict-verify checkpoints for the traces, fact cards for the decks — so the
[workspace](08-workspaces.md) comes out review-ready in one command: an
`alix.toml` (carrying the goal and the source as the `[cite]` root `src`, which
every generated locator names; `--title` names it) and one file per item under
`decks/`: a `trace:` deck per trace and a facts deck per deck, wired together
with `requires:` so they unlock in dependency order, each citing the real
source through that `src` root. Writing the whole set from one understanding keeps the
items **coherent** (each builds on its prerequisites instead of repeating them).
Before the hidden staging workspace becomes visible, Alix initializes every
complete member and [freezes its evidence](13-trace-decks.md). Cited excerpts
(from files and directories alike) and local card images land below each
member's `assets/deck-<token>/` directory. The fill also lists, per facts
deck, the files its cards draw on (with line ranges for a file longer than 400
lines; a facts deck with cards and no files refuses the build); alix freezes
them as that deck's [sources](12-the-ai-exam.md#sources), bound to its topic, and saves the source folder as its `src` root on this
machine only. Trace decks get no sources. A missing or changed required source,
or a listed file that cannot be frozen, aborts publication instead of leaving a
live or partially frozen workspace.
`--link <URL>` (repeatable) records each URL in the workspace `alix.toml`
as its `link` key, a tutor reference every member reads after its own
`link:` entries; the exam never reads it. Review continues to use the frozen
assets.

The destination is `--into <dir>`, defaulting to a folder named after the
source under the decks root of the profile in use (`--profile <name>`, else
the default profile). An `--into` folder must lie inside a profile's decks
root.

### The destination is new or empty

`alix workspace generate` builds only into a folder that does not exist yet
or is empty (no entries at all, hidden ones included). Anything else is
refused before the backend is asked, and there is no `--force` for it: the
planner sees only the source, so it cannot fit new decks to the ones a
workspace already holds. To rebuild, generate into a new folder. The build
happens in a scratch staging folder next to the destination and becomes the
workspace in one step once every deck's evidence is frozen.

This is the tool's high-water mark: name what you want to understand, and `alix`
assembles a dependency-ordered curriculum of facts and traces — gated by
[mastery](12-the-ai-exam.md) — that you climb.

## The explore trace — `--trace`

Before you even know what to trace, `alix deck generate <source> --trace` builds a
short **tour of the source's shape**, written as a trace deck: you predict what
kind of program it is (from the manifest), its domain nouns (from the module
list), how it's driven (the entry point), its spine (the central file), and
finally the first paths worth tracing, each hop revealing the real lines
cited under the `cite:` root `src` it declares for the source, as
[a trace build](13-trace-decks.md) does. It's
written to a file (`-o`, default `explore.md`, relative to the current
directory; `--into` places it inside a workspace), and you trace it from the [web picker](15-the-web-app.md): run `alix`
and pick it.
