# alix JSON API — the thin-client contract

This documents the HTTP+JSON surface that `alix`'s own web app consumes, as the
contract for any other client (native mobile, alternative web UIs). The library
crate is the single source of logic; this server surface is a thin consumer, and
so is every client.

> **Teeth.** Every response shape below is pinned by full-object snapshot
> tests (`mod contract` in `src/serve/contract.rs`); the pinned examples are emitted to
> `tests/contracts/*.json` — the canonical machine-readable examples, and the
> input corpus for client-model codegen (e.g. quicktype → Dart). A shape
> change fails CI and names the section here to update. Code, this file, and
> the CHANGELOG move in one commit.

## 0. Stability & versioning

- The contract version is the crate version at the commit you are reading this
  file from — the doc has no version of its own; git does that job.
- alix is **pre-1.0**: breaking changes are allowed and land as **Breaking**
  entries under `CHANGELOG.md`'s Unreleased/release sections. Code, this doc,
  and the CHANGELOG move in the same commit.
- **Clients MUST ignore unknown fields.** New response fields appear without
  notice; that is not a break.
- **Enum vocabularies are open sets unless marked closed.** New `mode`, `state`,
  augment-target, or phase values may appear; switch statements need a default
  arm. Closed sets are marked *(closed)* below.
- Fields marked *(presentational)* exist for alix's own web page (tree glyphs,
  icons, key hints). They are on the wire and stable enough to render, but
  native clients should not build logic on them; they may change with UI work.

## 1. Connecting

- Default bind: `0.0.0.0`, port `7777` (profile `[serve] port`, `--port`).
  `--local` binds only `127.0.0.1`. Every server requires its profile's
  pairing token, local or not.
- The token lives in its own file, `<data-dir>/tokens/<profile>` (Linux:
  `~/.local/share/alix/tokens/<profile>`): TOML with the single key
  `token`, 32 lowercase hex characters (128 random bits), mode 0600 on
  unix. The first start of a profile mints it after the port is bound;
  every later start reads it. On reading, comments and blank lines are
  fine, but a file that is not TOML with `token` as its only key and 32
  lowercase hex characters as its value, or that has a group or other
  permission bit set (0600 and 0400 pass), stops the start with an error
  naming the file; nothing repairs it. Deleting the file and
  restarting replaces the token. A LAN start prints the pairing URL and
  triple:

  ```
  On another device, open in a browser:
    http://<this-machine's-IP>:<port>/?token=<hex>
  Or pair the app with:  host <IP>  port <port>  token <hex>
  ```

- There is no discovery endpoint (no mDNS, no `/api/ping`); host/port/token are
  handed to a client out of band from this printout — which also renders the
  pairing URL as a terminal QR code, with the machine's real IP.
- Several instances can serve side by side: each `alix profile <name>` owns
  one decks root and has its own port and token. Each instance is its own
  host/port/token triple to pair against.
- `GET /api/version` →
  `{"version":"0.9.0","commit":"c152742caa38","root_id":"root-00000000000000000000000000","profile":"study","host":"study-box"}`
  is the cheap "am I talking to alix, and which served folder" check. `profile`
  names the launch profile serving this root and is always a string; `host` is
  the serving machine's hostname without its domain, `null` when the system
  reports none. A client names the server `study@study-box` when both are
  available, or `study` when the hostname is unavailable.

## 2. Authentication

- Every server has a token, and **only `/api/*` is guarded**. The page
  shell (`/`, `/theme.css`, `/theme.js`, `/alix-logo.js`, the composed
  `/review.css`, `/review.js`, `/kids.css`, `/kids.js`, and
  `/fonts/<name>.woff2`) and `/img/<key>` stay open: the browser must
  bootstrap from the `?token=` URL, and `<img>` tags cannot send headers. Treat `/img` URLs as
  unauthenticated on the LAN by design. A key is derived from the picture's
  path and a secret the server draws at every start, so it cannot be
  computed without an API response, and it changes with every restart.
- `GET /health` is open too, with no token and no `Origin` check: it lets
  `alix profile list` tell a running profile from a stopped one without
  sending a token. It answers 200 `HealthDto` and names the profile to
  anything that can reach the port; it reveals no version, folder, or deck.
- Present the token as an `Authorization: Bearer <token>` header. A
  `?token=` query parameter on `/api/*` is not read: a request that carries
  the token only there answers 401. The launch link's `/?token=` is read by
  the page, which stores it and sends the header.
- Comparison is constant-time. Failure → **401** with an empty body.
- **Foreign origins are refused.** Before the token check, any `/api/*`
  request that carries an `Origin` header is answered **403** with
  `RefusalDto` (`{"error":"foreign origin"}`) unless the header is `http://`
  or `https://` followed by exactly the request's `Host` value (ASCII
  case-insensitive; the scheme is not compared). A request without `Origin`
  passes. A reverse proxy must forward the browser's `Host` header.

## 3. Conventions

- JSON keys are the Rust field names verbatim; no renaming layer.
- **Query values are decoded as a form:** `%XX` escapes and `+` as a space,
  on every route that reads a query. A query that names a key the route
  reads twice answers 400; a key the route does not read is ignored, named
  once or twice. An escape that is not two hex digits, or one that cuts a UTF-8
  character, does not refuse the query: the route answers as it does for a
  name it does not know (`?sitting=%GG` on `GET /api/remote/exam/carried`
  answers 404; sync pull, sync push, share ZIP and receive ZIP answer 400).
- **Documented keys are present by default.** Optional values serialize as
  `null` rather than being dropped ("nullable" in the tables means
  null-possible). Some keys are omitted entirely when absent instead; each
  such key says so in its own table row, so read the row rather than a list
  here, and treat a missing key as `null`.
- Responses: `Content-Type: application/json; charset=utf-8` and
  `Cache-Control: no-store` on all JSON. No ETags, no conditional requests.
- Every response whose size is known carries `Content-Length`, whatever its
  size; none is chunked. There is no `Server` header.
- **No CORS headers.** A browser-based client must be served by alix itself
  (same origin). Native clients are unaffected.
- **Errors are bare status codes with empty bodies unless an endpoint names a
  structured exception.** Library removal returns `RemovalFailureDto` after a
  partial destructive result. Paired sync returns `SyncRootDto` for a root
  mismatch, `SyncConflictDto` for a revision conflict, and `SyncFailureDto`
  for every 500 (as does `GET /api/version`). A foreign `Origin` returns
  `RefusalDto` (§2). These bodies let a client
  explain the refusal without exposing a host path.
  `400` is overloaded (malformed body, unknown deck name, store failure —
  per-endpoint meaning in §5). `409` = "no active session/exam/trace/walk of
  the kind this endpoint needs", or on a walk route a stale
  `X-Alix-Study-Revision` or a hint the current item cannot open. `401` =
  bad/missing token. `403` = a request with a foreign `Origin` (§2, `RefusalDto`), or an
  adult-only endpoint (§4.5) called while `[serve] audience = "kids"`. `404` = unknown
  route, or a current picture key whose file does not read. `405` = a known
  path called with a method it does not take; the `Allow` header lists the
  methods it takes (a read-only GET route also takes HEAD, §3.1). `410` = a
  picture key that is not current (§5 Images). `413` = a declared body over
  the route's cap (§3.1). `503` = a background owner thread is gone and the server is
  draining; the request was fine, so it is the one error worth retrying as-is.
  Clients should not assume other bodies stay empty forever; a JSON
  `{"error": ...}` body may be added pre-1.0.
- **A bare deck name that occurs in more than one container is a 400**
  (ambiguous) — use the qualified `<workspace>/<file>` key instead, which
  always resolves.
- **The polling pattern** (ask, exam, augment): a POST kicks a
  background thread and returns immediately with `thinking`/`busy` true; poll
  the matching GET until it clears, then read `error` or the results. alix's
  own client polls at 400 to 600 ms depending on the family (tutor 400, exam
  and augment 600). `elapsed` (seconds, nullable) is progress
  feedback for the in-flight call.

### 3.1 Transport behaviour

- **Methods.** A read-only GET route also answers HEAD, with the GET's
  status and headers, `Content-Length` included, and no body. A GET route
  whose handler can change state (write a file, start or land background
  work, take a one-time status, or move a session) answers HEAD with 405,
  and its `Allow` header leaves HEAD out: `/api/state`, `/api/decks`,
  `/api/version`, `/api/sync/entries`, `/api/sync/pull`, `/api/generate`,
  `/api/receive`, `/api/ask`, `/api/exam`, `/api/augment`,
  `/api/trace/ask`, `/api/walk/ask`, and `/api/remote/ask`. Every other GET
  route answers HEAD. A known path called with any other method it does
  not take answers 405 with an `Allow` header. The
  503, `Origin` and token checks run before routing, so a refusal (401, 403,
  503) never carries an `Allow` header: a request without the token learns
  nothing about a path's methods.

- **Body size.** A declared `Content-Length` over a route's cap is answered
  413 at once, without reading the body; a body of exactly the cap is read.
  A body that ends before its declared length is answered 400. Both answers
  come before the route looks at the body, so they are the same on every
  route that reads one.
- **Unread bodies.** Every request body the server does not read (a route
  that takes none, a wrong method, an unknown path, a 401, 403 or 503, a body
  refused for its size) is read and discarded in the background from the
  moment the server drops it, which can be before the answer is built,
  until it ends, until the frame that reaches 128 MiB, or for 30 seconds.
  So a client that sent `Expect: 100-continue` can be told to send a body
  the server is about to refuse or ignore. When the
  body ended, the connection stays usable for the next request; when a bound
  stopped the discard, the connection is closed.
- **Headers before the body.** `POST /api/sync/push` checks its headers
  (`X-Alix-Root`, `X-Alix-Pulled-Revision`) before reading the body. The
  other routes read the body first and then check what they need: a missing
  or malformed `X-Alix-Study-Revision` (400) on `POST /api/grade`,
  `/api/choose`, `/api/hint`, `/api/confidence`, `/api/ask`,
  `/api/walk/choose`, `/api/walk/grade` and `/api/walk/hint`; the kids
  audience (403) on `POST /api/ask/card/create`,
  `/api/walk/ask/card/create`, `/api/remote/ask/draft` and
  `/api/remote/ask/card`. A complete request gets the status it got before;
  a client that sends headers and then withholds the body waits for it. The
  `Origin` and token checks (§2) still run before any body byte is read, on
  every `/api/*` route; a second, outer layer then discards what was not
  read.
- **Behaviour of the HTTP layer that no test pins.** An absolute-form request
  target (`GET http://host/api/decks HTTP/1.1`) is routed and guarded by its
  path. Some request-target bytes are refused with 400 before any handler
  runs. A
  connection that never finishes its request head stays open and holds a
  shutdown open.
- **Shutdown** waits for open connections and running handlers without a
  bound; any connection discarding an unread body (above) adds at most 30
  seconds. An owner thread that fails stops the server accepting new
  connections at once; only requests already in flight get `503`.
- **A panic in a handler** answers that request `500`, and is kept even when
  its client has gone. The server keeps answering until it is stopped, and
  the process then ends with the panic.
- **`--log http`** records `at=<ms since start> took=<ms>` per request.
  `took=` runs from the start of the request to the point where the response
  head is built, so it includes reading the request body and any wait for a
  handler thread, and not the transfer of a large response body.

## 4. Flows

### 4.1 The review loop

1. `GET /api/decks` → the picker catalog (`DeckListDto`). Names never contain
   filesystem paths, and requests cannot construct paths — but only a
   **deck** row's `name` is a key `/api/select` accepts; a group row's name
   (`is_workspace`, or a folder) is a container, not a session (see
   `DeckItemDto.name`). `DeckItemDto.selectable` says this on the wire
   directly, so a client no longer has to infer it from `is_workspace`.
2. `POST /api/select {deck, topology?, region?, depth?, cram?, skip_introduction?, session?, track_confidence?}`
   builds a session. **The response is either a `StateDto` or a
   `TraceSessionDto` — branch on `kind` (`"review"` | `"trace"`) before anything
   else.** A trace deck traces; a fact deck reviews. `depth` is
   `"recognize" | "recall" | "reconstruct"` *(closed)*; omitted → the deck's
   remembered last depth. `cram` (default false) also queues cards that
   aren't due (a due card still grades as a normal review).
   `skip_introduction` (default false) serves a fresh card for a grade
   instead of an introduction: `introducing` is never true, no introduction
   pick is built, and the first `/api/grade` is the card's first learning
   event (`introduced_ms` stays unset, which the store already allows). `session`
   overrides `max_session` (the cards one sitting serves) for this launch; its
   new-card share stays the instance's `new_cards_percent`.
   `track_confidence` switches the deck's stored confidence tracking on or
   off before the session starts; omitted keeps what is stored.
3. Render from `StateDto` (`phase:"review"`, `card`, `mode`, `depth`, counts).
   Every `StateDto` carries `study_revision`, the monotonic identity of the
   current review transition. **Echo it in the `X-Alix-Study-Revision`
   header on every card-relative POST** (`/api/grade`, `/api/skip`,
   `/api/introduce`, `/api/check`, `/api/choose`, `/api/hint`,
   `/api/confidence`, `/api/remove`,
   `/api/restart`, `/api/ask`, `/api/ask/note`,
   `/api/ask/card/draft`, `/api/ask/card/create`). A missing or malformed
   header is a 400. A stale revision is a 409 and mutates nothing, so
   retrying a request whose reply was lost can never grade the next card;
   on a 409, refetch `GET /api/state` and continue from its fresh
   `study_revision`.
   For typed checks call `POST /api/check {lines}`; whether the lines pair
   by position (`typeline`) or match in any order is derived server-side
   from the card's mode, never sent by the client. A position-paired check
   grades the submitted prefix: it returns one result per line SENT, in the
   same positions, so a client submitting one field at a time can tell
   progress from completion, and `passed` stays false until the sent count
   equals the number of `line` steps in `answer_steps`. A line sent beyond
   that count is not truncated away: it comes back with an empty `expected`
   and `passed: false`, so a client one field out of step sees the mismatch.
   **`lines` carries one entry per gradeable `line` step, not per `back`
   line**: a quotation or a table owns no field, so sending a blank for it is
   one field too many, not a position to skip. A card whose whole answer is a
   quotation or a table has nothing to type and never reaches a typing mode;
   a cloze card's hidden spans are exact text even when a span is `>`. The
   target is the deck's authored answer: a `format` reshape changes what a
   reveal mode shows, never what a typed check expects. For a choice pick call
   `POST /api/choose {index, card}` (single answer) or
   `POST /api/choose {indices, card}` (select-all, when the state carried
   `choices_multiple`), where `card` is the `card.id`
   of the card the pick was made on: the revision proves the client saw a
   transition, the id proves it is answering the card it rendered, and a pick
   naming any other card is a 409. A submission whose shape mismatches the
   served question (an `index` against a select-all, `indices` against a
   single answer, both, or neither) is a 400. **Both are evidence only**: they
   report input-vs-expected and leave the session on the same card. Nothing
   is recorded yet.
4. `POST /api/grade` is **authoritative**: `{grade: "failed"|"partly"|"passed"}`
   *(closed)*, or `{covered, total}` for the explain-keypoints rubric. It
   applies the grade, saves progress, and returns the next `StateDto`.
   **After a correct Recognize pick, offer the learner a demote.** The pick
   feedback is evidence, not a grade, so a learner who guessed right should be
   able to say so: alongside the commit action, send `{grade: "failed"}`
   instead. Both shipped clients do this with a quiet "I guessed" control
   (`web/alix/review/study.js`, `mobile/alix/lib/review/review_card.dart`), and
   neither auto-continues, so the learner always has the last word. Nothing in
   the protocol enforces it, which is why it is written down here: a client
   that omits it silently records lucky guesses as knowledge, and the guess
   rate is highest exactly where the option count is lowest.
   Other transitions: `/api/skip`, `/api/introduce` (acknowledge a new card the
   learner has no recorded attempt on), `/api/remove` (mark for deck-file
   removal), `/api/restart`.
5. `GET /api/state` re-checks server-side due-ness (a missed card can cool back
   in) — poll it on the summary screen. Session end is `phase:"done"` on the
   same `StateDto`; there is no separate finished flag.
6. `POST /api/deselect` returns to the select phase.

### 4.2 The trace (trace decks)

`TraceSessionDto` drives a predict-and-verify loop: `phase` cycles
`"predict"` → `"reveal"` → … → `"done"` *(closed)*. Submit a prediction with
`POST /api/trace/predict {text}`; grade with `POST /api/trace/grade {delta}`
where `delta` is a single key `"n"|"p"|"f"` (got it / partly / missed it —
the same letters as the review grade keys). `POST /api/trace/restart`
retraces; `POST /api/trace/leave` exits and, like every closer, returns the
picker `StateDto`.

### 4.3 The exam

An exam is written ahead, then taken. `POST /api/exam/generate {deck,
needs_work_only?}` starts writing the questions in the background (several
may run, one per deck); `GET /api/exam/preparing` reports them, and `POST
/api/exam/generate/cancel {deck}` stops one. All three reply with
`PreparingJobsDto`, the full job list after the server handled the request.
Requests in flight together may be handled in a different order than they
were sent, so a client applies a reply only when its `sequence` is higher
than the last one it applied. The finished exam is kept in the deck's store, so it survives
leaving the page and restarting the server; the deck row's `exam_prepared`
says a current one is there. Questions are written one topic at a time, each
from that topic's frozen source copies alone. With `needs_work_only: true` the exam covers only the
topics that have not passed (needs work, unexamined), read from
the server's own store; when every topic has passed, or none has, it covers
all of them.

`POST /api/exam/start {deck}` → `ExamDto` opens the prepared exam in
`"answering"`, at the first unanswered question, with earlier answers kept;
`phase` then walks `"grading"` → `"results"` (→ `"remediating"` →
`"remediated"`). Poll `GET /api/exam` while `thinking`. `POST
/api/exam/answer {text, goto?}` saves and moves; an answer locks once the
learner moves on from it non-empty, and a locked answer is not changed.
`POST /api/exam/grade {text}` submits the last answer and starts grading;
grading uses the prepared exam up. `POST /api/exam/remediate` generates
remediation cards for each failed topic whose answers missed key points, one
call per topic, each card bound to its topic in the personal file; `POST /api/exam/close` →
`StateDto`. A prepared exam is current while every topic it asks about is
still examined over the same sources; otherwise start answers 409 and keeps
it, and generating again rewrites only the changed or new topics, keeping the
other topics' questions and answers. When grading settles, each examined
topic's result is recorded under its topic id with the source fingerprint it
was examined over; whether the sitting may set a standing was decided once at
its start (the review condition), together with the evidence stamp a standing
records.

### 4.4 Augment

`POST /api/augment/open {deck}` → `AugmentDto` (coverage rows per target).
`deck` may also name a **workspace or folder**: the screen then covers the
union of every member's cards, and the rows gain the workspace-only `icon`
target (0/1-covered by whether an emblem exists).
`POST /api/augment/generate {targets: [{target, with?}]}` kicks a batch, each
entry carrying its own optional guidance steer (poll `GET /api/augment` while
`busy`); the `AugmentDto` reports batch progress via `queued`, `done`, and
`failed` as the targets run one at a time.
`POST /api/augment/remove {target, topology?}` deletes cached content;
`POST /api/augment/close` → `StateDto` (409 when no augment session is open;
opening a review, browse, or walk ends one). Target names are an open set
(currently include `choices`, `notes`, `questions`, `keypoints`, `format`, `topology`, `icon`).

### 4.5 Ask (the tutor)

`POST /api/ask {question}` starts a call; poll `GET /api/ask` while
`thinking`; the growing `transcript` carries the whole exchange.
`POST /api/ask/note` condenses the exchange into a deck note. The trace has its
own mirror: `/api/trace/ask`, `/api/trace/ask/note`, `GET /api/trace/ask`, and
so does the walk (§4.13): `/api/walk/ask`, `/api/walk/ask/note`,
`/api/walk/ask/card/draft`, `/api/walk/ask/card/create`, `GET /api/walk/ask`,
always about the walk's current item and minting into the walked deck. The
walk's card routes take no `X-Alix-Study-Revision` and `403` for a kids
audience like their review counterparts. On the tutorial walk (§4.13) the note
and both card routes answer `403`; asking stays open.
Frozen excerpts are always supplied as evidence. When the tutor is given
none of the deck's frozen sources (`sources/<deck-id>/`) and neither a
readable local `cite:` root nor a fetchable `link:` URL is available, `status`
carries a deterministic warning that the tutor has only the frozen evidence
rather than the full current source.

`POST /api/ask/card/draft` asks the tutor to distill the conversation into one
draft card, following the same polling pattern: it starts a background call
and returns immediately, `thinking` while it's in flight; poll the shared
`GET /api/ask` and read the result off the response's `draft` field
(`DraftCardDto`), which persists there until the subject changes. `POST
/api/ask/card/create {front, back}` (`CreateCardReq`) mints the learner's
edited version of that draft into the deck's personal file
(`<deck>.local.md`), never the authored deck, bound by a `<!-- topic: -->`
line to the topic of the card the review is on; synchronous, no polling. Both endpoints are adult-only (`403` when
`[serve] audience = "kids"`) and both require an active review (`409`);
`/api/ask/card/create` further `409`s when the review has no current card,
and rejects an unparseable body with `400`. Success is `200` with `{"id":
"card-<token>"}` (`CreateCardResp`), not `201`: alix's JSON responder
always answers `200` on success, so "created" is expressed by the DTO shape,
not the status line. A duplicate (the card's canonical content already exists
in the deck or its personal file), malformed front/back (empty after
trimming, or not exactly one well-formed card), a topic id two topics of the
deck share, or a current card whose topic has no id is `422`. A deck file
that no longer loads is `500`, with nothing written.

### 4.6 Import

`POST /api/import {name, text, dest?}` → `ImportDto`, synchronous. `name`'s
extension picks the path: `.tsv` converts (Anki export, via
`import::tsv_to_deck`), `.md` lands as a deck as-is; anything else is 400.
`dest` names a workspace/folder row (absent/empty → the served root) — the
same resolution map `/api/select` uses, never a client-supplied path. Unlike
`generate`'s lenient save, an upload that doesn't parse is rejected outright:
400, and the file is removed rather than kept around invalid — the original
upload still exists on the user's device, so nothing is lost.

### 4.7 Generate

`POST /api/generate {url, guidance?, dest?}` kicks a deck generation from a
web page — the first polled job of this family, following §3's polling
pattern: poll `GET /api/generate` while `phase:"generating"`, then read
`error` or the result. `url` must be `http://`/`https://`; the web surface
generates from URLs only — unlike the CLI's `alix deck generate`, which also
accepts a local path, since a LAN token holder must not be able to point the
server's AI at the server's own filesystem. `guidance`, when non-empty,
replaces the configured `[generate] extra` steer for this job only. `dest`
resolves exactly like `import`'s (§4.6). Unlike `import`, placement is
**lenient**: a generated deck that fails to parse is still saved, with the
problem reported in `error` — nothing costed by the model call is thrown
away. A destination name collision is checked before the model call, not
just at save time: if `dest` already has a same-named deck, `POST` responds
immediately with an error-phase `GenerateDto` and no job, so the collision
costs nothing. Only one generation runs at a time — `POST` while one is in flight is
409; a **finished** job (an `error` or `done` phase) is replaced by the next
`POST`. `POST /api/generate/close` clears the job unconditionally; a
still-running worker finishes into a discarded channel, the same as leaving
Augment.

### 4.8 Share

`POST /api/share {deck?, with_sources?}` stages a row and starts a `wormhole send` on it,
following §3's polling pattern: poll `GET /api/share` while
`phase:"staging"`/`"code"`, then read `error` or `"sent"`. A folder includes
only augmentation documents whose stable IDs match its initialized decks and
recursively excludes `.alix/`, `*.local.*`, temporary files,
backups, hidden files, and conflict copies. A single
deck with augmentation, deck-owned assets, or carried sources travels in an
internal bundle containing the `.md` file, `assets/deck-<token>/`,
`augment/deck-<token>.json`, and `sources/deck-<token>/` when present.
Progress never travels. Each deck's frozen exam sources
(`sources/deck-<token>/`) are copies of the sender's own files, so they stay
home unless `with_sources` is `true` (default `false`); without them the
receiver cannot take the exam, and `ShareDto.sources_omitted` counts the
source files left out. The machine-local roots file
`sources/deck-<token>/manifest.local.toml` never travels. `deck` is the same resolution-map name
`/api/select` uses; absent/`null` shares the served root. `phase` walks
`"staging"` (job started, no code yet) → `"code"`
(`code` set, show it to the other side) → `"sent"`, or `"error"` at any
point, including a spawn failure (`wormhole` not installed), which still comes
back as an error-phase `ShareDto` with the install hint, not a bare error
status. Only one share runs at a time: `POST` while one is in flight is 409; a
**finished** job (an `error` or `sent` phase) is replaced by the next `POST`,
mirroring Generate. `POST /api/share/close` cancels an in-flight transfer
(kills the wormhole child) and clears the job unconditionally.
`GET /api/share/zip[?deck][&with_sources=1]` is the offline fallback:
synchronous, no polling, it stages the same way and streams back a `.zip`
instead of a wormhole code.

### 4.9 Receive

`POST /api/receive {code, dest?}` starts a `wormhole receive` for the given
code into a scratch dir, following §3's polling pattern: poll `GET
/api/receive` while `phase:"receiving"`, then read `error` or `"done"` (the
landed name plus any `stripped` private state, recursively sanitized under the
same rules as §4.8, that leaked in because the sender didn't use `alix share`).
An internal single-deck bundle validates and lands the member's SHA-256-named
assets before the `.md` file, then adopts its matching augmentation into the
destination content root; it never adopts progress. `dest` resolves exactly
like Generate's (§4.7). Landing never
overwrites: an existing entry of the same name at `dest` is an `error`, not a
silent replace. Only one receive runs at a time: `POST` while one is in flight
is 409; a **finished** job (an `error` or `done` phase) is replaced by the next
`POST`, mirroring Share. Spawn failure (`wormhole` not installed) also surfaces
as an error-phase `ReceiveDto` with the install hint, never a bare error status.
`POST /api/receive/close` cancels an in-flight transfer (kills the wormhole
child) and clears the job unconditionally.

`POST /api/receive/zip[?dest]` is the offline fallback: synchronous, no
polling, it takes a `.zip` archive as the raw request body (§8) instead of a
wormhole code, unpacks it, lands it the same way, and responds a `"done"`-
phase `ReceiveDto` (`elapsed: 0`).

### 4.10 Library removal

`POST /api/library/remove/preview {name}` resolves a loose deck, a workspace
member, or a manifested workspace through the catalog and returns
`RemovalPreviewDto`. Unknown and ambiguous names, plus plain grouping folders,
are 400. The response states how many decks and cards with progress are at
stake, the earliest review timestamp, dependents, and the exact Alix-owned
artifact labels. Labels are semantic and display-safe, never absolute host
paths. Preview flushes pending progress first and returns 500 if that flush
fails.

`POST /api/library/remove {name}` performs the previewed irreversible removal
only while the Study owner is idle; an active review, browse, exam, trace,
tutor, or augment session returns 409 without changing files. A loose deck or
member loses its deck text, progress, frozen assets, augmentation, and `.bak`
siblings. A workspace composes that rule across initialized members, then
removes its Alix-owned workspace state and manifest. Ordinary source files and
uninitialized Markdown remain, and the workspace and `decks/` directories are
removed only when empty. An external workspace store loses only the matching
member progress documents, never the store root or unrelated state.

Success returns `RemovalDto`, drops matching recent entries, invalidates every
in-memory progress projection that could cover the removed target, and refreshes
the catalog. Deletion is deck-first and sequential. A mid-set failure returns
500 with `RemovalFailureDto`; `completed` and `failed` let the client report the
partial result, and `recovery` points to `alix doctor`. The server log retains
the operation's request timing but never the exact failing path. Retrying is
safe to attempt after following the recovery instruction, but removal has no
undo and completed artifacts are not restored.

### 4.11 The remote surface (paired thin clients)

A paired phone, or any other native client, can borrow the desktop's AI
backend for the tutor, the AI exam, and deck generation over
`/api/remote/*`, instead of needing a model CLI of its own. **The iron rule:
no endpoint under `/api/remote/*` ever writes the server's own store,
session, decks, or recent list.** These handlers only compute an answer and
hand it back: a result leaves the server only as the HTTP response, never
onto disk, with three bounded exceptions. A remote note whose card the
desktop serves is also appended to that deck's personal sidecar (see the note
call below), so the desktop holds it and the next sync pull carries it to the
phone. A card created through `POST /api/remote/ask/card` on a served deck is
appended to the same sidecar. A generated exam waits in the served
folder's private state (`.alix/exam/remote.json`) from the moment its
questions exist until the phone closes it or a new exam start replaces it
(see the exam calls below), so a restarted server still holds it; a close
whose file cannot be removed answers 500 and the exam stays.

A remote tutor turn is stateless on the server: `POST /api/remote/ask
{card, history, question}` re-sends the card's required stable `deck_id` and
`card_id`, its fallback text, and the prior exchanges (`history`, a list of
`RemoteTurn`) every time; an empty `history` is exactly the first turn. The
server first resolves `deck_id` through its served catalog and then matches
`card_id` exactly in the same assembled deck the desktop tutor uses. A match
therefore includes authored and personal cards, cached formatting and notes,
personal sidecar notes, links, sources, frozen excerpts, and the same
`source_access` decision. The card's local `cite:` root (the tutor chapter
of the book states the rule), when allowed and live, becomes the AI helper's
working directory. Unknown or ambiguous deck ids, an absent
card id, or a deck/catalog load failure use the request's fallback text
instead and set `card_only: true`; no path supplied by the client is opened.

Poll
`GET /api/remote/ask` while `thinking`, then read `answer` or `error`,
mirroring §4.5's pattern. A settled reply stays readable on `GET
/api/remote/ask` until the next POST replaces the slot, and a GET before any
POST is not an error, just a blank `RemoteAskDto` (`thinking: false`,
`card_only: false`, everything nullable is `null`). `status` is always
serialized. It carries the same frozen-only warning as the desktop tutor when
frozen evidence exists without usable live source context, and is `null`
otherwise. `POST
/api/remote/ask/draft {card, history}` distills the exchange into a draft
card the same way `/api/ask/card/draft` does. Like `/api/ask/card/draft` and
`/api/ask/card/create` (§4.5), it is adult-only (403 under `[serve] audience
= "kids"`); `POST /api/remote/ask` itself carries no such gate. `POST
/api/remote/ask/note {card,
history}` (since 0.6.0) condenses the exchange into at most three note lines
the same way `/api/ask/note` does; unlike the draft call it carries no kids
gate, matching the web's own note route. An empty `history` is refused
(400): there is nothing to condense. All three share the `remote_ask` slot,
so a call into any one while another is thinking answers 409. The server
returns the condensed lines (`RemoteAskDto.note`) and the client places them
on its own copy. When the card resolved against the served catalog
(`card_only` false), the server also appends the same lines to that deck's
personal sidecar (`<deck>.local.md`, never the authored deck), so a later
pull carries the note back to the phone instead of replacing the phone's
sidecar without it; a card-only call writes nothing on the server. A failed
sidecar write comes back as `error` with no `note`.

`POST /api/remote/ask/card {deck_id, card_id, front, back}` (`RemoteCreateCardReq`)
mints the learner's edited draft on the desktop: when `deck_id` resolves
against the served catalog, the server validates and dedups exactly as
`/api/ask/card/create` does, binds the card to the topic of `card_id` (the
card the draft was made on), appends the stamped block to that deck's
personal sidecar (never the authored deck, never the store) and answers
`200` with `{id, block}` (`RemoteCreateCardResp`), where `block` is the
exact text appended, for the phone to append unchanged to its own copy. It
is synchronous, holds no slot, and is adult-only (`403`). A deck the desktop
does not serve is `404` with nothing written (the phone then mints the card
alone); a `card_id` the served deck does not hold, or one whose topic has
no id, is `400` with a plain-text message naming the id (for the topic
case, also `alix deck init` as the remedy) and nothing written; a duplicate or malformed card,
or a topic whose id two topics share, is `422`, as on the local route,
with one exception for a retry whose reply was lost: when the sidecar
already holds exactly the plain card this (trimmed) front and back would
make, with nothing else in its block, the answer is `200` with that card's
`{id, block}` (its bytes as stored) and nothing is appended. A match against
the authored deck stays `422`, even when the sidecar holds the same card.

A remote exam is written on the desktop and then carried by the phone. `POST
/api/remote/exam/start {deck, cards?, ideas?}` resolves **its own copy** of the
named deck, by the same resolution `/api/select` uses (a bare name, or a
qualified `<workspace>/<file>`), and starts writing the exam. A deck that
declares no sources (no row in its workspace's
`sources/<deck-id>/manifest.toml`) is refused outright (409): there is nothing
to examine. The browser's `requires:` deck lock is
read from the server's own store, which is not the phone's truth, so a remote
exam skips that check and the phone applies its own gate. Each exam asks three
questions per topic, aimed at ideas the phone's `ideas` document picks (never
asked, then last failed, then oldest); for a topic the document lacks, or whose
sources changed, the server lists the ideas first.

Generation takes minutes, so the phone polls `GET /api/remote/exam` (a
`RemoteExamDto`, §6): `generating`, then `ready` once the exam is complete, or
`generating` with `error` set if it failed. The generation slot holds one exam
at a time: a start while one is generating is 409; a start while one is `ready`
or failed replaces it (500, with the ready exam kept, if its file cannot be
removed first). `GET /api/remote/exam/carried?sitting=<id>` hands over the
`ready` exam as a `CarriedReplyDto` (§6): 400 without `sitting`, 404 when the
slot holds no ready exam with that id. The phone stores it, then `POST
/api/remote/exam/close {sitting}` ends the exam on the desktop: it cancels a
running generation, removing the exam's file only if that file already holds
the same sitting, or removes a ready exam's file, and answers 500 with the
exam ready if that file cannot be removed; a sitting the slot does not hold is
200 and changes nothing; a body that is not JSON with a `sitting` is 400.
Once closed, the desktop keeps nothing about the exam. A generation still
running when the server stops is lost; a ready exam survives a restart. An exam
whose own grade request, answers left blank, would exceed 2 MiB fails its
generation with `the exam is too large to hand to a phone`.

The phone answers from its own copy, with no desktop. Unlike the browser's
page-at-a-time `/api/exam/answer` + `/api/exam/grade`, it submits every answer
as one batch: `POST /api/remote/exam/grading` with a `GradeRequest` (§6) starts
one grading job, and `POST /api/remote/exam/grading/remediate` with a
`RemediationRequest` starts one that writes cards for the gaps it names.
Poll `GET /api/remote/exam/grading` while `thinking`; each answer is a
`GradingReply` (§6), and a remediation's cards come back as
deck-format text on `GradingReply.cards_by_topic` for the **client** to parse
and store: the server generates them but never keeps them. The request carries
everything the grading reads: the server opens no deck, reads no source, writes
nothing under the served folder, and runs the model without tools. The deck
name in it only selects the effort of a served deck's workspace; a name the
server does not serve selects the global one. The body is capped at 4 MiB
(413 past it), and the answers together at 256 KiB; a request with answers
over that, unreadable, of a version other than 1, with no question, with an answer count that differs from
the question count, with topic numbers that are not 0 up without a gap, or a
remediation with no topic or a topic with no gap, is 400. The grading slot
holds one job: a request equal to the running job, or to a finished one, is
answered with that job and not run again; a different request while a job runs
is 409; after a finished job a different request starts a new job, and after a
failed job any request runs again.
`POST /api/remote/exam/grading/close {sitting}` drops the job when its sitting
matches, cancelling a running call, and is 200 either way (400 without a
readable body). The server keeps no idea history: the exam carries the updated
ideas document for the phone to store.

`POST /api/remote/generate {url, guidance?}` mirrors §4.7's `/api/generate`,
minus everything the iron rule forbids: there is no `dest` (a phone chooses
its own destination) and no server-side collision pre-check (the phone owns
collisions). `url` must be `http://`/`https://`, exactly like the web.
Poll `GET /api/remote/generate` while `phase:"generating"`, then read the
full deck text off `RemoteGenerateDto.deck` and a suggested file name off
`filename` (§6): the client places the file, the server never does, so
unlike `GenerateDto` a parse failure does not flip `phase` to `error`; `cards`
is simply `null` and the client validates its own copy. `POST
/api/remote/generate/close` clears the job unconditionally.

Each family is single-flight and lives in its own slot, kept separate from
the browser's own `ask`/`exam` state: a second client pairing to the same
instance, or a double `POST` while one call is already in flight, gets
`409` (an identical grading request gets the running job instead). Every
`/api/remote/*` POST body is capped at 256 KiB, except the two grading calls
(4 MiB); an over-cap body is a bare `413` and a malformed one a bare `400`: a
long re-sent transcript is the likely way to reach the cap as a conversation
grows. Errors are
bare status codes here too (§3), and the pairing token (§2) applies exactly as
it does to the rest of `/api/*`.

### 4.12 Sync (paired phone)

Paired sync moves one picker entry at a time while keeping progress writes
revision-checked per deck. A client first reads `GET /api/sync/entries`, then
pulls a selected entry with `GET /api/sync/pull?entry=<name>`. The pull is a
rootless ZIP whose `.alix/pull.json` manifest identifies every payload file
and every initialized member deck. Listing the entries first stamps any card of an initialized
member that has no id yet, as opening it for review would, so every card
travels with the desktop's id. The ZIP includes the same authored and
generated material as share, plus, when each exists as a regular file, that
person's progress document, the member's `*.local.*` sidecar, and the
entry's `alix.local.toml`. It never
includes recent state, `.alix/sync.toml`, backups, temporary files, or conflict
copies. External recent entries are not sync entries. Query values are
decoded as a form (§3), so a space in an entry name may be sent as `%20` or
`+` for both sync pull and share ZIP requests, and a literal `+` as `%2B`.

An initialized member the desktop cannot canonicalize or fully parse is named
in its entry's `left_out` list and omitted from `members`, the pull manifest,
and the push index. Its authored bundle files do not travel in that pull. A
push addressed to its deck id answers 404 when no served member carries that
id, resolves to that member when exactly one does, and answers 400 when several
served members carry it.

Before pulling a newer entry, the client pushes each locally changed progress
document with `POST /api/sync/push?deck=<deck-id>`. It sends the root identity
from the last pull in `X-Alix-Root` and the revision it pulled in
`X-Alix-Pulled-Revision`. The latter is `none`, `0`, or a canonical positive
decimal without a sign or leading zero; `u64::MAX` is refused because it cannot
advance. The document body keeps the client's writer label, but its revision
field is ignored. An accepted push advances the pulled revision and preserves
the previous desktop document as one `.json.bak` generation.

A `409 SyncConflictDto` means the desktop revision moved. The client must offer
an explicit choice: keep the desktop document and pull it, or keep the phone
document and retry against the conflict body's `desktop_revision` (`none` when
that value is null). A `412 SyncRootDto` means `X-Alix-Root` is missing,
wrong, or no longer the served library's root; the client must stop and
re-pair or explicitly adopt the returned root. Neither case writes the pushed
document; the desktop may still mint its root identity on a first request and
flush its own progress before the comparison.

`GET /api/sync/entries`:

| Status | Meaning |
|---|---|
| 200 | `SyncEntriesDto`; `unpacked_bytes` is the sum of the pull manifest's file byte counts. |
| 401 | Missing or wrong pairing token. |
| 500 | `SyncFailureDto`; root identity or catalog failure. |
| 503 | The catalog owner is unavailable. |

`GET /api/sync/pull?entry=<name>`:

| Status | Meaning |
|---|---|
| 200 | Streamed ZIP with `Content-Length`, `Cache-Control: no-store`, and `.alix/pull.json`. |
| 400 | Missing, unknown, or ambiguous entry name. |
| 401 | Missing or wrong pairing token. |
| 500 | `SyncFailureDto`; root, catalog, staging, or archive failure. |
| 503 | The catalog owner is unavailable. |

`POST /api/sync/push?deck=<deck-id>`:

| Status | Meaning |
|---|---|
| 200 | `SyncPushDto`; the document committed on the study owner thread. |
| 400 | Missing or malformed revision header, query deck id, or document; an ambiguous served deck id; or a body that ends before its declared length. |
| 401 | Missing or wrong pairing token. |
| 404 | No served entry owns that deck id. |
| 409 | `SyncConflictDto`; the disk revision differs from the pulled revision. |
| 412 | `SyncRootDto`; `X-Alix-Root` is missing, wrong, or changed while the request was read. |
| 413 | The document exceeds the 64 MiB sync-push cap. |
| 500 | `SyncFailureDto`; root identity, catalog, desktop-progress flush, current-document, backup, or atomic-write failure. |
| 503 | The catalog or study owner is unavailable. |

### 4.13 The walk

A walk reads one fact deck once, item by item, without drilling it: the
learner grades each item, but nothing is scheduled or introduced and no
review history is written. `POST /api/walk {deck, cram?}` opens it and returns a
`WalkDto` (`kind: "walk"`). The items are the ones a review of the deck would
serve, every direction and every cloze blank its own item, locked and personal
cards included. An item is waiting unless its last walk grade is a pass. While
any item waits, a walk holds only the waiting items: those never walked, then
those whose last walk grade was a miss or partly, each group in deck order with
a card's sibling items spread apart within their topic, so `total` is what is
left of the pass and a walk left early continues where it stopped. Once none
waits, a walk holds them all, least recently walked first, ties in deck
order. With `cram: true` (default `false`) a walk holds every item in deck
order, starting after the most recently walked item and wrapping around;
`POST /api/walk/restart` keeps the walk's cram choice.

Each item cycles `phase` `"front"` → `"answer"` *(closed, with `"done"`)*.
An item whose card has authored choices (`mode: "choice"`) is answered with
`POST /api/walk/choose {index}`, or `{indices}` when `choices_multiple` is
set, which returns the same `ChooseFeedbackDto` / `MultiChooseFeedbackDto`
as `/api/choose` and opens the answer. Every other item (`mode: "flip"`, or
`mode: "line"` for a `reveal: line` card) is opened with
`POST /api/walk/reveal`. A `"line"` item's client reveals its steps one per
press, as in a review, and sends the reveal with the last one. A pick on a flip item, a second pick, or
a body with both or neither shape is a 400; a reveal on a choice item changes
nothing. Nothing about the attempt is recorded. After a pick, `pick` is
`"correct"` or `"wrong"` (absent before one), so a reloaded client shows the
right controls. On the front, `POST /api/walk/hint {card}` opens the card's
authored hints (204; 409 off the front, for another card, or for a card
without hints), and a later pass is stored as partly, as in review.

Opening a walk records `walk` as the deck's last launch (`last_launch` in
`DeckItemDto`). `POST /api/walk/grade {grade}` (`failed`, `partly` or
`passed`) grades an open answer: it records the item's `walked_ms` and its
walk grade in the deck's progress document, saves it, and moves to the next
item. A flip or line item takes any grade; after a correct pick only
`passed` or `failed`; after a wrong pick only `failed`. Any other grade, or a
grade off the answer, is a 400 and records nothing. After the last
item the phase is `"done"`; `POST /api/walk/restart` starts the next walk
from the store, and `POST /api/walk/leave` returns the picker `StateDto`.
`topic_first` is true on the first item of each topic in every walk, so
a client presents that topic by itself as it does in review.

A walk is a session like a review or a trace: opening one ends any of those,
and opening any other session (select, browse, exam, augment, reset,
deselect) ends the walk. Every walk mutation (`choose`, `reveal`, `grade`,
`hint`, `restart`) echoes the `study_revision` of the last `WalkDto` in
`X-Alix-Study-Revision`, as review mutations do: missing is a 400, stale is a
409. Opening, grading and restarting move the revision; a pick, a reveal and
a hint do not. A client answers any 409 with `GET /api/walk`, which is a 409
only when no walk is open.
`GET /api/state` does not report a walk; poll `GET /api/walk`.

`POST /api/tutorial` (no body) opens the tutorial: the deck that ships with
alix, written into `tutorial/profiles/<name>/` under the platform data root,
outside the served decks folder, where that profile's progress is kept too. It
is a walk like any other,
served by the `/api/walk/*` routes, with three differences: its `WalkDto`
carries `tutorial: true`, opening it adds nothing to the recent list, and
nothing personal is written while it runs:
`/api/walk/ask/note`, `/api/walk/ask/card/draft` and
`/api/walk/ask/card/create` answer `403`, including a request from a client
that still shows an earlier walk. Every open rewrites the tutorial's files
when they differ from the shipped ones and resumes its progress. A failure to
write them is a 500 with the plain-text body `the tutorial could not be
opened` (the detail, which names the folder, goes to the server's stderr only);
a server with no
platform data folder answers 503. A kids audience gets `403`.

## 5. Endpoint reference

Statuses: every `/api/*` endpoint can additionally return 401 (token) and 403
(foreign `Origin`, §2); both are omitted below. `/health` is not guarded and
answers neither. Every path answers 405 to a method it does not take, and
every route that reads a body answers 413 past its cap and 400 to a body
shorter than its declared length (§3.1); the tables name these only where a
route's own cap is worth stating.

### Meta & config

| Method | Path | Body | Response | Errors |
|---|---|---|---|---|
| GET | `/health` | – | `HealthDto` | open: no token, no `Origin` check (§2) |
| GET | `/api/version` | – | `VersionDto` | 500 `SyncFailureDto`, root identity failure; 503 catalog owner unavailable |
| GET | `/api/bug-report` | – | private diagnostics ZIP | 500 collection or archive failure |
| GET | `/api/doctor` | – | `DoctorDto` | – |
| GET | `/api/pair` | – | `PairDto` | – |
| GET | `/api/decks` | – | `DeckListDto` | 500 listing failure |
| GET | `/api/state` | – | `StateDto` (or `BrowseDto` while browsing) | – |
| GET | `/api/ask-info` | – | `AskInfoDto` | – |
| GET | `/api/keys` | – | web-private (§7) | – |
| GET | `/api/picker-keys` | – | web-private (§7) | – |
| GET | `/api/browse-keys` | – | web-private (§7) | – |

`GET /api/version` returns the build `version`, the build's git `commit` (12
hex digits, `-dirty` when built from uncommitted changes, empty when built
without a git checkout), the served folder's stable `root_id` (paired clients
compare it before any progress write), the launch `profile`, and the serving
machine's `host`.

### Review session

| Method | Path | Body | Response | Errors |
|---|---|---|---|---|
| POST | `/api/select` | `{deck, topology?, region?, depth?, cram?, skip_introduction?, session?, track_confidence?}` | `StateDto` \| `TraceSessionDto` (branch on `kind`) | 400 bad body / unknown deck / build failure; 500 progress flush failure |
| POST | `/api/browse` | `{deck}` | `BrowseDto` | 400 (same causes); 500 progress flush failure |
| POST | `/api/deck-drawer` | `{deck}` | `DeckDrawerDto` | never errors; empty DTO on any failure |
| POST | `/api/reset` | `{deck}` | `ResetDto` | 400 bad body / unknown deck / load failure; 500 progress flush failure |
| POST | `/api/workspace/deadline` | `{name, date}` (`date`: `"YYYY-MM-DD"` \| `null`, required) | `DeckListDto` (refreshed) | 400 bad body / missing or bad date / not a workspace row; 500 write failure |
| POST | `/api/deselect` | – | `StateDto` | 500 progress flush failure |
| POST | `/api/grade` | `{grade}` or `{covered, total}` | `StateDto` | 400 neither shape; 409 no session |
| POST | `/api/skip` | – | `StateDto` | 409 |
| POST | `/api/introduce` | – | `StateDto` | 409 |
| POST | `/api/check` | `{lines: [string]}` | `CheckFeedbackDto` | 400 bad body / no card; 409 |
| POST | `/api/choose` | `{index, card}` for a single pick, `{indices, card}` for select-all (`card`: the current `card.id`, required) | `ChooseFeedbackDto` \| `MultiChooseFeedbackDto` | 400 bad body / no question / shape mismatch; 409 no session / another card |
| POST | `/api/hint` | `{card}` (the current `card.id`, required) | 204, no body | 400 bad body / missing revision header; 409 no session / stale revision / another card / a card without hints |
| POST | `/api/confidence` | `{card, confidence}` (`card`: the current `card.id`, required; `confidence`: `"sure"` \| `"unsure"` *(closed)*) | 204, no body | 400 bad body / missing revision header; 409 no session / stale revision / another card / tracking off |
| POST | `/api/remove` | – | `StateDto` | 409 |
| POST | `/api/restart` | – | `StateDto` | 409 |

`/api/hint` records that the current card's hints were opened: a pass graded
on that card afterwards records Partial (a fail stays a fail), however many
hints were opened. The mark lives in the session, so a page reload keeps it
and any move to another card (a grade, skip, introduce, remove, or restart)
clears it. It does not advance `study_revision`. Repeating it is harmless.

`/api/confidence` records the learner's Sure/Unsure mark for the current
card while the session tracks confidence (`StateDto.track_confidence`). The
next grade of that card stores it on its review in the deck's progress; any
move to another card clears it, like the hint mark. It does not advance
`study_revision`, and a repeat replaces the mark.

`/api/reset` wipes a row's stored progress (schedules, mastered flag)
outright — a typed-name confirmation is client UX, not enforced here; a
token holder is trusted to call it, the same trust class as `/api/grade`.

`/api/workspace/deadline` sets, moves, or clears (`date: null`) a workspace's
"ready by" target in its `alix.local.toml` ({#deadlines}). `date` is a
required key: send `null` explicitly to clear a deadline, but omitting the
key entirely is a 400, not a clear (a client bug must never be read as
"clear"). `name` must resolve to a real workspace row (an `alix.toml`
manifest, not a plain folder of decks); anything else, a missing `date` key,
or a `date` that doesn't parse as `YYYY-MM-DD`, is 400 and the file is left
untouched. It responds with the same `DeckListDto` shape `GET /api/decks`
returns, refreshed, so the picker re-renders the `deadline` readout (§6
`DeckItemDto`/`DeadlineDto`) in one round trip instead of a follow-up fetch.

### Library removal

| Method | Path | Body | Response | Errors |
|---|---|---|---|---|
| POST | `/api/library/remove/preview` | `{name}` | `RemovalPreviewDto` | 400 bad body / unknown, ambiguous, or plain-folder target; 500 progress flush failure |
| POST | `/api/library/remove` | `{name}` | `RemovalDto` | 400 bad body / unknown, ambiguous, or plain-folder target; 409 active session; 500 flush failure or `RemovalFailureDto` after a partial removal |

### Import

| Method | Path | Body | Response | Errors |
|---|---|---|---|---|
| POST | `/api/import` | `{name, text, dest?}` | `ImportDto` | 400 bad body / unrecognized extension / bad TSV / unknown `dest` / parse failure |

### Generate

| Method | Path | Body | Response | Errors |
|---|---|---|---|---|
| POST | `/api/generate` | `{url, guidance?, dest?}` | `GenerateDto` | 400 bad body / non-http(s) `url` / unknown `dest`; 409 a generation is already in flight |
| GET | `/api/generate` | – | `GenerateDto` (poll) | 409 no generation |
| POST | `/api/generate/close` | – | 200 | – |

### Share

| Method | Path | Body | Response | Errors |
|---|---|---|---|---|
| POST | `/api/share` | `{deck?, with_sources?}` | `ShareDto` | 400 unknown `deck`; 409 a share is already in flight |
| GET | `/api/share` | – | `ShareDto` (poll) | 409 no share |
| POST | `/api/share/close` | – | 200 | – |
| GET | `/api/share/zip` | – (`?deck=` and `?with_sources=1` queries, optional) | zip bytes (§8) | 400 unknown `deck` / staging or zip failure |

### Sync (paired phone)

See §4.12 for ordering, header grammar, and the route-specific status tables.

| Method | Path | Body | Response | Errors |
|---|---|---|---|---|
| GET | `/api/sync/entries` | - | `SyncEntriesDto` | 500 `SyncFailureDto`, root or catalog failure; 503 catalog owner unavailable |
| GET | `/api/sync/pull?entry=<name>` | - | streamed rootless ZIP containing `SyncPullManifest` | 400 missing, unknown, or ambiguous entry; 500 `SyncFailureDto`, root, catalog, staging, or archive failure; 503 catalog owner unavailable |
| POST | `/api/sync/push?deck=<deck-id>` | version-1 per-deck progress document; `X-Alix-Root` and `X-Alix-Pulled-Revision` required | `SyncPushDto` | 400 malformed or ambiguous; 404 deck not served; 409 `SyncConflictDto`; 412 `SyncRootDto`; 413 over 64 MiB; 400 body shorter than declared; 500 `SyncFailureDto`, root, catalog, or write failure; 503 catalog or study owner unavailable |

### Receive

| Method | Path | Body | Response | Errors |
|---|---|---|---|---|
| POST | `/api/receive` | `{code, dest?}` | `ReceiveDto` | 400 bad body / unknown `dest`; 409 a receive is already in flight |
| GET | `/api/receive` | – | `ReceiveDto` (poll) | 409 no receive |
| POST | `/api/receive/close` | – | 200 | – |
| POST | `/api/receive/zip` | raw zip bytes (§8; `?dest=` query, optional) | `ReceiveDto` (`done` phase) | 413 over 50 MB; 400 not a zip / not exactly one entry / unknown `dest` / landing collision |

### Ask

| Method | Path | Body | Response | Errors |
|---|---|---|---|---|
| POST | `/api/ask` | `{question}` | `AskDto` (empty question: 200, no call started) | 409 |
| GET | `/api/ask` | – | `AskDto` (poll) | 409 |
| POST | `/api/ask/note` | – | `AskDto` | 409 |
| POST | `/api/ask/card/draft` | – | `AskDto` (draft lands on `draft` once polled) | 403 kids; 409 no active review |
| POST | `/api/ask/card/create` | `{front, back}` (`CreateCardReq`) | `CreateCardResp` | 400 bad body; 403 kids; 409 no active review / no current card; 422 duplicate, malformed, shared topic id, or topic without id; 500 deck no longer loads |

### Exam

| Method | Path | Body | Response | Errors |
|---|---|---|---|---|
| POST | `/api/exam/generate` | `{deck, needs_work_only?}` | `PreparingJobsDto` (an already running job is kept) | 400 unknown deck; 409 declares no sources / locked / a current exam is already prepared |
| GET | `/api/exam/preparing` | – | `PreparingJobsDto` | – |
| POST | `/api/exam/generate/cancel` | `{deck}` | `PreparingJobsDto` (the jobs left) | 400 unknown deck |
| POST | `/api/exam/start` | `{deck}` | `ExamDto` | 400 unknown deck; 409 nothing prepared / prepared exam stale (kept for regeneration) / declares no sources / locked; 500 progress flush failure |
| GET | `/api/exam` | – | `ExamDto` (poll) | 409 |
| POST | `/api/exam/answer` | `{text, goto?}` | `ExamDto` | 409 |
| POST | `/api/exam/grade` | `{text}` | `ExamDto` | 409 |
| POST | `/api/exam/remediate` | – | `ExamDto` | 409 |
| POST | `/api/exam/close` | – | `StateDto` | 500 progress flush failure |

### Augment

| Method | Path | Body | Response | Errors |
|---|---|---|---|---|
| POST | `/api/augment/open` | `{deck}` | `AugmentDto` | 400 unknown deck; 409 load failure; 500 progress flush failure |
| POST | `/api/augment/generate` | `{targets: [{target, with?}]}` | `AugmentDto` | 409 |
| GET | `/api/augment` | – | `AugmentDto` (poll) | 409 |
| POST | `/api/augment/remove` | `{target, topology?}` | `AugmentDto` | 409 |
| POST | `/api/augment/close` | – | `StateDto` | 409; 500 progress flush failure |

### Trace

| Method | Path | Body | Response | Errors |
|---|---|---|---|---|
| GET | `/api/trace` | – | `TraceSessionDto` (poll) | 409 not tracing |
| POST | `/api/trace/predict` | `{text}` | `TraceSessionDto` | 409 |
| POST | `/api/trace/grade` | `{delta: "n"\|"p"\|"f"}` | `TraceSessionDto` | 400 no delta; 409 |
| POST | `/api/trace/restart` | – | `TraceSessionDto` | 409 |
| POST | `/api/trace/ask` | `{question}` | `AskDto` | 409 |
| GET | `/api/trace/ask` | – | `AskDto` | 409 |
| POST | `/api/trace/ask/note` | – | `AskDto` | 409 |
| POST | `/api/trace/leave` | – | `StateDto` | 500 progress flush failure |

### Walk

| Method | Path | Body | Response | Errors |
|---|---|---|---|---|
| POST | `/api/walk` | `{deck, cram?}` | `WalkDto` | 400 bad body / unknown deck / folder / trace deck / unreadable progress / load failure; 500 progress flush failure |
| POST | `/api/tutorial` | – | `WalkDto` (`tutorial: true`) | 403 kids; 500 tutorial files not writable (text body) / progress unreadable / flush failure; 503 no data folder |
| GET | `/api/walk` | – | `WalkDto` (poll) | 409 not walking |
| POST | `/api/walk/choose` | `{index}` or `{indices}` | `ChooseFeedbackDto` \| `MultiChooseFeedbackDto` | 400 no revision / bad body / not on the front / not a choice item / shape mismatch; 409 |
| POST | `/api/walk/reveal` | – | `WalkDto` | 400 no revision; 409 |
| POST | `/api/walk/grade` | `{grade}` | `WalkDto` | 400 no revision / bad body / off the answer / grade not accepted after the pick; 409 |
| POST | `/api/walk/hint` | `{card}` | 204 | 400 no revision / bad body; 409 off the front / another card / no hints / stale |
| POST | `/api/walk/restart` | – | `WalkDto` | 400 no revision; 409 |
| POST | `/api/walk/ask` | `{question}` | `AskDto` (empty question: 200, no call started) | 409 |
| GET | `/api/walk/ask` | – | `AskDto` | 409 |
| POST | `/api/walk/ask/note` | – | `AskDto` | 409, 403 (tutorial) |
| POST | `/api/walk/ask/card/draft` | – | `AskDto` | 409, 403 (kids, tutorial) |
| POST | `/api/walk/ask/card/create` | `CreateCardReq` | `CreateCardResp` | 400, 409, 422, 500, 403 (kids, tutorial) |
| POST | `/api/walk/leave` | – | `StateDto` | 500 progress flush failure |

### Remote (paired clients) (since 0.6.0)

Every arm below is `/api/remote/*` (§4.11). `remote_ask`, the exam
generation slot and the exam grading slot are single-flight and kept
separate from each other and from the browser's own `ask`/`exam` state: a
second client pairing to the same instance collides with the first, same as a
double `POST`.

| Method | Path | Body | Response | Errors |
|---|---|---|---|---|
| POST | `/api/remote/ask` | `{card, history, question}` (`RemoteAskReq`) | `RemoteAskDto` | 413 over the cap; 400 bad body / missing deck or card id / empty question / a card with empty front and back; 409 a turn is already thinking |
| GET | `/api/remote/ask` | – | `RemoteAskDto` (poll) | – |
| POST | `/api/remote/ask/draft` | `{card, history}` (`RemoteDraftReq`) | `RemoteAskDto` | 413 over the cap; 400 bad body / missing deck or card id / empty `history`; 403 kids; 409 a turn is already thinking |
| POST | `/api/remote/ask/note` | `{card, history}` (`RemoteNoteReq`) | `RemoteAskDto` | 413 over the cap; 400 bad body / missing deck or card id / empty `history`; 409 a turn is already thinking |
| POST | `/api/remote/ask/card` | `{deck_id, card_id, front, back}` (`RemoteCreateCardReq`) | `RemoteCreateCardResp` | 413 over the cap; 400 bad body / a `card_id` the served deck does not hold, or one whose topic has no topic id (plain-text message naming it); 403 kids; 404 the desktop does not serve `deck_id`; 422 duplicate (except an identical retry of a sidecar card, which answers 200 with it), malformed, or a topic id two topics share; 500 the id could not be minted or the deck no longer loads |
| POST | `/api/remote/exam/start` | `{deck, cards?: [card-id], ideas?: object}` | `RemoteExamDto` | 413 over the cap; 400 bad body / unknown or ambiguous deck name; 409 an exam is already generating (close it first) / the server has no instance store / the deck fails to load / the deck declares no sources, its sources folder fails verification, a topic id is duplicated, or no topic has a source / `cards` names no card of the deck / the sitting id cannot be minted; 500 the ready exam it would replace cannot be removed |
| GET | `/api/remote/exam` | – | `RemoteExamDto` (poll; `phase:"idle"` when the slot holds no exam) | – |
| GET | `/api/remote/exam/carried?sitting=<id>` | – | `CarriedReplyDto` | 400 no `sitting`; 404 no ready exam with that id |
| POST | `/api/remote/exam/close` | `{sitting}` | 200 (also for a sitting the slot does not hold) | 400 no readable body; 500 the exam's file cannot be removed (the exam is then ready) |
| POST | `/api/remote/exam/grading` | `GradeRequest` (up to 4 MiB) | `GradingReply` | 400 unreadable / answers over 256 KiB (§4.11); 413 over 4 MiB; 409 a different grading job is running |
| POST | `/api/remote/exam/grading/remediate` | `RemediationRequest` (up to 4 MiB) | `GradingReply` | 400 unreadable / no topic / a topic with no gap; 413 over 4 MiB; 409 a different grading job is running |
| GET | `/api/remote/exam/grading` | – | `GradingReply` (poll; `phase:"idle"` when the slot holds no job) | – |
| POST | `/api/remote/exam/grading/close` | `{sitting}` | 200 | 400 no readable body |
| POST | `/api/remote/generate` | `{url, guidance?}` | `RemoteGenerateDto` | 413 over the cap; 400 bad body / `url` not `http://`/`https://`; 409 a generation is already thinking |
| GET | `/api/remote/generate` | – | `RemoteGenerateDto` (poll) | 409 no job |
| POST | `/api/remote/generate/close` | – | 200 | – |

### Images

| Method | Path | Response |
|---|---|---|
| GET | `/img/<key>` | image bytes (content type by extension); 410 a key that is not current; 404 a current key whose file does not read |

`<key>` is 16 lowercase hex characters, opaque to clients; the URLs arrive
inside `CardDto.images[]` / `images_back[]` `src`, in `diagram` content units'
`src` (see ContentUnitDto), and `DeckItemDto.icon`. A key answers only while
its picture belongs to the active session or, with no session, to the last
deck listing. Any other key (one from an earlier start, a wrong one, or one
never issued) answers **410** with an empty body, which says only that the key
is not current; a client re-reads the response that carried it. A current key
whose file is missing or unreadable answers **404** with an empty body; the
address stays right, so re-reading would bring back the same address. Keys
change with every server start.
Unauthenticated (see §2). Part of the contract.
Native clients need it to show card images.

## 6. DTO reference

Types are JSON types; `?` = nullable (still always present). Anchors are the
Rust struct names — `grep 'struct StateDto' src/serve/dto.rs` finds the other
side. Canonical example payloads live in `tests/contracts/<Anchor>.json`,
emitted by the very tests that pin these shapes — always in sync by
construction.

### StateDto

The review-session payload; returned by every review action.

| Key | Type | Meaning |
|---|---|---|
| `kind` | string | Always `"review"` — the discriminator vs `TraceSessionDto`. |
| `study_revision` | number | Monotonic identity of the current review transition; card-relative mutations echo it in `X-Alix-Study-Revision`. |
| `phase` | string | `"select"` \| `"review"` \| `"done"` *(closed)*. `done` is session end. |
| `card` | CardDto? | Null in select phase and when done. |
| `choices` | [string]? | Choice options; the correct indices are never sent (see `ChooseFeedbackDto`). |
| `choices_multiple` | bool? | `true` when the served pick is select-all-that-apply (`choices: multiple`): submit `indices`, not `index`. Null on a single pick and off `choice` mode. |
| `choice_runs` | [[InlineRun]]? | Display projection for `choices`, in exact index lockstep. Null when `choices` is null. |
| `keypoints` | [string]? | Explain-check rubric lines. |
| `keypoint_runs` | [[InlineRun]]? | Display projection for `keypoints`, in exact index lockstep. Null when `keypoints` is null. |
| `introducing` | bool | New card (no attempt or acknowledgment recorded, even if presented before): show, then `/api/introduce`, no grading. |
| `topic_first` | bool | True only for the first card ever introduced from a nonempty topic: no card of that topic has progress when the sitting opens, and none was introduced earlier in it. A client presents that card's topic by itself; every other card offers it on demand. Chained restarts remain in the same sitting. |
| `mode` | string | The check being rendered: `flip` \| `typing` \| `typeline` \| `choice` \| `line` \| `explain` (open set). |
| `depth` | string | `recognize` \| `recall` \| `reconstruct` *(closed)*. |
| `input` | string | `type` \| `draw`. |
| `remaining` / `initial` / `reviews` / `passed` / `failed` / `introduced` | number | Session counters; `introduced` counts new cards introduced this sitting (a first pass is introduction-only, so `reviews` alone reads 0). |
| `partial` | number | Partial passes this sitting, at any depth. Recognize grades are ordinary FSRS reviews and land in `reviews`/`passed`/`failed` like every depth; this is the one extra grade nuance a summary may want. |
| `can_restart` | bool | Anything servable right now (would a restart build a non-empty sitting). |
| `next_due_ms` | number? | Present only at `done`: the soonest epoch-millis instant a card of this sitting becomes servable (introduction floors included; at Recognize this is the only source), falling back to the schedule-wide next due instant, so an empty or cooling sitting can say when to return. Absent on a live session and when nothing is scheduled. Clients format it terse and approximate (e.g. "next due in 4 min"), never ticking. |
| `due_left` / `new_left` | number | Backlog beyond this sitting, computed only at `done` (0 on a live session): how many due and never-met cards a chained sitting would still find, minus what this sitting drilled. Lets the summary say "N still due" or "Start N new" and chain the drain. |
| `met_total` / `deck_total` | number | The deck's lifetime standing, computed only at `done` (0 on a live session): how many of its cards carry any progress at all, out of how many it holds. Independent of the sitting, so a summary can place today's work against the whole deck. |
| `recognize_gap` | object? | Present only on a `done` Recognize sitting that excluded cards (Recognize schedules pick-capable cards only, so `due_left`/`new_left` cannot see them): `{recall, unaugmented}` — how many of the deck's cards are workable at Recall right now, and how many can build no pick at all. The summary points at those two exits (continue at Recall / augment choices) instead of claiming nothing is due. Absent everywhere else. |
| `label` | string | Session header label *(presentational)*. |
| `topology` | string? | The review order this sitting was opened under, absent when none. A client re-selecting this deck echoes it back so the scope survives. |
| `region` | string? | The region within `topology` this sitting was scoped to, absent when the whole order is in play. Echo it back with `topology`. |
| `save_error` | string? | Absent while saving works. Set (human-readable reason) once session progress can no longer be persisted, e.g. another writer replaced this deck's progress document; it stays set until a save succeeds, so clients should show it persistently and advise reopening the deck. |
| `track_confidence` | bool | Present and `true` when the session's deck tracks confidence: the client asks Sure/Unsure in place of its reveal or submit action and sends the pick to `/api/confidence` before grading. Absent otherwise. |
| `load_warnings` | [string] | Deck-load diagnostics for the open session (absent when none): a stamped diagram that did not resolve falls back to source at review, and this is the loud trace of it. Clients surface it once at session open. |

Select-phase baseline: `phase:"select"`, `card:null`, `mode:"flip"`,
`depth:"recall"`, `input:"type"`, counters 0.

### CardDto

| Key | Type | Meaning |
|---|---|---|
| `id` | string? | The card's prefixed id (`card-<token>`; `card-<token>-b<stamp>` for a blank span, `card-<token>-g<hash>` for a blank group, `card-<token>-t<row>` for a table row, `card-<token>-r` for a reversed twin), the same spelling `CreateCardResp` returns. Null for a card that carries no id marker yet. Clients compare it to tell whether the served card actually changed, and send it back on `POST /api/choose`; it is stable across edits to the card's text. |
| `front` | string | The question's plain-text content, with inline Markdown markers stripped. On a cloze card it is the whole card from its heading down: the asked span (or group) as `⍰`, every sibling span and cover as `⬚`, so no hidden text reaches a client before the reveal. A titled card table's row asks the title, a line break, then `• ` and the row's cell; the reversed half of such a row puts the second column's cell there. |
| `front_runs` | [InlineRun] | Display projection of `front`. |
| `front_units` | [ContentUnitDto]? | Present when the front contains a task list, fenced code, a pipe table, or a display-math line. When present, clients render the front from these units instead of `front` / `front_runs`. A cloze card's masked mermaid fence yields its `diagram` here. |
| `front_steps` | [FrontStepDto] | A cloze card's question with its own blanks filled in, one step per own blank in directive order and cumulative (step *n* fills blanks 1..*n*); a region group contributes one step at its first `blank: rect`. The last step is the revealed question. Empty on every other card. |
| `hole_steps` | [int] | For each asked `⍰` in `front_runs` (or `front_units`), in reading order, the index into `answer_steps` of the step it asks, which is also its position in a `/api/check` `lines` array. Lets a client type each blank in place even when the author wrote the directives out of reading order. Present only when every blank the card asks is a text span outside math and outside a fence; omitted otherwise, and then the client asks for the answer in fields of its own. |
| `topic_context` | [string] | The card's topic: its `# ` heading and that topic's prose, in file order. A blank line between paragraphs rides as an empty string; leading and trailing blanks are omitted and a run collapses to one. Present only when the card sits under a topic; omitted when empty. It explains the card and is NEVER the question. A client presents it by itself on the first introduction from a topic (`topic_first`); every other card offers it on demand. Image syntax inside it is prose, not a media element. |
| `topic_context_runs` | [[InlineRun]] | Display projection per topic line. Omitted when empty, like `topic_context`. |
| `topic_context_units` | [ContentUnitDto] | The topic's structural blocks in source order: one unit per raw fence and per closed, nonempty bare-`$$` block. A math fence or bare-`$$` block yields a display-math `sentence`; other fences yield `code`. Nothing freezes a topic's fence, so it never yields a `diagram`. An unmatched `$$` stays in the line projection and consumes no unit. Omitted when empty, like `topic_context`. |
| `back` | [string] | Answer-line content with inline Markdown markers stripped (may be a reshaped view). |
| `back_runs` | [[InlineRun]] | Display projection per answer line. |
| `back_units` | [ContentUnitDto] | Ordinary-answer projection. Markdown soft wraps are joined before inline rendering; fenced code, display math, checklists, and pipe tables remain structural units. Full reveal renders these. |
| `answer_steps` | [AnswerStepDto] | The steps a client walks the answer in: reveal counts every step, typing asks only the gradeable ones. Always present. |
| `reshaped` | bool | `back` is the `format` augment's display shape. True only on a reveal mode: a typed mode is served the deck's AUTHORED answer, so `reshaped` is false there and `back` is what the check grades. |
| `note` | [NoteDto] | Post-answer notes, in authored order. Empty when the card has none. |
| `hints` | [[ContentUnitDto]] | The card's hints (`> [!TIP]` blocks above the divider), one unit list per hint, in authored order. Always present; empty when the card has none. A client offers them one at a time while the answer is still being produced, the same window as the topic, and shows the first only after `POST /api/hint` succeeds. The reversed half of a card carries none. |
| `images` / `images_back` | [ImageDto] | Front / back images, rendered as ordered blocks on that side. Empty when none. |
| `citations` | [CitationDto] | Ordered `<!-- at: -->` citations. Empty when none. |
| `crumb` | CrumbDto? | Topology breadcrumb (region heatmap). |

### FrontStepDto

`{front: string, front_runs: [InlineRun], front_units?: [ContentUnitDto], rects_revealed: bool}`,
the same three fields as the card's own, for the question at one step of
`front_steps`, plus `rects_revealed`: true on the step that uncovers the card's
image rects and every later step, false before it and on every step of a card
without rects. A filled blank is its hidden text in place of the `⍰`, carried
by runs flagged `answer`; a formula's filled piece renders boxed. `front_units`
follows the `CardDto.front_units` rule.

### AnswerStepDto

The answer as a client walks it, so the reveal count, the field count, and the
typed target all come from one stream instead of three derivations of `back`.
A tagged union on `kind`, always present, always covering `back` exactly once:
the spans are half-open, ordered, and non-overlapping, and `back_from` of the
first step is 0 while `back_to` of the last equals `back.length`.

| kind | keys | meaning |
| --- | --- | --- |
| `line` | `back_from`, `back_to` | One gradeable answer line: the learner must produce it, and it spans exactly one wire line. |
| `quote` | `back_from`, `back_to`, `units` | A quotation run: never typed, revealed as ONE step whatever it spans, and carrying its own `[ContentUnitDto]` so a client never parses quote syntax. |
| `table` | `back_from`, `back_to`, `units` | A pipe table: never typed, revealed as ONE step over its header, delimiter row, and body rows, and carrying that single `table` unit in `units` so a client never parses pipe syntax. |

TWO counts, never one. `answer_steps.length` is what a line-by-line reveal
walks; the number of `line` steps is how many fields a typed check asks for
and how many entries `POST /api/check` expects. Collapsing them turns a quoted
card from "one ignored field" into a card that never completes. A card whose
answer holds only non-`line` steps has nothing to type, so it is served a
reveal mode instead of a typed one.

`answer_steps` and `back_units` are separate streams with no 1:1 relationship
and no shared index: full reveal renders `back_units`, and a partial reveal
walks `answer_steps`. Indexes address `back` as sent, never a line the client was not
served. A card is projected in ONE answer space: a reveal mode is served the
`format` augment's reshape, and a typed mode is served the deck's authored
answer, so `back`, `back_runs`, `back_units`, `answer_steps`, and `reshaped`
always describe the same text. A typed check grades exact words, and a typing
surface shows blank fields, so a reshape the learner never saw must never
become what they have to reproduce. Example payload:
`tests/contracts/CardDto.quote.json`.

### NoteDto

One post-answer note. `units: [ContentUnitDto]` is its body, the same tagged
union the other `*_units` fields carry. `badge: string` is the GitHub alert
badge, lowercased: one of `note`, `tip`, `important`, `warning`, `caution`.
Always present: a note alix adds (a card table's note column, an AI
augmentation, a note the tutor condensed) is `note`, indistinguishable from an
authored `[!NOTE]`. A client that renders no badge styling still renders
`units` and loses nothing but colour.

### CitationDto

`locator: string` is the citation's `at:` label as the deck writes it:
`<key>:<path>[:<lines>]` under one of the deck's `cite:` roots, or the bare
`<key>` of a frozen URL passage; a frozen excerpt keeps the same label.
`excerpt: ExcerptDto?` is that locator's resolved source panel (its `path` is
the cited path as the locator writes it, never the file's location on the
server and never the asset object). `error: string?` explains why this locator could not resolve or why its
fingerprint no longer matches. A mismatched, missing, or ambiguous fingerprint
never returns newly addressed source lines. Exactly one of `excerpt` and
`error` is normally non-null when source access is configured.

### ImageDto

`src: string` (a `/img/<key>` URL, see §5), `alt: string?` (the `![alt](src)`
embed's alt text, null when the embed set none), `regions: [RegionDto]?`
(omitted when the image carries none), `crop: CropDto?` (omitted when the
image has no viewport).

### RegionDto

`{role: "asked"|"mask"|"cover", reveal_on_answer: bool, x: number, y: number,
width: number, height: number, unit: "px"|"%"}`. Geometry is in the source
image's own coordinate space (`"px"`) or percentages of the full source
(`"%"`); all regions and the crop on one image share one unit. Every region
is drawn as a mask. `role` names the region's purpose: `"asked"` is the
region this card asks, `"mask"` belongs to a sibling card, `"cover"` hides
content that would give an answer away. `reveal_on_answer` alone decides
unmasking: when true (an asked region, or a cover on a card whose block poses
no sibling questions) the client removes the mask on local answer reveal;
when false (a sibling mask, or a cover on a region or cloze card, whose
content could give a sibling's answer away) the mask stays on both sides. Clients never infer reveal behavior from `role` or the
card id. Masking is client-local view state: no endpoint records a reveal.

### CropDto

`{x: number, y: number, width: number, height: number, unit: "px"|"%"}`. The
visible viewport onto the source: clients render the crop window, not the
full image. Region coordinates stay in full-source space, never crop space.

### InlineRun

`{text: string, bold?: bool, italic?: bool, strike?: bool, code?: bool,
link?: bool, sub?: bool, sup?: bool, ins?: bool, answer?: bool,
math?: MathView}`.
False style flags and absent `math` are omitted. `answer` marks a blank's
hidden text shown filled in on a `front_steps` question. Concatenating `text` produces
the matching content projection. For a math run, `text` is delimiter-free
LaTeX source and the style flags are false. `strike` is `~~strikethrough~~`,
pure presentation with no study semantics. `link` is an autolink
(`<https://...>` or `<user@host>`): `text` is the bracket-free URL serving as
both label and content, styled as a link with NO navigation attached (inert).
`sub`, `sup`, and `ins` carry the styled HTML subset (`<sub>`, `<sup>`,
`<ins>`): the tags are dropped from `text` and at most one of the three is set
on a run (the grammar allows one open element at a time). Clients render them
as subscript, superscript, and underline.
Clients render runs in order and use `text` as the accessible label and
fallback.

### MathView

`{display: bool, svg?: string, error?: string}`. Exactly one of `svg` or
`error` is present. `display:false` is inline math; `display:true` is a
standalone display formula. `svg` is a self-contained, path-based artifact
generated by the Rust core. It is an ephemeral display projection: clients
must not treat it as card identity or persist it back into a deck, store, or
augmentation cache. A client that does not understand `math` may continue to
render `InlineRun.text`.

Web clients may import SVG only from `MathView.svg`; authored `text` must never
enter `innerHTML`. The artifact requires no CDN, runtime font, or client-side
LaTeX renderer.

### ContentUnitDto *(tagged union — its `kind` is unrelated to StateDto's)*

`{"kind":"sentence", "text": string, "runs": [InlineRun]}`,
`{"kind":"code", "lines": [string]}`,
`{"kind":"diagram", "src": string, "width": number, "height": number,
"alt": string, "regions"?: [RegionDto], "revealed_alt"?: string}`, or
`{"kind":"checklist", "items": [ChecklistItemDto]}`, or
`{"kind":"table", "aligns": [string], "header": [[InlineRun]],
"rows": [[[InlineRun]]]}`, or
`{"kind":"quote", "units": [ContentUnitDto]}`. Sentence `text` remains
the authored text; `runs` is its display projection. `ChecklistItemDto` is
`{checked: bool, text: string, runs: [InlineRun]}`; `text` is the content
projection and `runs` preserves inline formatting for display.

A `table` unit is a bare pipe table (one no card mapping claimed): a `|`
line whose next line is a delimiter row, plus the `|` lines that follow.
`aligns` holds one of `none` / `left` / `center` / `right` per column, read
from the delimiter row's colons; `header` is one run list per header cell and
`rows` are the body cells, each padded or truncated to the header width for
display (only the mapped-card table enforces widths). Table units appear in
`back_units`, `front_units`, and each `NoteDto.units`;
`topic_context_units` carries only raw fences and closed bare-math blocks.
A table in an answer is ONE block, like a quote: it is excluded from the typed
target, since typing pipe syntax tests transcription rather than
understanding, and it reveals whole rather than a row at a time (see
`AnswerStepDto`). Example payload:
`tests/contracts/CardDto.table.json`.

A `quote` unit is a bare blockquote run: quoted content, never a note (a
blockquote whose first line is a GitHub alert badge is a `NoteDto` instead).
It carries its own `units`, so a quotation can hold prose, code, or a list,
and the `>` markers never reach a client. A quote is ONE block: it is
excluded from the typed target, since typing a quotation back tests
transcription rather than understanding, and it reveals whole rather than a
marker line at a time (see `AnswerStepDto`). `back` / `back_runs` still carry
its raw lines, which a client slices by a step's span. Example payload:
`tests/contracts/CardDto.quote.json`.

A `diagram` unit is a frozen mermaid fence, rendered: it occupies the
fence's own position in the unit stream. `src` is a `/img/<key>` URL (see
§5 Images); `width`/`height` are LOGICAL pixels — the raster behind the
URL is larger (2x), so clients size the element from these fields, never
from the image's natural size. The server resolves availability: a fence
that is not frozen, whose stamp is stale, whose frozen objects are
missing, or whose spans do not bind arrives as a plain `code` unit in the
same position instead — clients never decide fallback. Example payload:
`tests/contracts/CardDto.diagram.json`.

A diagram whose fence carries bound spans arrives MASKED: `regions`
(absent when empty) are RegionDto overlays in the raster's own pixel
space (the image's natural size), drawn by the same machinery as image
regions — the asked mask lifts on answer, sibling masks and covers stay.
`alt` is then the visible label inventory in reading order with masked
labels elided (never the mermaid source: source node ids can spell out a
masked label's text), and `revealed_alt` (absent when nothing is masked)
is the post-answer accessible name — asked labels revealed, siblings and
covers still elided. Clients swap the element's accessible name to
`revealed_alt` when the answer state changes. An unmasked diagram keeps
the fence's mermaid source as `alt`. Example payload:
`tests/contracts/CardDto.front_units.masked.json`.

### ExcerptDto / LineDto

`ExcerptDto`: `path: string`, `lines: [{n: number, text: string}]`,
`truncated: bool`, `prose: bool`. `path` is the path the locator cites under
its root (the root's url for a frozen url passage), for display. `prose` is true when the cited file's
extension is `md`, `markdown`, `txt`, `rst`, `adoc`, `org` or `tex`
(compared without case); a client may wrap the lines of a prose excerpt and
keeps the lines of any other excerpt unbroken.

### CrumbDto

`regions: [string]`, `current: number`, `cells: [[Cell]]` (one cell per card
per region; the same `Cell` shape as `DeckDrawerDto.heatmap`)
*(presentational)*.

### BrowseDto

`phase: "select"|"browse"`, `label: string`, `cards: [CardDto]`.

### DeckListDto

`workspaces: [DeckItemDto]`, `recent: [DeckItemDto]`, `folders: [DeckItemDto]`.

### DeckItemDto

| Key | Type | Meaning |
|---|---|---|
| `name` | string | The stable resolution key for this row (also used by `/api/reset`, `/api/browse`, and import's/generate's `dest`). **Only deck rows are selectable:** a group row (`is_workspace`, or a folder) is a container — `/api/select` rejects it with 400. Drill into `members` and select one of those. |
| `selectable` | bool | **structural**: this row's `name` is the kind of thing `/api/select` accepts (a deck; false for workspace/folder rows). `reviewable*` is state, not structure. |
| `label` | string | Display title. |
| `meta` | string? | Badge text: for an examined deck the highest exam standing with the day it was reached and the last full sitting's day and points (`last exam (4 Nov) 15 / 18`, `passed (2 Nov) · last exam (4 Nov) 15.5 / 18`, `mastered (4 Nov) · last exam (4 Nov) 17 / 18`, plus ` · N to drill` on a mastered deck with unretired cards); otherwise a completion state (`done ✓`, `exam due`); a group's `N decks`, or an `error` row's generic explanation line; `null` for `new`/`started` rows, whose state chip is their only signal *(presentational: parse nothing from it)*. |
| `state` | string | `new` \| `started` \| `finished` \| `examdue` \| `error` for decks; `workspace` \| `folder` \| `error` for groups (open set). An `error` deck's own document fails to load, or its progress document cannot be read: render it red and keep it listed (`selectable` stays `true`), but treat it as unstartable: every `reviewable*` flag is false and `/api/select` and `/api/browse` both reject it with 400. An `error` group is a workspace whose `alix.toml` does not parse: `meta` carries the parse message, `members` is empty. |
| `locked` | bool | A `requires:` prerequisite isn't passed (exam-gating only — drilling stays allowed). |
| `reviewable` | bool | Anything to do at any depth (or trace/exam special cases). On a **group** row this aggregates its members — it describes what's due inside, not that the group itself can be selected. |
| `reviewable_recognize` / `reviewable_recall` / `reviewable_reconstruct` | bool | Per-depth honest due-ness — gate depth choices on these. Same group-aggregates-members caveat as `reviewable`. `reviewable_recognize` is pick-only: it needs a card that is both due at Recognize **and** recognizable (see `can_recognize`). |
| `can_recognize` | bool | The deck has at least one recognizable card: authored task-list options, or cached choice distractors (`alix deck augment --target choices`), that build a pick. Gate the **Recognize** depth on this: a deck without it can build no pick, so Recognize is unavailable (grey it out) even under cram. Group rows aggregate members. |
| `mastered` | bool | A full sitting that met the review condition scored every answer PASS (`mastered_at_ms`). |
| `passed_at_ms` | number? | When every topic of the deck first passed at `pass_threshold`, in a sitting that met the review condition; unlocks dependents' exams. Null when never. |
| `full_exam_result` | {pass, partial, total}? | Raw verdict counts of the last full sitting (points are pass + partial / 2). Null when none. |
| `topics` | {passed, needs_work, unexamined} | Topic counts by status, read from the deck's topic results: a result counts only while its fingerprint equals the topic's current sources' fingerprint, so a topic whose sources changed is `unexamined`. All zero for a deck without an exam. |
| `exam_changed` | bool | The deck holds a standing (`passed_at_ms` or `mastered`) and the material it was earned on has changed since: a sourced topic's fingerprint differs from the standing's stamp, or an unsourced topic holds a card id the stamp does not list. Render the badge dashed; it still unlocks. False without a standing. |
| `exam_filter` | string | What "only topics needing work" would select: `none` (every topic passed) \| `partial` \| `all` (no topic passed) *(closed)*. `none` for a deck without an exam. |
| `is_trace` | bool | Selecting it traces instead of reviewing. |
| `examable_now` | bool | Its exam can be sat right now. |
| `examable` | bool | Declares sources, so has an exam at all (even if locked). |
| `exam_prepared` | bool | An exam was written ahead over the deck's current sources and waits to be taken (`POST /api/exam/start`). |
| `recent` | bool | Belongs in a recents view. |
| `is_workspace` | bool | Group flavor. |
| `description` | string? | Workspace goal line. |
| `members` | [MemberDto] | Workspace/folder members. |
| `path` | string? | Location hint *(presentational)*. |
| `icon` | string? | `/img/<key>` emblem URL. |
| `icon_svg` | bool | *(presentational)* |
| `has_topology` | bool | A focus drawer (region view) is available. |
| `badge_depth` | string? | Highest badged depth (`recognize`\|`recall`\|`reconstruct`). |
| `badge_dotted` | bool | The badge lapsed (render dotted) *(presentational)*. |
| `new_cards` | bool | Fresh material since badging. |
| `crammable` | bool | The row has at least one card a cram could serve: an authored **or personal** card that has not retired, with a readable progress document (a session serves both, so both count). Independent of due-ness: it stays true while every depth sits in a cooldown, which is when a cram is wanted. Gate the depth control on `reviewable || crammable`, and each depth chip on its own `reviewable_*` unless cram is on. Group rows report `false` (they are not selectable). |
| `last_launch` | string | How the deck was last launched: `recognize`, `recall`, `reconstruct`, or `walk`. Before any launch, the deck's default depth. A client offers this launch as the deck's primary action. |
| `last_activity_ms` | int? | When the row was last worked on: the latest review, introduced or walked card, or exam sitting (epoch ms); on a workspace or folder row, the latest among its members; `null` when there is none or the progress document is unreadable. Also on each entry of `members`. A client marks the greatest value among the rows it lists as the place to continue. |
| `track_confidence` | bool | Present and `true` when the deck tracks confidence; absent otherwise. A client shows it as the launch menu's toggle and sends a change with `/api/select`. |
| `deadline` | DeadlineDto? | A workspace's "ready by" target ({#deadlines}). Present only on a workspace row whose `alix.local.toml` sets one; `null` on every deck/folder row and on a workspace with none set. **Additive**: clients must tolerate its absence/null, same as any other optional field here. |

### DeadlineDto

| Key | Type | Meaning |
|---|---|---|
| `date` | string | ISO `YYYY-MM-DD`. |
| `days_left` | number | `date` minus today, in local days. Goes negative past the date (render "was due", not an error). |
| `ready` | number | Member decks counted ready: passed, or finished with no exam grounding to pass. |
| `total` | number | The workspace's member decks. |

### MemberDto

`DeckItemDto`'s fields minus `recent`, `is_workspace`, `description`,
`members`, `path`, `icon`, `icon_svg` and `deadline`, plus `indent: number` and
`tree: string` (the `├─`/`└─` branch prefix) — both *(presentational)*.
`selectable` is always `true` here — a member row is always a deck file,
never a group.

### DeckDrawerDto

`description: string | null` (the deck's frontmatter `description:`, if any),
`heatmap: [Cell]` (one cell per card in file order). A `Cell` is
`{tier: string, locked: bool}`. `tier` comes from the seven-value
vocabulary `"unseen"` | `"seen"` | `"learning"` | `"learned-strong"` |
`"learned-fading"` | `"learned-weak"` | `"retired"`). The tiers are a ladder
of what the learner DID: `unseen` has no store entry; `seen` has one but no
correct answer yet (a wrong attempt stays `seen`); `learning` was correct at
least once (`total_passes > 0`) but has not graduated, which with
`[review] short_term = false` only a card failed or partly passed before its
first pass reaches, since one pass graduates; the three `learned-*`
values are a graduated card banded by its CURRENT Recall retrievability
(strong: `>= 0.9`, matching the scheduler's default request retention; weak:
`< 0.7`; fading between; the thresholds live lib-side, clients only map the
strings to colors); `retired` is past the retire cap, evaluated before the
bands because a retired card's long interval decays its retrievability and
would otherwise paint the best-known cards `learned-weak`. `locked` is
orthogonal to the tier: it is true when the card is a sub-card whose parent
has not graduated, so it is typically true alongside `unseen`. A locked card
counts toward the deck totals but is served by no session.
`topologies: [{name, principle, regions: [{name, cells: [Cell]}]}]` (always
present, empty when the deck has no topology augmentation; `cells` are the same shape as
`heatmap`), and a nested progress funnel `total`, `seen`,
`graduated`, `retired` (all `number`). `total` is the deck's card count (not
derivable from `heatmap`, which lists only stamped cards); the rest count cards
at or past a stage and nest `retired <= graduated <= seen <= total`: `seen` was
presented at least once, `graduated` reached FSRS review (shown to the user as
"learned"), `retired` is past the retire cap. The drawer prints them middle-dot
separated (`N cards · s seen · k learned · r retired`), hiding every component
that is zero, so a fresh deck reads as a plain "N cards". Powers the picker's
focus drawer.

### CheckFeedbackDto

`results: [{input, expected, passed}]`, `passed: bool`. Evidence only — grade
separately.

### ChooseFeedbackDto

`chosen: number`, `correct: number`, `passed: bool`. This is where the correct
choice index is disclosed.

### MultiChooseFeedbackDto

The select-all reply (`choices_multiple` states): `chosen: [number]`,
`correct: [number]`, `passed: bool`. Both lists are ascending and
deduplicated; `chosen` echoes the submission after that normalization, and
`passed` is exact set equality, no partial credit.

### AskDto / ExchangeDto / AskInfoDto / DraftCardDto

`AskDto`: `transcript: [{q, a, units}]`, `thinking: bool`, `previous_card:
bool`, `can_distill: bool`, `status: string?`, `error: string?`, `draft:
DraftCardDto?`.
`can_distill` is true only when the transcript has an answer newer than the
last note or card made from it and no tutor call is running. Clients use this
server-owned gate for both distillation actions. `previous_card` is true
while the running call belongs to a card the learner has left: a note still
condensing when the card advances keeps running and is written to the card
it was asked on (ADR 0056), the slot stays held until it settles, and the
next poll then carries `status: "note saved"` beside the new card's empty
transcript; a question or draft left behind by an advance is dropped
(ADR 0027). A client shows the held slot as the tutor still working on the
previous card. `status` may report that only
frozen evidence is available when the live source cannot be used. `draft` is
the last card the tutor drafted from the conversation (`POST
/api/ask/card/draft`, §4.5); it persists until the subject changes.
`DraftCardDto`: `front: string`, `back:
[string]`. `AskInfoDto`: `backend: string` (the configured AI backend's
canonical lowercase name: `"claude"` | `"gemini"` | `"codex"` | `"copilot"`;
clients use it to name who is answering), `model: string`, `effort: string`
(literal `"default"` when unset).

Each `ExchangeDto` keeps the raw answer in `a` for transcript replay and note
or card creation. Its `units: [ContentUnitDto]` is the same answer parsed with
the deck content grammar, including inline code runs and fenced `code` units;
clients render `units` and do not parse `a` themselves.

### CreateCardReq / CreateCardResp

`CreateCardReq` is the request body for `POST /api/ask/card/create` (§4.5):
`front: string`, `back: [string]`, the learner's edited draft. It derives
`Deserialize` only, so it is documented here but not snapshot-pinned (§8's
"request bodies aren't snapshot-tested" note). `CreateCardResp`: `id: string`
is the newly minted personal card's prefixed id (`card-<token>`), matching
how the store keys ids.

**Card id format.** A card id is always a JSON **string** on the wire (it has
always been, since JSON object keys are strings). Its *value* is the card's
prefixed **id**: `card-<token>` for a plain card, `card-<token>-b<stamp>`
for a blank span (`-g<hash>` for a group), or `card-<token>-r` for the reversed
half of a dual-direction card. Deck ids are `deck-<token>` and name the deck's
state documents (`.alix/progress/deck-<token>.json`, `augment/deck-<token>.json`) and
asset directory (`assets/deck-<token>/`). It is no longer a decimal `u64`.
Clients must treat an id as an opaque string and never parse it as a number.

### RefusalDto

| Field | Type | Notes |
| --- | --- | --- |
| `error` | string | Why the request was refused before routing. `"foreign origin"` is the only value. |

Example: `tests/contracts/RefusalDto.json`.

### HealthDto

| Key | Type | Meaning |
|---|---|---|
| `app` | string | Always `"alix"`. |
| `profile` | string | The launch profile this server runs. |

No other key. Once a server's owner has failed, every request, `/health`
included, is answered 503 while the server stops.

Example: `tests/contracts/HealthDto.json`.

### VersionDto

| Key | Type | Meaning |
|---|---|---|
| `version` | string | The crate version. |
| `commit` | string | The commit the server was built from; empty when it was built without a git checkout. |
| `root_id` | string | Stable identity of the served folder, `root-` plus 26 canonical Crockford base32 characters. |
| `profile` | string | The launch profile serving this root. |
| `host` | string? | The serving machine's hostname without its domain; null when the system reports none. |

### SyncEntriesDto / SyncEntryDto

`SyncEntriesDto`: `root_id: string`, `entries: [SyncEntryDto]`.

| `SyncEntryDto` key | Type | Meaning |
|---|---|---|
| `name` | string | Exact top-level picker name accepted by `entry=`. |
| `kind` | string | Exactly `workspace` or `deck`. |
| `members` | integer | Successfully loaded initialized member count; 1 for a loadable loose deck. |
| `unpacked_bytes` | integer | Sum of `bytes` in this entry's pull manifest. |
| `fingerprint` | string | 13 lowercase base32 characters (the XxHash64 value in the deck-locator fingerprint form) over this entry's pull-manifest file rows in byte-wise `path` order, each `path`, NUL, `bytes` in decimal, NUL, `fingerprint`, LF. Equal fingerprints mean the pull would land identical files; a phone skips such an entry. |
| `left_out` | `[string]` | Entry-relative paths that could not be loaded and are omitted from the pull and push index. |

Example: `{"root_id":"root-00000000000000000000000000","entries":[{"name":"Biology","kind":"workspace","members":2,"unpacked_bytes":4096,"fingerprint":"9yb0b38z4tq3b","left_out":["decks/draft.md"]}]}`.

### SyncPullManifest / SyncFileDto / SyncDeckDto

The version-2 `.alix/pull.json` document inside a sync ZIP:

| Key | Type | Meaning |
|---|---|---|
| `version` | integer | Exactly 2. |
| `root_id` | string | Identity of the served root that produced the pull. |
| `entry` | string | Exact picker entry name. |
| `kind` | string | Exactly `workspace` or `deck`. |
| `files` | `[SyncFileDto]` | Every ZIP path except `.alix/pull.json` itself. |
| `decks` | `[SyncDeckDto]` | One row per initialized member. |

`SyncFileDto` has `path: string`, `bytes: integer`, and `fingerprint: string`.
Paths are root-relative slash-separated ZIP names with no empty, `.`, `..`,
root, or prefix component. Fingerprints are 13 lowercase base32 characters, the same form as deck locator fingerprints.

`SyncDeckDto` has `path: string`, `deck_id: string`, and `revision: integer?`.
The revision is null when no progress document existed in the pull.

Example: `{"version":2,"root_id":"root-00000000000000000000000000","entry":"Biology","kind":"workspace","files":[{"path":"decks/cells.md","bytes":4,"fingerprint":"028t5cy4tqkff"}],"decks":[{"path":"decks/cells.md","deck_id":"deck-cells","revision":null}]}`.

### SyncPushDto / SyncConflictDto / SyncRootDto

An accepted push returns `SyncPushDto { deck_id: string, revision: integer }`.
Example: `{"deck_id":"deck-cells","revision":8}`.

A revision conflict returns all keys in `SyncConflictDto`:

| Key | Type | Meaning |
|---|---|---|
| `deck_id` | string | Deck whose write was refused. |
| `desktop_revision` | integer? | Current disk revision, null when no document exists. |
| `pulled_revision` | integer? | Revision asserted by the client, null for a `none` header. |
| `desktop_writer` | `Writer?` | Current disk writer `{device, at_ms}`, or null with no document. |

Example: `{"deck_id":"deck-cells","desktop_revision":9,"pulled_revision":7,"desktop_writer":{"device":"desktop","at_ms":42}}`.

A root mismatch returns `SyncRootDto { root_id: string }`, naming the root the
server currently exposes. Example:
`{"root_id":"root-00000000000000000000000000"}`.

### SyncFailureDto

Every 500 from the sync routes and from `GET /api/version` carries all keys in
`SyncFailureDto`:

| Key | Type | Meaning |
|---|---|---|
| `class` | string | `damaged-sync-state`, `unreadable-deck-file`, or `malformed-request`. |
| `message` | string | What failed; alix's own files by their fixed names (`.alix/sync.toml`, `alix.local.toml`), a deck by its minted id, everything else by its kind. Never a host path or a user-authored file name. |
| `remedy` | string | One sentence fixed per class: `damaged-sync-state` says ``Run `alix doctor` on the computer.``, `unreadable-deck-file` says ``Check the file on the computer, then run `alix doctor`.``, `malformed-request` says `Update both apps, then file a bug report.` |

Example:
`{"class":"damaged-sync-state","message":"cannot read .alix/sync.toml","remedy":"Run `alix doctor` on the computer."}`.

The same class and message go to the server's stderr and to its log record
for the request (`sync=<class> message=<message>`); a bug-report archive keeps
that record after its redaction pass.

### DoctorDto / DoctorRowDto

The web doctor report (`GET /api/doctor`): the CLI's free checks (config,
local log path, store, decks, backend, share), serialized in that order. The costed
`--backends` end-to-end probe stays CLI-only — this endpoint never makes a
network call.

`DoctorDto`: `rows: [DoctorRowDto]`.

| Key | Type | Meaning |
|---|---|---|
| `name` | string | The check's name: `config` \| `log` \| `store` \| `decks` \| `backend` \| `share` (open set; mirrors `alix doctor`'s rows). |
| `status` | string | `ok` \| `warn` \| `fail` (open set). |
| `detail` | string | What was found, one line. |
| `remedy` | string? | The fix; present whenever `status` isn't `ok`. |

Example (from the pinned test, illustrating the shape, not a real report):
`{"name":"config","status":"ok","detail":"~/.config/alix/config.toml parses","remedy":null}`
and ``{"name":"share","status":"warn","detail":"`wormhole` not found on PATH","remedy":"pipx install magic-wormhole"}``.

### PairDto

The pairing sheet (`GET /api/pair`): the URL another device should open to
reach this instance, and a QR of it to scan.

| Key | Type | Meaning |
|---|---|---|
| `url` | string | The pairing URL (`http://<lan-ip>:<port>/?token=<t>` when reachable off-device, else the loopback URL, which also carries `?token=<t>`). |
| `svg` | string? | A complete, self-contained inline `<svg>` element encoding `url` as a QR code — safe to inject directly into the page. Rendered black-on-white deliberately (scannability over theme-matching). `null` on a localhost-only instance, since there's nothing another device could reach. |
| `lan` | bool | Whether this instance is reachable off-device (mirrors `svg`'s presence). |

Example (localhost-only, from the pinned test):
`{"url":"http://127.0.0.1:7777/","svg":null,"lan":false}`.

### ResetDto

The result of `POST /api/reset`: what got wiped.

| Key | Type | Meaning |
|---|---|---|
| `deck` | string | The row's resolved display name (as sent in the request). |
| `cards_cleared` | number | How many card schedules were removed. |

A `deck` naming a workspace/folder row resets every member deck it lists, not
just one file. Example (from the pinned test):
`{"deck":"rust.md","cards_cleared":17}`.

### RemovalPreviewDto

The result of `POST /api/library/remove/preview`: the irreversible stakes and
the Alix-owned artifact set, before any removal.

| Key | Type | Meaning |
|---|---|---|
| `target` | string | The resolved catalog name sent by the client. |
| `kind` | string | `"deck"` or `"workspace"` *(closed)*. |
| `decks` | number | Deck files covered by the target. |
| `cards_with_progress` | number | Cards whose earned progress will be removed. |
| `earliest_review_ms` | number? | Earliest review timestamp among that progress, as epoch milliseconds; null when no review timestamp exists. |
| `files` | [string] | Display-safe labels for owned files that will be removed. |
| `directories` | [string] | Display-safe labels for owned directories that will be removed. |
| `dependents` | [string] | Decks whose `requires:` edge names a removed deck; removal still succeeds and unlocks them. |

Example: `tests/contracts/RemovalPreviewDto.json`.

### RemovalDto

The result of a completed `POST /api/library/remove`.

| Key | Type | Meaning |
|---|---|---|
| `target` | string | The removed catalog name. |
| `kind` | string | `"deck"` or `"workspace"` *(closed)*. |
| `removed` | [string] | Display-safe labels for every artifact actually removed. |
| `decks_removed` | number | Number of deck files removed. |
| `directory_removed` | bool | True only when an empty workspace root was removed too; always false for a deck. A false value for a workspace means unowned files kept the folder in place, which clients must explain to the user. |
| `dependents` | [string] | Decks unlocked by the removal. |

Example: `tests/contracts/RemovalDto.json`.

### RemovalFailureDto

The 500 response when removal completed only part of its ordered set. This is
the structured exception to the bare-error convention in §3.

| Key | Type | Meaning |
|---|---|---|
| `target` | string | The catalog name removal attempted. |
| `error` | string | `"removal incomplete"`. |
| `completed` | [string] | Display-safe labels for artifacts already removed. |
| `failed` | string | Display-safe label for the artifact that stopped removal. |
| `recovery` | string | User-facing instruction to inspect and repair with `alix doctor`. |

Example: `tests/contracts/RemovalFailureDto.json`.

### ImportDto

The result of `POST /api/import`: the placed file's name and its card count.

| Key | Type | Meaning |
|---|---|---|
| `deck` | string | The written file's name (its `name` after sanitizing to a bare file-name and forcing a `.md` extension). |
| `cards` | number | How many cards it parsed to. |

Example (from the pinned test): `{"deck":"kanji.md","cards":40}`.

### GenerateDto

The result of `POST`/`GET /api/generate`, polled per §3's pattern (§4.7).

| Key | Type | Meaning |
|---|---|---|
| `phase` | string | `generating` \| `done` \| `error` (open set). |
| `deck` | string? | The placed file's name — set once `done`. |
| `cards` | number? | Cards it parsed to — set once `done`. |
| `elapsed` | number? | Seconds since the job started (kept ticking even after it finishes). |
| `error` | string? | Set on `error` — including a parse failure on a deck that was still saved. |

Example (from the pinned test):
`{"cards":12,"deck":"rust-ownership.md","elapsed":41,"error":null,"phase":"done"}`.

### ShareDto

The result of `POST`/`GET /api/share`, polled per §3's pattern (§4.8).

| Key | Type | Meaning |
|---|---|---|
| `phase` | string | `staging` \| `code` \| `sent` \| `error` (open set). |
| `code` | string? | The wormhole code mnemonic, once received — shown to the other side. |
| `elapsed` | number? | Seconds since the job started (kept ticking even after it finishes). |
| `error` | string? | Set on `error` — including a spawn failure (`wormhole` not installed), which surfaces the install hint here rather than a bare error status. |
| `sources_omitted` | number | Source files left home because the request did not set `with_sources`; `0` when they were carried or the share has none. |

Example (from the pinned test): `{"phase":"code","code":"7-alpha-bravo","elapsed":3,"error":null,"sources_omitted":2}`.

### ReceiveDto

The result of `POST`/`GET /api/receive` (and the synchronous `POST
/api/receive/zip`), polled per §3's pattern (§4.9).

| Key | Type | Meaning |
|---|---|---|
| `phase` | string | `receiving` \| `done` \| `error` (open set). |
| `landed` | string? | The landed file/folder name — set once `done`. |
| `stripped` | [string] | Private state, temp, conflict, backup, or hidden entries (§4.8) stripped from a leaked folder, if any. |
| `elapsed` | number? | Seconds since the job started (kept ticking even after it finishes); always `0` for the synchronous `/api/receive/zip`. |
| `error` | string? | Set on `error` — including a spawn failure (`wormhole` not installed), which surfaces the install hint here rather than a bare error status. |

Example (from the pinned test):
`{"phase":"done","landed":"rust-decks","stripped":["progress"],"elapsed":9,"error":null}`.

### ExamDto

| Key | Type | Meaning |
|---|---|---|
| `phase` | string | `generating` \| `answering` \| `grading` \| `results` \| `remediating` \| `remediated` *(closed)*. |
| `deck` | string | Deck name. |
| `strictness` | string | `strict` \| `balanced` \| `lenient` *(closed)*. |
| `total` / `current` | number | Question count / current index. |
| `question` | string? | The current prompt (answering phase). |
| `question_units` | [ContentUnit]? | `question` parsed like a tutor answer, except a prose run stays one unit: inline code, math, and fenced code blocks. |
| `answer` | string | Saved answer for the current question. |
| `answer_locked` | bool | The current answer was given and moved on from; it cannot change. |
| `on_last` | bool | |
| `grades` | [ExamGradeDto] | Populated in results. |
| `topics` | [ExamTopicDto] | The examined topics in deck order, populated in results. |
| `verdicts` | {pass, partial, total}? | The sitting's raw verdict counts; null until graded. A client shows points as pass + partial / 2 over total. |
| `full` | bool | The sitting examines every topic of the deck that has sources. |
| `mastered` | bool | A full sitting where every answer was PASS. |
| `exam_high_mark` | string? | The deck's highest exam result after the sitting, worded by the lib: `"mastered (4 Nov)"` or `"passed (2 Nov)"` (local date; the year only outside the current one); null before results or while the deck has neither. |
| `exam_changed` | bool | After results: the deck holds an exam high mark and the material it was earned on differs from this sitting's evidence stamp, as in `DeckItemDto.exam_changed`. Render the mark dashed. False before results. |
| `unsourced_topics` | [string] | Labels, in deck order, of the topics holding cards that no source binds, so the sitting does not examine them; the leading topic is named by the deck title. A client lists them as not examined. |
| `gaps` | [string] | Named understanding gaps. |
| `can_remediate` | bool | A failed topic has an answer that missed key points. |
| `remediated_count` | number? | Null until remediation completes. |
| `unlocks` | [string] | Deck names this sitting unlocked (it set the deck's `passed_at_ms`). |
| `thinking` | bool | Poll while true. |
| `error` | string? | |
| `elapsed` | number? | Seconds the in-flight call has run. |

### ExamTopicDto

`topic_id: string` (the topic's id, the deck id for the leading topic),
`fingerprint: string` (the fingerprint of the sources the topic was examined
over; the result is recorded under `topic_id` with it, and counts only while
it equals the topic's current one), `label: string` (the topic's heading, or
the deck title for cards without one), `cards: [card-id]` (the topic's member
cards), `pass: bool` (the share of PASS reached `pass_threshold`),
`verdicts: {pass, partial, total}`. A topic that drew no question is not
listed (nothing is recorded for it), and `ExamGradeDto.topic` indexes this
list.

### ExamGradeDto

`topic: number` (index into `topics`), `shape` (`instance` \| `boundary`
\| `fix`, closed), `mental_model: string` (the idea the question tests),
`question`, `points: [string]`, `answer`, `verdict`, `feedback`,
`missed: [string]`, and the model-written ones parsed as `ExamDto.question_units`
is: `question_units: [ContentUnit]`, `points_units: [[ContentUnit]]`,
`feedback_units: [ContentUnit]`, `missed_units: [[ContentUnit]]` (one list per
point or miss). `answer` is the learner's own text and stays raw. **`verdict` is uppercase**: `PASS` \| `PARTIAL` \| `FAIL`
*(closed; note this vocabulary differs from grade tokens — two domains)*.

### AugmentDto / AugmentRowDto

`AugmentDto`: `deck`, `cards: number`, `rows: [AugmentRowDto]`,
`busy: string?` (the generating target), `elapsed: number?`, `error: string?`,
`queued: [string]` (targets still waiting behind the busy one in the current
batch), `done: [string]` (targets the current batch has already finished
successfully), `failed: [{target, error}]` (targets the current batch
attempted and failed; one target's error doesn't stop the rest from running).
`AugmentRowDto`: `kind`, `label`, `covered: number`, `eligible: number`,
`items: [string]`, `busy: bool`.

### TraceSessionDto

| Key | Type | Meaning |
|---|---|---|
| `kind` | string | Always `"trace"`. |
| `phase` | string | `predict` \| `reveal` \| `done` *(closed)*. |
| `description` | string | |
| `description_runs` | [InlineRun] | Display projection of `description`. |
| `total` / `current` | number | `current` is **1-based**. |
| `path` | [HopDto] | The rail. |
| `prompt` | string? | |
| `prompt_runs` | [InlineRun]? | Display projection of `prompt`; null with it. |
| `givens` | [string] | |
| `given_runs` | [[InlineRun]] | Display projection of `givens`, one run list per given. |
| `locator` | string? | The checkpoint's `at:` label, `<key>:<path>[:<lines>]` or a bare `<key>`. |
| `prediction` | string? | Echoed on reveal. |
| `excerpt` | ExcerptDto? | |
| `excerpt_error` | string? | |
| `points` | [string] | Key points to self-check against. |
| `point_runs` | [[InlineRun]] | Display projection of `points`, one run list per point. |
| `note` | string? | |
| `note_runs` | [InlineRun]? | Display projection of `note`; null with it. |
| `summary` | SummaryDto? | Present at `done`. |

### WalkDto

| Key | Type | Meaning |
|---|---|---|
| `kind` | string | Always `"walk"`. |
| `phase` | string | `front` \| `answer` \| `done` *(closed)*. |
| `card` | CardDto? | The current item, rendered as review renders it (answer included; a client shows it once `phase` is `answer`). Null at `done`. |
| `choices` | [string]? | The authored options of a choice item, in a stable order for the whole walk; null on a flip item and at `done`. The correct index is sent only in the choose reply. |
| `choices_multiple` | bool? | `true` on a select-all item: submit `indices`. Null otherwise. |
| `choice_runs` | [[InlineRun]]? | Display projection of `choices`, in index lockstep; null with it. |
| `topic_first` | bool | True on the first item of each nonempty topic in this walk: present the topic by itself. |
| `mode` | string | `choice` \| `line` (a `reveal: line` item) \| `flip`. |
| `input` | string | `type` \| `draw`, as on `StateDto`. |
| `position` | number | How many items this walk has passed: the 0-based index of the current item, equal to `total` at `done`. |
| `total` | number | Items in this walk. |
| `label` | string | The deck's display name *(presentational)*. |
| `study_revision` | number | The revision every walk mutation echoes in `X-Alix-Study-Revision`. |
| `pick` | string? | `correct` \| `wrong` after a pick on this item; absent otherwise. |
| `save_error` | string? | Absent while saving works; set as on `StateDto` once a grade could not be saved. |
| `tutorial` | bool? | `true` on the tutorial walk (`POST /api/tutorial`): hide note and card creation. Absent otherwise. |

### HopDto

`prompt: string`, `delta: string?` (`passed` \| `partly` \| `failed`, null
while untraced), `current: bool`.

### SummaryDto

`passed`, `partly`, `failed`, `total`: numbers; `weak: [number]` (**1-based**
hop numbers).

### RemoteCard / RemoteTurn / RemoteAskReq / RemoteDraftReq / RemoteNoteReq

Request bodies for the remote surface (§4.11). The server holds no tutor
session of its own for a remote call, so the client sends the stable ids,
fallback card text, and history every time; these derive `Deserialize` only,
so, like `CreateCardReq`, they are documented here but not snapshot-pinned
(§8).

`RemoteCard`: required `deck_id: string`, required `card_id: string`,
`subject: string`, `front: string`, `back: [string]`, `at: string?`. The text
fields and optional citation locator are the card-only fallback payload; `at`
is the first citation's `<key>:<path>[:<lines>]` label (a label that does not
parse is dropped, not an error).

`RemoteTurn`: one prior tutor exchange the client re-sends: `q: string`,
`a: string`.

`RemoteAskReq` (`POST /api/remote/ask`): `card: RemoteCard`, `history:
[RemoteTurn]`, `question: string`.

`RemoteDraftReq` (`POST /api/remote/ask/draft`): `card: RemoteCard`,
`history: [RemoteTurn]`.

`RemoteNoteReq` (`POST /api/remote/ask/note`; since 0.6.0): `card:
RemoteCard`, `history: [RemoteTurn]` (the same shape as `RemoteDraftReq`,
kept as its own type so the name matches its own endpoint).

`RemoteCreateCardReq` (`POST /api/remote/ask/card`): `deck_id: string`,
`card_id: string`, `front: string`, `back: [string]`, the learner's edited
draft for the served deck; `card_id` (required) names the card the draft was
made on, and the new card joins that card's topic.

Example `RemoteAskReq` body (a real request from `tests/api.rs`'s remote
round-trip suite):
`{"card":{"deck_id":"deck-d1","card_id":"card-q1","subject":"sample.md","front":"2 + 2","back":["4"],"at":null},"history":[],"question":"why does this matter?"}`.

### RemoteCreateCardResp

The reply to `POST /api/remote/ask/card` (§4.11): `id: string`, the minted
card's prefixed id (`card-<token>`), and `block: string`, the exact stamped
text the desktop appended to its sidecar, or for an identical retry the kept
card's stored bytes, which have that same form (`## front`, the back lines, the
`<!-- topic: ... -->` line, the `<!-- id: ... -->` line, each
newline-terminated). The phone appends the
block as it is, so the next pull's copy of the sidecar is identical to what
the phone already holds.

### PreparingJobsDto

Every exam being written ahead, as one reply of `/api/exam/generate`,
`/api/exam/preparing`, or `/api/exam/generate/cancel`: `sequence: number`
(increases with every such reply the server handles; it starts from the
server's clock in milliseconds, so it keeps increasing across a restart
unless the clock moved back; a reply with a lower `sequence` than one already
applied is stale), `jobs:
[PreparingDto]`.

### PreparingDto

One exam being written ahead (an entry of `PreparingJobsDto.jobs`):
`deck: string` (the name the request gave), `state: "generating" | "ready" |
"failed"` *(closed)*, `elapsed: number` (seconds since it started),
`estimate: string?` (a rough wait worded for the learner, e.g. `"usually 10
to 20 minutes"`; null once it finished, or when there is none for the
backend), `error: string?`
(set when `failed`).

### RemoteAskDto

The reply to a remote tutor call (`POST`/`GET /api/remote/ask`, `POST
/api/remote/ask/draft`, `POST /api/remote/ask/note`; §4.11). Unlike
`AskDto`, it carries no transcript of its own (the client already holds it),
just the newest turn's outcome.

| Key | Type | Meaning |
|---|---|---|
| `thinking` | bool | Poll while true. |
| `card_only` | bool | Fixed when the job starts and unchanged on thinking, settled, and error replies. True means the server used only the request's fallback card payload; false on the idle DTO. |
| `status` | string? | Fixed when the job starts and always serialized. The desktop tutor's frozen-only warning when frozen evidence exists without usable live context; otherwise `null`. |
| `answer` | string? | The tutor's reply to a question call. `null` for a draft or note call, or while thinking. |
| `units` | [ContentUnitDto] | The settled question answer parsed with the deck content grammar. Empty while thinking and for draft, note, error, or idle replies. The raw `answer` stays available for history replay. |
| `draft` | DraftCardDto? | The drafted card from a draft call. `null` for a question or note call, or while thinking. |
| `note` | [string]? | Condensed note lines (at most three) from a note call, since 0.6.0. `null` for a question/draft call, or while thinking; an empty array is a valid settled outcome ("nothing to save"), not an error. |
| `error` | string? | Set on failure. |
| `elapsed` | number? | Seconds the in-flight call has run; `null` once settled. |

Example, settled with a draft (from the pinned test):
`{"thinking":false,"card_only":false,"status":"The tutor has partial context.","answer":"so drops are deterministic","units":[{"kind":"sentence","text":"so drops are deterministic","runs":[{"text":"so drops are deterministic"}]}],"draft":{"front":"Why does Rust use one owner per value?","back":["so drops are deterministic","no GC needed"]},"note":null,"error":null,"elapsed":null}`.

Example, settled with a note (from the pinned test):
`{"thinking":false,"card_only":false,"status":null,"answer":null,"units":[],"draft":null,"note":["ownership drops values deterministically","no GC needed"],"error":null,"elapsed":null}`.

### RemoteExamDto

The state of a paired phone's exam generation (`/api/remote/exam`,
`/api/remote/exam/start`; §4.11). It says nothing about the questions: those
come in `CarriedReplyDto` once the exam is `ready`.

| Key | Type | Meaning |
|---|---|---|
| `sitting` | string? | The exam's id, minted when it starts (26 lowercase Crockford base32 characters) and unchanged until it is closed; a replacement on the same deck gets a new one. `null` at `idle`. The phone fetches, grades and records only the sitting it started. |
| `phase` | string | `idle` \| `generating` \| `ready` (open set). `idle` is the baseline when the slot holds no exam. A failed generation stays `generating` with `error` set and `thinking` false. |
| `deck` | string | The deck name exactly as sent to `/api/remote/exam/start` (so a workspace deck keeps its `<workspace>/<file>` form); empty at `idle`. |
| `unknown_cards` | [card-id] | Ids from the start request's `cards` that are in no topic with sources in the desktop's copy of the deck (missing from it, or in a topic without sources). |
| `thinking` | bool | Poll while true. |
| `elapsed` | number? | Seconds the generation has run, set only while it runs. |
| `error` | string? | Why the generation failed. |
| `estimate` | string? | A rough wait for the generation, set only while it runs (for example `usually 10 to 20 minutes`); `null` when the backend has no measured range. Never a commitment. |

Examples: `tests/contracts/RemoteExamDto.idle.json`, `.generating.json` and
`.ready.json` (written by the pinned tests).

### CarriedReplyDto

The reply to `GET /api/remote/exam/carried`: the ready exam as one
`CarriedExam` document the phone stores whole (in `<deck-id>.carried.json`,
with its answers and, after grading, its result), and the rendering the phone
shows.

| Key | Type | Meaning |
|---|---|---|
| `exam` | CarriedExam | The exam document, below. |
| `questions_units` | [[ContentUnit]] | `exam.questions[i].prompt` parsed as `ExamDto.question_units` is, one entry per question. |

`CarriedExam` (version 1; unknown keys are rejected): `version` (number),
`sitting` (string), `deck` (string, as in `RemoteExamDto.deck`), `strictness`
(`strict` \| `balanced` \| `lenient`, *closed*), `full` (bool: the exam
examines every topic of the deck that has sources), `unknown_cards` (as in
`RemoteExamDto`), `topics` (`topic_id`, `fingerprint` of the sources the
topic was examined over, `label`, `cards`: the topic's card ids), `questions`
(`topic_id`, `idea`: the position of the asked idea in that topic's list in
`ideas`, `prompt`, `points`: the key points a correct answer hits, `shape`:
`instance` \| `boundary` \| `fix`, `mental_model`), and `ideas`: the exam ideas
document as the generation updated it, `{"version": 1, "topics": {"<topic-id>":
{"fingerprint", "ideas": [{"text", "last_tested_ms", "last_test_passed"}]}}}`,
unknown fields rejected. The phone records a topic's `pass` under its
`topic_id` with its `fingerprint` in its own store, with the review condition
and evidence stamp it evaluated at its own start; the desktop records nothing
about a phone's exam. Because `points` is part of the document, a holder of the
pairing token and the learner on the phone can read the key points before
answering. Example: `tests/contracts/CarriedReplyDto.json`.

### GradeRequest and RemediationRequest

The bodies of `POST /api/remote/exam/grading` and
`POST /api/remote/exam/grading/remediate`. Unknown keys are rejected.

`GradeRequest` (its own `version`, 1): `version`, `sitting`, `deck`,
`strictness` and `full` as in `CarriedExam`, `questions` (`topic`: the number of
the question's topic among the topics that have a question, in `CarriedExam.topics`
order, counted from 0 without a gap; `prompt`; `points`), and `answers`, one
string per question in order (a blank answer is the empty string).

`RemediationRequest`: `sitting`, `deck`, and `topics` (`topic`: a topic number as
above; `gaps`: the missed key points of that topic, at least one).

### GradingReply

The answer to either grading call and to `GET /api/remote/exam/grading`.

| Key | Type | Meaning |
|---|---|---|
| `sitting` | string? | The sitting of the request the job was started with; `null` at `idle`. |
| `phase` | string | `idle` \| `grading` \| `results` \| `remediating` \| `remediated` (open set). A failed job keeps `grading` or `remediating` with `error` set. |
| `grades` | [object] | Set in `results`, one per question in order: `topic` (number), `verdict` (`PASS` \| `PARTIAL` \| `FAIL`), `feedback`, `feedback_units` ([ContentUnit]), `missed` ([string]), `missed_units` ([[ContentUnit]]), `points_units` ([[ContentUnit]]: the question's key points). |
| `topics` | [object] | Set in `results`, one per topic number in order: `pass` (bool), `verdicts` (`{pass, partial, total}`), `gaps` ([string]). |
| `verdicts` | {pass, partial, total}? | The raw verdict counts, set in `results`. A client shows points as pass + partial / 2 over total. |
| `mastered` | bool | Every answer was PASS, and there was at least one, in a full exam (`full` in the request: one that examines every topic of the deck that has sources). |
| `cards_by_topic` | [object] | Set in `remediated`, one entry per topic of the request: `topic` (number) and `cards` (that topic's deck-format text). The client parses and stores each entry's cards bound to its topic; the server never does. Empty in every other phase. |
| `thinking` | bool | Poll while true. |
| `elapsed` | number? | Seconds the running job has run. |
| `error` | string? | Why the job failed. |
| `estimate` | string? | Always `null`. |

Examples: `tests/contracts/GradingReply.idle.json`, `.grading.json`,
`.results.json` and `.remediated.json` (written by the pinned tests).

### RemoteGenerateDto (since 0.6.0)

A paired phone's deck generation (`/api/remote/generate*`; §4.11). Mirrors
`GenerateDto` (§4.7), but the server places nothing: there is no saved file
name, only the full deck text and a suggested one for the client to save
under.

| Key | Type | Meaning |
|---|---|---|
| `phase` | string | `generating` \| `done` \| `error` (open set). |
| `deck` | string? | The full generated deck text, set only in `done`. |
| `filename` | string? | A suggested file name (`generate::deck_name`, normalized to a `.md` stem), set only in `done`; the client decides where and under what name to save it. |
| `cards` | number? | The finished text's own parsed card count, best-effort: `null` if it doesn't parse. Unlike `GenerateDto`, a parse failure does not flip `phase` to `error`, since the server never saves the file either way; the client parses and validates its own copy. |
| `elapsed` | number? | Seconds the in-flight call has run. |
| `error` | string? | |

Example, done (from the pinned test):
`{"phase":"done","deck":"---\nlink: https://example.org\n---\n## Q\nA\n","filename":"example-org.md","cards":1,"elapsed":null,"error":null}`.

## 7. Web-page-private surface

These exist to serve alix's built-in web page and are **out of contract** —
they may change without notice and native clients must not depend on them:

- `GET /` (the SPA shell), `/theme.css`, `/theme.js`, `/alix-logo.js`, the
  composed `/review.css`, `/review.js`, `/kids.css`, `/kids.js`, and
  `/fonts/<name>.woff2`;
- `GET /api/keys`, `/api/picker-keys`, `/api/browse-keys` — desktop keyboard
  binding maps (`KeyboardEvent.key` values) for the page's shortcut system.

## 8. Known quirks

- **Every JSON request body is capped at 256 KiB** (the paired-sync push,
  the zip upload, and the two remote grading calls carry their own larger
  caps, named with each). A body past its cap answers 413 on every route,
  before the route reads it.
- **Two verdict vocabularies** remain, deliberately: self-grade tokens
  (`passed`/`partly`/`failed`, lowercase — grades, trace deltas and verdicts)
  and AI-exam verdicts (`PASS`/`PARTIAL`/`FAIL`, uppercase). Distinct
  domains, both closed sets.
- **`/api/deck-drawer` never errors** (empty DTO on any failure) and an
  empty `POST /api/ask` silently does nothing — clients cannot distinguish
  "none" from "bad request" there.
- **Request bodies are documented here but not snapshot-tested** (responses
  are). Body field names come from the same Rust-field convention.
- **No CORS** (see §3) — a browser client must be served same-origin by alix.
- **Three GET endpoints return ZIP bytes rather than JSON.**
  `GET /api/share/zip` carries staged deck material as §4.8's offline fallback
  to wormhole. `GET /api/bug-report` carries only redacted diagnostics,
  token-free config, and hashed deck inventory. `GET /api/sync/pull` carries
  one entry for a paired client (§4.12). All three use
  `Content-Disposition: attachment` and `Cache-Control: no-store`. None
  uploads anything.
- **`POST /api/receive/zip` is the one non-JSON API *request***, deliberately:
  the request body is raw `application/zip` bytes (§4.9), not a JSON envelope
  — avoids a base64 dependency for what's already a binary transfer. Capped at
  50 MB; rejected with 400 before the body is read when `Content-Length` says
  it's over, and the read itself is also capped (the header can lie or be
  absent) so an oversized upload can't be used to exhaust memory.

## 9. Planned surface (additive)

Remaining Maybes, not committed: a **workspace-init button** (`alix workspace
init` stays CLI-only for now) and a **stats panel** (`alix stats`'s per-depth
breakdown, not yet on the wire). Neither is scoped or scheduled.
