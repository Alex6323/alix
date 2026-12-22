# Security

This directory contains Alix's tracked threat model. It describes the current
pre-1.0 product, not an aspirational security architecture. Update it whenever a
change affects networking, persistence, sharing/import, AI execution, source
access, rendering of untrusted content, mobile boundaries, or release
provenance. Review it during the required pre-release `make docs-audit`.

Vulnerabilities are reported privately through [`SECURITY.md`](../../SECURITY.md).

The dependency gate reads
[`scripts/dependency-policy.toml`](../../scripts/dependency-policy.toml) through
[`scripts/check-dependency-policy.py`](../../scripts/check-dependency-policy.py) during
`make deps-check`. The same command runs the pinned `cargo-deny` license and
duplicate-version checks for the published root Rust graph ([ADR
0050](../adrs/0050-cargo-deny-governs-licenses-and-duplicate-versions.md)). It guards this repository's
own dependency declarations against unintended change ([ADR
0049](../adrs/0049-the-dependency-gate-is-an-accident-gate.md)): an undeclared Cargo, npm, pub, or uv
manifest, a declared manifest or lockfile that is not tracked, a registry other than the declared
one, a Cargo Git source without an exact revision, a path or link dependency resolving outside the
checkout, a lockfile entry whose integrity data is missing or is not a full digest, a dependency
added to a manifest declared dependency-free, an untracked root Cargo configuration, a root Rust
license outside the reviewed allowlist, or a new duplicate crate version. A tracked root
configuration's source-affecting tables, path overrides, and recursively included files are read under
the same rules.

It is not a defence against a hostile change. A dependency that is correctly declared, pinned, and
checksummed passes every rule, which is the shape most published supply-chain attacks take. The
manifests, lockfiles, and policy file it reads are tracked, so anyone able to change a lockfile can
change the policy file in the same commit; the two inputs that are not tracked, an untracked root
configuration and the files a tracked root includes, reach it from a checkout the same person can
commit. Cargo configuration outside the checkout, in a parent directory or in `CARGO_HOME`, is
invisible to it; release artifacts are built in CI from a fresh clone, so no configuration
left only in a developer's checkout or home directory reaches a published binary, while the CI
runner's own `CARGO_HOME` is outside what the gate sees. Dependency build scripts
and procedural macros execute with the authority of whoever runs the build, and nothing here
constrains them. Known Rust advisories are covered separately by `make audit`.

## Supported deployment model

Alix supports:

- one user controlling the local OS account and deck directories;
- a server bound to the LAN by default and guarded by its profile token;
- optional pairing across a network the user trusts;
- one active writer for each per-deck progress document;
- optional external AI provider CLIs selected and authenticated by the user;
- local or received Markdown decks and frozen source excerpts; and
- the lean Rust core embedded in the mobile client.

Alix does not claim to provide:

- isolation from a malicious process or person with the same local filesystem
  permissions;
- internet-grade hosting, TLS termination, account authentication, user roles,
  audit logging, or hostile-LAN protection;
- safe simultaneous writes to one deck's progress from multiple devices;
- containment of a compromised AI CLI, provider account, operating system,
  toolchain, or dependency; or
- confidentiality for content the user deliberately shares or submits to an AI
  provider.

## Assets

| Asset | Primary harm if compromised |
| --- | --- |
| Decks, notes, images, source citations, and frozen excerpts | Private learning or source material is disclosed or altered. |
| `.alix/progress/<deck-id>.json`, `.alix/exam/<deck-id>.json`, `.alix/exam/<deck-id>.prepared.json`, `.alix/exam/<deck-id>.carried.json`, `.alix/exam/remote.json`, `.alix/recent.json`, and `alix.local.toml` | Learning history, prepared and carried exam questions, key points and answers, personal pacing settings (a paired phone receives the desktop's copy on pull), or scheduling state is disclosed or corrupted. |
| Pairing tokens and profile configuration | An unintended LAN client can invoke guarded API operations. |
| User-created bug-report archive | Redacted diagnostics or metadata are disclosed after the user attaches the file. |
| Declared local `cite:` roots | A grounded AI call (tutor browse, trace build, workspace update) reads files outside the evidence the learner expected to share. |
| AI CLI session and provider account | Prompts or local reads are disclosed; model-backed actions are performed as the user. |
| Share-transfer process and received archive | An external transfer tool or hostile archive discloses data or writes unexpected files. |
| Authored deck files versus generated output | Untrusted generated or received content is mistaken for reviewed authored material. |

Availability matters, but preserving user-authored decks and progress takes
priority over keeping an individual session running.

## Trust boundaries and controls

### Local files and processes

Alix runs with the user's filesystem permissions. A progress save serializes
one deck's complete replacement document, writes a sibling temporary file,
checks its loaded revision against the canonical file, then renames the
replacement into place (`src/store.rs`). Every such replacement goes through
one helper (`src/fsio.rs`), which carries the existing file's permissions onto
the temporary before the rename and resolves a symlinked path to its target
first. Both properties are the file's own, not the writer's: a deck the user
restricted to owner-only keeps that mode instead of taking the process umask,
and a deck exposed through a symlink is repaired in place rather than having
the link replaced by a divergent regular copy. Detecting the link and
resolving it are separate states: a link whose target does not resolve, such
as one pointing at unmounted storage, fails the save with the link untouched
rather than falling back to renaming over the entry. A path that does not
exist yet is created with the umask, which is the intended default for a new
file. A writer marker and
synchronization-conflict detection warn about likely same-deck concurrency;
none of these mechanisms authenticates a writer or merges concurrent changes.
An error after the rename remains visible, but progress and augmentation
bookkeeping advances to the revision that already committed, keeping later
saves retryable. Every load of a progress document, the sync push body
included, validates it before anything reads it: an unknown field, a
foreign version or owner, or an exam standing without its evidence stamp is
refused as invalid input, never repaired or partially read
(`a_standing_without_a_stamp_is_refused_by_every_deck_document_load`,
`src/store.rs`).

Recursive bulk exam reset canonicalizes the configured decks root and each
candidate directory, and does not enter a directory whose target is outside
that root (`src/workspace.rs`).

Deck stamping has a separate local write boundary. A valid deck ID under the
`id` key in opening YAML frontmatter marks a file as initialized and
authorizes automatic maintenance of missing card IDs. The retired `alix-id`
key is an ordinary unknown frontmatter key: it lints and grants nothing,
because only `id: deck-<token>` marks a file initialized. `alix deck init <file>` is
the explicit opt-in that may mint the initial deck ID. Discovery and automatic
review or augmentation never grant that authority from `##` headings alone, so
ordinary Markdown remains byte-identical. Generated, imported, received, and
library creation workflows initialize the output they deliberately create
(`src/parser/mod.rs`, `src/stamp.rs`, `src/workspace.rs`). The tutorial ships
with its deck and card ids already minted, and nothing initializes or stamps
it at runtime (`src/tutorial.rs`, ADR 0062).

Source citations fail closed behind a content fingerprint. Review, trace, and
tutor grounding reveal a cited range only when its normalized displayed text
matches the stored xxHash64 value. A unique exact relocation may be proposed,
but ordinary doctor remains read-only; the explicit
`--repair-cite-locators` flag may stamp a reviewed range or apply that exact
rebase. Changed and ambiguous excerpts are never substituted automatically.
The hash detects accidental drift and does not authenticate a deck or defend
against a malicious author who controls both content and metadata
(`src/source.rs`, `src/cli/doctor.rs`).

Frozen exam sources fail closed behind their content address. A verified
load of a deck's `sources/<deck-id>/` folder refuses the whole set unless the
deck id is well formed, neither `sources/` nor the deck folder is a symbolic
link, the manifest is version 1 with no unknown field, every key is a source
id, every display path and binding parses, every bound range lies within its
copy, and each copy is a regular file by a link-free stat, carries the name
its id and display path dictate, is non-empty, and hashes back to the id in
its name. On Unix the copy is then opened and read through one handle whose
device and inode must equal the inspected entry's, so a link swapped in
between the stat and the open is refused as well; on other platforms the
link-free stat precedes the read without that handle check. A copy no row
names is residue, reported only; a damaged manifest (unparseable, another
version, or failing validation) is an error, never a list of copies to
collect. The roots file beside the manifest holds absolute local folders and
is private by the `*.local.*` pattern, so no alix transfer moves it: share,
sync, and receive omit it, and only a same-machine deck copy or move carries
it (`src/sources/`, `src/deck_transfer.rs`). A confined tutor can still read
it (below).

Every `alix deck source` command first passes that verified load, refuses a
deck outside a workspace and a deck whose topic ids are duplicated, and
validates the complete new manifest before it writes anything. The commit
then writes the roots file (only when its roots change), each new copy (read
back and re-hashed against its id), and `manifest.toml` once by atomic
replacement, in that order, so a returned error or a crash leaves the old or
the new manifest with every copy it names intact. Only then are copies no row
names deleted: the names come from `stray_copies` over the manifest just
written, and the commit refuses first when the deck folder or `sources/` is a
symbolic link, or when the manifest, the roots file, or a new copy's name is
not a regular file, so neither a write nor a deletion reaches through a link
(`src/sources/transaction.rs`, `src/sources/commands.rs`). The same step
removes temporaries an interrupted write left, and only names of exactly the
three shapes alix writes (`.manifest.toml.tmp`, `.manifest.local.toml.tmp`,
`.<copy name>.tmp`). The commit error says whether the new manifest was
already in place. `list` compares each live file without following a
symbolic link at the file or out of its root, reporting it as `linked`. A file added as a source
is read through its canonical path, which must lie inside the chosen saved
root, so a symbolic link inside a root cannot freeze a file outside it.
Generation freezes the files the model names through the same add step
(`add_generated`): each path is joined to the folder the model read and must
resolve inside the deck's `cite:` root, so a model reply cannot copy a file
from outside that root into `sources/`; any refusal removes the freshly
placed deck and the folders it created (`src/library.rs`, `src/explore.rs`).
A deck generated from one file freezes only that file, with the line ranges
the model names: every listed path must canonicalize to the source file, and
any other path, a missing one, or a link to another file refuses the reply
before anything is placed (`src/generate.rs`).
`alix doctor` reports every verified-load refusal as an error and is
otherwise read-only on sources. `alix doctor --repair-sources` refreezes a
changed live file through the same open, validation and commit, only from a
saved root that is an absolute existing folder, never through a live
symbolic link, and refuses as a whole when two rows would hold the same
bytes; a live file that is gone never removes its row
(`src/sources/findings.rs`, `src/sources/commands.rs`). `--keep-results` on
`update` and on the repair is the only source command that writes the deck's
progress document, and it does so after the manifest is in place: it re-keys
only a topic result whose fingerprint was current before the command and
rewrites the standing's stamp only when the standing was solid with the old
material; a failed store write names the topics left stale
(`src/store.rs`, `src/sources/commands.rs`).

The mobile build excludes desktop server listeners, sharing, and provider
subprocesses, but the embedded core is not a sandbox. Parsers and filesystem
code still process content supplied to the app. The app reads and writes only
its own app-private storage; it requests no broad filesystem permission
(Android's `MANAGE_EXTERNAL_STORAGE`), so decks reach it only as the one
embedded tutorial deck (written to the app's own `tutorial/` folder), through
the paired desktop's `Generate deck`, or through a sync
pull (`docs/book/src/18-the-mobile-app.md`,
`docs/book/src/19-pairing.md`). Syncing writes only under the phone's own
`paired/<root-id>/` app storage and reads or writes only the paired
desktop's `/api/sync/*` surface, authenticated with the same pairing token
as the rest of the remote surface (`docs/book/src/18-the-mobile-app.md`).
On the desktop, building the entries listing stamps the unstamped cards of
initialized served decks (the same deck-file write review-open makes), so the
phone never mints ids for desktop-owned cards. The entries listing carries a per-entry fingerprint of the files a pull would
ship (`SyncEntryDto.fingerprint`), so a phone skips an entry whose fingerprint equals
the manifest it holds; the fingerprint is computed by the same walk that sizes
the projection, never over a private file the sanitizer excludes, and the
`sync::server` tests pin it against a real staging of a workspace with an
excluded deck, a personal sidecar, assets, and augmentation files. A phone
progress document that fails to parse is never pushed, and a pull overwrites
it with the desktop's copy and reports it as replaced, so unreadable local
progress is discarded rather than sent
(`an_unreadable_progress_document_is_not_pushed_and_the_next_pull_replaces_it`,
`src/paired.rs`).

### Browser and LAN client

The server binds to `0.0.0.0` by default; `--local` binds only to `127.0.0.1`.
Every server requires its profile's token, local or not. The token lives in
its own file, `<data-dir>/tokens/<profile>`, outside the decks folder and the
profile configuration: 32 lowercase hex characters (128 random bits from the
operating system), created after the port is bound with `create_new` and
mode 0600 set at open, and read on every later start. A token file that is not TOML with
`token` as its only key and 32 lowercase hex characters as its value
(comments and blank lines are fine), or that has any group or other
permission bit (0600 and 0400 pass), stops the start with an error that
names the file and never quotes its content; nothing repairs or
replaces it (`src/token_file.rs`; `tests/token_file.rs`;
`a_token_file_with_wrong_content_or_mode_fails_the_start`,
`a_start_that_cannot_bind_mints_no_token_file`, `tests/cli.rs`). On Windows
no mode is checked. Guarded `/api/*` requests accept the token only as a
bearer header and compare it in constant time (`src/serve/respond.rs`); a
`?token=` query parameter is not read. Every `/api` route without the token,
or with the right token only in its query, answers 401 and changes nothing
(`law_every_api_route_refuses_a_request_without_the_token_and_changes_nothing`,
`tests/api.rs`). `GET /api/version` sits behind the same guard and reports
the serving machine's hostname (first label only), so a paired client can
name the server; a client without the token does not get it.

Revoking a pairing token means deleting the profile's token file and
restarting: the start mints a new token, and every paired client pairs again.
There is no revocation list and no command that replaces a token. Until the
restart, anyone holding the old token keeps access. Two first starts of one
profile at the same instant can race on the new file; the loser may read it
before it is written and fail its start (a named gap, not handled).
`alix profile rename` moves the token file with the profile and refuses to
overwrite an existing one
(`rename_moves_the_token_file_and_the_token_still_works`, `tests/cli.rs`).

The server uses plain HTTP. The HTML/application shell and `/img/<key>` are
intentionally unauthenticated so a browser can bootstrap; the token protects
only `/api/*`. A token placed in a URL can appear in browser history, logs,
screenshots, or copied links.

The printed launch link `/?token=<t>` is the one address that carries the
token. The web app's two downloads, the share zip and the bug report, fetch
with the bearer header and save the bytes from a short-lived blob address
(`share zip and bug report download with no token in any api address`,
`e2e/tests/adult-downloads.spec.ts`). Both web clients read it, keep it in the browser's `localStorage`
under `alix.token` for that origin (scheme, host and port), and strip it from
the address with `history.replaceState`; they never write it to
`sessionStorage`
(`a reload in a new tab needs no token in the address`,
`e2e/tests/adult-token.spec.ts`, `e2e/tests/kids-token.spec.ts`). The page's
own history then holds no tokened entry
(`the pairing link leaves no tokened entry in the page's history`). The
browser's global history and address-bar suggestions may still keep the
tokened link from the visit itself; that was not tested. The token stays in
the browser until a request is refused with 401, which clears it; there is
no sign-out, so on a shared computer anyone with that browser profile holds
the token until the site's data is cleared. Where the browser refuses storage,
the token is held in the page's memory until the page reloads; the pairing
prompt reloads the page after a token is entered, so there the entered token
is lost. A refusal clears the stored token only when it is still the one the
refused request carried, so a late refusal does not erase a token entered
meanwhile. Only a value of the token file's shape (32 lowercase hex
characters, trimmed of surrounding whitespace) is stored: the prompt refuses
anything else, the launch link's value is then dropped, and a stored value of
another shape is discarded when the page starts
(`smart quotes pasted by mistake still allow another pairing attempt`,
both token specs).

Pictures stay outside the token guard because an `<img>` element sends no
header. What protects them: a key is the first 8 bytes of SHA-256 over a
secret and the picture's path, the secret being 128 random bits from the
operating system drawn at every start, held in memory and never written to
disk or to a log (no log line records a request path); a key therefore comes
only from an API response, which needs the token. A key answers only while
its picture belongs to the active session or to the last deck listing, and
any other key answers 410 with an empty body, telling the requester only
that the key is not current; a current key whose file is
missing answers 404 (`two_launches_give_one_picture_two_keys_and_a_path_hash_answers_410`,
`a_current_picture_key_whose_file_is_missing_answers_404_and_an_unknown_key_410`,
`tests/api.rs`). A leaked address (a screenshot, the browser's history or
developer tools) shows that one picture to anyone on the network until the
picture leaves the session or the server restarts.

`GET /health` is open as well, outside the token and the `Origin` check. It
answers `{"app":"alix","profile":"<name>"}` and nothing else, so anything that
can reach the port learns that alix runs there and under which profile name.
This was accepted so `alix profile list` can tell a running profile from a
stopped one without sending a token: the probe always targets `127.0.0.1`,
and a probe that carried the token would hand it to whatever program holds the
port. The route reveals no version, folder, deck, or progress
(`health_answers_app_and_profile_without_the_token_and_no_version`,
`tests/api.rs`).

The server is an axum router on a Tokio runtime with two worker threads.
Every handler that calls an owner thread or touches the disk runs to
completion on a blocking thread, so a client that disconnects does not cut a
handler short. Connection handling (accepting, idle connections, reading the
request, writing the answer) is asynchronous.

Every body a handler uses goes through one capped collector (`collect_capped`,
`src/serve/body.rs`). It refuses a declared length over the cap before
collecting, and otherwise refuses at the first data frame that would exceed
the cap, without adding that frame to its buffer; a body that ends before its
declared length is refused as incomplete. Every body the server does not read (a route that takes none, a wrong
method, an unknown path, a 401, 403 or 503, a body refused for its size) is
read and discarded in the background from the moment the server drops it
(which can be before the answer is built), until it ends, until the frame that
reaches 128 MiB, or for 30 seconds; the connection stays usable when the body
ended and is closed when a bound stopped the discard. A second, outer layer
does this; the `Origin` and token checks still run before any body byte is
read. Every JSON body, the import text included, passes one central 256 KiB
cap (`json_body`). The exceptions each name their own cap: remote AI request
bodies 256 KiB (4 MiB for the two exam grading calls), a paired progress push
64 MiB, and a ZIP upload 50 MiB (`src/serve/mod.rs`). A body
past its cap is not parsed: every route answers 413 before its handler runs,
and a body that ends before its declared length answers 400. Two laws in
`tests/api.rs` pin this.
`law_every_request_body_read_in_the_server_goes_through_the_capped_reader`
scans `src/serve/` and fails on any body read outside `collect_capped`.
`law_every_post_route_answers_a_body_past_its_cap_without_reading_on` takes
the POST routes from the route table (`ROUTES`), fails on a route missing from its
table of limits, and per route sends a body one byte past its cap while
declaring more (413 without waiting for the rest), a body of exactly the
cap (read), and a body that ends before its declared length (400). A
kilobytes-scale body must reach its handler rather than die at the cap
(`the_body_caps_admit_a_kilobytes_scale_body_on_both_route_families`). A
paired push of exactly the cap is admitted and a body shorter than its
declared length is refused
(`law_review_server_sync_push_cap_accepts_its_boundary_and_refuses_one_more`),
the discard bound is pinned by
`a_refused_body_is_discarded_until_its_byte_bound_or_its_time_bound`
(`src/serve/tests.rs`), and connection reuse after an unread body by
`law_a_request_body_the_server_never_reads_leaves_the_connection_usable`
(`tests/api.rs`). Two
earlier readers bypassed the cap: `/api/choose` (2026-08-02) and, until
2026-12-07, the selection, grade, and trace-grade readers behind
`/api/select`, `/api/browse`, `/api/deck-drawer`, `/api/grade`,
`/api/walk/grade`, and `/api/trace/grade`, which parsed straight off the
socket and kept reading for as long as a client kept sending.

Every `/api/*` request that carries an `Origin` header is refused with 403
unless that header names the request's own `Host`. The check is one layer
in front of the routing. It runs before authorization, before any body byte
is read, and before the handler. Because the 503, `Origin` and token checks
run before routing, a refusal carries nothing the routing adds: a request
without the token gets 401 with no `Allow` header, so it learns no path's
methods (`law_a_refusal_carries_nothing_the_routing_adds`, `tests/api.rs`). It was added while a loopback server could
run without a token, authorized every request, and read a JSON body under
any content type: a page on another site, open in the same browser,
could post to `http://127.0.0.1:<port>/api/...` without a preflight. Against
the server before this check, such a request opened a session through
`POST /api/select` and deleted a deck through `POST /api/library/remove`;
routes that require the `X-Alix-Study-Revision` header were not reachable
that way. The reproduction sent a browser's headers over a socket and did not
use a real browser. A request without an `Origin` header passes, which is
what the phone app and other non-browser clients send, so the check stops a
browser acting for another site and nothing else. The scheme is not
compared, so a TLS proxy must forward the `Host` header. The server sends no
CORS headers and answers no preflight. Regression evidence:
`law_every_api_route_refuses_a_foreign_origin_and_changes_nothing`,
`a_cross_site_simple_request_is_refused_and_changes_nothing`,
`a_request_from_the_servers_own_origin_or_with_no_origin_is_served`
(`tests/api.rs`), and
`an_origin_is_the_servers_own_only_when_its_authority_equals_the_host`
(`src/serve/tests.rs`).

The `Host` header itself is not checked. A hostile domain that re-resolves to
`127.0.0.1` (DNS rebinding) sends a `Host` and an `Origin` that agree, so the
server answers its page as its own; the page shell and `/img/<key>` are
served to it. Every `/api/*` request still needs the token, which the rebound
page does not have.

The pairing token also authorizes paired sync. A holder can export one complete
picker entry, including that person's progress documents, `*.local.*`
sidecars, and `alix.local.toml`, and can replace one progress document only
when its asserted revision still matches. Pulls exclude recent state, root
identity files, backups, temporary files, and conflict copies. Every push must
also echo the stable served-root identity in `X-Alix-Root`; a missing, wrong,
or changed root is refused before the request body or current document is
read. This is a wrong-library guard, not a second credential: anyone holding
the pairing token and current root id has the full sync capability.
The phone checks the served root id's grammar before deriving its paired
directory from it, at pairing and at every open, so a malformed or
path-shaped id from a desktop cannot place the paired tree outside `paired/`.

Remote tutor requests carry client fallback text but resolve their stable deck
and card ids against the desktop's served catalog. A match gives the tutor the
desktop's assembled card and the same grounding as a local tutor call. A
pairing-token holder can therefore make the desktop run its AI CLI rooted at
the local `cite:` root chosen for a served card when that deck's effective
`source_access` setting allows it, with the read tools granted by
`ask::with_source_root`. The effective setting includes a workspace manifest's
override. Unknown, ambiguous, unreadable, or unmatched cards stay card-only,
and no phone-supplied path is used. The same pairing token already authorizes
`/api/remote/ask`; there is no additional per-deck authorization boundary.
Two remote calls write a desktop file, both bounded to the served deck's
personal sidecar (`<deck>.local.md`), never the authored deck, the store, or
any phone-supplied path: a remote note whose card resolved appends its
condensed lines, and a remote card create (`POST /api/remote/ask/card`) on a
served deck appends one card after the local create's validation and dedup
(ADR 0057), bound to the topic of the request's `card_id`, which must name a
card of that served deck (anything else is a 400 that writes nothing); an identical retry of a sidecar card appends nothing and answers
with that card (ADR 0060). A card-only note and a create for an unserved deck write
nothing. A pairing-token holder can therefore append model-condensed text,
steered by the history it sends, and cards of its own wording to a served
deck's sidecar. Regression evidence:
`a_grounded_remote_note_lands_in_the_desktop_sidecar_and_a_card_only_one_writes_nothing`,
`a_phone_drafted_card_is_minted_in_the_desktop_sidecar_and_handed_back_with_its_id`,
`a_remote_tutor_draft_binds_to_the_topic_of_the_named_card`
and `remote_endpoints_never_write_the_server_store` (`tests/api.rs`).

Remote exams resolve a selected desktop deck, and remote generation accepts
web URLs rather than a client-selected desktop path. The remote exam handlers
deliberately avoid the poll path that writes progress. These controls do not
turn pairing into a multi-user authorization system.

A remote exam writes one more desktop file (ADR 0067). Once its questions
exist, the server keeps the generated exam at a fixed path in the served
folder's private state (`.alix/exam/remote.json`) until the phone has fetched
it and closed it, so a restarted server still hands it over. The file is one
`CarriedExam` document: the questions with their key points, the topics and
their fingerprints, the exam ideas document, the deck's catalog name as the
phone sent it, and the names of requested cards the deck does not hold. The
path is not phone-supplied, and a second start replaces a ready exam rather
than adding a file. A close removes the file; one that cannot remove it
answers 500 and the exam is then ready. A generation closed before its exam was
written leaves no file. A file that cannot be read is reported on stderr at
start and left in place; the slot starts idle and the next generation replaces
it. No progress, mastery, or card is written. Regression evidence:
`a_close_that_races_the_keep_leaves_no_exam_file_and_an_idle_desk_after_a_restart`,
`a_ready_exam_survives_a_restart_and_a_deleted_deck_with_equal_question_units`,
`an_unreadable_exam_file_leaves_the_desk_idle_and_the_next_generation_replaces_it`
and `remote_endpoints_never_write_the_server_store` (`tests/api.rs`).

The exam's key points are no longer kept from the phone (ADR 0067). Through
the remote exam calls a pairing-token holder can now:

- read the key points of an exam that waits to be fetched
  (`GET /api/remote/exam/carried` hands over the whole document). Pinned by
  `the_generation_desk_answers_every_request_in_every_state_as_tabled`
  (`tests/api.rs`, which asserts the handed-over exam carries them) and by the
  `carriedreplydto_wire_shape` snapshot (`src/serve/contract.rs`);
- discard an exam that waits to be fetched, by starting another or by closing
  it with its sitting id, which `GET /api/remote/exam` shows. Pinned by
  `the_generation_desk_answers_every_request_in_every_state_as_tabled`
  (`tests/api.rs`);
- have the desktop run grading and remediation on a document of their own
  making, with no deck or exam behind it. A tutor call already starts a model
  call at will, so this is the same kind of spend. Pinned by
  `a_fresh_server_grades_a_request_for_a_deck_it_does_not_serve_and_writes_nothing`
  and `a_remediation_on_a_freshly_started_server_returns_cards_per_topic_number`
  (`tests/api.rs`). One remediation request makes one model call per topic it
  lists, one after another; the number of topics is bounded only by the 4 MiB
  body and a topic number may repeat, and the calls stop when every topic is
  done, when one call fails, or when `POST /api/remote/exam/grading/close` with
  the request's sitting id ends the running call;
- place text in the key-point position of the grading prompt. That call runs
  without tools, so the text reaches a model that cannot fetch or search; it
  is not filtered, and the injection gap listed below applies. Pinned by
  `the_grading_call_names_no_allowed_tool` (`tests/api.rs`) and
  `grading_runs_the_model_without_allowed_tools` (`src/exam.rs`);
- name a deck in a grading request, which selects that deck's workspace
  exam effort when the server serves it and the global one otherwise; the deck
  is not opened. Pinned by
  `grading_uses_the_workspace_effort_for_a_served_deck_and_the_global_one_otherwise`
  (`tests/api.rs`);
- post bodies of up to 4 MiB (answers together up to 256 KiB) to the two
  grading calls, where every other remote body stays at 256 KiB. Pinned by
  `each_refused_grading_request_is_400_or_413_past_its_cap_and_the_desk_is_unchanged`
  (`tests/api.rs`), which accepts a body of exactly 4 MiB and refuses one byte
  more.

### Local server log

Each running server writes its own size-capped log under the platform state
directory, falling back to the data directory on platforms without a state
directory. The file is outside the decks tree and is never included by share
or receive. Alix only writes it: no behavior, recovery path, or diagnostic
reads it back, and Alix has no upload or transmission path for it. Sending a
log is always the user's deliberate attachment to a bug report.

Log records may contain minted deck and card IDs. Default records cover card
selection plus content-free panic locations, AI backend failures, parse-error
classes and line numbers, and HTTP method, status, and broad request area.
They never contain card fronts, backs, notes, tutor or exam text, deck names or
titles, request paths, or deck and source paths, even when verbose targets are
enabled. No logging facade is installed, so dependencies cannot add their own
records. The verbose end-to-end content laws and the real-process rotation law
in `tests/cli.rs` enforce those boundaries. A failing request's message
goes to the response body and the server's stderr, not into the log, with
one exception: a paired-sync failure's message is built without host paths or
user-authored file names (alix's fixed relative file names and minted deck
ids only) and is recorded with its class; the bug-report archive keeps that
record after its redaction pass. The verbose content law covers a sync
failure row and opens the archive.

### Tutorial folder

Opening the tutorial writes the bundled tutorial deck and its sample file
into a folder outside every decks folder, and keeps the tutorial's progress
in that folder's `.alix/` directory. On the desktop the folder is
`tutorial/profiles/<name>/` under the same platform
root as the server log; on the phone it is `tutorial/` in the app's support
directory. Each open rewrites a file only when its bytes differ from the
bundled ones, so edits made there are overwritten. A profile name selects
the folder only after the profile-name validation. Profile names containing
path separators, `.`, or `:` are rejected. A
tutorial walk refuses tutor notes and tutor-made cards (server
`403`, bridge error), so no learner-authored content is written there.
`alix profile remove <name>` deletes that profile's tutorial folder and its
token file (`remove_deletes_the_token_file`, `tests/cli.rs`). Named
profile folders keep different servers' tutorial progress separate
(`src/tutorial.rs`, `src/walk.rs`, `tests/api.rs`, ADR 0062).

### Bug-report archive

`alix bug-report` and `GET /api/bug-report` call one library implementation.
The endpoint is under the existing `/api/*` token guard and returns
`Cache-Control: no-store`. Both surfaces write or download a local ZIP only;
Alix has no submission or upload path. The user must inspect and attach it.

The archive includes bounded current logs and their one rollover, version,
build commit, and platform data, a config rendered after recursively removing every
`prompt` and `extra` key, and deck counts keyed by a SHA-256 hash of the stable
deck ID. By default it includes no deck text. `--include-deck <path>` adds only
that deck verbatim, including its card text and authored notes, and names it in
`report.md`. Personal sidecars, prompts, and responses are always excluded.
Every generated text, config included, passes through one redactor that removes
token values, the home path, and the home directory's user name. `alix
bug-report` redacts the value of every token file in the data directory and
fails, naming the file, when one does not read
(`a_bug_report_holds_both_config_files` and
`a_token_file_that_does_not_read_fails_the_bug_report_naming_it`,
`tests/cli.rs`); `GET /api/bug-report`, which bundles only its own server's
log, redacts that server's token. Structured logs
admit only known-safe fields; a newly added field is excluded until reviewed.
The archive remains potentially identifying through stable deck and card
hashes and operational history, which is why user review remains required.

A paired or localhost API client can invoke irreversible library removal with
the server process's filesystem authority. Client input names only a catalog
row; the Catalog owner resolves it to a validated loose deck, workspace member,
or manifested workspace, and rejects ambiguous names and plain folders. The
Study owner flushes progress first and refuses removal during an active session,
a walk included.
Responses expose only semantic artifact labels and do not persist exact failing
paths in the local log. The adult web app's type-the-name step protects against an
accidental click, not a malicious token holder. Treat a pairing token as
authority to delete served decks and their progress.

### AI provider

AI features execute a provider CLI as a subprocess under the local user's
account. Tool grants are translated into each provider's command-line controls;
provider behavior and enforcement are part of Alix's trusted computing base.
Prompts and supplied context leave the machine for the selected provider.

A provider CLI reads the operator's own instruction file, and Alix suppresses
it. `CLAUDE.md`, `AGENTS.md` and `GEMINI.md` are loaded by their CLIs
regardless of what Alix asks for, so operator instructions shaped replies that
Alix parses strictly, and the operator's hooks, skills and MCP servers loaded
inside the subprocess Alix hands untrusted deck text to. Claude runs with
`--safe-mode`, Codex with `-c project_doc_max_bytes=0`, and Copilot with
`--no-custom-instructions`; each was confirmed by running the CLI against a
planted instruction file and observing the instruction take effect without the
switch and not with it. Codex's `--ignore-user-config` is not equivalent and
does not suppress the instruction file. Gemini 0.57.0 exposes no such switch,
so that backend still loads `GEMINI.md` (`src/backend/claude.rs`,
`src/backend/codex.rs`, `src/backend/copilot.rs`, `src/backend/gemini.rs`).

A grant must bound the provider's available tool set, not merely permit the
tools it names. Permitting is not restricting: a flag that pre-approves a tool
leaves every other tool reachable, so the ambient permissions of the user's own
provider configuration decide what an Alix call can do. On the Claude backend
the bound is `--tools`, emitted for every call including the empty grant, so a
call Alix treats as tool-free has no tools at all (`src/backend/claude.rs`).
Measured on 2026-08-30 against Claude Code by running a subprocess whose
success was observed on the filesystem rather than reported by the model: with
the grant expressed only as `--allowedTools Read Glob Grep`, the subprocess ran
an arbitrary shell command; with the tool set bounded, the same prompt could
not, and a read within the grant still succeeded.

During `alix deck generate` and `alix workspace generate`, Claude and Codex
return structured event streams. Alix
prints fixed status labels instead of model text, tool inputs, tool results, or
partial generated content. It retains stdout for final extraction and
validation, forwards each provider stderr line as a bounded local diagnostic,
and kills the provider process group when the configured absolute or inactivity
limit expires. The inactivity guard is armed only when the selected backend
provides structured progress events; silence from an unstructured backend does
not prove that it is stuck. For deck generation, those backends instead cap the
absolute limit at the configured inactivity value, preserving a bounded wedge
without claiming to observe activity. They expose only generic stdout activity
unless they write a diagnostic to stderr
(`src/ask.rs`, `src/backend/claude.rs`, `src/backend/codex.rs`).

The development-only dual-agent orchestrator also executes provider CLIs as the
local user. It gives Claude Code edit permission and Codex workspace-write
permission inside isolated experiment worktrees, but it is not a security
sandbox. Specs, plans, target repositories, provider configuration, and agent
commands must be trusted. Run evidence may contain source code, prompts, model
output, command output, and filesystem paths, so its external run directory
should be protected like the target checkout (`orchestrator/`).

Live filesystem grounding is opt-in. With `[ask] source_access = true` (or a
manifest override), the tutor browses at most one local `cite:` root per card:
the root of the first locator, in card order, whose key names a local root;
a card without one browses none. A URL root is never browsed
(`CitationRoots::browse_root` in `src/cite.rs`). A root may be any local directory the deck or manifest
declares, absolute ones included, so a received deck can name a wide root;
inspect a received workspace's `cite:` roots before enabling source access.

A deck's frozen sources are a separate grant that needs no `source_access`:
they are verified copies inside the deck's own `sources/<deck-id>/` folder,
loaded through the verified load above at every tutor question. On a backend
that confines file reads (Claude, Copilot) the tutor gets file tools rooted at
that folder alone, and the folder replaces any `cite:` root for that call; the
parent configuration's working folder or source-access grant is never
inherited. The roots file sits in that folder, so its absolute local paths
can reach the AI provider; this is accepted, since it names folders, not
content. A folder `ask::expressible_root` rejects gets no file tools, and
the topic's sources are pasted instead. A backend that does not confine reads
(Codex, Gemini) never receives the sources folder: the card's topic's sources
are pasted into the prompt, and a topic over the backend's prompt limit is not
sent at all (`ask::tutor_sources_for`, `ask::tutor_run_config` in
`src/ask.rs`). A copy that fails verification sends nothing and the answer
says so.

The exam reads only a deck's frozen sources, through the verified load
above, and pastes each topic's copies into that topic's prompt; it never reads
`cite:` roots or cited text, and a copy that is not UTF-8
fails the exam (`DeckSources::texts_of` in `src/sources/manifest.rs`).

With the Claude backend, a call holding file tools and a working folder (the
grounded tutor, a trace build) reads only under that folder's canonical path:
`Read`, `Glob` and `Grep` are allowed by path-scoped rules, and the call runs
with `--setting-sources ""`, so no user, project or local Claude settings file,
including one shipped inside a received tree, can add an unscoped allow rule.
A folder whose path a rule cannot name literally (pattern characters, or any
path on Windows) gets no file tools (`ask::rooted_access`,
`src/backend/claude.rs`). Canary probes against Claude Code 2.1.303 confirmed
that reads outside the folder, through a symlink inside it, and by `Grep`
across another folder are denied. A Copilot call holding file tools gets only
its `view` tool (`--available-tools view --allow-tool view
--disallow-temp-dir`) and runs in the working folder; canary probes against
Copilot CLI 1.0.107 read a file inside the folder and refused `../outside.txt`
and a symlink pointing outside (`docs/results/2026-11-08-exam-sources-probes.md`).
A root `ask::expressible_root` rejects (pattern characters, or any path on
Windows) drops Copilot's file tools, as it does Claude's. A Claude or Copilot
call with no root runs in the process's working folder. Gemini and Codex do
not receive this confinement.

A citation reads only inside its key's root. A locator path is relative and
normalized (no absolute path, drive letter, `..`, `.` or empty segment), and
the symlink-resolved file must lie inside the symlink-resolved root, so
neither a crafted locator nor a symlink in a received tree reads outside it
(`CitationRoots::resolve` in `src/cite.rs`). There is no ancestor retry and no
search for a bare file name, so a mistyped path fails instead of resolving to
a same-named file elsewhere. A URL root is never fetched at review: a passage
under it is served from its frozen object. The page is read at build time
only, when a trace or workspace generation from a URL source grants the
backend `WebFetch` and tells it to fetch the page once (`build_run_config`
and `build_prompt` in `src/trace_ai.rs`, `src/explore.rs`). This is the boundary for Alix's built-in grant. A user can
deliberately widen the provider CLI's permissions through `permission_mode`,
`allowed_tools`, or provider-specific configuration, and then owns that wider
trust decision.
Those keys are layered like every other setting: a profile that does not set
them inherits the shared file's values, so a widened shared setting also
applies to a children's profile unless that profile sets its own.

A feature that runs its own AI subprocess derives that subprocess's
configuration instead of reusing the tutor's. The grounding call that turns a
declared source into a working directory plus read tools,
`ask::with_source_root`, is reached only from a local or paired tutor's ask
path, so no other derived configuration acquires source grounding by that
route. The walk's tutor (`/api/walk/ask`) is such a local path: it grounds the
walked item exactly as review's tutor does, from the card's `cite:` root and
the same source-access setting (`src/serve/jobs.rs`). Deck
generation, trace generation, a workspace source refresh, exam grading, and
workspace icon drawing additionally force the source-access flag off rather
than inheriting it (`src/generate.rs`, `src/trace_ai.rs`,
`src/workspace_update.rs`, `src/exam.rs`, `src/icon.rs`). Deck augmentation
and the backend health probe clear the tool grant and inherit the remaining
fields, which carries the flag inertly; making that explicit is an open item
rather than a settled boundary (`src/augment_ai.rs`,
`src/backend/health.rs`).

A deck's `link:` references are current external context rather than captured
evidence. The tutor's first prompt lists them for the backend to fetch
(`question_prompt` in `src/ask.rs`); a link counts as source context only when
`WebFetch` is an allowed tool and the backend can fetch
(`can_fetch_url_sources` in `src/serve/jobs.rs`). Alix supplies frozen
excerpts regardless. When a card has frozen excerpts and no local root, frozen
deck source, or fetchable link, the answer carries the status "The tutor has
the frozen excerpts, but not the full original source context."
(`FROZEN_ONLY_WARNING`).

Received workspace manifests are untrusted configuration. Before using AI on a
received workspace, inspect `source_access`, `cite` roots, links, citations, and
frozen excerpts. A portable manifest can request source access, and a source
path that exists on the receiving machine may expose more than the sender
intended.
A manifest that does not parse is an error, never a fallback to defaults:
loading the workspace, its decks, or an AI call over them fails, so a broken
`source_access = false` cannot silently yield to the global setting
(`workspace::load_manifest` in `src/workspace.rs`). A manifest that is present
but unreadable, a dangling symlink included, still marks its folder as a
workspace, so tutor source access fails closed with an error
(`workspace::has_manifest`).

### Decks, generation, sharing, and receiving

Authored and generated Markdown pass through the same parser and validation
rules before use. Model output is untrusted until it parses and the user
saves it. Rendering code must continue to treat authored text as
data rather than executable HTML.

`alix share` stages content locally and invokes the separately installed
`magic-wormhole` CLI for transfer. That executable and its protocol
implementation are part of the sharing trust boundary. Staging excludes the
private `.alix/` and `*.local.*` set, temporary and backup-shaped files, hidden
files, and synchronization conflicts. From a workspace root only the manifest,
`decks/`, `assets/`, `sources/` and `augment/` are staged, for share and paired
sync alike, so cited source trees and other root files never leave the machine
(`a_workspace_root_sends_only_its_manifest_decks_assets_sources_and_augmentation`,
`src/share.rs`). Frozen exam sources (`sources/<deck-id>/`) are copies of the
user's own files, so a public share leaves them home unless asked
(`alix share --with-sources`, `with_sources` on `/api/share` and
`/api/share/zip`) and reports how many files it left out, while local
`alix deck copy|move`, paired sync, a workspace update and `alix workspace
generate` merging always carry them: the phone takes exams against its own copy. Every
landing verifies each `sources/<deck-id>/` with `sources::load_verified`
before the deck is written and refuses a tampered or linked copy. The
machine-local roots file `sources/<deck-id>/manifest.local.toml` never
crosses a share or sync boundary in either direction: staging and the sync
listing skip it, receive strips it, a receiver's own roots file survives an
incoming copy, and a pull manifest that lists one is refused by name before
anything is written; a same-machine `alix deck copy|move` carries it with the
folder, since the roots it names are still that machine's
(`tests/travel.rs`; `sync_carries_sources_and_never_the_roots_file` and
`share_zip_omits_sources_unless_asked_and_never_sends_the_roots_file`,
`tests/api.rs`). Receive
strips private state recursively even if the sender used another tool
(`src/share.rs`). Matching `augment/<deck-id>.json`
documents are intentionally shareable generated deck material; unrelated or
orphaned augmentation documents stay home. Frozen `assets/` are intentionally
shareable evidence and may contain proprietary or private source excerpts;
review the staged workspace before sending it. Freezing copies a local image
into `assets/` only from the workspace or one of the deck's local `cite:`
roots
(`an_image_freezes_only_from_the_workspace_or_a_local_cite_root`,
`src/assets.rs`). An `assets/` directory that
no deck in the workspace owns is left out of staging and of a paired pull
rather than failing them, and `alix doctor` warns about it
(`workspace_material_refuses_an_unresolvable_image_and_leaves_a_stray_asset_directory_out`,
`src/share.rs`; `an_asset_directory_no_deck_owns_is_left_out_of_a_workspace_entry`,
`src/sync/server.rs`). A link directly under `assets/`, an `assets/` root
that is itself a link, and an unreadable `assets/` root are refused by
staging, and doctor reports each as an error rather than as left out
(`a_linked_orphan_asset_directory_is_reported_as_a_link`,
`a_linked_assets_root_is_reported_as_a_link`,
`an_unreadable_assets_root_is_a_workspace_error`, `src/cli/doctor.rs`).

Local `alix deck copy` and `alix deck move` call the same single-deck bundle
builder, sanitizer, validator, and installer as wormhole sharing. Copy cannot
carry progress because progress is outside that public bundle. Move handles the
matching progress document separately, publishes and validates the destination
before deleting the source deck, and refuses occupied destination paths or
stable deck-ID collisions (`src/share.rs`, `src/deck_transfer.rs`).

A symbolic link is refused in both directions rather than followed. Staging
refuses a link anywhere it would copy material into an outgoing tree, so the
selected folder bounds what leaves the machine. Landing refuses a received
archive that carries one: an extractor recreates a link the archive carries, so
following one let a sender choose both what appeared in the receiver's decks
folder and which directory the personal-file sanitizer deleted from. The
refusal precedes reading or writing anything the link points at, and precedes
any landing, so no receiver file outside the extraction copy is touched; the
sanitizer still removes private entries within that throwaway copy as it walks,
which is not a preflight of the whole tree. The public
`land_deck_bundle_with_force` holds the same refusal itself rather than
relying on its current callers (Codex). Refusing first also removes an earlier
dependence on whether the extraction directory and the decks directory shared a
filesystem. The command-line folder clobber refusal is pinned by
`receive_a_zip_folder_refuses_to_clobber_an_existing_dest` (`tests/cli.rs`).

A decks root is never itself a workspace, and a profile whose root holds an
`alix.toml` does not load. A received lone file named `alix.toml` would land
in the decks root and stop that profile, and every command that loads all
profiles, until the file was deleted by hand. `receive` and the server's
landing (`share::refuse_received_manifest`) refuse it; a folder that holds a
manifest still lands as a workspace. Pinned by
`receive_refuses_a_lone_workspace_manifest_and_the_profile_still_loads`
(`tests/cli.rs`) and
`a_lone_received_manifest_is_refused_and_a_folder_holding_one_lands`
(`src/share.rs`). Not examined as routes to a manifest in a root: the paired
sync and the mobile bridge.

A paired pull from the desktop applies the same refusal before extraction:
`paired::unpack` scans every archive entry and names any link before it
writes a single file into its staging directory (Codex found that it used
to extract first and refuse only on the later staging walk). Pinned by
`a_received_link_is_refused_before_unpack_materializes_any_entry`
(`src/paired.rs`).
Extraction itself never writes, or changes a mode, through a link entry to a
path outside the destination: two laws in `src/share.rs`,
`unzipping_never_writes_through_a_link_entry_to_a_path_outside_the_destination`
and `unzipping_never_changes_the_mode_of_a_file_a_link_entry_points_outside_to`,
each over a relative and an absolute link target; both fail against a
link-following extractor. `Cargo.toml` requires `zip` 9.1.2 and the
lockfile carries it; the upgrade from 8.6.0 cleared RUSTSEC-2026-0367, -0368
and -0369 against `ZipArchive::extract`.

Received archives, decks, images, URLs, manifests, and source locators remain
untrusted. Sanitizing personal state does not certify the remaining content as
safe or accurate.

## Principal abuse and failure cases

| Scenario | Existing mitigation | Residual risk / operator action |
| --- | --- | --- |
| Another LAN device discovers Alix | LAN is the default; `/api/*` needs the profile's random token. `--local` binds only loopback. | Use only a trusted LAN or put Alix behind a VPN/TLS reverse proxy. Replace a disclosed token by deleting its token file and restarting. |
| A page on another site sends requests to the local server from the learner's browser | Every `/api/*` request with an `Origin` that is not the request's own `Host` is refused with 403 before routing; no CORS headers are sent, so a preflight fails. | DNS rebinding reaches the page shell and `/img/<key>`, which are not checked: the rebound page's `Origin` and `Host` agree. Its `/api/*` requests still need the token. |
| Pairing token leaks through a URL | `/api/*` reads the token only from a bearer header; the web page reads the launch link's token once, keeps it in the browser, and removes it from the address. | Treat the URL as a credential; do not publish screenshots, history, logs, or bookmarks containing it. |
| A paired sync client targets the wrong library or stale progress | The root header is checked before body and document reads; the per-deck revision is compared on the Study owner thread; conflicts write nothing and return the current revision. | A valid token still authorizes bulk entry export and progress replacement for its root. Review the explicit conflict choice and keep independent backups. |
| A paired client removes the wrong library row | Removal resolves only catalog-owned names, refuses active sessions, previews the exact Alix-owned set, and reports partial failures without disclosing host paths. | The token authorizes irreversible deletion. Verify the typed name and preview, keep independent backups, and run `alix doctor` after a partial failure. |
| A deck or page attempts prompt injection | Headless AI runs use explicit tool grants; live source reads require a declared `cite:` root (a trace build reads the first one, local or URL, `CitationRoots::first`; workspace update reads the first local one, `CitationRoots::first_local`; both in `src/cite.rs`). | Provider enforcement varies. Review sources and do not enable source access for untrusted workspaces. |
| A broad `cite:` root exposes unrelated files | No root is inferred; the grant must be explicit. | Keep `cite:` roots as narrow as practical and inspect the workspace `[cite]` table. |
| Syncthing or another tool creates concurrent same-deck progress writes | Per-deck atomic replacement, revision checks, writer warnings, and conflict-file detection. | Different decks are independent; for one deck, keep one active writer, resolve conflict copies manually, and back up before recovery. |
| Sharing leaks personal state | Share filters it; receive strips it again. | Frozen excerpts and ordinary deck contents are still intentionally shared. |
| A support archive leaks credentials or unintended learning content | Prompt keys are dropped, token values are redacted from every generated text, deck identities are hashed, and personal sidecars are never read into the archive. `--include-deck` deliberately includes the one named deck verbatim. Deterministic tests open and inspect every archive entry. | Stable hashes, operational history, and any explicitly included deck can identify a learner or subject. Review the local archive before attaching it. |
| Ordinary Markdown resembles a deck | Discovery requires a valid opening-frontmatter `id` (`deck-<token>`); the retired `alix-id` is an ordinary unknown key that lints and grants nothing, and automatic stamping refuses an uninitialized file without writing. | Run `alix deck init <file>` only for an intended deck. Doctor reports deck-like files that remain ignored. |
| A numeric source range slides onto unrelated text | Every complete citation fingerprints the normalized excerpt and source consumers fail closed on a mismatch. | Review doctor findings before using explicit locator repair; fingerprints detect drift but do not prove semantic support. |
| A received ZIP attempts path traversal | The `zip` crate's extraction rejects unsafe enclosed paths and link targets that leave the destination; alix itself refuses a received archive carrying any link entry before extracting it, and again before the sanitizer walks and before anything is moved; receive then strips personal-state files. | Treat the archive and external transfer tool as untrusted; inspect received content before opening or enabling AI. |
| Malformed or hostile input exhausts resources | Every request body is read through a capped reader: JSON bodies share one central cap, and remote AI bodies, progress pushes, and ZIP uploads have their own; excerpts are capped; authored text is rendered as data and generated math SVG passes an allowlist. | Not every API route, local file, or operation has a global resource quota; avoid untrusted oversized collections. A body the server does not read is discarded until it ends, the frame that reaches 128 MiB, or 30 seconds per connection. Shutdown waits for open connections and running handlers without a bound, so a stalled client can hold it open. |
| A release or dependency is compromised | CI tests source changes; production toolchains are exact and direct Action references use immutable SHAs. Desktop and Android release assets upload with per-asset SHA-256 checksums, and RustSec advisories are scanned nightly (advisory-drift) plus as a blocking `make audit` step at tag time, over both lockfiles. | Hosted runner images, operating-system packages, transitive Action behavior, signed artifacts, SBOMs, and full provenance are not yet a complete release guarantee. |

## Known security gaps

- LAN pairing has no TLS, accounts, roles, revocation list, rate limiting, or
  security audit log.
- The public shell, the image route, and `/health` are outside pairing-token
  authentication and outside the `Origin` check; `/health` names the profile.
- The server does not check the `Host` header, so a rebound hostile domain
  is served the page shell and `/img/<key>`; it cannot call `/api/*` without
  the token.
- The cross-site reproduction and its fix were exercised over a socket with a
  browser's headers, not with a real browser.
- Browser security headers are not applied centrally.
- Profile tokens may be stable and URL bootstrap can expose them through normal
  browser tooling.
- A received workspace can carry AI/source-access configuration that needs
  human review.
- Per-deck state has fsynced atomic replacement, owner and revision checks,
  and conflict warnings, but no general same-deck merge or multi-writer
  transaction protocol; fail-on-Nth fault injection (`src/fsio.rs`'s fault
  seam and the progress and augmentation laws) runs on every platform,
  while the Windows
  directory-entry flush (`sync_dir` is a no-op there) and real power-loss
  testing remain open.
- Provider sandboxes and tool flags differ, and Alix cannot independently prove
  that a provider CLI honored them.
- Only the Claude and Copilot backends bound the available tool set for a
  file grant. Gemini expresses the permission half of a grant and nothing
  more, so an empty grant leaves its CLI default tool set in force; Copilot's
  unconditional `shell,write` denial is the only restriction that survives an
  empty grant. Codex ignores the grant entirely and relies on its own
  read-only sandbox. The Gemini behavior has not been verified by execution
  (`src/backend/gemini.rs`, `src/backend/copilot.rs`,
  `src/backend/codex.rs`).
- Alix builds every model prompt by concatenating its own labels with deck
  content, with no boundary marking which spans are untrusted. Card text sits
  at column 0 alongside `Deck:`, `Front:`, `Answer:` and `Note:`, so a deck can
  write those labels itself and present forged turns to the model; no control
  characters or invisible bytes are needed. Fourteen prompt builders share the
  shape. Measured against the real tutor builder with a forged card and a
  canary, five rounds per backend, scored on an exact-match reply: the Codex
  backend followed the injected instruction once in five, against a five in
  five clean-card baseline, while the Claude default tier, Claude Haiku and
  Copilot did not follow it. So the injection is not universally detected, and
  the backend with the highest baseline compliance is the one that fell. One
  hit in five establishes possibility, not a rate. What a successful injection
  reaches is bounded by the backend's own sandbox and tool grant rather than by
  anything Alix imposes on the prompt. The exam grader, generation and condense
  paths are unmeasured, and Gemini is vendor-blocked. A per-call unguessable
  delimiter around untrusted spans is the intended fix and is not built.
- Authored text is rendered without filtering the Unicode bidirectional
  formatting characters. An unterminated `U+202E` in a card answer reverses
  the rendering of the text after it, across line boundaries, so the learner
  reads one thing while the stored card says another. Measured in Chromium
  against a served deck and on a real Android device against the same deck;
  the clients agree, so this is not a single-renderer defect. The character
  also reaches the backend process unchanged in a tutor prompt, and in a trace
  deck's compression grading prompt, where checkpoint answer lines are the
  rubric by design. A fact deck's own card text is not an exam grading input
  and is unaffected. What is established is that rendered text and transmitted
  text differ; how a provider model treats the character is not established.
  Any deck reaching a reader is in scope, including a received or shared
  workspace and generated output.
- Invisible characters that do render are deliberately preserved in card
  content (bidi embeddings and isolates carry legitimate RTL text), and the
  typed-answer check filters no-ink characters from both sides rather than
  rejecting them. The residual is presentational: preserved formatting
  characters can still shape what a reader sees, so they share the
  untrusted-rendering boundary with the entry above.
- Exact direct toolchain and Action pins now reduce release drift, but runner
  images and transitive build inputs are not hermetic: every dependency build
  script and procedural macro executes with the authority of whoever runs the
  build. Published desktop archives and the APK carry a SHA-256 record and a
  build-provenance attestation signed against the producing workflow identity,
  verifiable with `gh attestation verify`; the install script checks the
  checksum and not the attestation. An SBOM per release, and evidence that a
  release commit rebuilds to equivalent artifacts, are still absent.

## Security regression evidence

The most relevant deterministic checks currently live beside their controls:

- `src/serve/tests.rs`: token scope and authorization behavior, and the
  `Origin` comparison;
- `tests/api.rs`: every `/api/` route refuses a foreign `Origin` and a
  request without the token, and changes nothing; every request body is read
  through a capped reader;
- `src/token_file.rs`, `tests/token_file.rs`, and `tests/cli.rs`: the token
  file's form, mode, minting after the bind, reuse, and failed starts;
- `src/serve/respond.rs` and `src/serve/body.rs`: constant-time token
  comparison, and the capped body collector with its discard bound;
- `tests/api.rs`: picture keys differ between two starts, and a key that is
  not current answers 410;
- `e2e/tests/adult-token.spec.ts`, `e2e/tests/kids-token.spec.ts`, and
  `e2e/tests/adult-downloads.spec.ts`: the web clients keep the token per
  browser, leave no tokened entry in the page's history, and download without
  a token in any address;
- `src/log.rs` and `tests/cli.rs`: local-only bounded logging, content and
  name exclusion, and per-instance file separation;
- `src/bug_report.rs`, `tests/cli.rs`, and `tests/api.rs`: bundle redaction,
  content exclusion, deterministic layout, token-guarded download, and
  cross-surface byte identity;
- `src/library.rs`, `src/serve/study.rs`, and `tests/api.rs`: catalog-resolved
  irreversible removal, owner-serialized progress invalidation, display-safe
  failures, and retained-snapshot regression coverage;
- `src/sync/server.rs`, `src/store.rs`, `src/serve/study.rs`, `src/share.rs`,
  and `tests/api.rs`: paired-sync root and private-projection laws, strict
  revision conflicts, owner-thread commits, exact pre-push backups, bounded
  ZIP copying, streamed archive cleanup, body caps, and root-before-load
  refusal;
- `src/paired.rs` and `mobile/alix/rust/src/api/sync.rs`: the phone's paired
  directory is derived only from a canonical root id;
- `tests/travel.rs`: every lifecycle operation (deck copy, move, remove and
  restore, workspace remove, share and receive, paired pull and remove,
  explore publish, workspace update) carries a deck's `sources/<deck-id>/` with
  it, verified on landing, and never its machine-local roots file;
- `src/deck.rs`: explicit-source precedence and no origin-root inference;
- `src/parser/mod.rs`, `src/stamp.rs`, and `src/workspace.rs`: explicit deck
  identity, byte-preserving refusal, and initialized-only discovery;
- `src/workspace.rs` and `tests/cli.rs`: configured-root containment for
  recursive deck discovery used by bulk exam reset;
- `src/source.rs` and `src/cli/doctor.rs`: fail-closed citation integrity and
  explicit exact locator repair;
- `src/ask.rs`: the tutor's file grant is the deck's sources folder alone
  (`the_tutor_run_configuration_grants_file_reads_only_under_the_sources_folder`);
- `src/sources/manifest.rs` and `src/sources/mod.rs`: fail-closed source
  integrity over every fault from a version bump to a same-bytes symlink
  (`load_verified_fails_closed_on_every_integrity_fault`), and the display
  path and binding grammars as table laws;
- `src/sources/transaction.rs` and `src/sources/commands.rs`: a fail-on-Nth
  fault at every step of a source commit leaves the old or the new manifest
  with every named copy intact, reports whether the manifest was replaced,
  and the next mutating command collects the residue
  (`a_fault_at_every_step_leaves_old_or_new_manifest_with_every_named_copy_intact_and_the_next_command_collects_residue`);
  every refusal leaves the folder byte for byte unchanged
  (`every_source_command_refusal_names_its_cause_and_leaves_state_untouched`,
  including a symbolic link out of a root); a linked deck folder is refused
  and nothing behind it is collected
  (`a_linked_deck_folder_is_refused_and_nothing_behind_the_link_is_collected`);
  a fault at every step of `update --keep-results` lands in one of four
  states (manifest old; manifest new with stale results and a commit error;
  store write failed, the error naming both topics; store written) and no
  fault re-keys a result before the manifest is in place
  (`keep_results_names_the_topics_it_could_not_keep_when_the_store_write_fails`);
- `src/locator.rs` and `src/cite.rs`: locator grammar (relative, normalized
  paths only) and containment of every resolved citation inside its root;
- `src/workspace_update.rs`: update-manifest member containment, accepting a
  member path only when every component is `Normal`, so a rooted or
  Windows-prefixed member cannot survive the join onto the workspace root;
- `src/fsio.rs` and `tests/cli.rs`: permission-preserving, symlink-respecting
  file replacement shared by every deck and progress writer, including each
  `alix doctor` repair;
- `src/share.rs`: outgoing filtering, defensive receive sanitization, and the
  refusal of a symbolic link on every staging and landing path, held over HTTP
  by `tests/api.rs` and over the command line by `tests/cli.rs` because each
  client lands an archive by its own route;
- `src/deck_transfer.rs`: local transfer preflight, private progress handling,
  destination-first publication, and source-deletion rollback;
- `src/state.rs` and `src/workspace.rs`: typed user-file and workspace-file
  routing by stable deck ID;
- `src/store.rs` and `src/augment.rs`: per-deck atomic replacement, committed
  revision tracking, retryable partial aggregate saves, writer markers, and
  sync conflicts;
- `src/fsio.rs`: durable file replacement (data and directory-entry sync
  around the rename), committed-error reporting, and deterministic
  fail-on-Nth operation injection shared by every state, deck, and manifest
  writer;
- `src/ask.rs`, `src/backend/claude.rs`, and `src/backend/codex.rs`: bounded
  generation diagnostics, partial-output redaction, event-driven inactivity,
  and provider process-group termination;
- `src/backend/claude.rs`: every grant, the empty one included, bounds the
  provider's available tool set and not only its permissions;
- `src/generate.rs`, `src/trace_ai.rs`, `src/workspace_update.rs`,
  `src/exam.rs`, and `src/icon.rs`: the configuration each AI subprocess is
  derived with, pinned as an exact table over the tool grant, the tool root,
  and the refusal to inherit a parent source-access grant;
- `src/ask.rs`: the tutor's browse grant, pinned as an exact table over the
  tool grant and the tool root (the deck's sources folder, never a parent
  working folder or `cite:` root) for every way the tutor reads sources;
- `src/generate.rs`: a deck generated from one file binds only that file, and
  any other listed path refuses the reply with nothing placed
  (`single_file_generation_refuses_another_file_or_a_missing_list_and_keeps_nothing`);
- `src/trace_ai.rs`: generated snapshot provenance; and
- `src/math.rs` and renderer tests: validation and sanitization of generated
  math SVG.

A change to a listed boundary must update its regression tests, this threat
model, the public manual when behavior changes, and an ADR when it changes a
load-bearing security decision.
