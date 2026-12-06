# Changelog

All notable changes to this project are documented here. The format is based
on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Mobile: a paired desktop is shown by name (`rust@anna-laptop`, or the machine
  name alone without a launch profile) in the picker heading and the desktop
  switcher, also while the desktop does not answer; its address shows only
  until it has reported a name. `GET /api/version` gains `host`, the serving
  machine's hostname without its domain.

- Mobile: Settings → About names the commit the app was built from.

- The pickers show what you last worked on: the deck with the latest review,
  introduced or walked card, or exam sitting, per workspace, read from the
  progress files (so it follows a sync). On the phone that row has an orange
  title and a `last review (1 Dec)` line, and a "Continue" item in the
  middle of the bottom bar opens it: a workspace opens, a deck starts at once
  the way it
  was last studied (same depth, or a walk), without the launch sheet.
  Continue is dimmed when that depth has no cards now. A deck whose held
  exam was worked on last reads `exam in progress (1 Dec)` and Continue
  reopens that exam. In the web app that
  row carries a "last" mark and the cursor starts on it.
  `GET /api/decks` rows and members gain `last_activity_ms`.

- Mobile: every item in the picker's bottom bar has its name under its
  glyph, and search is also available inside a workspace or folder, where it
  covers the rows that screen lists.

- `alix deck guide` prints the deck-authoring guide built into this alix (the
  deck format, card shapes, diagrams, authoring practice, the init and doctor
  steps, and exam sources), for handing to another AI together with a source;
  the book's chapter 11 includes the same text.

- Walk with cram: with cram ticked (web Depth menu, phone deck sheet), a walk
  serves every card in deck order, starting after the card walked last and
  wrapping around. `POST /api/walk` takes an optional `cram`.

- `RemoteExamDto.sitting` names the exam the phone started, minted at its
  start and new for a replacement on the same deck. The phone fetches, grades
  and records only that sitting.

- `alix share --with-sources`, the web Share sheet's folded "Include exam
  sources" option, `with_sources` on `POST /api/share` and
  `GET /api/share/zip`, and `ShareDto.sources_omitted`: a public share leaves
  each deck's frozen exam sources (`sources/deck-<token>/`) home by default,
  since they are copies of your own files, and says how many source files it
  left out (the receiver cannot take the exam without them); the flag carries
  them.

- `alix deck source add|remove|update|bind|unbind|list|root set|root unset`
  manage a workspace deck's sources: frozen copies of local, non-empty UTF-8
  text files in `sources/<deck-id>/`, named by their SHA-256 and listed in a
  `manifest.toml` with their `<key>:<path>` display path and the topics they
  ground, optionally by line ranges (`10-80,120|<topic>`). A key's local
  folder lives in the private `manifest.local.toml`. Decks, sources and
  topics are named by unique id prefixes. Every command checks the whole
  folder first, refuses twins, URLs, empty or non-UTF-8 files and files
  outside their root, writes copies before the manifest, and deletes copies
  no row names and temporaries an interrupted write left.

- `alix doctor` checks each workspace deck's sources folder: a damaged folder
  or a binding to a topic the deck lacks is an error, and a copy no row names
  is a note. `--warn-on-source-drift` warns for each source whose live file
  changed, is gone, or cannot be read, and names each key with no usable root
  on this machine with the command that saves one. `--repair-sources`
  refreezes changed sources, keeping their bindings; it refuses the whole
  repair when two sources would hold the same bytes, keeps a source whose
  live file is gone, names why a source under an unusable root was skipped,
  and deletes copies no row names. `alix deck source list` shows a key whose
  saved root is not an absolute existing folder as `unchecked`, with the
  reason.

- `alix deck source update --keep-results` and
  `alix doctor --repair-sources --keep-results` declare that a refrozen file
  keeps its meaning: each affected topic's result moves to the topic's new
  material, and the deck's passed or mastered standing is not marked
  *sources changed* (see below) because of it. A result already stale before
  the command is never revived, and a standing already marked *sources
  changed* stays marked. The manifest is written first; when
  the progress store cannot be written afterwards, the command fails naming
  the topics whose results were not kept.

- Topics carry permanent IDs: `alix deck init` and opening a deck write one
  `<!-- id: topic-<token> -->` line closing each `#` heading block (after its
  prose, before its first card). The cards above the first `#` are the
  deck's leading topic, identified by the deck ID. A misplaced, repeated, or
  malformed topic marker is a parse error; `alix doctor` warns on a topic
  without an ID and reports a topic ID shared by two topics, in one deck or
  across decks, as an error naming the copy to delete. alix never remints a
  duplicated topic ID. Only blank lines may follow a topic marker before the
  topic's first card or the next `#`. `alix deck init` reports the topic IDs
  it assigned, a synced deck travels with its topic IDs minted, and
  `alix workspace update` may retire a topic but refuses a proposal that
  copies or invents a topic ID, and a deck that already repeats one.

- `[exam] effort` sets the backend effort for writing and grading exams,
  over `[ask] effort`; a workspace's `alix.local.toml` may set its own.

- `alix reset <target> --exam` clears only exam state (each topic's result,
  the record of the material a standing was earned on, the deck's passed and
  mastered instants, its last full count) and keeps drilling progress. It names
  the decks whose exams it will
  lock before asking.

- Per-backend prompt limits for the exam: each sourced topic's exam prompt
  is measured ahead of the call (Codex 1,048,576 characters; Copilot and
  Gemini 128,000 estimated tokens; Claude 1,000,000 estimated tokens), and
  Generate exam or a fresh sitting refuses to start on a topic over the
  configured backend's limit, naming the topic, the backend, the size and
  the limit. `alix deck source list` shows every sourced topic's measure per
  backend and marks the ones it exceeds; `alix deck source add|bind|update`,
  `alix doctor --repair-sources` and `alix doctor` warn with the same line
  and never refuse.

- The AI exam sets a standing only through a sitting that meets the review
  condition at its start: every card of every topic without a source,
  retired cards included, has graduated at Recall or deeper, its latest
  grade there passed, and it is not yet due. A sitting without it still runs
  and records every topic's result, but sets neither passed nor mastered.
  A standing records the material it was earned on (the sourced topics'
  fingerprints and the ids of the unsourced topics' cards, sidecar cards
  included) and reads as *sources changed* once that material changed
  (`alix stats` prints `passed (sources changed)`; the web API's
  `ExamRowDto.exam_changed`); it still stands and still unlocks, and
  passing again re-earns it on the current material. A deck that has lost
  every source keeps its standing the same way, where before its row showed
  none. `alix doctor` warns on
  a topic result whose topic left the deck, and `alix reset --orphans`
  removes it.

- `alix doctor` warns when two topics of a deck share a heading (separate
  topics that read the same) and, on a deck with an exam, when a topic holds
  more than 15 cards: the exam asks three questions per topic, so splitting a
  long topic examines more of it.

- Web: **Tutorial** in the deck picker's ☰ menu, and a **Tutorial** button
  when the picker finds no decks, open a nine-card tutorial as a walk. It
  ships with alix, is never listed in the picker or the recent list, and
  keeps its files and progress in a folder of its own under the platform
  state (else data) directory: `tutorial/default/`, or
  `tutorial/profiles/<name>/` for a profile launch. Opening it again
  continues where you stopped. Its tutor offers Ask but not notes or cards.
  `POST /api/tutorial` opens it, and `WalkDto.tutorial` marks it.

- The build's git commit, `-dirty` when built from uncommitted changes:
  `alix --version` prints it (`alix 0.8.0 (c152742caa38)`), and the server's
  startup banner, its log, the bug report, and `GET /api/version` (`commit`)
  carry it. A build without a git checkout shows the version alone.

- Web: the depth menu's **skip intro** tick-box (`s`) grades never-seen
  cards at once instead of introducing them first, for that launch, as the
  phone's launch sheet already could. The confidence tick-box gets `f`.

- Confidence tracking on the web: the depth menu's **confidence** tick-box
  makes a deck ask **Sure** or **Unsure** in place of Reveal or Submit, and a
  single-answer choice card then selects first and submits on Sure/Unsure.
  The mark is stored with the review; scheduling ignores it.

- The phone shows a cited card's source. Tapping a revealed answer on a card
  with `<!-- at: ... -->` citations opens the Hide sheet with a Hide / Source
  switch; Source lists each cited path with numbered lines, or the reason the
  excerpt is unavailable; code never wraps, and a line wider than the screen
  scrolls sideways.

- Staged hints: a `> [!TIP]` block between a card's question and its `---`
  divider is a hint. Several are offered one at a time while you answer, from
  a **Hint** chip (or `i` on the web), and opening any of them turns a pass on
  that card into Partial. Any other badge above the divider is an error, and
  `alix doctor` warns when a hint spells out an answer line. `CardDto.hints`
  and `POST /api/hint` carry them to clients.

- `alix doctor` warns about a topic that has prose but no card before the
  next `#` heading.

- Deck frontmatter accepts `cite:`, a list of keyed roots such as
  `- code: crates/core`, and `alix.toml` accepts a `[cite]` table. A
  malformed `cite:` (not a list of one-key mappings, a bad or repeated key,
  an empty root) makes the deck invalid. `alix doctor` reports as errors a
  bad `[cite]` key, a deck key repeating a manifest key, a root that is a
  file, two roots where one contains the other, and a URL root in a deck
  outside a workspace.

- The phone's deck list shows a strip of card tiers under each deck and
  workspace member, one cell per card like the web drawer's heatmap, with the
  deck's card count at its end. Strips fill in after the list appears. A search
  field in the top bar finds decks, workspaces, and workspace members across
  the phone's own decks and the pulled desktop copy. Deck rows no longer show
  a placeholder icon.

- Walk sessions on the server: a walk reads a deck once, served under
  `/api/walk` (the routes a trace used before; traces moved to `/api/trace`,
  below). Each answer is
  graded as in a session (Missed it / Partly / Got it, or the pick flow on an
  authored choice), and the last walk grade is kept per item as `walk_grade`
  beside `walked_ms`; nothing is scheduled and no review history is written.
  A walk serves the items not yet got in deck order, so a missed card comes
  back and a left walk resumes where it stopped; once all are got, a walk is a
  full pass, least recently walked first. Authored hints open on a walk's
  front and cap a Got it at Partly, and the tutor is available on each item.
  The walk's answer routes (`/api/walk/choose`, `reveal`, `grade`, `hint`,
  `restart`) require the `X-Alix-Study-Revision` header that review
  mutations carry: the client echoes the `study_revision` of the state it
  last read, so a retried request cannot act on the next item.

- The phone can walk a deck: **Walk** in a deck's launch sheet, set off by a
  short centered hairline because Cram and Skip introduction do not apply to
  it. Walk answers are graded and hints open as on the web.

- The web picker can start a walk: **Walk** in a deck's Depth… menu (key `w`).

- `[review] short_term = false` turns off FSRS's same-day learning steps: a
  card's first correct recall graduates it onto a day-scale interval, so a deck
  loads in one pass per card. A miss before that pass schedules the card a day
  or so out without graduating it. The default stays on.

- A paired phone's tutor is grounded like the desktop's when its stable deck
  and card ids match: it receives the assembled card, every note layer, links,
  frozen evidence, and the same allowed live source root. An unmatched or
  unreadable card falls back to the phone's card text and says that it was
  answered from the card alone.

- A launch can skip the introduction of new cards. On the phone, the launch
  sheet (below) has a **Skip introduction** switch under
  Cram: switched on, that one session grades every fresh card on first sight
  instead of showing it, waiting out the settle gap, and only then asking.
  The first grade is the card's first learning event; nothing is introduced
  and no introduction pick is built. Over the API it is `skip_introduction`
  on `/api/select`. For a pass over material you already know; a first
  encounter with a deck still wants the introduction.

- The phone can cram. The launch sheet (below) starts with a **Cram** switch
  above the three depths: switch it on, then pick a depth. Cram belongs to
  that one launch and is never saved.
  A crammed session also serves cards that are not due, under the same rules
  as the web app's cram: a due card grades as a normal review, an early pass
  only re-anchors the due date and records nothing, a miss lapses normally,
  and retired cards stay out. Useful for loading material shortly before it
  is needed rather than when the schedule says so.

- Every published desktop archive and the Android APK now carry a
  build-provenance attestation, signed during the release run against the
  workflow identity that produced the file. Verify one with
  `gh attestation verify <file> --repo Alex6323/alix`. The `.sha256` records
  stay as they were; a checksum shows a download was not corrupted, while an
  attestation also covers an archive and checksum replaced together. The
  install script checks the checksum only.

- Paired phones can list and pull complete picker entries, including their
  private progress and local sidecars, then push revision-checked progress by
  deck id. Each served folder gets a stable `.alix/sync.toml` root identity;
  pulls are streamed from bounded temporary archives and pushes have a 64 MiB
  cap.

- `GET /api/version` now also reports `profile`, the launch profile serving
  that root, or `null` when alix was started any other way. The phone's picker
  heads the paired desktop's section with that name instead of the address it
  dialled, and falls back to the address when there is no profile to name.

- `alix deck restore` can swap the progress-only backup left by an accepted
  paired-phone push. Bare `alix doctor` reports malformed or duplicate profile
  root identities and nested `.alix/sync.toml` files.

- `alix profile add` refuses a decks folder that equals, contains, or sits
  inside another profile's folder; bare `alix doctor` reports every existing
  overlap without rewriting profiles.

- A bare `<!-- ignore -->` among a card's trailing comments keeps the card in
  the file, with its id and history, but takes it out of review, the exam, and
  every count; an ignored card may lack an answer. `alix stats` reports the
  count and `alix list` marks the cards.

- `alix doctor` warns when a cloze card's question, as shown before the
  reveal, still shows a span's hidden text outside its blank: on the `##`
  line, in another block, as an uncovered second occurrence, or in the
  card's topic heading and prose. Case and whitespace are ignored and only
  whole words match.

- The phone can now sync with a paired desktop: the Sync button beside the
  desktop's heading in the picker runs a cycle over everything beneath it
  (list, push every changed deck, pull, tidy renamed entries), app open runs
  one in the background once the desktop answers with the same root, and a
  review session's summary silently pushes that deck's progress. A one-line
  status shows under that heading while a cycle runs
  or its report is unread; tapping it opens the report (received, sent, kept,
  phone-only, removed, renamed, left out, not on this phone, orphaned,
  refused), and a push or pull conflict surfaces a choice naming what each
  side discards. A desktop entry the phone has never pulled now shows as
  its own row below the picker's entries, name and size only, tap to pull
  it for the first time. Settings gains a "Paired desktop" row to switch
  between saved pairings.

- A deck whose exam material changed since its standing was earned shows
  that on the web deck row (the exam badge gets a dashed border), the phone
  picker and exam result (a dashed underline), and the exam result screens
  (`exam_changed`). The web and phone exam results also list, in one line,
  the topics the exam leaves out because no source grounds them
  (`unsourced_topics`). A long exam badge on a web picker row now truncates
  with an ellipsis and leaves the deck name showing.

### Removed

- Web picker: the Mastered window, its header button and its key (`m`)
  are gone. A mastered deck is an ordinary row and stays in the main list
  without a search; cram it from the depth menu or sit its exam again from
  there. The `[keys.picker]` key `mastered` no longer exists; a config file
  that sets it fails to load as an unknown key.

- Breaking: the deck frontmatter key `source` and the workspace `alix.toml`
  key `source` are gone, and with them URL exam material. A deck that still
  declares `source:` gets the ordinary unknown-key lint; an `alix.toml` that
  still declares it fails to parse. The exam reads only a deck's frozen
  sources (`alix deck source add`); a reference URL belongs in `link:`.

- The phone's shared-folder decks root and its `MANAGE_EXTERNAL_STORAGE`
  permission, and the review screen's "another device wrote the store"
  notice; decks reach the phone through the paired desktop instead.

### Changed

- Phone: the deck list shows workspaces first, then loose decks, each in the
  order of the titles shown, ignoring case. Rows used to follow file and
  folder names, which the list does not show, with workspaces and decks
  mixed.

- Phone: a topic you meet for the first time is no longer a sheet that opens
  by itself over its first card. It is shown once as a page in the card's
  place, in a review and in a walk: the heading where the question stands,
  the prose where the answer stands, an empty bar, and "Next", which shows
  the card. When the prose is longer than the screen, "Next" is switched off
  until it was scrolled to its end. "Context" still opens the sheet.

- Deck-authoring guide: a front that refers to a label or running example
  introduced only by its topic's prose puts `(see context)` right after the
  reference. A term the subject teaches is not marked, and setup that fits
  in a few words goes on the front instead. Steers generated decks.

- Deck-authoring guide: a hint goes only on a hard, well-posed card and
  names a first step (an operation, a governing idea, a part of the card to
  inspect). It discloses no part or encoding of the answer and no other
  card's answer, and the conditions that make the answer unique stay on the
  front. The guide's own example hint is replaced to follow the rule. Steers
  generated decks.

- Deck-authoring guide: a diagram may appear in an answer when it shows a
  source-supported relation the answer text does not already state; one
  that only repeats the text is left out. Steers generated decks.

- Deck-authoring guide: except on a masked-label card, a diagram card asks
  the learner to use the picture (explain a relation, follow a path for a
  case) rather than transcribe it, and never asks for an answer visible in
  the unmasked picture. Steers generated decks.

- Deck-authoring guide: a diagram draws only source-supported entities,
  steps, groups and relations; no invented dependency or grouping either.
  Steers generated decks.

- Deck-authoring guide: outside the required cases, a diagram is added only
  for a conditional path whose order matters or an existing diagram whose
  spatial relation teaches more than prose; a list or table is not redrawn
  as boxes, and a diagram card asks a relation no other card asks. Steers
  generated decks.

- Deck-authoring guide and the book's directive table no longer say a
  topic's context is never shown while answering: it is not printed on the
  card, and the learner opens it on demand, also while answering.

- Deck-authoring guide: a test for an answer that says too much. Leave out
  one part at a time; a part the front is answered without is extra, and of
  two parts that each say the whole answer one stays. Steers generated decks.

- Deck-authoring guide: a note or the topic prose never shows a case
  together with the outcome a card asks for, and a note never states another
  card's answer. Steers generated decks.

- Deck-authoring guide: a card is also trivial when an earlier front or the
  topic prose states its answer; the card moves before that front or goes,
  or the prose changes. Steers generated decks.

- Phone: a tap on the path above a source excerpt shows the whole path in a
  small box, wrapped when it is long; the next tap closes it. A long path is
  still cut at the start in the header itself.

- Phone: a cloze blank in a sentence is as wide as the word it hides, at
  least eight characters, and the revealed word is drawn centred inside the
  blank on one line. The blank keeps its width hidden and revealed, so
  Reveal and Hide no longer reflow the sentence. A hidden text too long for
  one line, and blanks in lists, tables, quotations and code, look as before.

- Phone: the speaking-person glyph on a card waiting for Reveal is smaller
  and fainter, and a line-by-line card now shows it too, until its first
  line is revealed.

- Phone: inline code in a question is set at 17 px on the baseline of the
  23 px question text around it, instead of at the question's own size.

- Phone: once a card is answered (revealed, checked, or a choice picked) its
  question is drawn at 62% strength, so the answer stands out against it.
  The gaps at the line between the two are rebalanced: 20 px under the
  question, 16 px over the answer.

- Phone: a code block on a card, in a note, in the context sheet or in a
  tutor answer has no box any more: no panel, no rounded corners, no side
  padding. Code and prose share the left edge, and the code takes the colour
  of inline code.

- Phone: while a plain card waits for Reveal, its empty answer area shows a
  quiet glyph of a person speaking, a cue to say the answer before revealing
  it. A question that needs the room keeps it and the glyph stays away.

- Deck-authoring guide: a front names a document or its author only when
  that document is itself what is being learned, and a statement too general
  to decide a concrete case is not asked directly. Both steer generated decks.

- Phone: a sync that cannot reach the paired desktop says "Sync failed: the
  server is unreachable." in the status line and the report, and any other
  failure nothing else names says "Sync failed. Try again."; the technical
  error text is no longer shown.

- Phone: Hide on an answered cloze card empties its blanks again instead of
  opening a sheet under the sentence, which left the answer readable. A
  second tap on Hide, or a tap on the card, fills them again. Other cards
  keep the Hide sheet.

- Phone: the notice after a sync ("Synced: 3 received, ...") leaves by itself
  after four seconds. It used to stay until it was swiped away.

- Phone: the list's bottom bar has five fixed places (Search, Switch or
  Configure, Continue, Sync, Add) on the main list and inside a workspace,
  with Continue always in the middle. A control that cannot be used is
  dimmed in its place; it used to be left out, which moved Continue. Sync
  inside a workspace from the paired desktop pulls that workspace alone.

- Phone: the Hide sheet has a "Close" button at its bottom edge, like the
  Source sheet. A tap on the sheet or on the question above it no longer
  brings the answer back; "Close" or a swipe down does.

- Grading takes two steps on the web and on the phone: a grade no longer
  ends the card. Once the answer shows, "Missed it", "Partly" and "Got it"
  are offered; a click, tap or grade key picks one, a single "Next" button
  takes their place, and the pick cannot be changed. "Next" stores the
  picked grade and serves the next card, in a review and in a walk; on the
  web it is also the `continue` key (`space` or `enter`), and a grade key
  after the pick does nothing. On the phone the three grades stand in the
  place of the bar under the card until one is picked. Choice cards,
  Recognize's "Knew it" and "Not yet", the key-point verdict of an explain
  card and "Seen" are unchanged.

- Web: once a hint was opened on a card, "Got it" is dimmed and switched
  off, in a review and in a walk, as on the phone: a click or its key picks
  nothing, and its tooltip says "A hint was opened, so the top grade is off
  for this card." It was offered there before and was stored as Partly. The
  tutorial deck's hint card says so.

- Phone: on a choice card with one answer, a tap on an option selects it
  and no longer answers the card; a tap on another option moves the
  selection, and a "Check" button under the card commits it, in a review and
  in a walk. Check is dimmed until an option is selected; a tap on it
  then shows "Pick an option first." in a small box above it. A select-all card
  keeps its Submit button.

- Phone: once a hint was opened on a card, "Got it" under it is dimmed and
  switched off, in a review and in a walk: it keeps its place, and a tap on
  it shows "A hint was opened, so the top grade is off for this card." in a
  small box above the button, which closes on the next tap or after a few
  seconds, and grades nothing. "Got it" was offered there before and was stored
  as
  Partly. The next card offers all three again.

- Phone: in a code block on a card, in a note, in the context sheet or in a
  tutor answer, a line too long for the block still wraps, and each wrapped
  continuation now starts with a small dim arrow, so it is not read as a new
  line. A block in which no line wraps looks as before. Code blocks with
  cloze blanks are not marked yet.

- Phone: the notes sheet shows one note at a time instead of all of them
  stacked. The sheet's title is the kind of the note on screen ("Note",
  "Tip", "Important", "Warning" or "Caution") in that kind's colour, in
  place of the "Notes" title, the badge word above the note and the coloured
  bar at its left; the note starts at the title's left edge. The tabs sit
  below the note, in reach of the thumb, and a tap on a tab shows its note
  and its title. The sheet closes with a Close button at its bottom
  edge and has no close mark.

- Phone: the context and hints sheet closes with a Close button at its
  bottom edge, in reach of the thumb, and has no close mark; its text scrolls
  above the button.

- Phone: on a choice card that is not answered yet, the question comes
  first: it takes the height it needs and the options keep at least 38% of
  the card, each scrolling in its own space. After the pick (or Submit on a
  select-all card) the answer has the room again and the question keeps 38%.

- Phone: a tap on the hide sheet brings the answer back; its close mark is
  gone. Hide and Source each open their own sheet, and the switch between
  them in the sheet's header is gone. The Source sheet closes with a Close
  button at its bottom edge, in reach of the thumb, and has no close mark.

- Mobile: the review and the walk get a bar of labelled glyphs under the
  card, below Reveal and the grades. Before the answer: Context, Hint, Skip.
  After it: Context, Source, Hide, Ask, Notes. This replaces the Context and
  Hint chips beside Reveal, the tutor glyph beside the grades, the tap on a
  revealed answer (Hide and Source) and the review's menu (Skip). A glyph the
  current card cannot offer is dimmed in place; one no card of the sitting
  has offered is left out. The bar is hidden while the keyboard is open.
  Notes no longer show under the answer: Notes opens them in a sheet, with
  one tab per note when a card has several. Context stays available after
  the answer, without its hint switch. Hide now also covers a choice pick, a
  typed check and a sketch. A walk gains Skip, which moves an unanswered
  item to the end ungraded. The tutorial's wording follows.

- A source excerpt from a prose file (`.md`, `.markdown`, `.txt`, `.rst`,
  `.adoc`, `.org`, `.tex`) now wraps its long lines in the web app and the
  phone app, on fact cards and trace reveals; a code excerpt still scrolls
  sideways. `ExcerptDto` gains `prose: bool` for it.

- The deck-authoring guide (`alix deck guide`, and the deck generator's
  prompt) now says which of its rules are hard, which are judgement, and that
  a card which cannot meet them is left out. It also defines what one expected
  answer means, what counts as a yes/no front, what topic prose may say, how
  select-all cards are built, and when a rewritten card keeps its id.

- Mobile: inline code on a review card is no longer broken in the middle. A
  span that fits on one line moves to the next line whole; a span longer than
  one line is shown as a code block between the text around it. This holds
  for questions, answers and notes.

- Mobile: a long question is no longer cut at 38% of the review card while the
  room below it is empty. It takes what the answer and note are not using,
  and keeps 38% only beside a long answer. A card region that hides content
  now fades at that edge, with a small chevron while there is more below;
  the "more" pill that sat on top of the text is gone.

- Mobile: a sync that needs nothing from you no longer leaves a "Synced:"
  line above the deck list. When it changed what the phone holds, its
  result shows as a brief notice with a Details button, in plain words
  ("Synced: 3 received, 2 sent, 1 removed, 1 renamed"); a sync that only
  sent progress to the desktop shows nothing. The line stays only for a sync
  that needs attention (an
  error, a conflict, a deck the server left out, or a replaced, refused or
  orphaned entry). A running sync no longer shows a "Syncing" line either:
  the Sync glyph in the bottom bar is dimmed until it ends.

- Mobile: the main list's top bar has the app's name at the left and a
  three-dot menu at the right holding Theme, Tutorial, Support Alix and
  Settings, each with its glyph. The Settings page keeps Connected devices and
  About; its
  "Paired server" row is gone (the bottom bar's Switch item opens the same
  sheet) and "Generate deck" is now the bottom bar's "Add" item, shown while
  a pairing is saved and dimmed while the server is out of reach. The bar's
  labels are verbs: "Switch" (was "Server", with a swap glyph) and, inside
  a workspace, "Configure" (was "Settings").

- Mobile: mastered decks are listed in place like any other deck; the
  separate Mastered row and screen are gone. Workspace rows have no border.
  The sync item is no longer tinted. The back button closes an open search.
  The paired desktop's heading stays under the top bar while its rows scroll.

- The deck row's exam line says `last exam (4 Nov) 15 / 18` where it said
  `last (4 Nov) 15 / 18`, web and phone.

- A session that opens with no cards no longer becomes the deck's remembered
  launch, so the next plain open returns to the depth last actually studied.

- Mobile: the app no longer calls the paired machine a desktop, since it may
  be any machine that runs alix. Messages say "the server", or the server's
  name in the picker's own notices once it has reported one; the switcher
  sheet is titled "Decks from", and the Settings row and the bottom-bar
  control are "Paired server".

- Mobile: the picker's common controls moved to a bottom bar within thumb
  reach. Search and sync (an icon button) sit there, joined by a paired-desktop
  switch once two
  desktops are paired; the menu stays in the top bar. A workspace's deadline
  is now set from a workspace settings button in the opened workspace's
  bottom bar; the long press on a workspace row is gone. A workspace nested
  inside one pulled from a paired desktop offers no deadline control, since
  the desktop takes a deadline only for a top-level workspace.

- `alix deck generate` builds its prompt from the deck-authoring guide
  (`docs/include/deck-authoring-guide.md`) instead of its own format and quality
  rules: the deck format and authoring practice for every card style, and the
  shape table for the default mixed style. The prompt now asks for cards grouped
  under `#` sections with a short prose paragraph each, also for a web page or a
  single file. For the mixed style, the `--review` pass and
  `alix workspace generate` carry the guide's shape table and shared card rules
  as before, without the line asking for varied card shapes.
  `alix deck generate` also asks for mermaid diagram cards when the deck lands
  in
  a workspace and `sekien` is found; `--print`, a deck outside a workspace, and
  a machine without `sekien` get no diagram instructions.
  A deck generated from a single file now lists the line ranges each section
  rests on, or the whole file, so its exam asks per section. A single-file
  generation into a workspace now fails, keeping no deck, when the model's
  sources list is missing, malformed, or names another file, as folder
  generation already does for a missing or malformed list.

- Math renders with RaTeX 0.1.16 (was 0.1.13): `\slashed` and `\centernot`
  now render, and limits under `\sum` and `\lim`, the brace of `\underbrace`,
  and the rows of `aligned` sit slightly tighter. `\dots` picks low or
  centered dots from the symbol after it, as LaTeX does (`1, 2, \dots, n` now
  shows low dots), and `\cdots` and `\dotso` add a thin space before
  punctuation or a closing delimiter. Because these three now look at the
  next token, which alix cannot prove they leave alone, a blank on a scripted
  brace group right after one (`{x}^2` in `\cdots {x}^2`) is rejected.

- Graphemes follow Unicode 17 (was 16). A span's `position:` anchor counts
  graphemes, so where the rules changed before a span (a ZWJ between two
  symbols Unicode 17 no longer counts as pictographic, such as U+2388 HELM
  SYMBOL, is now two graphemes), `alix doctor` warns that the span binds at a
  different position than its anchor says. The span still binds to the same
  text; `alix doctor --repair-positions` rewrites the anchor.

- Phone exam: each question fills the screen above a one-line answer box that
  grows to four lines, and a hairline under the question marks where it ends,
  as on review cards; the question counter moves into the header, and Back
  and Next sit under the box, hidden while the keyboard is open (a tap on the
  question closes it). Continue later is gone: the close button and the
  system back gesture ask before leaving, and leaving keeps the exam where it
  was left.

- Phone exam: a generated exam is fetched once to the phone, which keeps it in
  a file of its own and answers it without the desktop; the desktop writes
  the exam, grades the answers it is sent and writes remediation cards from
  the gaps it is sent, and keeps nothing about a fetched exam. The
  `/api/remote/exam/*` calls change to match (`docs/API.md`) and now send the
  exam's key points to the phone. An exam open across this update is lost on
  both devices. An exam whose deck's exam material changed since it was
  generated is stale: the phone sends nothing of it to be graded and offers
  only **Discard exam**, on **Take exam** and in place of **Submit**.

- A walk serves the cards you have never walked before the ones you missed,
  each in deck order, so coming back to a walk continues with new cards
  instead of repeating earlier misses first.

- Phone: while paired, the home screen no longer says the phone's own folder
  has no decks; the desktop's decks are the listing. The Tutorial stays in
  Settings.

- Review and walk keep the action (Reveal, Check, Submit) at the center of
  the bottom bar whatever else the card offers: **Context** takes a fixed
  slot on its left and **Hint** one on its right, and an absent one leaves
  its slot blank, on the phone and in the browser. On the phone the three
  grade buttons have equal widths, centered as a group, and **Ask** is a
  speech-bubble button at their right. With large text, side chips move to
  a line of their own and the grade buttons stack, at full size; a browser
  narrower than 640px wraps the bar as before.

- The line between a review card's question and answer is now solid and
  spans the text column, edge to edge with the text, on the phone and in the
  browser; it was a centered, fading line at 70% width.

- Phone: **End exam** under each exam question is now **Continue later**. It
  leaves the exam open with its answers kept, so **Take exam** on the deck's
  sheet resumes where you left off; it no longer discards the exam. The answer
  being typed is saved as an editable draft when you leave (Continue later,
  close, back) or when the app goes to the background, so a paused or killed
  app no longer loses it. The exam's file on the phone keeps a `locked` flag
  per answer.

- A blank (cloze) card keeps its question at the top, where a plain card has
  it, on the phone and in the browser; it no longer sits vertically centered
  and shifts upward when the answer and note appear.

- Phone: the **Take exam** hint reads "graded by your paired desktop", like
  **Generate exam**, and the Support row reads "Support Alix" (also on the
  site).

- Phone exam: **Generate exam** prepares the exam from the deck's launch sheet
  instead of a waiting screen. The row counts the time so far while you keep
  studying or close the app, a tap on it offers to cancel, and it turns into a
  filled **Take exam** when ready; the exam no longer opens by itself. A result
  is now recorded even when the app restarted after the sitting began.

- The phone's **SYNC** button pulls every entry the paired desktop lists,
  including ones not yet on the phone, so SYNC on a freshly paired phone
  lands the desktop's workspaces instead of doing nothing. Tapping one
  not-yet-pulled row still pulls only that entry, the launch cycle still
  pulls only entries already on the phone, and an entry without enough free
  space is still refused and reported. An entry whose download the phone
  cannot apply is reported and the cycle goes on with the rest.

- Sync file fingerprints are written as 13 base32 characters (the `digest`
  field is now `fingerprint`) and the pull manifest is version 2. Phone and
  desktop must run the same version, and a paired phone needs a fresh pull.

- `alix deck generate` from a local folder or file into a workspace, and
  `alix workspace generate`, freeze the files the model drew on as each
  deck's exam sources, bound per topic (with line ranges for files longer
  than 400 lines; a single file binds whole to every topic), and save the
  source folder as the deck's `src` root. A file that cannot be frozen stops
  the generation, naming the file, and writes nothing. From a folder, the
  model returns with each deck a list of the files each `#` topic drew on; a
  topic holding cards that this list leaves out, or cards before the first
  `#` heading, also stop it, naming the topic. With `--review` (the extra AI
  pass that removes redundant cards), the reviewing pass returns that list
  for the deck it rewrites.
  A `--force` regeneration or import keeps the replaced deck's sources
  while its `.bak` exists, so `alix deck restore` brings back a deck with its
  exam; the next
  forced replace of that deck removes them. `alix workspace
  update` refuses a proposal that retires a topic its sources are bound to,
  and an apply whose staged sources manifest was edited after review. `alix
  doctor` warns about a `sources/<deck-id>/` folder no member deck or
  member's backup owns.

- Breaking: a workspace `alix.toml` that does not parse is an error, never a
  silent fallback to defaults. The picker lists the workspace as an `error`
  row carrying the parse message and no members, `alix doctor` reports it, and
  every other reader (review, the tutor, AI calls, transfer, freezing) fails
  naming the file. The same holds for an `alix.toml` that is present but
  unreadable, a dangling symlink included: its folder is still a workspace.

- Breaking: a trace build (`alix deck generate <trace deck>`) takes its scope
  from the deck's first `cite:` root, local or URL (the workspace `[cite]`
  table first, then the deck's own), and refuses a deck without one; a URL
  root still freezes each passage verbatim, in a workspace member only. `alix
  workspace update` reconciles against the first local `cite:` root. The trace
  session no longer carries `source`
  (`TraceSessionDto.source` is gone from the web API).

- Breaking: `--source-url <URL>` is renamed `--link <URL>` and is repeatable;
  each value must be an http or https URL. `alix deck generate` writes them as
  the deck's `link:` list; `alix workspace generate` writes them as the new
  workspace `alix.toml` key `link` (one URL or a list), which every member's
  tutor reads after the member's own `link:` entries.

- Breaking: `DeckItemDto` and `MemberDto` rename `has_exam` to `examable`
  (declares sources) and `examable` to `examable_now` (can be sat right now);
  the phone bridge renames `DeckEntry.has_exam` and `deck_has_exam` the same
  way.

- Breaking: content names carry no algorithm prefix. Frozen asset objects are
  `asset-<52 base32>.<ext>` (the SHA-256 digest in the token alphabet) and
  locator and diagram `fingerprint:` values are 13 base32 characters (a
  64-bit digest). Decks and asset folders in the old form fail as ordinary
  invalid input.

- A deck's frozen exam sources travel with it: `alix deck copy|move|remove|
  restore`, `alix workspace remove`, paired sync, a workspace update, and
  `alix explore` merging carry or remove `sources/deck-<token>/` exactly as
  they do the deck's assets, and every landing verifies the copies before the
  deck is written. The machine-local roots file
  `sources/deck-<token>/manifest.local.toml` never leaves the machine: share,
  sync and receive leave it out, a receiver's own survives an incoming copy,
  and a paired pull that lists one is refused; a same-machine `deck copy` or
  `move` carries it with the folder. `alix deck copy` and `move` refuse a
  destination whose member already carries one of the deck's topic ids.

- The tutor reads a deck's frozen sources. On
  Claude and Copilot it browses the deck's sources folder read-only, with a
  map from each display path to its copy and the card's topic named as the
  place to start; on Codex and Gemini each question carries the card's
  topic's sources (only the bound lines when ranged). A topic over the
  backend's prompt limit is answered from the card alone, and the first
  answer says so in one line. The tutor no longer browses a deck's only
  local `cite:` root for a card that cites none.

- Breaking: exam results are recorded per topic. Each examined topic keeps
  its latest result under its topic id, with the fingerprint of the sources
  it was examined over, and the result counts only while that fingerprint is
  the topic's current one, so a topic whose sources changed reads as never
  examined until it is sat again. A topic reads as passed, needs work, or
  never examined; it passes when its share of Pass answers reaches
  `pass_threshold`. A deck's progress gains `passed_at_ms` (every topic
  passed, by a sitting that met the review condition; it unlocks dependents'
  exams), `mastered_at_ms` now means a full sitting with every answer Pass,
  `full_exam_result` keeps the last full sitting's counts, and `exam_stamp`
  records the material a standing was earned on. Neither instant moves on a
  later sitting. A deck that has sat its exam once is never locked again by
  its prerequisites. `exam_failed_at_ms` is removed, and a progress document
  that still carries it, or that holds a passed or mastered standing without
  its `exam_stamp`, fails to load. Remediation is offered whenever an answer
  missed key points, even in a sitting that passed. The phone evaluates the
  review condition and the material record against its own store when it starts
  a
  sitting and records every sitting's result, passed or not, under each
  topic's id.

- Breaking: every card in a personal file (`<deck>.local.md`) needs a
  `<!-- topic: <topic-id> -->` line directly before its `<!-- id: -->` line,
  naming the deck topic it belongs to (the deck id for the leading topic).
  A card without one, with it elsewhere, or with two is skipped alone (its
  progress is kept), with a load warning and an `alix doctor` error, as is
  a topic line outside any card; a card naming a topic the deck lacks counts
  in the leading topic and doctor warns. In a deck file the line is a parse
  error. Exam
  remediation runs once per failed topic and binds each card to it, and a
  tutor card joins the topic of the card it was drafted on; both refuse a
  topic id two topics share. Wire: remediation cards come back as
  `GradingReply.cards_by_topic` (`[{topic, cards}]`, `topic` the topic's
  number in the grade request), and `RemoteCreateCardReq`
  requires `card_id`, the card the draft was made on (an id the deck lacks,
  or one whose topic has no id, is a 400).

- Breaking: the AI exam reads a workspace deck's frozen sources, one topic
  at a time: each topic's calls carry only its own copies, whole (a ranged
  binding only its lines), so nothing is fetched or truncated. A topic with
  no source is not examined; a deck without sources, and every loose deck,
  has no exam. Two headings with
  the same text are two topics, and a duplicated topic id refuses the exam.
  The exam ideas document is keyed by topic id
  (`{"version", "topics": {"<topic-id>": {"fingerprint", "ideas": [{"text",
  "last_tested_ms", "last_test_passed"}]}}}`) and the prepared exam records
  each topic's source fingerprint, model and effort. A prepared exam whose
  topic sources changed is kept: Take
  exam answers 409, `exam_prepared` reads false, and Generate exam rewrites
  only the changed topics. Starting an exam no longer checks that the
  backend can reach a source.

- Breaking: `alix doctor --repair-source-locators` is renamed
  `--repair-cite-locators`, and the citation drift flag is
  `--warn-on-cite-locator-drift`, so the `source` flags name deck sources
  only. The old spellings are unknown flags.

- Breaking: a `#` heading block is a **topic** everywhere, in the book, the
  web and phone interfaces, doctor and parse messages, exam prompts, and the
  web API. The web API's `section_context`, `section_context_runs` and
  `section_context_units` are `topic_context`, `topic_context_runs` and
  `topic_context_units`.

- The phone's sync conflict choice reads "Keep the phone's progress" and
  "Keep the desktop's progress", each naming what it keeps (the phone side
  says when it holds no card progress), with the later save marked newer and
  one line saying the other side is lost.

- An exam is now written ahead and taken later, from its own entry rather
  than from a session. Web: the focused deck's **Generate exam** chip writes
  it in the background on the server (**Writing exam** shows the minutes and
  a rough wait, **Stop** cancels), a notice says when it is ready, and
  **Take exam** opens it. The chip fills, in the theme's accent colour, when
  the exam is due and unlocked, and a locked exam stays unfilled and
  disabled. **Learn** and Enter always drill, also on an exam-due deck, and
  session summaries no longer offer an exam or announce that one is ready.
  Phone: the exam moves to the deck's launch sheet, where a row below Walk
  reads Generate exam, Preparing, then Take exam, and a left sitting resumes
  with its answers; the session summary no longer offers it. Both offer
  **only what needs work**, on by default: a tick (web) or switch (phone)
  that stays visible and is disabled when every topic has passed. The
  prepared exam is kept in the deck's store until graded, so it survives a
  closed page or a restarted server; answers are saved as given and lock
  once you move on. API: `POST /api/exam/generate` (with
  `needs_work_only`), `GET /api/exam/preparing` and
  `POST /api/exam/generate/cancel` are new, and all three reply with
  `PreparingJobsDto`, the list of exams being written, whose `sequence`
  grows with every reply; `DeckItemDto.exam_prepared` and
  `ExamDto.answer_locked` are new; `POST /api/exam/start` opens only a
  prepared exam.

- An exam asks three questions per topic, one for each of three ideas
  picked from the topic's idea list: never asked first, then last failed,
  then asked longest ago. It used to ask a fixed number for the whole deck
  (`[exam] num_questions`, default 5); that key is removed, and a config
  that still sets it fails to load. The idea lists
  and their history live in `.alix/exam/<deck-id>.json` (the phone keeps
  its own and sends it with `POST /api/remote/exam/start` as `ideas`;
  `CarriedExam.ideas` returns it updated, and `RemoteExamDto.estimate`
  gives a rough wait).

- `[exam] timeout_secs` defaults to 3600 seconds per call instead of 300:
  writing an exam's questions at a high effort takes many minutes, and the
  old limit cut generation off.

- A deck with an exam becomes **exam due** once every card has been answered
  right at least once, at any depth (Recognize included) or in a walk; it used
  to need every card graduated in Recall review, so a deck drilled only at
  Recognize or Reconstruct never became due. It now stays exam due after
  passing, until a full sitting masters it. `alix stats` reports passed and
  mastered before the drill state.

- Phone launch sheet: Walk reads "every card once, unscheduled" and Recognize
  "pick the answer from options" (they claimed no grading and four options).

- An exam result shows the point total (Pass 1, Partial 0.5), the count for
  each examined topic, and each question's shape; **mastered** appears only
  for a perfect full sitting.

- Exam wire: `ExamDto` drops `passed` and `is_trace` and
  gains `topics` (an `ExamTopicDto` per examined topic: `topic_id`,
  `fingerprint`, label, card ids, pass, verdict counts; a topic that drew no
  question is left out), `verdicts` (the sitting's counts), `full` and
  `mastered`; the phone's `GradingReply` carries per-topic `pass`, verdict
  counts and `gaps`, `verdicts` and `mastered`, and its `CarriedExam` carries
  `full` and each topic's `topic_id`, `fingerprint`, label and card ids;
  `ExamDto` drops `cooldown_ms` and gains `exam_high_mark`,
  `exam_changed` and `unsourced_topics`. Each grade row gains `topic`,
  `shape` and `mental_model`. `ExamDto.unlocks` names the decks this sitting
  unlocked. `POST /api/remote/exam/start` takes `cards` and examines the
  topics holding them, listing ids it does not know in
  `RemoteExamDto.unknown_cards`. `DeckItemDto` and `MemberDto` gain
  `passed_at_ms`, `full_exam_result`, a `topics` tally (`passed`,
  `needs_work`, `unexamined`), `exam_filter` and `exam_changed`.
  `StateDto.exam_due` is removed.

- The deck row badge, on the web and the phone, shows an examined deck's
  highest exam standing and the day it was reached, then the last full
  sitting's day and points (`passed (2 Nov) · last exam (4 Nov) 15.5 / 18`,
  `last exam (4 Nov) 15 / 18` when not passed). The exam results screen, web and
  phone, names the same standing (`mastered (4 Nov)`), carried by
  `ExamDto.exam_high_mark`.

- The exam takes each topic from its heading and the prose under it, not
  from its cards: it covers everything the source teaches within that
  topic, including what no card states yet.

- Trace decks have no AI exam: finishing a trace's checkpoint path no longer
  opens one, and the web and phone no longer offer a trace exam or show the
  wait before retrying it. `[exam] retry_cooldown_secs` is removed, and a
  config that still sets it now fails to load.

- Exam questions stand alone: the examiner is told to reproduce any example
  it builds on, to put code in a fenced block one statement per line, to drop
  thinking aloud, and never to name a fix question's mistake. The web exam
  renders questions, feedback and key points as formatted text (inline code,
  math, code blocks), and a question's code block shows line numbers.
  `ExamDto.question_units`,
  `ExamGradeDto.{question,points,feedback,missed}_units`
  `CarriedReplyDto.questions_units` and the `_units` fields of
  `GradingReply.grades` carry the parsed text.

- The desktop no longer copies the tutorial deck into a new decks folder; a
  first run creates the folder empty. A `tutorial.md` copied in by an
  earlier version stays an ordinary deck. `alix profile remove` also
  deletes that profile's tutorial folder.

- Web: an answer typed into several fields (a cloze with several blanks)
  submits on Shift+Enter; Enter now moves to the next field. With confidence
  tracking, Space is Unsure and Enter is Sure (Shift+Space and Shift+Enter
  where Space types or ticks, where plain Enter marks nothing), and the two form
  one button split by a hairline
  on the centre.

- Progress files gain `track_confidence` on a deck and `confidence`
  (`"sure"` | `"unsure"`) on a review. A tracked deck's progress no longer
  loads in an older desktop or phone build, so update both before syncing it.

- The exam writes its questions per topic, cycling through a new instance, a
  boundary, and a statement with a seeded mistake to fix. The topic's cards
  go into the prompt as scope, so the questions avoid what the deck already
  asks.

- Web: a code block in a card's question sits on a much lighter panel in the
  light palettes (6% black instead of 25%), so the code, not the box, draws
  the eye; dark palettes are unchanged.

- Review: typing a cloze card on the web and the phone happens in the blanks
  themselves, and the result shows there (green when right; on a miss, what
  you typed, struck through, before the answer). Each blank is checked against
  its own answer, so swapped answers are misses. A blank inside a code fence
  or a formula keeps its field below the question. Cloze cards lose the
  dividing line under the question, which now sits with its field or choices
  in the middle of the card. `CardDto` gains `hole_steps`.

- Review: **Skip** leaves the web's bottom row and moves into the ☰ menu as
  **Skip card**, and the phone gains the same **Skip card** in a new ⋮ menu in
  the review header (it had no way to skip). The row before the answer reads
  Context, the main button, then Hint, on both.

- A topic now runs to the next `#` heading and nothing else ends it: a `#`
  with no title (also `# ##` or `# <!-- an aside -->`) is an error, "topic
  heading is empty; write its title", instead of ending the topic. A deck
  that used one fails to parse until the line is removed or given a title. An
  empty card-table front cell now reports "table row has an empty front
  cell".

- A card's topic context (its `#` heading and the prose under it) no longer
  shows on the card face. It opens as a sheet that slides up from the bottom
  of the page, takes only the room its prose needs, and carries a `×` in its
  top-right corner; a click on the dimmed page, `c` or Escape (web) and a
  swipe down (phone) also close it. Until the answer shows, a quiet
  **Context** chip opens it: in the bottom row on the web (also `c` and the
  review menu's **Context** entry), left of Reveal on the phone. The first
  card ever introduced from a topic opens the sheet by itself, once; review
  state marks that card (`topic_first`), and a topic with any progress stays
  quiet in later sittings.

- A long inline code run wraps after its punctuation (`::`, `.`, `(`, `/`
  and the like) on the web, the children's page and the phone, instead of
  splitting an identifier mid-word, so `Ledger::get_public_key` breaks as
  `Ledger::` and `get_public_key`. Words inside the run split only when
  wider than the line.

- A titled card table now asks its title: the `##` heading above the table is
  the question every row shows, with the row's first cell beneath it as a
  bullet, instead of a dim label over the cell. The reversed half of a
  `direction: both` or `reverse` table asks the same title with the second
  column's cell as its bullet. The card JSON drops `context` and
  `context_runs`; the title now arrives inside `front`.

- Every revealed answer can be hidden for a self-test, not only a new card's.
  On the web, `h` or a click on the answer lays a cover with an eye-off glyph
  over it and hides the note; on a cited card the hide marker sits beside
  the source marker, and a click on the answer hides it rather than swapping
  in the source (the marker and `s` still do). On the phone, a tap on the
  answer hides it under a **Hide** sheet that rises from the answer's top
  edge, leaving the question in view; its close mark shows the answer again.

- Question and answer prose on the web and on the phone is left-aligned
  inside a block that shrinks to its content and is centred in the card: a
  short question or answer sits in the middle, a wrapped paragraph reads as a
  left-aligned block, and a block holding code, a table, a checklist or a
  quotation spans the whole column. Before, both clients centred the question
  line by line and set the answer at the column's left edge. A note stays
  left-aligned at the full column width.

- The note region sits at the bottom of the card, directly above the buttons,
  sized to its content, on the web and on the phone alike: a long note takes
  room from the answer down to a third of the card, past which the note
  scrolls inside its own region. The web's fixed 30% note cap and the phone's
  single scrolling column (the note following the answer) are gone; the
  phone's question, answer and note are now three regions that scroll on
  their own.

- The deck generator and the manual's card-shape guide now name select-all
  cards (`choices: multiple`) for material where several items share a
  property, such as "which of these statements are false".

- Progress files record a deck's last launch as `last_launch` (`recognize`,
  `recall`, `reconstruct`, or `walk`) instead of `last_depth`, and the picker
  API's `DeckItemDto.last_depth` is now `last_launch`. A progress file that
  still carries `last_depth` no longer loads; rename the key in the file's
  `deck` object. The phone app needs a matching update.

- Sharing a workspace (`alix share`, the web Share dialog) and the phone's
  paired sync send only its alix files: the `alix.toml` manifest, `decks/`, the
  `assets/` its decks own, and their augmentation. Source trees under `cite:`
  roots, notes, and any other file at the workspace root stay home, so a
  workspace holding cloned repositories no longer ships them, and a symbolic
  link inside them no longer fails the share or the sync.

- `alix doctor` reports drift of frozen citations (the live root or file
  gone, the text changed, moved, or ambiguous) only with the new
  `--warn-on-cite-locator-drift` flag, and only as a warning. A live
  citation that does not resolve is still an error. An unchanged frozen
  whole-file citation no longer reads as moved, and
  `--repair-cite-locators` rebases each frozen citation to its own lines
  when several share one locator.

- Generators that write locators declare their input under the `cite:` key
  `src`. `alix workspace generate` writes `[cite] src = "<source>"` into the
  manifest and cites `src:<path>:<lines>`. A trace build and
  `alix deck generate --trace` add `- src: <dir>` to the deck's `cite:` (for a
  file, its folder), unless a root the deck already sees holds the input, in
  which case they reuse that key. `alix deck generate` from a local file or
  folder does the same for its facts deck.
  An input outside every root while `src` is taken stops the build before the
  model is called. Prompts quote a locator path that contains a space. `alix
  workspace update`
  refuses a proposal that changes the deck's `cite:`.

- Every `<!-- at: -->` locator names a `cite:` key: `<key>:<path>[:<lines>]`,
  or a bare `<key>` for the frozen passage of a URL root. A locator without a
  key, a key no root declares, or a path that leaves its root is an error for
  review, `alix doctor`, and freezing alike; nothing searches parent folders
  or file names on its behalf. A live range that runs past the end of its
  file is an error, no longer clamped. The `locator` label in `CitationDto`
  and `TraceSessionDto` carries the key, as does a tutor card's `at`.
  Freezing keeps the locator exactly as authored. `alix doctor` checks every
  live citation of a workspace member.

- `alix deck copy` and `alix deck move` refuse when a `cite:` key the deck's
  locators use would resolve to a different root in the destination workspace
  (or to none), naming each key and both roots. A relative root resolves
  against its own workspace, so the same relative `[cite]` entry in both
  manifests names two folders. Transfer never rewrites locators or `cite:` and
  changes neither manifest.

- `alix doctor` reports a trace checkpoint's locator problem only as an error,
  no longer also as a warning, and checks a frozen locator's key and shape even
  when the deck's frozen assets are invalid.

- With `source_access` on, the tutor can browse the `cite:` root of the
  card's first locator whose key names a local root; a card with no such
  locator browses no `cite:` root. A URL root is never browsed.

- The web apps and the mobile app draw every unrevealed cloze blank as an empty
  outlined pill of one fixed width, asked or hidden, so the gap never hints at
  the answer's length; the asked pill carries a faint accent fill, and a
  hidden sibling's pill is muted and dashed, so the two differ without colour.
  Reveal fills the card's own blanks in the question itself, highlighted in the
  accent colour, and no separate answer area repeats them. A `reveal: line`
  card fills one blank per press.

- The sunrise and ocean palettes' accent is a shade darker on the web apps
  (adult sunrise `#e65b00`, ocean `#0d939f`; kids Sunrise `#e07936`, Ocean
  `#0fa4b0`), so an asked blank's outline clears 3:1 against the card.

- A cloze card's question is the whole card from its `##` line down: the
  heading and every prose line, with the asked span as `⍰` and its siblings
  as `⬚`, so hidden text no longer reaches a client before the reveal
  (except a mermaid node id that spells a masked label). The reveal
  shows the same question with the card's own blanks filled in. On the wire
  `CardDto` loses `context_leads` and `context_units` and gains `front_steps`
  (one filled question per own blank, each with `rects_revealed`, true from
  the step that uncovers the rectangles a `blank:` masks on the card's
  image); `context` now carries only a card table's title, and `InlineRun`
  gains an `answer` flag. `⍱`, the marker around filled-in answer text in a
  revealed question, is a parse error in authored text, as `⍰` and `⬚` are.

- A `blank:`, `cover:` or `crop:` line (a blank asks hidden text or an image
  region, a cover masks an image region without asking, a crop shows only
  part of an image) binds to the block directly above it:
  a run of text lines, an image line, a code fence or a `$$` block. Comment
  lines and link definitions in between are skipped. A text blank's hidden
  words must be in that block, and `occurrence=` and `position:` count
  within it. A region line under a note, directly under `---`, after a blank
  line, or (for a rect or crop) under text is now an error. Pre-1.0: move
  such lines directly below the block they mark, above any note.

- A cloze card has no answer section: it needs no answer lines, a `---`
  divider on it is an error (`blank_card_divider`), and so is a `direction:`
  written on it (`blank_card_direction`). A deck-wide `direction:` still
  skips cloze cards. Pre-1.0: fold text after `---` on a cloze card into a
  note.

- The deck generator and the exam's remediation cards write a text cloze card
  as the sentence on its `##` line with the `blank:` comments directly below,
  with no separate question or answer lines; the shared card-shape guide
  teaches the same shape.

- The bundled tutorial deck's gap-fill card is the sentence on its `##` line,
  and the book, README and slides describe a blank as hiding text in the
  block above it.

- An image `blank:` requires `hidden="..."`, like a text blank, and no
  `blank:` accepts one that is empty once grading ignores spaces, invisible
  characters and trailing punctuation. A rect
  without it asked with no answer text, so a typing check on it could never
  pass. Pre-1.0: add the answer to every unlabelled image blank.

- On the phone, a short vertical hairline separates the deck title from the
  "X left" counter in the review and walk bars, so a cut-off title no longer
  runs into the count.

- Review `skip` and `remove` have no default key (were `ctrl-s` and
  `ctrl-x`); the **Skip card** and **Remove card** menu items still work,
  and a button whose action has no key shows no key hint. The
  `[keys.browse] remove` setting is gone: no browse action ever used it, and a
  config that sets it fails as an unknown key. The tutor's `ask` key defaults
  to `a` (was `?`), and its web button and menu item read **Ask**.

- A config fails to load when `[keys.review] submit` holds a plain character,
  which an answer field would type as text, or when two review or browse
  actions that are live at the same moment share a key; the error names the
  key and the actions.

- Default key bindings no longer claim browser or system shortcuts: the
  tutor's **Make this a note** (`[keys.review] make_note`) defaults to
  `ctrl-s` (was `ctrl-n`), and review and browse `quit` lose `ctrl-c`.

- The web app now honors the `submit`, `continue`, and `quit` review bindings
  (a typed answer or a multiple-choice selection, moving on from an answered
  card or a pick in a walk, and
  leaving a session, walk, or trace), and their buttons show the configured
  key. `continue` now defaults to `space`, then `enter`. Browse `quit` is
  rebindable in the web app; Backspace always leaves too. The picker's search
  placeholder and shortcuts sheet show the configured picker keys, and the
  trace screen spells its fixed keys as `shift+enter` and `enter`.

- On the phone, tapping a deck opens the launch sheet (depth, Cram, Skip
  introduction, Walk) instead of starting a review at the last depth, and a
  long-press on a deck does nothing. The sheet no longer marks the last depth
  used, and its launches are framed rows like the deck list's.

- The phone's review bar names the deck instead of the check mode, a new card
  no longer shows a `new` tag or a hint line, and a cram session's summary
  marks **New session** as cram.

- Browsing a deck no longer adds it to the recent decks; a browse leaves no
  trace.

- A card introduced and left ungraded no longer comes back as due in a later
  sitting: due now means scheduled, so it waits for a new-card slot and is
  graded at first sight. `alix stats` no longer counts it as due.

- A card the tutor adds to a deck, and a remediation card from a failed
  exam, is new: the drill introduces it like any other new card instead of
  treating it as already seen.

- A trace deck's session is now called a trace, not a walk. Its web API
  routes moved from `/api/walk` and `/api/walk/{predict,grade,restart,leave,ask,
  ask/note}` to the same paths under `/api/trace`, and the session payload's
  `kind` is `"trace"` instead of `"walk"` (the payload is now documented as
  `TraceSessionDto`). `/api/walk` now serves walks (see Added). On the web and
  the
  phone the done screen reads "Trace again", "Trace finished.", and "Trace
  it again before re-sitting", and leaving mid-way asks "Leave the trace?"
  with "Keep tracing".

- Every note is a badged block, on the web and on the phone alike: the badge
  word above the text and a 1px bar down its left edge, both in GitHub's own
  colour for that badge (`#0969da` NOTE, `#1a7f37` TIP, `#8250df` IMPORTANT,
  `#9a6700` WARNING, `#cf222e` CAUTION on light themes; `#4493f8`, `#3fb950`,
  `#ab7df8`, `#d29922`, `#f85149` on dark ones), the same on every palette.
  The tinted box, the chip and the hairline between the answer and the notes
  are gone; the text is dimmer than the answer so a note never competes with
  it. A note alix adds (a table's note column, an augmentation, a note the
  tutor condensed, a trace checkpoint's note) is a NOTE like any other, so
  `NoteDto.badge` is always present on the wire and the mobile bridge's
  `NoteView.badge` is no longer optional. A session summary's remark ("Next
  due in N min.") is plain text rather than a note box. The web palettes'
  `--note-border`, `--note-ink`, `--note-bg` and `--note-line` tokens are
  removed (`--note-code` stays), and each palette now declares its
  `color-scheme`. The theme sheet's sample card previews its note the same
  way: the NOTE bar and word in the previewed palette's blue, no box.

- The tutor writes a personal note as a deck-grammar note: the `>` block
  under the `<!-- note: card-id -->` marker opens with `> [!NOTE]`, and a
  block with no badge line is no longer read (`alix doctor` names it by line
  and card). A personal file written before this change still loads its cards,
  but an old unbadged note is ignored and `alix doctor` warns about it. The
  `format` augmentation's fingerprint now covers the badge of every note, so
  a reshape cached for a card with a machine note is recomputed on the next
  `alix deck augment --target format`.

- **Make this a note** and **Make this a card** now enable only for an
  unprocessed tutor answer and disable again after a note is saved or a card
  draft lands. Notes use only exchanges since the last note, keep one key
  point per line, omit points the card's notes already cover, and save nothing
  when they cover everything.

- The web tutor's leave confirmation now moves focus out of the chat box so
  `Enter` confirms **Leave anyway**, and the chip shows that key like the
  other leave prompts do. `Escape` chooses **Stay** and restores the caret to
  the chat box.

- Tutor replies now use the deck content grammar on both reply wires. The web
  tutor renders fenced multi-line code as code blocks and backticks as inline
  code while keeping the raw reply for follow-up questions, notes, and cards.

- The phone's tutor sheet now matches the desktop tutor: a reply renders with
  the card's own unit widgets (code blocks, checklists, tables, quotations); a
  reply answered from the card alone says so under the latest answer; **Make
  this a note** and **Make this a card** enable only for an answer nothing
  was made from yet, and a note condenses only the exchanges since the last
  one; and the conversation belongs to the review screen, so closing the
  sheet mid-call loses nothing: the answer, note, or draft lands anyway, a
  note saved while the sheet is closed is announced on the review screen,
  and reopening shows the whole transcript. The next card's tutor waits
  while the previous card's note or draft is still being made, since the
  desktop makes one thing at a time; a desktop restarted mid-call forgets
  the call, and the phone reports it as failed instead of waiting forever.
  SnackBars sit on the palette ground in its ink on every theme.

- Remote tutor card requests now require `deck_id` and `card_id`, and every
  remote tutor response includes `card_only`. A client that omits either id
  receives an ordinary 400 response.

- A revealed answer is set in the card's proportional face, ragged right, on
  the web and on the phone alike. Monospace stays where it carries meaning: a
  code span, a fenced block, a typed line's expected text. Both clients had
  set the whole answer in monospace. The note is set the same way.

- The review card reads as one column on the web and on the phone: the
  question, the answer and the note wrap at one shared measure instead of
  the phone insetting the answer and the note inside the question.

- The "more below" and "more above" markers on an overflowing answer or note
  are now buttons. Pressing one scrolls that region by most of its own height,
  so a long answer can be walked from the marker itself.

- The phone's picker names the folder you opened in its bar, where the root
  screen shows the wordmark, and drops the heading that used to repeat it in
  the list. The wordmark itself now reads "Alix"; the lowercase spelling is
  the command's name, not the app's.

- Every row in the phone's picker now opens with a disc: a workspace's own
  icon, or its initial when it declares none, and the card glyph for a deck.
  Nothing sits on the right any more: no due dot, no overflow menu, no
  chevron. Dropping the menu also drops the height it forced on a paired row,
  which stood 24 logical pixels taller than a local one for it, and the list
  starts off the bar by the same 6 pixels that separate its rows.

- A review or trace on the phone no longer shows the alix wordmark in its bar,
  the way a chat screen names the person rather than the app. The review's
  check tag (NEW, FLIP, SELECT ALL and the rest) moves into the space that
  frees, so the card itself starts where the tag used to sit and gains that
  height for its question and answer.

- An `assets/` directory that no deck in the workspace owns is left out of
  `alix share` and of a paired phone's pull instead of failing the whole
  workspace; `alix doctor` warns about it, and reports a link or an
  unreadable `assets/` root, which share and sync refuse, as an error.

- The phone's sync report labels a loose deck by reading that one deck
  file instead of listing the whole paired root first.

- A paired phone's sync cycle pulls only the entries whose files changed
  since its last pull: `GET /api/sync/entries` carries a per-entry `digest`
  over the pull manifest's file rows, and the phone compares it with the
  manifest it holds. A pull that lands keeps the modification time of every
  file whose bytes did not change, so the picker re-parses only what the
  pull changed.

- A workspace listing resolves each member's physical path once, when the
  workspace lists its members, instead of three times per listing (the
  member dedup, the prerequisite table, and the dependency forest each
  resolved every member again).

- The phone keeps parsed decks in memory across picker listings. Every
  listing used to parse every deck again; a repeat listing over unchanged
  decks now parses none, so returning from a review to the picker costs the
  row derivation only. Entries are validated by the file's modification time
  and size, as the web server's cache already did, and the cache drops whole
  once it holds more than 1024 paths.

- Machine-managed progress and recent history now live under `.alix/` beside
  every deck: at the workspace root for members and in the containing folder
  for loose decks. CLI and server resolution are identical, workspace
  `alix.toml` no longer accepts `store`, and the `--store` override and global
  deck-state fallback have been removed.

- A deck's personal-file twin is now `<deck>.local.md` instead of
  `<deck>.personal.md`, matching the private `*.local.*` naming rule.

- `--lan` refuses a `--token` or `[serve] token` value shorter than 16
  characters before the server binds; minted tokens are unaffected.

- The mobile app now stores pairings keyed by the paired desktop's root
  identity, keeping one entry per root instead of a single overwritten
  config, and refuses a desktop whose `/api/version` predates that identity.
  Pre-1.0: re-pair once after upgrading.

### Fixed

- Mobile: a checked option row on a choice card speaks its verdict to a
  screen reader ("Correct", "Wrong", "Correct, not picked") together with
  the option's text. The check, cross and "!" glyphs used to be silent.
  (Found by Codex.)

- Mobile: a review that is restarted shows the page of its first topic
  again when that topic is met for the first time. The restarted sitting
  used to skip the page if the sitting before had shown it. (Found by
  Codex.)

- A personal card (made by the tutor or by an exam's remediation) shows the
  context of the topic it belongs to, on the web and on the phone. Context
  used to be switched off on every personal card, and such a card never
  opened its topic's page.

- Mobile: with a desktop paired, the main list is read again when you come
  back from a workspace or folder, so "Continue" and its mark name the
  workspace you just studied in. The list used to keep what it showed before,
  and "Continue" could lead to a workspace studied earlier.

- Mobile: search results on the main list follow the titles shown
  (workspaces first, then decks, each by title). A deck inside a workspace
  used to stand right after its workspace, so it could precede a loose deck
  with an earlier title.

- Mobile: in the paired desktop's list, an entry the phone has never pulled
  now stands where its kind and name put it (workspaces first, then decks,
  each by the name shown). All never-pulled entries used to follow all
  pulled ones, so a workspace could sit below a deck.

- Mobile: a card picture that cannot be loaded says "Picture missing" in its
  place. The card used to keep the picture's room and draw nothing, and a
  masked picture or a diagram vanished without a word. The alt text is not
  shown there, since it can give the answer away.

- The tutorial and the manual no longer describe Hide as a second try before the
  grade. Hide is for producing an answer yourself after you could not; the grade
  stays the one the first attempt earned.

- Mobile: a long context, a stack of hints, or a long source excerpt no longer
  ends hard at the sheet's lower edge above Close. The edge that hides part
  of it fades out, with the chevron while there is more below, as on the card
  and in the notes sheet. A table or code line that scrolls sideways no
  longer switches that chevron on or off.

- A source excerpt's header names the file as the card's locator writes it
  (`tutorial-sample.py`), not the folder it resolved to on the machine showing
  it, in the web app and on the phone, on cards and in traces. On the phone a
  path too long for the line is cut at its start, so the file name stays in
  view. `ExcerptDto.path` carries the cited path for every excerpt, as it
  already did for a frozen one.

- A note or answer sentence with a quoted or bracketed question or exclamation
  in the middle (`No runtime "is it set yet?" flag is needed`) no longer
  splits into two paragraphs after the closing quote.

- Mobile: with large system text the picker bar's labels are drawn whole and at
  one size (their scaling stops at 1.2x) instead of being cut off.

- Mobile: a deck list whose rows all fit on the screen no longer scrolls by a
  few pixels, which let the first row slide under the server's heading.

- Mobile: a deadline set or cleared on a workspace pulled from a paired
  desktop is no longer lost on the next pull. The phone now sets it on the
  desktop first and changes its own copy only once the desktop saved it; if
  the desktop does not answer, nothing changes and a message says why.

- Mobile: a plain folder of decks no longer offers a deadline control. Only
  a workspace has a deadline; the list never showed a date set on a plain
  folder.

- `alix deck generate` no longer fails, and discards the generated deck,
  when its last card ends in a code block: the block's closing fence was cut
  as if it wrapped the reply.

- Mobile: the tutor sheet no longer rises under the status bar when a long
  answer fills it, and its title shows the card's inline code and other
  styling as the card does, instead of raw backticks.

- Mobile: the exam row on the deck sheet now shows why the paired desktop
  could not generate an exam (`failed: <reason>`), and a Why it failed button
  opens the whole text, instead of only saying that it failed.

- Mobile: the exam's Continue later sits between Back and Next instead of on
  a row of its own, leaving more room for the question, above all in
  landscape.

- Mobile: an exam being prepared on the paired desktop no longer vanishes from
  the deck sheet when one status check goes unanswered (for example while the
  phone sleeps); the sheet keeps showing the preparation and offers Take exam
  once it is ready.

- Mobile: when the paired desktop refuses an exam, or the phone cannot prepare
  or cancel one, the deck sheet's exam row says so; the message used to appear
  beneath the open sheet, where it could not be seen.

- Mobile: the review bar keeps one height whether or not the tutor's Ask
  button is offered, so the card above it no longer shifts by two pixels.

- The tutor no longer says it has only the frozen excerpts on a deck whose
  sources are frozen: it reads those sources, so the warning now shows only
  when no source material is available.

- Phone: "Exam ready" shows once, when the exam arrives on the phone, and names
  the deck by its title; it no longer reappears each time a workspace opens.

- Phone exam: code blocks number their lines, as on the web, so a question
  citing "line 3" can be followed. A hairline separates a question from the
  answer, and each question opens at its top instead of the previous
  question's scroll position. A long question scrolls without a scrollbar.

- Phone exam: leaving a prepared exam on a deck inside a workspace folder no
  longer hides it. The picker offered "Generate exam" instead of "Take exam",
  and the desktop refused the new exam while the old one stayed open.

- Phone exam: a long question scrolls within its own area and the answer field
  stays on screen; a question's code blocks and formatting render instead of
  showing raw Markdown fences. Each result row shows the question it grades,
  formatted feedback, and, below a pass, what a complete answer covers and
  what was missed.

- Alix Kids: a box whose `alix.toml` cannot be read shows "needs a grown-up"
  on the home screen and inside the box, instead of "all caught up" and "This
  box has no decks yet".

- A deck whose file fails to load (for example an unclosed cloze span) is an
  `error` row in `/api/decks` with the line "this deck cannot be read; run
  alix doctor", instead of a `new` row. Alix Kids shows it as "needs a
  grown-up" on the box, the deck, and the launch screen, instead of "all
  caught up", "New", and two disabled practice buttons.

- Mobile: a deck whose file fails to load is marked `error` in the deck list
  and does not open, instead of showing as a quiet deck with nothing due.

- Remediation saves the progress store only when it revives a retired card,
  so it no longer advances the store's sync revision otherwise. A new
  remediation card lives in the deck's personal sidecar and gains a progress
  entry when it is first studied, so it shows as unseen until then. A
  remediation that revives a card saves that revival before it writes any new
  card, so a failed save writes nothing new and a retry counts every card.
  The phone also remembers which topics of an exam it already made
  remediation cards for, and does not offer them again.

- The phone's exam screen shows the error when saving a remediation's cards
  fails, and its button then reads `Remediate again`, instead of failing
  silently.

- Long prompts no longer fail to start on Codex and Copilot: every backend now
  receives the prompt on stdin, where those two took it as one command-line
  argument that Linux refuses past 128 KiB. A CLI that exits before reading
  its prompt now reports its own error instead of "broken pipe".

- Copilot's grounded reads now name Copilot's real file tool (`view`), so a
  source-grounded tutor reads files instead of inventing their content, and
  they are confined to the source folder: a path outside it, `../`, or a
  symlink pointing out is refused.

- The phone's sync status no longer counts one conflicted deck twice when
  its push and the pull right after it both find the conflict.

- The phone's exam screen now shows the desktop's reason when grading fails,
  as the web does.

- `alix reset --exam --all` no longer follows a directory symlink outside the
  configured decks root and clears another folder's exam progress.

- A card added on the desktop and synced to the phone before the desktop
  stamped it no longer gets a second id on the phone. The desktop now stamps
  such cards before serving the entry, so phone reviews of the card stay
  attached after the next pull.

- The web exam no longer shows "Preparing your exam…" and a working
  indicator forever when its questions could not be generated; it shows the
  error and Close.

- `POST /api/tutorial` answers every failure to open with one 500 body,
  `the tutorial could not be opened`; a rejected walk or a failed progress
  flush used to return an empty body.

- Profile names now reject `:` so a Windows drive prefix cannot select a
  config or tutorial folder outside the profile directories.

- `alix deck init` on a workspace member deletes the files in
  `assets/deck-<token>/` the deck no longer references. Each re-freeze of a
  changed citation used to leave the old excerpt behind, and sharing or
  syncing the deck carried every one of them.

- On the web, typing a `c` into an answer field (or the explain box) types
  it instead of opening the topic context.

- On narrow screens the web review card no longer runs to the right edge:
  it keeps the same gutter on both sides.

- On the phone, a tutor card whose Add reply was lost no longer ends up on
  the desktop only: the phone says no answer arrived (instead of "did not
  keep"), keeps the draft locked, and a second Add gets the card the desktop
  already kept. `POST /api/remote/ask/card` answers such an identical retry
  with the kept card instead of `422`.

- On the web, a pick or typed-check result that arrives after the card has
  changed (for example after a quick Skip) is ignored; it could mark the next
  card answered before its answer was shown.

- On the phone, a screen reader reads inline code as written; the invisible
  line-break points that let long code wrap no longer enter its text.

- A paired pull refuses an archive carrying a link before extracting any of
  it, as `alix receive` already did; before, it extracted into its private
  staging folder first and refused only afterwards.

- On the phone, a topic context too long for the screen no longer pushes its
  sheet
  under the status bar, where its close mark could not be reached; the sheet
  now stops at the top of the review or walk header.

- `alix receive`, the web app's ZIP receive, and the phone's paired pull now
  extract archives with `zip` 9.1.2, clearing three advisories against the
  8.6.0 extractor (RUSTSEC-2026-0367, -0368, -0369: setuid bits kept, link
  entries pointing outside the destination, modes applied through links). No
  exploit against alix was reproduced: its extraction already refused writes
  through such links, and every receive path refuses a link before reading or
  moving anything. A received archive carrying a link is now refused before
  anything is extracted, still naming the entry.

- On the phone, a tutor draft that duplicates a cloze card (or any other
  block that yields several cards) is now refused as a duplicate, as on the
  desktop: the phone's dedup compared the wrong fingerprint, so such a draft
  was minted twice. Remediation cards after a failed exam are checked the
  same way.

- A short answer over a long note no longer leaves a gap between them while
  the note scrolls: on both clients the note takes the room the answer is not
  using, and the answer keeps a third of the card only when its own content
  needs it. A long answer under a long note still keeps that third.

- On the phone, a question typed into the tutor sheet but not yet sent
  survives closing the sheet: reopening it on the same card shows the text
  again. Sending it, or moving to another card, clears it.

- A card drafted on a paired phone no longer vanishes at the next sync
  pull: the phone sends the accepted draft to the desktop
  (`POST /api/remote/ask/card`), which mints it into the served deck's
  personal sidecar and hands back the stamped block, and the phone records
  that block under the same id. A deck the desktop does not serve is still
  minted on the phone alone; a refused create adds nothing on the phone.

- On the web, a tutor note still being made when you move to the next card
  is no longer dropped: it lands on the card you asked it on, the panel says
  the tutor is still working on the previous card until it does, and a note
  saved after the panel was closed is announced on the page (`AskDto` gains
  `previous_card`). A question or card draft left behind by an advance is
  still dropped, and the leave prompt now says so.

- A condensed tutor note no longer refers to an example that exists only in
  the conversation: the condense prompt requires every key point to read with
  only the card in front of the learner, an example a point depends on is
  carried into the note as a short fenced code block or dropped, and the note
  extraction keeps such a block intact (a bullet inside it is no longer
  stripped, and the three-line cap counts key points, not code).

- A tutor note made on the phone now lands on the desktop too: a remote note
  whose card the desktop serves is appended to that deck's personal sidecar
  (`<deck>.local.md`), so the next sync pull carries it back instead of
  replacing the phone's sidecar without it. A card the desktop does not
  serve still gets the note on the phone only.

- The web tutor offers **Make this a card** during a walk too, minting into
  the walked deck's personal file (`/api/walk/ask/card/draft` and
  `/api/walk/ask/card/create`).

- A select-all card no longer makes the keyboard cursor look like a pick: the
  cursor is an outline ring, and a picked option is filled and marked with a
  check.

- A phone sync no longer stops at a deck whose progress file on the phone
  cannot be read: that file is not pushed, the pull replaces it with the
  desktop's copy, and the sync report lists the deck as replaced.

- A walk honors `reveal: line`: on the web and the phone, such a card shows
  one answer line per **Reveal** instead of the whole answer at once.

- The web picker remembers a walk: after walking a deck, its main button is
  **Walk** instead of falling back to **Learn** at the last depth.

- The web picker keeps its search text after you leave a session, so a
  filtered list stays filtered instead of showing every deck again.

- Security: with `source_access` on, the Claude tutor could read any file the
  user can read, not only the deck's `cite:` root. A grounded Claude call now
  allows `Read`, `Glob` and `Grep` only under the root's resolved path and
  loads no Claude settings files (`--setting-sources ""`), so your own
  Claude allow rules no longer apply to it. A root path with pattern
  characters, or any root on Windows, gets no file tools.

- `alix doctor <deck>` did not show its `cite:` roots. It now prints a `cite:`
  line listing each root by key, and its `settings:` and `cite:` lines include
  what a member deck inherits from its workspace, tagged `(workspace)`.

- A URL trace build wrote each cited sentence into its `at:` locator, which
  does not parse. Inside a workspace the build now asks the model to copy each
  passage verbatim between two marker lines carrying a token minted per build,
  freezes it as a text object in the deck's asset folder, and
  cites it as `<!-- at: src fingerprint: ... asset: ... -->` under the `cite:`
  root `src` naming the URL. A missing, unclosed, or altered marker, or a
  checkpoint without a passage, fails the build naming the checkpoint, and
  nothing is written. Outside a workspace the build stops before calling the
  model.

- Citation drift was judged against a deck's first local citation root
  (declared under `source:` in 0.8.0, under `cite:` now) whatever root a
  citation came from, so an unchanged file under a later root was reported
  as gone.

- Freezing collapsed same-named files from different citation roots into one
  citation path, so two roots each holding `x.txt` froze as the same file.

- A citation path its root lacked was retried against every parent folder
  and then by file name, so a mistyped folder could freeze an unrelated file
  of the same name.

- `alix doctor` warns about each unknown key and each invalid value in
  `alix.toml`'s `[defaults]`, which alix ignores silently, and reports `cite`
  inside `[defaults]` as an error.

- `alix doctor` now reports a live `at:` citation it cannot resolve (a missing
  file, or a key no `cite:` root declares) as an error in every mode; plain
  doctor used to pass it with a warning.

- `alix doctor` warns about a frozen excerpt or image in a deck's asset folder
  that the deck no longer references, such as the old excerpt left behind
  after a citation's range changed and the deck was initialized again.

- `alix doctor` warns about a subfolder, a prose file, or any other non-deck
  entry in a workspace's `decks/` folder. Hidden files, personal `.local.md`
  files, `README`/`LICENSE`, backups and sync-conflict copies keep their own
  handling.

- A card whose `$$` display math runs across a `##` line no longer gains a new
  id line every time the deck is stamped; its id now lands after the math.

- In the web app, a long inline code path in a question, answer or note wraps
  instead of running off the right edge.

- In the web tutor, a long conversation no longer squeezes the card shown at
  its top to a sliver.

- A note no longer breaks into paragraphs at a `!`, `?` or `.` inside inline
  code or math, so `` `pin!` `` or `` `select!` `` keeps its code formatting on
  the web and the phone.

- A note made only of symbols or emoji (such as ✅) is no longer dropped.

- The manual said a card removed mid-session is deleted from the deck file when
  the session ends; it is deleted right away.

- On the phone, a sync conflict that a background sync records during a trace
  on a paired deck now opens the conflict choice when the trace ends, finished
  or left early, so progress graded on the unresolved side is resolved before
  it is pushed. A review left early now asks the same way; a finished review
  already did.

- On the phone, tapping a paired trace deck that has an unresolved sync
  conflict opens the conflict choice instead of the trace session, so grading
  no longer writes progress on the unresolved side.

- Opening a review, a browse, or a walk now ends a running augment session,
  and closing an augment session that is no longer open answers 409 instead
  of tearing down the session that replaced it.

- A trace deck's checkpoints are scheduled with the configured `[review]`
  settings (`retention`, `short_term`, a workspace deadline); they had used
  the built-in defaults.

- A card cannot retire before it graduates, so the deck counts stay nested
  as `docs/API.md` documents them (`retired <= graduated <= seen <= total`);
  `retire_after` also rejects a
  zero-day duration instead of hiding a deck's Learning cards.

- Making a tutor answer into a note refreshes the current card without hiding
  its revealed answer.

- A generated or installed workspace emblem is written as a standalone SVG
  document, carrying the SVG namespace declaration; a wrong or empty one in
  the source is replaced, and a root tag spelled other than lowercase `<svg>`
  is refused, since element names are case-sensitive there, as is input
  whose closing tag does not follow its root, which used to panic. Without the
  declaration a browser parses the file as markup that is not SVG and paints
  nothing, so an emblem
  the phone drew correctly was invisible in the web picker, which also lost
  the chevron the row shows when there is no emblem. Existing emblem files
  are not rewritten; regenerate one to repair it.

- A paired-sync request that fails with a 500 answers with a class, a message
  that names alix's own files by their fixed names and a deck by its minted id,
  never a host path or a user-authored file name, and one remedy sentence; the
  class and message reach the server log and the bug-report archive, and
  the phone shows the message and remedy instead of a bare status number.

- A sync route that fails answers with the failure's message and prints it
  on the server's stderr; `GET /api/sync/entries` sent an empty 500 and
  discarded the failure. The log record carries no host path.

- The phone refuses to pair with a desktop whose root id is not `root-`
  plus 26 lowercase Crockford base32 characters, and it never joins an
  unchecked root id into its paired directory path, so a malformed or
  path-shaped id cannot place the paired tree outside `paired/`.

- An `https` pairing URL without a port now dials 443; it dialed 80.

- Listing the picker no longer freezes the phone. The bridge ran the listing
  on the UI thread, so a large workspace held the app for the whole parse;
  it now runs on a worker while the screen stays responsive, the local
  decks appear as soon as they are listed, and the paired desktop's follow.
  Until the first listing answers the screen shows nothing in place of the
  list rather than the empty-folder hint.

- A picker row now reads its workspace manifest's `[defaults]`. A member of a
  `direction: both` workspace greyed out its Recall launcher and dropped its
  "new" badge while an ungraded card waited, because the picker's loader
  applied the built-in defaults instead of the workspace's. Editing a
  manifest's defaults also refreshes an already-listed member.

- A note no longer breaks into two paragraphs in the middle of a sentence. Note
  bodies are split one paragraph per sentence, and the splitter ended a sentence
  at any full stop followed by a space, so "structure (e.g. a Merkle path) was
  considered" rendered as two paragraphs; it also never broke on `?` or `!`.
  Sentence bounds now come from Unicode UAX#29, which keeps abbreviations and
  decimals whole and does break on question and exclamation marks.

- A workspace deck's drawer counts the cards a session actually drills. It
  loaded the member deck without the workspace manifest's `[defaults]`, so
  under `direction = both` it described half the deck: the card total, the
  seen/learned/retired funnel, and every heatmap cell.

- Listing a folder of table decks no longer takes time quadratic in the rows.
  Deciding whether a table card can be shown as a multiple-choice question
  rebuilt that card's distractor pool by scanning every card in the deck, once
  per card, and ranked the whole pool to pick three; the deck's columns are now
  indexed once and each card answers from that index. A folder holding one
  800-row table deck served a warm listing in 4.667 s and now serves it in
  0.016 s; a 1600-row deck's recognizability scan alone fell from 9.19 s to
  0.012 s.

- A table row whose column holds answers that differ only in inline markup is
  offered as a multiple-choice question again. Such a pair collided when the
  question was assembled, after the three distractors had been picked, which
  dropped the card out of Recognize entirely; candidates are now compared
  before the pick, so a colliding one is passed over instead.

- Inline code on the phone is painted in the theme's code colour, so a code
  span stands out from the text around it; it was distinguished by font
  family alone.

- Opening a workspace on the phone, and listing one anywhere, parses each
  member deck once instead of two or three times, classifies the folder once,
  and no longer re-parses a prerequisite chain for every member that depends
  on it. The picker's drill-in is one bridge call.

- `alix doctor` no longer reports alix's own `.bak` backups under a
  workspace's private state (the progress document an accepted paired-phone
  push or a deck overwrite preserves) as synchronization conflicts needing
  deliberate recovery. They count as backups instead: the folder run's backup
  total includes them and `--remove-backup-files` deletes them.

- A paired pull larger than 32 KiB no longer arrives chunked without a
  `Content-Length`; the phone's sync client refused every real-sized entry
  with an absurd free-space figure while tiny fixtures passed. Downloads now
  always state their length.

- Paired sync reports a member it cannot canonicalize or fully parse through
  the entry's `left_out` paths instead of disabling every sync route. Pulls
  omit that member and its owned bundle files, percent-encoded entry names
  resolve for pull and share, and a served-root identity failure prints before
  the success banner.

- A deck where only some cards have buildable choice options now opens its
  first sitting at Recall; Recognize is the default only when every card has
  options.

- Adult web review keeps several formulas and question images visible together
  instead of clipping a later formula or shrinking an image to a speck.

- A phone exam waiting to be fetched survives a desktop restart. Once its
  questions exist, the desktop keeps the exam in `.alix/exam/remote.json`
  until the phone has fetched it and closed it, and a restarted server hands it
  over under the same `sitting` id. Before, the exam lived only in the server's
  memory and a restart or shutdown lost it. An exam that cannot be kept now
  fails its generation with a message instead of handing out questions that
  would not survive.

- A rejected exam reply is retried with the parser's complaint and the reply
  text around the fault. The retry reason used to start with a copy of the
  reply, so its size cap cut the complaint off and the model was told nothing
  about what to correct.

## [0.8.0] - 2026-09-02

### Added
- Deck normalization drops invisible bytes with no rendered role from
  prose: form feed, DEL, an interior BOM, an interior carriage return,
  and the two bidi reversal overrides (LRO/RLO). Fenced code keeps
  every byte; every invisible character with a rendered role (zero-width
  joiners, word joiner, soft hyphen, variation selectors, bidi isolates
  and embeddings, and the rest) is untouched.

- Typed grading draws the ink line: a character that paints no
  horizontal ink (soft hyphen, zero-width space, joiners, word joiner,
  variation selectors, bidi isolates and embeddings, tag characters)
  no longer grades, on either side of the comparison, so an answer is
  judged on what the screen shows rather than on what a device's
  keyboard or emoji picker happens to emit. Spacing characters still
  grade.

- `alix doctor` reports the invisible characters a deck keeps: one calm
  per-deck note with counts by class, emoji-aware so bytes inside a
  well-formed emoji stay silent. It warns only where a byte has no
  legitimate reading: tag characters outside a flag emoji (they encode
  invisible text) and bidi override characters inside a code fence
  (rendered order may differ from stored order).

- `alix doctor` flags a pipe table that declares no mapping: a bare table
  still renders plain, and the new lint asks for an explicit
  `<!-- cards -->` or `<!-- plain -->` so a forgotten mapping cannot
  silently turn fifty vocabulary rows into one card.

- Images accept the GFM title (`![alt](src "title")`, single-quote and paren
  spellings too). The title is parsed and ignored for now; previously a
  titled image failed as malformed and degraded to literal text, losing the
  picture on paste.

- `alix workspace augment <dir> --target <...>` warms a whole workspace in one
  go. The card targets (choices, notes, questions, keypoints, format) run as a
  single batched call over every member's cards rather than one call per deck,
  and each result is filed back under the deck that owns the card. `icon`
  joins them as the target only a workspace has, giving the workspace emblem
  its first path outside the web app. `--target order` stays on `alix deck
  augment`, since a review order is built per deck and a workspace has no
  single answer for it.

- `alix doctor --normalize` rewrites a deck that drifted out of canonical
  bytes after it was initialized, for when an editor put a byte-order mark,
  CRLF endings, or trailing blanks back. It refuses to write anything that
  would stop parsing.

- Badged notes and quotations are styled. Each of the five badges opens its
  own callout with a chip naming it, tinted from the theme you are using
  rather than from GitHub's palette, and several notes stack in authored
  order instead of sharing one box. A quotation carries a left rule and keeps
  the answer's own face, so its boundary is visible without a `>`. Kids gets
  the same five badges on a calmer palette; mobile matches. `[!NOTE]` and
  `[!IMPORTANT]` share a hue because alix palettes carry four semantic
  colours, not GitHub's five; the word and a heavier chip border tell them
  apart. The accent paints the wash and the borders only, never small text,
  so a chip's label and its note's body both keep the theme's own ink.

- A bare blockquote in an answer is a quotation, and every client renders it
  as one. `back_units` gains a `quote` unit carrying its own units, so a
  quotation can hold prose, code, or a list, and the `>` markers no longer
  render as text. A quotation is excluded from the typed target: typing one
  back tests transcription, not understanding, so the learner types the
  answer's own prose while the quote stands as supporting content. A `>` line
  inside a fence or a display-math block is that block's source and is graded
  like any other answer line, and a card whose whole answer is a quotation has
  nothing to type, so Reconstruct explains it rather than asking for text.

- A card carries `answer_steps`: the steps a client walks its answer in, one
  per gradeable line and one per quotation run. Reveal counts every step and
  typing counts only the gradeable ones, so a two-line quotation now reveals
  as ONE block under `reveal: line` (adult, kids, and mobile) instead of a
  marker line at a time, and no typed field is drawn for it on any client.
  The `>` markers no longer reach the line-reveal surfaces either.

- Links display as their labels (decision 8, first slice):
  `[label](destination)` renders the label styled as an inert link on
  every card surface, with the brackets, parentheses, and destination
  dropped from display; the deck file keeps the authored syntax
  untouched. Anchor and relative destinations render the same way
  (anchor navigation stays a documented non-feature). Emphasis works
  inside and across labels, code spans keep the syntax literal, and
  grading compares the label text. Reference links resolve against the
  deck's own definition lines and render the same way, in all three
  GFM forms (`[text][label]`, `[text][]`, bare `[text]`); labels match
  by Unicode case folding with interior whitespace collapsed (so
  `[STRASSE]` defines `[straße]`), on the authored spelling, so an
  escape or entity resolves against the same spelling and not across
  spellings. Only the grammar's six whitespace characters collapse, so
  a no-break space pasted from a web page or a PDF stays label content
  and never silently unifies two different labels. Matching never crosses deck
  boundaries, an undefined
  reference stays ordinary prose, and a protected `[` (escaped, code,
  math, entity) never opens a reference, keeping its text visible.
  A reverse or both-directions card carries its deck's definitions
  like the forward half.

- The math spellings aligned with GitHub (decision 11). Display math
  gains its two block spellings: a bare `$$` line opens a block that the
  next bare `$$` line closes, and a ```` ```math ```` fence carries its
  body the same way; both render as one display formula, exactly like a
  `$$...$$` line, with every interior line as verbatim math source
  (blank lines, `>` lines, and other card-markup shapes included). The
  fence spelling and a closed bare block render on card, section, and
  context surfaces alike. A card or note that opens a `$$` block without
  closing it fails loud at the opener's line instead of swallowing the
  rest of the card. An unmatched section or context opener stays literal
  and does not consume the lines after it.
  Inline math gains the backtick-anchored spelling: a dollar, a
  backtick-quoted body, a dollar (as in ``$`x^2`$``) renders exactly
  like `$x^2$`. Code-fence interiors, escaped markers, and empty bodies
  stay literal; kids and mobile inherit everything through the existing
  math-run wire.

- Bare pipe tables render as real aligned tables on every card surface
  (adult web, kids fronts, mobile): alignment colons in the delimiter row
  set column alignment, short rows pad, long rows truncate to the header
  width. Mapped card tables keep their strict column rules; kids answers
  show bare tables as literal lines for now.

- Sub-cards now stack to `######`: heading depths 5 and 6 are sub-card
  depths 3 and 4 under the same one-level-parent rule, so every ATX depth
  has a meaning. Seven or more hashes are ordinary answer text per
  CommonMark instead of an error.

- `~~strikethrough~~` renders struck through on every client, as GitHub
  renders it: pure presentation with no study semantics, and grading keeps
  comparing the unstruck content. Exactly the double-tilde pair strikes; a
  single or triple tilde run stays ordinary text, and line-start tilde
  fences are unaffected.

- HTML entities decode on display (decision 10, fourth slice): the
  full HTML5 named set (`&amp;`, `&euro;`, all ~2,100 names) plus the
  numeric `&#65;` and hex `&#x41;` forms render as their characters on
  every card surface, per CommonMark. Anything that is not a complete,
  valid entity stays literal, and a decoded character is content, not
  markup: `&#42;x&#42;` shows `*x*` without italics and `&lt;div&gt;`
  shows `<div>` without the reserved-tag error. Code spans and math
  keep entities as written. Emphasis next to an entity is judged on the
  spelling in the file, `&` on its left and `;` on its right, so
  `&Aopf;_x_` italicizes the variable rather than showing the
  underscores, and `_&nbsp;x_` emphasizes even though the entity decodes
  to a space. Grading compares the decoded text, so
  typing `Tom & Jerry` answers `Tom &amp; Jerry`; the deck file keeps
  the authored entity untouched.

- The styled HTML subset renders (decision 10, third slice): `<sub>`,
  `<sup>`, and `<ins>` pairs display as subscript, superscript, and
  underline on all three clients, with the tags dropped from the shown
  text. Grading compares the tag-free content, so typing `H2O` answers
  `H<sub>2</sub>O`. Pair interiors keep normal inline scanning
  (emphasis and code inside a pair still render), while code spans and
  escapes keep the tags literal. A dropped tag stays a boundary for the
  markup around it: `x<sup>2</sup>_i_` italicizes rather than reading as
  one word, and a superscript citation such as `[array]<sup>(1)</sup>`
  keeps its brackets instead of taking the superscript's parentheses as
  a link destination.

- Autolinks render as inert links (decision 10, second slice):
  `<https://...>` and `<user@host>` display as the bracket-free URL,
  styled as a link on all three clients with no navigation attached.
  The URL text is protected from emphasis (underscores in a URL never
  italicize), and code spans and escapes still show the brackets
  literally. Only ASCII whitespace and control characters end the URL,
  so a no-break space inside one is ordinary URL content.

- HTML tag shapes are a loud parse error (decision 10, first slice): a
  `<` directly followed by a letter, or `</`, on any deck surface
  (content, sections, fronts, notes, table cells) fails with the line,
  the column, and the two outs (backticks for literal markup, `\<` for
  a lone bracket). alix does not render HTML, so the shape is reserved
  instead of silently shown as text. Code spans, fence interiors,
  verbatim math, whole-line comments (the channel), complete image
  destinations (`![d](<a b.png>)`), non-tag brackets (`a < b`, `<3`),
  autolink shapes (`<https://...>`, `<user@host>`), and the
  `<sub>`/`<sup>`/`<ins>` pairs stay legal. The
  boundaries are exact: subset pairs close in order on the same line
  (nested, cross-nested, mismatched, doubled, and unclosed forms all
  error), an image destination is exempt only as the complete
  `![label](<...>)` form sealed by its paren (a link destination in
  angles is not), and a comment protects nothing mid-line: a tag
  inside `text <!-- <div> -->` errors like any other.

- Named mapping invocations: `<!-- choices: single -->` or
  `<!-- choices: multiple -->` below a task list makes it a choice card (one
  correct answer, or select-all-that-apply), `<!-- cards -->` below a pipe
  table makes it a card table, and the `choices:` frontmatter key declares a
  deck-wide task-list default with `<!-- plain -->` as the per-block
  escape. A comment naming no known invocation or directive is an
  `alix doctor` finding; a `choices: multiple` list that checks exactly one
  option is legal and silent.

- The select-all wire: a `choices: multiple` card serves every authored
  option with `choices_multiple: true` in the review state, and
  `POST /api/choose {indices, card}` grades the pick by exact set equality
  (`MultiChooseFeedbackDto`). Select-all builds only from the authored
  option set, so these cards are never AI-distractor gaps, and a
  cross-shape submission fails loudly. The adult web reviewer toggles these
  options independently, sends no request before its explicit Submit action,
  supports Space, digit, and Enter controls with focus reset for every new
  card, and marks chosen, missed-correct, and chosen-wrong options from the
  reply. The kids reviewer gets the same select-all flow: taps toggle marks
  and one Done action submits the set. The mobile reviewer completes the
  three clients: options toggle, a Submit chip grades the set through the
  embedded core, and the feedback marks the same three option states.

- `alix doctor --repair-frontmatter-order` rewrites each checked deck's
  frontmatter into the canonical key order. Opt-in only; frontmatter it
  cannot safely permute (a blank line or comment inside the block) is left
  as-is with a note.

- `alix doctor --repair-comment-order` rewrites each checked deck's
  trailing comment machinery into the canonical order: invocation,
  directives, region comments, locator, id last. Opt-in only; any order
  still parses, and content or an editorial comment bounds what may move.

- Mermaid diagrams render into decks: a ```` ```mermaid ```` fence in a
  workspace member freezes at `alix deck init` time into a deck-owned PNG
  plus a label-geometry file (rendering shells out to the optional `sekien`
  CLI; without it the deck still initializes and warns). At review the
  rendered diagram appears in the fence's own position on every client,
  and an unfrozen or stale fence falls back to its source in place. The
  diagram's authored theme (mermaid init directives and frontmatter,
  including the dark themes) decides its baked colors and compositing
  ground. `alix doctor` diagnoses missing, stale, orphaned, or corrupt
  frozen diagrams, and `alix doctor --repair-diagrams` removes orphaned
  stamps and re-freezes what needs it. A frozen diagram also renders
  inside a cloze card's context (the sentence above the hole), where the
  fence previously showed as raw source lines; a context fence that
  cannot render as a diagram now displays as a code block. A `blank:` or
  `cover:` span over a diagram label becomes a region mask ON the
  rendered diagram (the asked label's box lifts when the answer shows,
  sibling and cover boxes stay), with accessible text that names only
  the visible labels; a span must cover one complete label (a bare node,
  whose label is its id, masks like any other), and a span
  that does not bind keeps the card on its masked-source fallback. A
  deck whose stamped diagram cannot serve says so once when a session
  opens (web and mobile) instead of silently showing source.

- Image regions (ADR 0034): a deck can hide a region of a picture and ask
  what is under it. `blank:`, `cover:`, and `crop:` directive comments carry
  a closed named-field grammar with per-region minted stamps; a stamped
  blank is a reviewable card, a named group is one card asking every member
  (its id derived from the member stamps), and a cover masks without ever
  asking. A block carrying a `blank:` is a template, exactly like cloze: it
  produces only its region cards, and the block's note and prose ride each
  one, the prose as context with the card's own span shown as the blank
  marker and every sibling or cover span hidden (styling survives around
  the masks), while
  `cover:`/`crop:` alone keep the ordinary card; removing the last `blank:`
  re-exposes that card with its review history intact, and text holes or a
  task-list answer beside a `blank:` are a parse error. The review
  contract's `ImageDto` grows `regions` and `crop` (`docs/API.md`),
  classifying each region as asked, a sibling card's mask, or a cover.
  All three clients draw the masks: flat overlays carrying the same
  reserved-codepoint vocabulary as text blanks (the asked region shows the
  blank glyph, a sibling card's mask the hidden glyph, and a cover stays a
  plain glyphless fill), positioned over
  the image's painted rectangle so they track every resize, lifting on
  reveal exactly per `reveal_on_answer`; a cropped image renders as the
  crop viewport with regions kept in full-source space, shrinking to fit
  its bounded region with the crop's aspect kept instead of scrolling. A
  region reaching
  past the source edge is clipped at it, and an asked region that clips to
  nothing raises the client's error surface instead of silently showing
  the unmasked question. Each region also carries `reveal_on_answer`:
  true for an asked blank and for a cover on a card whose block poses no
  sibling questions (a cover exists to stop a question-side leak), false
  for a sibling mask and for a cover on a region or cloze card, whose
  content could give a sibling's answer away; clients never infer reveal
  behavior from the role. Image-region cards take no multiple-choice
  questions until the MC-family design settles; text-span blank cards can
  take them when their choices can be built.
  Spans bind into math source under a structural-unit law: a hidden text
  must be a complete structural unit of its formula (no cut control words,
  no split brace groups, no script cut from its base, no command cut from
  its argument groups, no contained column or row separators; a standalone
  symbol command such as `\pm` or a Greek letter qualifies, a base with
  its whole script such as `b^2` qualifies, and a whole-formula match
  always qualifies), the authored formula and every masked variant must
  re-parse under the product's renderer, and violations are loud binding
  errors naming the offending token. Masked math renders
  the blank as a boxed form instead of the text markers, the same forms
  cloze holes in formulas already use. A math span whose hidden text
  carries a LaTeX command while the block pins `input: type` gets the
  untypable-answer lint, exactly like cloze holes. Opening a deck mints a
  `position:` anchor into each span directive, the 1-based grapheme index
  of the bound occurrence in the block's visible text: never read for
  binding, it is the drift signal that lets `alix doctor` say exactly
  where a span used to point after the text moves. The stamper only ever
  mints a missing anchor; a divergent one is left untouched, restamping an
  untouched file never rewrites a byte, and `alix doctor` reports each
  divergence with its two concrete edits (keep the authored occurrence, or
  keep the old target via `occurrence=` when the anchor still starts one).
  `alix doctor --repair-positions` applies the keep-authored edit on
  demand, rewriting each diverged anchor to where the span binds today.

- `alix bug-report` writes a local, reviewable diagnostics archive, and the
  adult web app offers the same download from About. It includes bounded
  current and rolled logs, platform and version details, a token-free config,
  and only hashed deck identities with aggregate counts. By default it includes
  no deck text; `--include-deck <path>` deliberately adds exactly that deck
  verbatim, including card text and authored notes. Personal sidecars, prompts,
  and AI responses are always excluded. It never uploads anything,
  and removes configured tokens and home-directory identity from every text
  file. Panic locations, failed AI calls, parse-error classes, and HTTP-error
  classes now join card selection in the default bounded log, without request
  paths or learning content. Archives use the frozen versioned name and
  user-reviewable entry order; copied logs admit only known-safe fields, and
  copied config drops AI prompt overrides and extra guidance.

- A blank span can be named, `<!-- blank: span [base] hidden="Unit" -->`,
  and a note line can be written to that name: `> base: text` gives that
  blank a note of its own instead of the shared one, and `> base+: text`
  adds to the shared note. A `>` note belongs to the whole card, so until
  now a note that spelled out one blank's answer gave it away on every
  sibling card. A line is only an address when the card names a blank and
  the name before the `:` is one of them, so ordinary notes are untouched;
  `alix doctor` reports an address naming no blank of its card and shows
  the line as a note. The name is an address inside its own card, never an
  id: a lone named span keeps its stamp identity, so naming a blank you
  have already drilled keeps its history, and two cards may each have a
  `base`. A group only exists at two or more members.

- Two blanks of one card that share a name are drilled as a single card asking
  both spans, so a fact split across two blanks is no longer answered in
  halves. They need not be adjacent or on the same line, both show as blank
  markers, and the answer is typed as a list with one line per span. Grouping
  starts the merged card's history over, because recalling two spans together
  is a harder question than either alone and an inherited schedule would
  overstate what you know; the blanks you did not group keep theirs, and a
  name on a single span is not yet a group, so the reset happens only when
  the second member joins.

- Personal notes and cards now live in a file of their own beside the deck
  (`spanish.md` gets `spanish.personal.md`), leaving the authored deck
  byte-identical. Tutor notes, tutor-made cards, and exam remediation cards
  all land there; a `for:` frontmatter key names the deck the file belongs to,
  a `<!-- note: <card-id> -->` marker followed by `>` lines adds notes to one
  of its cards, and an ordinary card block adds a card of your own. A card
  closes with its `<!-- id: -->` line as it does in a deck, while a note's
  marker opens its block, because a note has to name the card it belongs to
  before anything below it means anything. Nothing in the file copies the
  deck, so nothing in it can go stale.
  A personal file is never listed as a deck, `alix deck init` refuses one
  rather than stamping it with an `id:` of its own, and `alix share` leaves
  it at home in both directions: it is never bundled, and an arriving bundle
  cannot overwrite yours.

- The example decks gained one for a blank inside a formula, showing that a
  `<!-- blank: span hidden="..." -->` directive works on `$...$` and
  `$$...$$` formula lines.

- `alix doctor` warns when a formula span pinned to `input: type` hides a
  LaTeX command, because the span's hidden text is the expected answer and
  typing `\pm` asks for the spelling of `\pm`. Without an authored `input:`,
  a formula span is sketched rather than typed on mobile; the desktop web
  app still serves the typed check.

- Deck authoring has a written rule for which card shape suits which
  material, and one worked example per shape. `docs/include/card-shapes.md`
  marks each row structural (the material has a property the shape
  exploits, so any other shape wastes it) or judgement (more than one
  shape is defensible), the manual includes it, and
  `docs/examples/shapes/` demonstrates every row. Each example is held to
  the shape it advertises, so a deck that stops producing what it
  documents fails the suite.

- Each running web-server instance now keeps an always-on local diagnostic log
  outside the decks directory. The current and one rolled file are capped at
  5 MiB each by default, contain operational timings and minted IDs but no
  learning content, names, titles, or paths, and are never uploaded or read
  back by Alix. `alix doctor` and the web Doctor sheet name the profile's
  readable, collision-safe log path; `[log]` configures its cap and verbosity.

- The session summary places the sitting against the whole deck: the
  "introduced" row now also reads how many of the deck's cards have ever
  been met, out of how many it holds. `met_total` and `deck_total` carry it
  on the JSON API.

- Card tables: a GitHub-flavored pipe table in a deck is a compact card
  source, one card per row (front | back | optional note). The header row
  names the columns and is never displayed; a `##` heading directly above
  the table titles it and is the row card's context. Each row carries a minted
  six-character stamp at its end and the table one container id line, so
  sorting, inserting, and editing rows preserves review history.

- Table cards draw their Recognize options from their own column, so a
  vocabulary table needs no AI augmentation and no authored options
  (both still take precedence where present). The new `sampling: on|off`
  key turns that off or on again, in the frontmatter for a whole deck, in
  a workspace's defaults, or in one table's directive comments, which win
  over the deck in either direction. `alix doctor` reports a `sampling:`
  key that can affect nothing.

- Tables accept the card directives (`direction`, `reveal`, `input`,
  `sampling`) between the table and its id line. Anything the format
  cannot hold (a fourth column, cloze markers or images in cells, stray
  content after the table) is a loud parse error rather than a guess.

- The adult web picker can remove a focused loose deck, workspace member, or
  whole workspace from its secondary menu. A type-the-name sheet previews the
  irreversible stakes and Alix-owned artifacts first; source files Alix does
  not own remain in place, active sessions block removal, recent and retained
  state are invalidated, and a partial failure names completed and failed
  artifacts with an `alix doctor` recovery step. The JSON API exposes the same
  preview and removal contract for other clients.

- Deck lifecycle completes with removal and restore. `alix deck remove
  <deck>` deletes a deck and everything that is its alone (file, review
  history, frozen assets, augmentations, and any `.bak` backups) after one
  confirmation that states the stakes: cards with progress, the
  reviewed-since date, the exact file list. Total by design: nothing is
  backed up and it cannot be undone. `alix deck restore <deck>` is the
  counterpart for overwrites: it swaps a deck with its `.bak` backups and
  is its own inverse, so restoring again swaps back. Overwrites (a forced
  import, trace or workspace regeneration) now back up the full trio (deck
  file, review history, augmentations), where they previously kept only
  the deck text, so a restore brings the history back too. `alix doctor`
  counts accumulated backups and `--remove-backup-files` deletes them
  after a confirmation.

### Changed
- **Breaking:** the scheduling key renames from `order:` to
  `review: scheduled|sequential`, in deck frontmatter and workspace
  `[defaults]`; `order:` now fails as an ordinary unknown key. In the same
  ruling the (unreleased) mapping grammar went key: value on every surface:
  the invocations are `<!-- choices: single -->` and
  `<!-- choices: multiple -->`, the deck-wide default is the `choices:`
  frontmatter key, and no `table:` key exists, so a pipe table becomes cards
  only through `<!-- cards -->` on the line below it. Single-word
  instructions without a key are not allowed in frontmatter; the bare
  `<!-- cards -->` and `<!-- plain -->` invocations stay per-block only. The
  pre-rename spellings (`tasklist:`, `table:`, `choices-single`,
  `choices-multiple`) fail as ordinary unknown vocabulary.

- **Breaking:** a GFM footnote definition line (`[^label]:` at line start,
  outside code) is now a hard parse error naming footnotes as unsupported.
  It previously parsed silently, as prose or worse as a link definition
  with a caret label, misrepresenting pasted content. Inline `[^1]` and
  regex classes like `[^abc]` stay ordinary prose.

- **Breaking:** the inline `\blank{...}` cloze marker is retired. Span and
  rect blanks (`<!-- blank: span hidden="..." -->` and its rect sibling) are
  the only cloze; `\blank{...}` in a deck now parses as ordinary literal
  answer text. The positional sub-ids the marker minted (`card-<token>-N`)
  are no longer composed or parsed, the store's hole fingerprint records are
  gone (an old progress document fails loud on its unknown field), and the
  formula rule carries over: a span inside a formula is sketched unless the
  block pins `input: type`, and a block's `input:` directive now reaches its
  span cards. Per-hole addressed notes
  survive addressed to region names, grouped or lone: `> g: text` replaces
  the shared block note for the card named g, `> g+: text` appends to it.

- alix normalizes a deck's bytes whenever it writes one. A leading
  byte-order mark is dropped, CRLF line endings become LF, and trailing
  spaces and tabs are removed. A hard line break survives as exactly two
  spaces, and a code fence keeps the trailing blanks on every line it owns,
  its opening and closing lines included: they are code, and a fence opener is
  fingerprinted byte for byte, so trimming one would silently drop a card's
  cached augmentations. Editors add these bytes without telling you and no
  deck needs them, so alix settles on one form instead of carrying whatever
  arrived. Initializing, stamping, augmenting, receiving, and every doctor
  repair write canonical bytes; a file alix never writes is left alone.

- **Breaking:** generation moved under the noun it produces. The top-level
  `alix generate` command is gone. `alix deck generate` takes a URL, a file,
  or a directory taken whole and always writes one deck; `--trace` still
  makes that deck a trace, and a `trace:` stub still builds in place.
  `alix workspace generate` takes a directory, explores it, and always builds
  a workspace, a one-item plan included; another source shape is refused with
  a pointer to the deck command. The requested noun fixes the result before
  the model call instead of letting the source type or plan size decide it.
  `--deck` is gone because `alix deck generate` is what it meant, and
  `--workspace <dir>` is now `--into <dir>` on both subcommands: for `deck`,
  an existing workspace receives the deck; for `workspace`, that folder is
  built and created when absent. Every other command already reads
  `alix <noun> <verb>`, and `alix deck --help` now lists the complete deck
  command set.

- A deck's `<!-- -->` comments are alix machinery, and `alix doctor` now says
  so uniformly. The finding used to depend on the comment's length: a one-word
  comment that named no invocation was reported, while a longer one was
  ignored, so `<!-- Transfer -->` was flagged and `<!-- ## About Interfaces -->`
  passed unnoticed. Recognition decides it now. Anything that is not a
  directive, a locator, an id, or an invocation is reported, and a
  directive-shaped comment with an unknown key is reported before the first
  card as well as inside one. Decks carrying commented-out outlines or prose
  will report more than before; a deck's own prose belongs in `description:`
  and its origin in `source:`.

- `alix workspace update` no longer aborts the whole run when one member's
  proposal is unusable. The member is reported by name with its reason, its
  staged deck, assets, and augmentation are left as the copy found them, and
  the other members still stage. The command exits non-zero, records the
  failures in the proposal so `--apply` reprints them, and applies only the
  members that updated. If every member fails there is no proposal to apply.
  The frozen-evidence precondition moved ahead of the first model call, so an
  unfrozen member now stops the command before any proposal is paid for.

- A pipe table in an answer is one block, like a quotation. Under
  `<!-- reveal: line -->` it takes a single reveal instead of arriving a pipe
  line at a time, and it is excluded from the typed target: typing pipe syntax
  back tests transcription, not understanding. `answer_steps` gains a `table`
  step carrying the table unit, so adult, kids, and mobile all draw the
  aligned table rather than raw `|` lines. The consequence to expect: a card
  whose whole answer is a table now has nothing to type, so Reconstruct
  explains it instead of asking for text. Typing the cells themselves is a
  separate feature and is not in this release.

- A thematic break is one lexical class: three or more of one marker, `-`, `*`,
  or `_`, with spaces or tabs allowed between them and an indent under four
  columns. `----`, `-----`, and `- - -` used to be ordinary content while
  `____` was already a break, which is a distinction no author could predict
  and one the manual could not justify. GFM reads all of them as breaks, and
  alix has no reason to differ. A line like `----` sitting in an answer is now
  a loud stray rather than text, so write `\----` or trail it with
  `<!-- plain -->`; measured exposure across every deck collection and
  committed example available to us was one occurrence, in a product note that
  alix never parses. A link definition now also stops at a `---`
  line, as it already stopped at `***`.

  Setext headings stay unsupported, deliberately: a `===` underline is still
  refused with a message naming the `#`-prefixed form, and a dash underline is
  simply read by the break rule above. Setext offers two heading levels and
  alix cards run to six, so it could never express the card grammar.

- **Breaking: AI walk grading is removed, including its `[trace] auto_grade`
  config key.** A trace walk is self-judged on every client, as the phone
  already was. The feature was config-and-plumbing only: no client ever read
  its wire fields, so nothing on screen changes. `WalkDto` loses `auto_grade`,
  `thinking`, `verdict`, `feedback`, and `grade_error`. A config still carrying
  `auto_grade` now fails to parse as an unknown key rather than silently
  ignoring it. Walk grading will return as a delivered feature rather than a
  half-wired one.

- **Breaking (deck format): the section terminator is gone; a bare `#` resets
  the context instead.** A section used to end early at a `---` alone between
  blank lines. That overloaded `---`, which already served as the frontmatter
  fence and the front divider, and it meant `***` and `___` could never be its
  equals. Now a `#` with no title opens an *empty* section context, so the
  cards after it carry none until the next titled `#`, and prose under a bare
  `#` joins that empty section like prose under any other heading. Attached
  directly under a card's own lines a bare `#` is an error, where a reset would
  silently truncate the card.

- The backslash escape reaches every break spelling. `\---` was literal text
  while `\***` and `\___` kept and displayed their backslash, which split a
  class the same release had just unified: all of them carry the front-divider
  meaning, so all of them need the escape. A whole line of break markers is
  escapable now, spaced spellings included, and the deck importer escapes the
  same shapes when it writes an imported cell.

- **Breaking (deck format): `---`, `***`, and `___` are interchangeable, and
  a break only divides a front.** Position decides what a break means, never
  which of the three you typed, and dividing a card's front from the answer
  attached below it is the only meaning a break has: anywhere else it
  is a line-numbered error, blank-surrounded between cards included. alix has
  no standalone horizontal rule, and the shape is reserved: section context is
  a short orienting line authored under a `#`, and a break there occurs zero
  times across every real collection, the shared study workspace, the committed
  examples, and the end-to-end fixtures. Keep the
  characters with `<!-- plain -->` on the
  line below, or `\---` for a dash spelling. `***` and `___` gain the
  front-divider role and the `<!-- plain -->` escape, which previously only
  `---` had; a break attached under a heading with no card open is stray for
  all three, as `---` already was. Decks using a `---` terminator between
  cards fail loudly.

- A `format` reshape changes what a card SHOWS, never what a typed check
  expects, which is what the manual has always promised. A card is now served
  in one answer space: a reveal mode gets the reshape, a typed mode gets the
  deck's authored answer, and `back`, `back_units`, `answer_steps`, and
  `reshaped` all describe the same text. Nothing validates the model's reshape
  and the prompt explicitly permits relabelling, so an accepted reshape could
  otherwise become the exact text a learner had to reproduce. A typing surface
  shows blank fields, so the learner could not see the substitution before
  submitting and would simply fail on the deck's own correct wording. Found by
  Codex with a deterministic red test against the shipped commit.

- **`POST /api/check` takes one line per gradeable step, not one per answer
  line.** A quotation owns no field, so a client that sent a blank for it is
  now one field too many rather than a position that silently passes. Clients
  in this repository are updated together; anything else reading the API needs
  the same change.

- A display reshape is keyed on the notes it was generated from. Adding a
  second alert to an already reshaped card used to leave the older reshape in
  place, which after the multi-note change meant the new note was silently
  omitted from review and browse while the deck file still held it. The
  format augmentation now has its own input fingerprint over the question,
  the answer, and the ordered note stack, so a note-only edit makes the
  reshape stale and it regenerates. Scheduling identity is untouched, so no
  other augmentation is invalidated, and a reshape cached before this release
  simply misses and regenerates on demand. Codex found this.

- A card carries several notes rather than one. A second badged
  blockquote used to be swallowed into the first note's body, with the
  last badge silently winning; each badged run is now its own note, in
  authored order, and every client renders one block per note. A badge
  line only opens a note at the start of a blockquote run, so a
  `> [!WARNING]` inside an open note stays body text, matching how
  GitHub reads alerts. A note alix adds rather than the author (an AI
  augmentation, a personal sidecar note) now stands beside the authored
  note as its own unbadged block instead of joining the author's, where
  it would have read as part of whatever their badge was saying. An
  AI-reshaped note replaces the whole stack, keeping the badge only when
  there was exactly one note to reshape.

- A card's note carries its GitHub alert badge to every client.
  `CardDto.note` is now a list of note objects (`{badge, units}`) rather
  than a flat list of display units, so a `> [!WARNING]` and a `> [!NOTE]`
  are finally distinguishable on the wire. `badge` is lowercase (`note`,
  `tip`, `important`, `warning`, `caution`) and absent for a note no
  blockquote opened: a card table's note column, an AI augmentation, or a
  personal note. Adult, kids, and mobile read the new shape; badge colours
  and the multi-note stack come next. A client written against the old
  flat list must unwrap `units`.

- Emphasis follows CommonMark's flanking rule on both sides of a run, so
  `*` and `_` next to punctuation no longer style text GitHub leaves
  literal. `a**.tail**`, `a*.tail*`, and `a**(x) y**` render as written
  now; before, alix bolded or italicized them. `_` also gets the spec's
  stricter rule, so an underscore between two word characters stays a
  literal underscore in more places. A deck relying on the old behaviour
  will show the markers instead of the styling. One known deviation, named in
  the code:
  CommonMark's punctuation class is Unicode category P or S, and alix
  approximates it as neither alphanumeric nor whitespace, so an accent typed
  as a separate character, or an emoji's invisible presentation selector,
  reads as punctuation when it sits immediately before a marker. The accent
  case is a regression: `*cafe` + combining acute + `*s` used to italicize by
  luck and now renders literally. Only that position is affected; the same
  accent anywhere else in the run, and the ordinary precomposed spelling, are
  unchanged.

- BREAKING: a note is a badged blockquote, and every other blockquote is a
  quote. A blockquote whose first line is exactly one of GitHub's five alert
  badges (`[!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`, `[!CAUTION]`,
  that spelling and that casing) is the post-answer note, and the `>` lines
  under it are its body. Any other blockquote is content: it belongs to the
  answer and reveals with it, which is how a deck carries an actual quotation
  for the first time. Existing decks are affected without failing: a bare `>`
  note becomes a quote in the answer, so add a badge line above each one. A
  badge alix does not know, a badge in the wrong case, and a badge with text
  after it on the same line are all quotes, matching GitHub, and each draws a
  doctor warning naming the shift; a badge whose body is empty or only blank
  `>` lines draws one too and shows nothing. A note is trailing card
  machinery like a directive comment, so a directive may stand above it and
  answer content may not follow it: prose or a quotation below a note fails
  loud naming the badge line, rather than being silently reordered below the
  note. A card that resolves no note carries no badge either, so an addressed
  cloze note never leaves its badge on a sibling hole's card. Sidecar notes in
  a personal file are unaffected: their `<!-- note: card-... -->` marker
  already declares them. Every prompt that writes a deck emits the badge:
  deck and workspace generation, the deck reviser, the exam's card shapes,
  the trace generator, and the shared card-shape guide, so generated material
  carries notes as notes rather than as quotations in the answer.

- BREAKING: comment machinery trails its block (everything-trails).
  A mapping invocation (`<!-- cards -->`, `<!-- plain -->`,
  `<!-- choices: single -->`, `<!-- choices: multiple -->`) now sits on
  the line directly below the table, task list, or `---` it maps,
  never above; a recognized invocation above its block fails loud with
  the line, the why, and the fix. One invocation maps exactly one
  block and consumes it, so adjacent tables each take their own and a
  second invocation below the first fails loud instead of silently
  overriding it, for a table as for a task list. Only the recognized machinery
  run stands between a
  block and its invocation: a note, a fence, a table, an editorial
  comment, or an unknown directive key in between is a block of its
  own, so the older one no longer binds. The run reads the same
  downward from a `---` divider and from a table as from a task
  list. Frontmatter stays the
  leading exception, and a table row's inline `<!-- r:... -->` stamp
  stays the one sanctioned inline position. Existing decks with
  leading invocations fail as ordinary invalid input; move each
  invocation below its block. Card directive comments (`reveal:`,
  `direction:`, `input:`, `at:` locators, the id) gather at the card
  end the same way: a recognized directive on the heading line or with
  card content below it fails loud with the line, the why, and the
  fix. A `diagram:` stamp keeps its place on the line after its fence.

- Link-definition lines (`[label]: destination`) are consumed as
  deck-wide metadata instead of being answer content: they no longer
  display, never join typed grading, and a card whose entire answer
  was definitions fails loud as answerless. Fences keep them literal,
  an escaped bracket or a hole marker keeps the line prose, and the
  deck file is untouched. The collected labels are what reference
  links resolve against. Recognition follows the GFM
  link-reference-definition block grammar, not a line shape: a
  destination is an `<angle>` form or a bare run with no raw
  whitespace and balanced parentheses, a title may sit whitespace-
  separated on the same line or continue on following lines, and
  definitions in section prose join the same deck-wide table. An
  invalid shape (raw-space destination, trailing prose, unclosed
  title) consumes nothing and stays visible answer content.

- The typing-mode character reveal is removed (ruled 2026-08-24 with the
  aid naming: revealing answer characters piecemeal only slow-fails the
  card, and partial recall belongs to the future grade-capped hint). The
  `review.hint` config key and its `tab`/`ctrl-h`/`ctrl-backspace`
  bindings are gone; a config still naming `review.hint` fails as an
  unknown key.

- Four reserved Markdown shapes are now line-numbered errors with a
  suggested rewrite instead of silently showing their markers as card
  content: setext `===` underlines, indented code blocks, nested `> >`
  quotes, and a thematic break of any spelling anywhere but the front
  divider (paragraph and task-list continuations, fence interiors, and
  standalone `===` lines stay legal). Trailing-space hard breaks are a
  non-spelling: content lines shed trailing whitespace.

- Markup-rejection parse errors are onboarding surfaces: every message
  that fires on ordinary pasted Markdown (an answerless heading, a deep
  heading without its parent, prose before the first heading, empty
  headings, malformed or mis-sized card-table lines) now names the line,
  why the shape is rejected, and a concrete supported rewrite.

- **Bare content shapes render literally (breaking).** A task list or pipe
  table without an invocation (or deck default) no longer becomes a choice
  card or card table: it stays literal content, so a pasted GFM document
  loads without acquiring study semantics. Existing decks that relied on
  auto-recognition must opt in via the new invocations or the deck-wide
  `choices:` default; generated decks declare `choices: single` themselves.
  Under an invocation, shape violations that used to be lints (mixed
  content, a wrong `[x]` count, a missing distractor) fail loudly.

- **A break line has exactly one legal shape (breaking).** A front divider
  sits directly above its answer with a blank line or the card's own heading
  above it; any other break is now a loud parse error instead of silently
  joining the answer as content. A literal break line is written `\---` for a
  dash spelling, or kept as content by `<!-- plain -->` on the line below. A
  bare `##` with no text after the hashes is now an empty heading, an error,
  rather than prose.

- Frontmatter alix writes follows one canonical key order: authored keys
  first (`title`, `description`, directives, `source`/`link`), machine lines
  last, so a minted deck `id` now lands at the bottom of the block instead
  of the top. An author's own order still never matters and is never
  diagnosed.

- **`format-version` is now a reserved key; a deck that does not declare it
  is format version 1 (breaking).** `alix deck init` and the personal
  sidecar writer no longer write the key, and a deck with an `id` but no
  `format-version` parses instead of failing. A hand-written
  `format-version: 1` is still accepted, and any other number is still
  refused.

- **A deck body starts with a heading (breaking).** A line that sits before
  the first `#` or `##`, outside any card, is now a parse error rather than
  silently becoming the section context of the cards above the first heading.
  A deck of plain cards still needs no section: opening with `##` is fine and
  those cards have no context. What a deck is about belongs in `title:` and
  `description:`.

- Every shipped deck now declares its name in frontmatter. The tutorial, the
  four decks bundled with the mobile app, and the nine committed examples
  carried an `# ` heading from the era when that heading was the deck's
  title; under the current rule it is section context, so those decks were
  showing as their filename stems. Each now has `title:` (and, where the
  intro prose was doing that job, `description:`), and the example
  screenshots were retaken against the checkout.

- **Heatmap, topology and crumb cells are objects now (breaking wire
  change).** A cell was a bare tier string; it is `{tier, locked}`, where
  `tier` keeps the same seven values and `locked` says the card is a sub-card
  whose parent has not graduated. The two are orthogonal: a locked card is
  usually still `unseen`. A card served in a session also carries its
  `section_context` with per-line runs and fence units, so a client can show
  the section a card sits under. Both are documented in `docs/API.md`.

- The prebuilt installer now resolves one immutable release tag and verifies
  the downloaded archive against that release's SHA-256 record before
  extracting or installing it. Missing, malformed, mismatched, and corrupt
  checksum paths fail closed on both Linux and macOS.

- **Headings are study structure, not deck metadata (breaking).** A `# `
  heading is now the SECTION CONTEXT for the cards beneath it, `###` and
  `####` are SUB-CARDS of the card above them, and a deck's name and
  description move into the frontmatter as `title:` and `description:`.
  A deck whose first line was an `# ` title now reads that title as a
  section, so every deck needs converting; `tags:` is no longer parsed. A
  sub-card is withheld from selection until every review unit its parent
  expands to has graduated at Recall (a two-hole cloze needs both holes, a
  titled table every row), and an `alix reset --card` of the parent closes
  the gate again. A withheld card counts toward a deck's totals but toward
  no due, new, or reviewable claim, so the picker, the queue, the backlog
  counts and the done summary agree. The gate is read when a sitting is
  assembled: a parent graduating mid-sitting frees its children for the
  next one, never under the card in front of you.

- The mask markers are now reserved codepoints: an asked blank shows as `⍰`
  and a hidden one as `⬚` (matching the boxed-`?` a masked formula renders),
  and authored deck text may not contain either character, the same way
  control characters are rejected. In exchange, literal `____` and `[…]` are
  ordinary prose everywhere, including beside blanks: a mask can no longer
  be counterfeited by text, so nothing needs rejecting.

- An image now owns its line: prose or a cloze hole sharing a line with an
  image is a parse error. The display model always tore such lines apart
  silently (the sentence kept a hole where the image syntax sat, the image
  moved to the card's media list); the format now says so loudly. Inline
  images in prose are a named roadmap item.

- A card's tier now reflects what the learner did (ADR 0035). The published
  seven-value vocabulary becomes `unseen` | `seen` | `learning`
  | `learned-weak` | `learned-fading` | `learned-strong` | `retired`, and
  `learning` means "correct at least once, not yet graduated" instead of the
  old `acquired`, which a merely acknowledged or peeked card could reach
  without ever answering. Revealing an answer no longer records anything:
  `POST /api/reveal` is removed, and revealing then leaving meets the card as
  new next sitting, reversing the earlier reveal-counts-as-encounter
  behaviour on Alex's ruling that only the Seen acknowledgment introduces a
  card. The whole "acquire" vocabulary is renamed to "introduction"
  (`/api/acquire` → `/api/introduce`, `StateDto` `acquire`/`acquired` →
  `introducing`/`introduced`, config `acquire_cooldown` →
  `introduction_cooldown`). This is a breaking, unversioned wire and config
  change (pre-1.0, no migration).

- Recognize is now an ordinary scheduled depth (ADR 0033). A recognition
  answer creates and extends its own FSRS schedule at a laxer desired
  retention (`[review] recognize_retention`, default 0.85), so recognition
  fades and returns instead of being asked exactly once forever. Recognize
  grades count in `reviews`/`passed`/`failed`; the per-depth
  `recognized`/`recognize_partly`/`recognize_missed` tallies are replaced by
  one `partial` counter for all depths. A pass now propagates credit to every
  shallower depth with an existing schedule. `alix list` shows three per-depth
  cells (state plus due, shallow to deep) instead of the `✓` mark and the
  Recall-only due column, and `alix stats` gains a `due now (recognize)` line.
  The recognize deck badge now means mature-at-recognize, the same bar the
  other depths always had. Existing progress files fail to open (pre-1.0, no
  migration); recognize progress was one boolean per card and is recoverable
  by one pass.

- `alix doctor` now reports a frozen source excerpt whose lines moved, and
  `--repair-source-locators` rebases it. Previously a moved excerpt was found
  anywhere in the file and passed silently, so a card could point a reader at
  unrelated code while doctor said nothing, which was true of dozens of
  citations in a real workspace. A rebase corrects the `at:` line numbers only:
  the
  frozen bytes and their fingerprint are untouched, so no card gains a claim it
  did not already have. An excerpt whose content actually changed is still
  reported and never repaired automatically.

- **Breaking:** remediation and tutor cards are no longer stored inside the
  progress file. They are Markdown blocks in the deck's personal file, so you
  can read, edit, and delete them yourself. A progress file written by an
  earlier version fails to load; there is no conversion (pre-1.0).

- **Breaking:** the "Promote to deck" review action is gone, with its
  `/api/promote` endpoint, its `StateDto.promotable` field, and its
  `[keys.review] promote` binding. A minted card is already a Markdown block
  in a file you own, so there is nothing left to promote it into. The review
  badge no longer carries a `remediation · ` prefix.

- `alix reset` clears a personal card's schedule and leaves the personal file
  alone, the same treatment the authored deck gets.

- Generated decks now pick a card shape from the material rather than
  choosing between plain and cloze. `alix deck generate` can produce card
  tables, line-by-line reveals, both-direction cards, and draw cards,
  which it previously had no way to emit, so a vocabulary source becomes
  a table and a procedure becomes an ordered reveal. Its prompt is built
  from the same rule the manual publishes, so the two cannot drift.
  Setting `card_style` still pins one shape for a whole run.

- `make web-debug` now runs the ordinary server with `--log http`, which keeps
  verbose request timings in the local log and mirrors them to stderr.

- A new card's badge now names its interaction too, not just "new":
  `new · choice` when it offers options, `new · draw` on a sketch card,
  `new · reveal` otherwise. It still never names the graded check the
  card's schedule will use once the card has been met.

- The session summary no longer starts the next card by itself. When a
  settle gap passes while the summary is open it says it is ready and arms
  Continue, leaving the choice to the learner instead of dropping them into
  a graded card.

- `alix deck init` writes the prepended frontmatter block closed
  directly after the `id:` line, with the blank line following the
  block instead of sitting inside it.

- Old deck formats are no longer recognized anywhere. The dedicated
  retired-key errors (`alix-id:`, `origin:`), the doctor's "un-converted"
  classification of decks and state documents, and the workspace manifest's
  `origin` rejection are gone, along with every "deck conversion tool"
  suggestion (no such tool ships). An old artifact now fails like any other
  invalid input: unknown keys lint, ids and locators fail the current
  grammar, unreadable documents error, and nothing suggests a remedy. The
  dedicated errors for a `" + "`-joined `source:` value (deck frontmatter
  and workspace manifest) and the stray-aggregate-state-file warning are
  gone on the same ruling; a joined source is an ordinary path that fails
  to resolve. The retired `%`-prefixed directive spelling is likewise gone
  from the config template `alix config --init` writes and from the
  backend source-reachability errors, which now say plain `source:`. The
  dead `Reveal::Cloze` enum variant is deleted outright, and the cloze
  image hash preimage now uses the current `![alt](src)` spelling.

- The retired `reveal = "cloze"` value is rejected in a workspace
  manifest's `[defaults]` too, the one scope that still accepted it, and the
  `workspace init` template stops advertising it. Cards declare blanks on
  their blocks with `<!-- blank: span ... -->` or
  `<!-- blank: rect ... -->` directive comments; no workspace default creates
  one.

- `generate`'s `max_cards` is now a soft ceiling with a default of 100
  (was a hard-worded 30): the prompt aims for the configured count, and a
  generation that comes back larger is kept in full with a warning
  instead of being constrained.

- Text-span blank cards are Recognize-eligible again, preserving the depth
  that the inline cloze cards they replace had before retirement. They enter
  choices augmentation, and authored, cached, or sampled distractors build
  their choice questions when they supply a usable option set; an
  image-region card, or a named group containing one, stays excluded.

- `alix doctor` reads a bare token in `requires:` as an ordinary dangling
  filename prerequisite. The dedicated note that singled the shape out and
  prescribed a rewrite is removed.

### Fixed
- A display formula on the question side of an adult web card scales to the
  room the question region leaves it, and the region shows the answer
  region's edge fade when content still overflows. The region is capped at a
  share of the card and hides its scrollbar, so a tall masked formula at a
  short window lost its denominator with nothing to say so; the shipped
  formula-cloze example image showed exactly that.

- The desktop entry written by `install-desktop.sh` no longer describes
  alix as a trainer "for the terminal"; bare `alix` opens the local web
  app.

- The codex backend forwards a configured `[ask] effort` to the CLI as
  its reasoning-effort config instead of silently dropping it. Nothing
  changes when `effort` is unset.

- `alix deck init` no longer fails on a card whose answer ends in a
  table: the stamper placed the card's id above the table, which the
  parser then rejected. A display table (one without a `cards`
  invocation) is answer content, and the id now lands after it,
  trailing blank directives included.

- A span blank bound inside a formula reveals its answer as rendered math,
  as the displayed answer regains its `$` delimiters; grading still compares
  the plain hidden text. Previously the revealed answer of a math-classed
  span showed raw LaTeX source.

- An exam labels each `source:` file by the path the deck declared rather than
  by the file's basename, so two sources that share a name are no longer
  indistinguishable to the examiner. A deck declaring `a/notes.md` and
  `b/notes.md` previously produced two prompt sections both headed `notes.md`,
  and any question or rubric point mentioning `notes.md` could belong to
  either. A source declared by a rooted path still reaches the prompt as its
  basename, so the exam never sends your directory layout to the model. On
  Windows that covers a root-relative declaration such as
  `\Users\you\notes.md`, which names a rooted location without being an
  absolute path.

- An AI call now runs without your own instructions for the CLI it shells out
  to. Every backend reads an operator instruction file (`CLAUDE.md`,
  `AGENTS.md`, `GEMINI.md`), and those instructions shaped replies alix parses
  strictly, so a rule as ordinary as "end every answer with a timestamp" made
  exam grading, distractors, notes and generation fail to parse. Claude now
  runs with `--safe-mode`, Codex with `-c project_doc_max_bytes=0`, and Copilot
  with `--no-custom-instructions`. Gemini offers no such switch, so that
  backend is unchanged and the gap is written down in the security notes.
  This also keeps your hooks, skills and MCP servers out of the subprocess
  alix hands untrusted deck text to.

- An AI call on the Claude backend now runs with the tool set alix grants it,
  and nothing else. Alix passed the grant as `--allowedTools`, which
  pre-approves the tools it names without removing any others, so whatever
  your own Claude Code settings allow was reachable from every alix AI call,
  including the ones alix treats as tool-free: augmentation, exam grading, and
  the workspace emblem. Deck text is untrusted input, so this mattered most
  for a deck you received from someone else. The grant is now also passed as
  `--tools`, which bounds the set, and the empty grant bounds it to nothing.
  Verified by running the subprocess and watching the filesystem rather than
  asking the model what it did.

- Receiving a shared deck, transferring one between workspaces, and merging
  explored material now write the deck in canonical bytes, as the deck format
  chapter already promised. A received folder is normalized all the way down,
  including decks in an ordinary subfolder. All three landed the sender's bytes
  unchanged, so
  a received deck could arrive with a byte-order mark, CRLF endings, and
  trailing blanks, and stayed that way until some later edit rewrote it. Found
  by Codex.

- Normalization now drops a whole run of carriage returns at end of line, not
  just one. A deck written with `\r\r\n` endings kept a carriage return per
  line through normalization, and stamping it then wrote a file mixing both
  terminators. Found by Codex.

- Repairing a duplicate card id when a deck is opened for review writes the
  deck in canonical bytes. It rewrote only the id token, leaving the rest of
  the file as it found it. Found by Codex.

- `alix workspace update` blames the member you wrote, not a staged path you
  never saw. When a backend reply is not a deck, the run failed with `cannot
  load proposed deck <staging>/decks/<name>.md` and a bare parse error, naming
  a file inside the staging directory and never showing what came back. The
  failure now reads `decks/<name>.md: the reply is not a deck (<reason>); it
  began: <the reply>`. The quoted reply is untrusted backend output, so its
  control characters are escaped rather than sent to your terminal.

- A diagram theme's base fill is read as a colour only when it is one.
  `hex_color` split the digits and handed each pair to `from_str_radix`,
  which accepts a leading `+`, so `fill:#+1+2+3` parsed as the colour
  `(1, 2, 3)` and picked a ground from it instead of being rejected. Every
  byte after the `#` must now be an ASCII hex digit, so a malformed fill
  fails with the message that says so.

- A quoted option on an authored choice card keeps its own text. The choice
  builders ran the checked options through the answer-DISPLAY helpers, which
  exist for an answer that carries supporting blocks: `readable_answer_lines`
  drops a `>` marker and `gradeable_answer_lines` removes a quoted line
  outright. So a `choices: single` card whose correct option was quoted could
  normalize onto an unquoted distractor and silently stop being a choice card,
  a quoted correct option and a quoted distractor projected differently (the
  odd one out gave the answer away), and a `choices: multiple` card lost every
  quoted correct option from its select-all set, which changed what the card
  asserts rather than how it looks. An authored option is exactly one
  task-list line and an invoked choice card may carry no other answer content,
  so an option is now offered as it was written.

- An AI reply that carries anything after its JSON answer is rejected by name
  instead of being cut to the last `}`. The exam and the augment passes both
  sliced from the first `{` to the last `}`, so a trailing sentence was
  silently discarded when it held no brace and reported as "the model did not
  return valid JSON" when it did. A reply now parses exactly one JSON answer
  and allows only whitespace or a closing fence after it; anything else says
  the backend returned unexpected content after its JSON answer, so a model
  that retracts a grade in a second object can no longer have its first grade
  taken. Both copies of the parser are now one.

- A fence marker inside a display-math block is math source, not the start of
  a code block. `$$`, a line of math, a ``` line, then `$$` parses as one
  closed block, but the renderer opened a code fence on the ``` and let it
  swallow the closing `$$`, so the card arrived as two code blocks instead of
  one rendered formula. Whichever block opened first now owns the other's
  marker until it closes, which is what the parser already did: a `$$` inside
  a fence stays code, and this is its missing other half.

- Both ends of the frontmatter fence now accept the same spellings. `--- `
  (with a trailing space) closed frontmatter but did not open it, because the
  opener was an exact compare while the closer trimmed, so a deck whose first
  line carried an invisible trailing space failed with a message about front
  dividers that never mentioned frontmatter. One predicate now decides both
  ends at all five sites that tested for a fence: a line starting with exactly
  `---`, spaces or tabs allowed after it, no indentation before it. The fifth
  was `generate`'s cleanup of a model reply, which found the deck's start by
  an exact compare: a reply whose opening fence carried a trailing space lost
  its whole frontmatter block, so the saved deck dropped `source`, `link`,
  `choices`, its title, and its identity metadata.

- `alix doctor` checks a workspace member's frozen excerpts even when the deck
  still holds an unfrozen `at:` citation. One live citation used to switch off
  the whole per-citation inspection, so a fingerprinted excerpt that had moved,
  changed, or gone ambiguous was never reported and the deck got a single line
  about freezing instead. The gate now covers only what it was for, an invalid
  frozen asset, and the live citations stay one counted error rather than
  becoming a warning each.

- Duplicate card identities are resolved by the `id:` line a deck file actually
  holds, not by the review-unit ids it expands into. Two consequences, both
  found by Codex. Copying a reviewed fact card and turning the copy into a cloze
  left the shared identity in place, because a plain card and a one-hole cloze
  claim different review-unit ids; the per-deck progress documents then both
  claimed the same hole-remap record and aggregate progress refused to open,
  blocking the library and session views until the identity was repaired by
  hand. And a block could be elected keeper of one of its holes and loser of
  another in the same scan, a verdict one `id:` line cannot satisfy, which
  severed the surviving block from the other hole's history.

- A duplicate repair rewrites the identity the parser read, never a matching
  token inside a fenced example. A card teaching deck syntax can show a complete
  card source, `id:` line included, and an example copied from that card's own
  source carries its token exactly. Resolution rewrote the example, corrupting
  what the learner reads, and left the real duplicate in place. Found by Codex.

- Two rows of the directives reference told authors their valid decks were
  invalid. It named `###`/`####` and said nothing goes deeper, while `#####` and
  `######` have been sub-cards all along (chapter 3 says so), and it gave
  `plain` a card-only scope while a break plus `<!-- plain -->` is legal in
  section context and its own description says so. Found by Codex.

- A shared archive can no longer decide which directory alix deletes files
  from. A `.zip` can carry a symbolic link and the extractor recreates it, so
  an archive whose payload was a link to a directory sent the receive-side
  sanitizer into that directory, where it deleted every entry matching its
  personal-file patterns (dotfiles, `recent.json`, `progress/`, `-bak` and
  `.json.tmp` names), and then planted the link among your decks. The rest
  depended on your filesystem layout: the link landed after a rename, or the
  fallback copy refused it with a message about sharing and a temporary path
  you never chose. An archive that carries a link is now refused, naming the
  entry by its place in the archive, and the message asks the sender for one
  that carries the file itself. The refusal comes before any path the link
  points at is read or written and before anything lands, so no file of yours
  is touched; entries the sanitizer already removed inside the throwaway
  extraction copy are the only deletions that can precede it.

- The same boundary holds on every path that copies material into an outgoing
  tree, not just the folder walk. Sharing a single deck refuses a linked
  augmentation file or a linked owned-assets folder, and refuses it before the
  bundle directory exists, so no partial copy is left behind; the workspace
  walk's augmentation and owned-assets copies refuse a link the same way. A
  link inside a deck's owned assets was already refused a step earlier, since
  an object whose name is not its content address is invalid material to
  bundle. The single-deck half was found by Codex.

- Sharing a folder never carries a file out of it. Staging asked `is_dir`,
  which follows a link, so a directory link inside the shared folder was
  recursed into and its contents copied into the outgoing archive or wormhole
  payload: a workspace that linked a notes, source, or media folder rather than
  duplicating it sent files the user never selected. A link is now refused by
  name before anything is staged, since the archive carries files rather than
  links, and the message says to replace it with what it points to. Found by
  Codex.

- The mobile app's sync-conflict list counts one conflict once. The walk behind
  the bridge's `sync_conflicts` visited every spelling of a workspace under the
  root, so a linked workspace made one conflict file look like two to resolve.
  Same physical-identity rule as the folder listings.

- One physical deck is one row, and one physical sync-conflict document is one
  thing to resolve, however many names reach it. A workspace or folder holding
  a deck and a link to that deck offered two study rows backed by one progress
  document, and a workspace deadline counted that deck twice; two workspaces
  sharing one `store` reported the same conflict document twice, under the two
  lexical spellings that reach it. Member discovery and the conflict list now
  apply the same physical-identity rule as the folder listings, after
  eligibility rather than before, so an ignored alias can neither add a row nor
  take one away. Found by Codex.

- A folder listing offers one physical workspace once. Linking a workspace into
  a deck collection is supported, and when the original and the alias were both
  under the configured root, the library listing and the picker catalog showed
  two entries backed by the same decks and the same progress: two choices that
  look independent and are not. Both routes now share one physical-identity
  rule, and in the picker it spans the recent entries and the scanned children,
  so the spelling you last used is the one you are offered. Found by Codex.

- `alix doctor --remove-backup-files` no longer counts one backup twice or
  fails after deleting it. The scan followed a directory alias a second time and
  a backup reached under two names was listed twice; the confirmed cleanup then
  deleted the file under the first name and errored on the second, after the
  destructive step, so the result no longer told the user whether cleanup had
  completed. Found by Codex.

- `alix doctor` counts one physical deck folder once, however many symlinks
  reach it. Exposing a synced or externally located workspace under a deck
  collection through an alias is ordinary, and the deck summary walked every
  spelling: one workspace with a permission problem reported two unreadable
  paths, and a readable one had its decks and its folder counted twice. The
  findings traversal already resolved aliases to one physical directory; the
  summary now does too. Found by Codex.

- `alix doctor` no longer certifies a decks folder it cannot read as healthy and
  empty. A folder whose permissions changed (a shared drive, a removable disk, a
  restored backup, a synced tree) produced a green `decks` row with zero decks,
  which is exactly the wrong answer to the command people run when their decks
  disappear. The target folder now fails with the path and the I/O error, and a
  subfolder that cannot be read is named in the row instead of counting as zero.
  A single deck file alix cannot read is named the same way: a readable folder
  holding one locked deck reported the deck as absent rather than as
  unreachable, so the same green zero-deck row survived one level down. Found by
  Codex.

- A break line after a card table is read by the break grammar rather than
  reported as trailing prose. While a table was active the scanner handed the
  outer grammar only headings, so a rule between a mapped table and the next
  card was refused with a message about directive comments, and
  `<!-- plain -->` below it, the sanctioned way to keep the characters, failed
  to load the deck instead of becoming section content. Found by Codex.

- A removal whose file replacement completed no longer wedges the rest of the
  sitting. A deck is written by renaming a finished temporary over it, and the
  directory sync after that rename can still fail (a network, FUSE, or
  sync-mounted deck folder, or a transient storage error). The rename had
  already happened, but the sitting recorded nothing, so the next Remove
  compared the deck against the text it held from session open, saw its own
  completed write, and refused as "changed on disk". Removal stayed refused
  until the deck was closed and reopened. The sitting now records what it wrote
  whenever the replacement committed, while the durability error still reaches
  the learner. Found by Codex.

- `alix doctor`'s repair flags reach every deck the check walked. Pointed at a
  folder that holds workspaces rather than decks, the check descends into each
  one and reports its findings, but all five repairs looked only at the top
  level, and even there only at decks that had been initialized, while the check
  also diagnoses uninitialized drafts. Since a repair is only ever offered by
  the warning that found the problem, the remedy the warning named did nothing
  at the scope people run it in, `alix doctor` with no argument included.
  Checking and repairing share one traversal now, which visits each physical
  directory once: a symlink pointing back into the tree used to print a single
  finding dozens of times and schedule one deck's repair as often. The
  initialized-only set and the symlink cycle were found by Codex.

- A card carrying two `id:` directives is refused instead of half repaired. The
  parser took the last one as the card's identity while a rewrite targeted the
  first, so a duplicate that alix appeared to resolve on open was still shared
  afterwards, silently and permanently. One card holds one identity, and a
  second `id:` is now a line-numbered error. Found by Codex.

- Opening a deck resolves every duplicated card in it, not just the first. A
  card pasted twice inside one deck left the second copy sharing an identity
  until some later open happened to catch it. Found by Codex.

- A deck that changed while alix was scanning is no longer written on the
  strength of that scan. The directory scan that names a duplicate's loser
  takes over a second on a real deck folder, and an editor save or a file sync
  inside that window can resolve the duplicate, reorder the blocks, or both,
  which leaves every address and every claim in the verdict describing text
  that no longer exists. Applying it then either severed a card from its
  progress or moved that progress onto the pasted copy. Each deck is digested
  as it is scanned, and a repair refuses unless every participating file still
  hashes to what the scan read. One deck's repairs land in a single write, so
  no repair can invalidate its siblings' evidence, and the deck about to be
  written is the last one read, so a save landing during the other reads is not
  overwritten by text from before it. Found by Codex.

- A duplicated cloze card or card table is repaired instead of reported as
  already resolved. Duplicate detection compares the composed id a review unit
  answers to, which suffixes the authored `id:` per cloze hole, table row,
  reversed half, and region, but a deck file only ever holds the authored value
  itself. Every repair therefore searched for a spelling no file contains and
  gave up. Copying a cloze card or a card table into another deck left both
  copies sharing scheduling identities, so grading one could move the other's
  progress. Repairs now address the authored value and the authored block: one
  block is one rewrite, however many review units it expands to. Found by
  Codex.

- Removing a card no longer overwrites edits made to the deck since the sitting
  opened. A sitting caches the deck text at open and replays its removals over
  that text, so a deck edited in an editor (or touched by a sync tool) while the
  review screen was open lost those edits on the next Remove, silently, with the
  exposure lasting the whole sitting. Remove now checks the file first and
  refuses when it moved: nothing is written, the card keeps its place and its
  progress, and the reason is reported where a failed save is reported. Found by
  Codex.

- Opening a deck can no longer re-mint another deck's card token on the word of
  the review-open line scan. That scan trades full parses for speed and cannot
  know a file was refused, so a neighbour the parser rejects outright still
  claimed its tokens; a valid deck sharing one was then named the loser and
  rewritten on open, which mints a fresh token and severs that card's review
  history. The line scan still gates the cost, but it now gates on a repeated
  raw token, counted before deck-level exclusion can hide one, and a rewrite
  requires the full parse to agree. Reported by Codex from a fence-law
  divergence between `dedup` and the parser, and reproduced end to end here: a
  no-break space on a closing `---` is enough.

- Copying a card inside one deck no longer detaches the original from its
  review history. The duplicate resolver addressed the losing card by token
  alone, and the first id comment carrying that token in document order is the
  card that KEPT it, so opening the deck re-minted the original and left the
  pasted copy holding its identity. The loser is now addressed by its own front
  line. Found by Codex.

- Two shipped documentation examples that did not parse are corrected. The
  README's headline deck wrote `A Vec<u8>, its bytes on the heap.`, which the
  HTML doctrine refuses because `<u` is a tag shape, so the first deck a reader
  copies failed to load; it is now backticked, matching the book's own spelling
  of the same line. The manual's front-image example put a `---` directly under
  a content line, which has been a `StrayDivider` error since dividers took
  their meaning from position, and the paragraph above it described the old
  behavior. Found by extracting every deck-shaped fenced block from the manual
  and the root guides and parsing each one; the committed example decks under
  `docs/examples/` were swept the same way and all parse.

- A region- or topology-scoped sitting's crumb no longer reports a locked card
  as unlocked. The crumb paints every region of its topology, including cards
  the sitting was scoped away from, but it read the lock axis from the
  sitting's own slice, and that answer covers only the cards in it. Any locked
  card outside the scope therefore came back unlocked. The lock graph was
  always the complete deck's, so the fix reads the deck-wide answer
  (`Locks::locked_ids_everywhere`) for a surface that paints beyond its slice.

- Continuing at Recall from the summary keeps the sitting's scope. A session
  opened on one review order, or on one region of it, was re-selected without
  either, so the next sitting silently widened to the whole deck. The review
  state now carries `topology` and `region`, and the summary's Continue action
  echoes them back.

- A supporting quotation is no longer graded as a claim the learner owes.
  Three surfaces still derived their gradeable items from the card's raw
  answer lines: the Explain checklist's fallback (an un-augmented card asked
  the learner to reproduce the quoted source, and counted it against them), an
  authored select-all (each quotation line became a correct option to pick),
  and a trace checkpoint's points (the walk presented the source as a point to
  predict, and the compression exam's rubric required it). All four grading
  paths, typing included, now read one shared projection of the answer's own
  claims. An atomic choice keeps the whole answer as its option, quotation
  included, but shows it without the `>` marker.

- Every adult surface that shows a WHOLE answer renders a quotation as a quote
  block. Only the progressive line reveal walked the answer's steps; the
  Explain reveal (with and without cached key points), a reshaped flip, a
  reshaped introduction, and deck browse each still walked raw answer lines, so
  the learner read `>` markers on exactly the flows that show everything at
  once. All of them now walk the same steps the progressive reveal does.

- The tutor's reference card shows a quotation as quoted content rather than
  as its `>` markers. The reference walked raw answer lines, so it kept the
  markup the review surfaces had already stopped showing.

- A one-line quotation renders as quoted content in the kids client too. The
  render path was chosen from the raw answer line count, so a card whose whole
  answer is a single `>` line took the plain-text branch and the child read the
  marker. The shortest quotation is the common one (a definition, a warning, an
  aphorism), and multi-line quotes happened to work, so nothing caught it.
  Found by Codex.

- TypeLine on a phone asks for one answer line at a time, as it always has in
  a browser. Mobile opened every gradeable field at once and submitted them
  all on the first Check, so an ordered answer could be read ahead and
  answered in one shot, which is the mode's whole point gone. The checked
  prefix now stands above the one open field, and the field is emptied only
  when the server accepts a longer prefix, so a miss stays visible. Found by
  Codex; the defect predates the `answer_steps` slice.

- A second fenced block after a line-reveal boundary renders its own diagram
  rather than repeating the first one. The answer was rendered in two passes
  and the second pass restarted fence pairing at zero.

- A card whose answer an AI reshape replaced can be typed again. Every client
  shows `display_back`, while the check graded the authored answer, so a
  learner typing exactly what was on screen could not pass a reshaped card at
  Reconstruct, and the mode was chosen from a line count nobody saw. The check
  and the mode now both follow the displayed answer. The Explain rubric still
  falls back to the authored lines, which is what keeps it truthful. Found by
  Codex during reciprocal review.

- A `reveal: line` card at Reconstruct asks for every line, not just the
  first. The check returned a result for every answer line however few the
  learner had submitted, and the client reads that count to decide whether
  another field is owed, so the first line closed the card and marked every
  remaining line wrong without ever offering its field. The reply now covers
  the submitted prefix, and a card passes only once the number of lines sent
  matches the answer. A line sent beyond that comes back failing instead of
  being discarded, so a client one field out of step sees the mismatch rather
  than a clean pass. Found by Codex during reciprocal review.

- A cloze card keeps its block's `at:` source citation, found by Codex during
  reciprocal review: the expansion built one card per hole and copied every
  other field but the citations, so a generated or hand-written cloze block
  with a locator produced review cards that could not be flipped to their
  source, silently, while the authored Markdown still carried the line.
  `alix doctor` also reports one authored locator once now, however many cards
  its block produced, instead of repeating the same finding per row or per
  hole, and it checks each of a card's locators separately, so a healthy one
  no longer hides a stale sibling on the same card.

- A deck or store file reached through a symlink survives being saved: the
  replacement lands on the link's target instead of renaming over the link
  and forking the two paths, and the file's own permissions carry onto the
  replacement rather than the process umask widening a restricted deck. A
  link whose target does not resolve, such as one pointing at storage that
  is not mounted, fails the save with the link untouched.

- Link display follows the GFM inline-link grammar at its edges: a nested
  bracket pair stays inside the label (`[array[index]](url)` links) while
  a nested link beats the outer one (`[foo [bar](/inner)](/outer)` links
  only `bar`, since links may not contain links) while a nested IMAGE does
  not, so `[![moon](moon.jpg)](/uri)` stays one link around its image, a
  parenthesized aside
  with a raw space is no destination (the prose stays visible and
  graded), and an escaped `\(` never opens a destination. Angle
  destinations and quoted or parenthesized titles render as links, with a
  title always separated from its destination by whitespace, an explicit
  empty `<>` destination included; unbalanced
  or whitespace-carrying bare destinations stay literal text, backticks
  included, so a code span cannot hide an unbalanced parenthesis from the
  destination grammar.

- A span blank no longer crashes a deck whose answer block contains an
  HTML entity, found by Codex during reciprocal review: the masking
  source map had assumed every escaped glyph was preceded by a
  backslash, so an entity at the start of a line killed the whole parse
  and a masked span next to an entity spliced the wrong bytes. Splices
  now cover an entity's whole authored footprint.

- Multi-backtick code spans keep their body as code in the display
  projection, found by Codex during reciprocal review: the glyph scan
  paired a backtick to the next single backtick instead of matching the
  opening run's exact length, so ``` ``<https://alix.study>`` ``` lost
  its brackets and rendered as a link instead of literal code. The scan
  now claims code spans with the same exact-run grammar as the parse
  classifier, and an unmatched run stays literal text. Fence-shaped
  lines inside per-line projections (a section's ```` ```rust ````
  line) stay verbatim instead of losing backticks to phantom empty
  spans.

- Mobile renders subscript below and superscript above the baseline,
  found by Codex during reciprocal review: both had been drawn as small
  text on the normal baseline, so `H<sub>2</sub>O` and `x<sup>2</sup>`
  were indistinguishable on the phone while web rendered them natively.

- A doubled backslash before an image marker no longer produces a
  silent third state, found by Codex during reciprocal review: the
  tag-shape carve-out judged `\\![d](<x.png>)` a live image by escape
  parity while the card scanner treated any backslash run as escaping
  the marker, so the deck loaded with neither the image nor an error.
  All three marker consumers (the card scanner, `image_references`,
  and the carve-out) now share CommonMark parity: pairs of backslashes
  are literal text, an odd run escapes the marker, and a live image on
  a line with leftover text fails loud as a mixed image line.

- The kids reviewer now shows a bare-table note after reveal, found by
  Codex during reciprocal review: the table renderer existed but was
  never handed to the kids study view, so a note authored as a
  comparison table left the explanation bubble empty.

- A card table whose delimiter row is narrower than its header gets its
  own diagnosis naming the valid rewrite (a `---` cell per header
  column), found by Codex during reciprocal review: the previous message
  recommended padding with empty cells, which is invalid in a delimiter
  row and led from one parse failure into another.

- Two consumers of the card-depth rule missed the depths 5/6 widening,
  found by Codex during reciprocal review: the fast duplicate scan at
  review open ignored copied depth-5/6 cards (two cards could keep one
  identity and alias their review history), and a reader-authored
  depth-5/6 note label leaked into a personal card's answer. Card depth
  is now one named predicate every consumer asks, so the next depth
  change cannot strand a range literal.

- A fence-shaped line carrying an info string (like a nested ```` ```rust ````
  opener quoted inside a longer outer fence) no longer closes the fence during
  review rendering. The parser already kept it inside the block; the web and
  review projections, the section and context unit walks, and the diagram
  capture now all apply the parser's closing rule, so the rendered code
  block matches the authored one instead of splitting into stray prose or
  math. Found by Codex during reciprocal review.

- Inline backslash escapes follow the CommonMark punctuation rule: a
  backslash before any ASCII punctuation character yields the literal
  character (it previously worked for only five characters), and a
  backslash before anything else stays literal, so `\blank{...}` is
  untouched. Grading keeps comparing the unescaped content.

- Code fences follow the CommonMark closing-length rule: a fence closes only
  on a delimiter of its own character at least as long as its opener. A
  four-backtick fence can now wrap a three-backtick sample the way GitHub
  renders it, instead of splitting into two blocks and leaking the sample as
  prose; a shorter delimiter leaves the fence open, reported by the
  unclosed-fence lint at the opener line.

- Frontmatter holding more than one YAML document is rejected loudly. A
  mid-line carriage return could smuggle a `---` document separator past
  the line scanner; the stamper then spliced the deck id into the
  invisible second document and a second stamp failed on the duplicate
  key (found by the weekly stamper fuzzing).

- Long section context no longer replaces the adult review question and pushes
  the card's answer choices down the page. A compact control below the divider
  now swaps context into the answer area while the question stays fixed.

- The adult picker now shows loose decks that have never been opened alongside
  workspace groups. Previously they existed in the search results but were
  invisible in the ordinary picker, leaving mixed deck roots looking empty.

- The adult picker's action footer no longer shifts when focus moves between
  decks whose early exam is available and decks whose exam is still locked.

- Adult review cards now use the height available between the header and
  footer on tall windows, keeping the mode and question near the deck title
  and the authored note near the review controls.

- Long notes in adult review now show edge fades and `more below` or
  `more above` pills, so hidden parts of an authored explanation remain
  discoverable and reachable while scrolling.

- Keyboard navigation through a long adult multiple-choice list now keeps the
  focused option clear of the answer region's overflow fades and hints at both
  edges.

- Choice-card notes can no longer silently describe the wrong option after a
  shuffle. `generate` and AI note augmentation reject position-dependent notes,
  while `doctor` diagnoses authored notes that name an option by number, letter,
  or screen position.

- Adult review now draws a visible note-coloured divider between a revealed
  answer or source excerpt and its authored note. The generic hairline blended
  into the card background, making the two sections appear joined.

- Adult review no longer repeats that a newly introduced card will be quizzed
  in about a minute after its answer is revealed. The `NEW` mode badge and
  `Seen` action already communicate that state, so the extra sentence made the
  card busier without giving the learner another choice.

- Adult deck filtering now closes the focus drawer when its selected row no
  longer matches. Previously an empty result could still show the hidden deck's
  description and heatmap above the `No decks match.` message.

- Deck lists now order numeric runs by value, so numbered titles appear as
  `10`, `11`, `100` instead of `10`, `100`, `11`. The same comparison governs
  root entries and dependency-tree siblings while preserving recent-first,
  prerequisite, and blocked-last ordering.

- A never-seen ordered card in the adult app now reveals one authored line at
  a time. `Reveal next` remains available until the sequence is complete, and
  only then changes to `Seen`; the same transition works from the Space key.

- Adult ordered-card reveals now keep earlier lines fixed while later lines
  appear below them, instead of recentering the growing answer upward after
  every step. The remaining-content indicator is now a compact pill.

- Adult draw cards now place the learner's frozen sketch beside the expected
  answer in labeled comparison panes. Narrow screens stack the same panes so
  neither side becomes unreadably small.

- The advertised `curl -sSf https://alix.study/install.sh | sh` install has
  been failing since 2026-08-03. GitHub's `/releases/latest` is repo-wide, and
  the `mobile-v0.3.0` APK release took that slot, so the installer resolved to
  a release carrying no desktop archive and got a 404. The APK release now
  publishes with `make_latest: false`, leaving the slot to the desktop `v*`
  release, and `make toolchain-check` fails if that pin is ever dropped.

- A deck whose cards are all inside the introduction cooldown can be
  crammed again from the **web** picker: the depth control stayed
  disabled once nothing was due, so the deck could not be reopened at
  all until the cooldown passed. The control now opens whenever a cram
  is possible (counting the deck's personal cards, which a session
  serves alongside the authored ones) and offers the cram tick-box;
  each depth still gates on its own due-ness unless cram is on, and the
  plain Learn button is unchanged. The mobile client has no cram
  control and is unaffected.

- Resetting one workspace deck's progress now reaches the picker
  immediately even when a workspace-wide augment view had been opened in
  the same run: the listing previously kept serving the pre-reset
  progress from a retained in-memory snapshot until the server
  restarted, so a successful reset looked like it had done nothing.

- A deck whose own progress document cannot be read now shows as a red
  `error` row in the picker (web, and a red `error` marker on mobile)
  with a generic explanation line pointing at `alix doctor`, makes no
  progress claims, and refuses to start a review, exam, or browse: a
  fresh session would write new progress over the unreadable document.
  The kids app shows such a deck as "needs a grown-up" instead of a
  false "New", with no practise buttons.
  The damage is scoped to that one document: sibling decks in the same
  store keep their real progress, listings and the web server no longer
  fail wholesale over one damaged file (the server boots and lists over
  it), and a multi-deck or workspace session still refuses when one of
  the decks it is actually opening is the damaged one. Previously one
  unreadable document could empty the whole listing's progress or block
  the server outright.

- A full-target `alix reset` no longer parses the progress it is about
  to discard: each target deck's document is opened alone (sibling
  documents in the same store are never read), a readable document
  still resets surgically with orphaned schedules preserved, and a
  target document that does not parse as a progress document is removed
  after the confirm prompt discloses it (removal happens first, so a
  removal failure aborts before anything else is erased; I/O and other
  non-parse failures still stop the command). Previously one corrupt
  document blocked the exact command that removes it.

- `alix reset <target>` opened the configured decks folder's progress
  store before looking at the target, so one unreadable file there
  blocked resetting an unrelated deck or workspace. The store is now
  opened only by the branches that use it (`--all` and exact `--card`);
  a target reset touches only the target's own store.

- The kids web app handed its error toast and its tutor unbound
  `setTimeout`/`setInterval` references, which browsers reject with
  `Illegal invocation` when called as plain object methods: the error
  toast never armed its auto-dismiss and the tutor's answer polling never
  started. Both timer sets are now bound to `window`.

- An unterminated `\verb` in a formula (`\verb|abc` with no closing
  delimiter) is now a loud math error on every rendered surface instead of
  silently rendering with the last authored character dropped, which is how
  the pinned renderer accepts it. Bind-time span validation rejects it the
  same way.

- A typed card with several expected answers can no longer be passed by
  answering only some of them. Grading returned one result per submitted
  line, so an unanswered line produced no result and the card passed when
  every returned result passed. Both the unordered and the ordered check now
  return a result for every expected line, failing the ones nobody answered.
  The adult web app was unaffected, because it submits one field per expected
  line including empty ones, but any client that sends only filled fields was
  told a partly answered card had passed.

- `alix doctor` reports a cloze block whose `>` note spells out one hole's
  answer. Every hole of a block shows the same note, so reviewing a later
  hole reveals an earlier one's answer before the learner has met it. The
  warning states the fact rather than a judgment: "the note contains the
  text of hole 1's answer (`Unit`); every other hole shows this note". It
  cannot see a paraphrase, only the answer's own text.

- Stamping never leaves a deck alix cannot read. The result is parsed before
  anything is written, and a stamp that would produce an unreadable file is
  refused with the file untouched. Tab-indented frontmatter did this: it
  parsed as written, and splicing the `id:` in made it invalid YAML.

- `alix deck init` refuses a deck whose code fence never closes, instead of
  writing an id line inside the fence. The card then still read as unstamped,
  so every later stamp appended another id and the file grew one each time.
  `alix doctor` already named the unclosed fence and its line.

- Stamping a deck that ends in a card table with no final newline put the
  row's stamp on a line of its own instead of in the row. The row then read
  as unstamped, so every later stamp minted it a new one and the row's card
  id changed with it, detaching that row's review history. Found by the new
  stamper fuzzing.

- A cloze hole cut out of a formula now defaults to the sketch input,
  because the hole's content is the expected answer and a formula's piece
  has no keyboard spelling. The mobile client honors the default; the
  desktop web app still serves the typed check. An `input:` written on the
  card or the deck wins over the default on mobile, since the rule only fills
  in where nothing was authored; the desktop web app currently ignores
  `input: draw` on a cloze card.

- A formula span whose hidden text sits directly against the next token
  renders again. In a derivative ending `nx^{...}`, a `blank: span` hiding
  the `n` produced the undefined `\cdotsx` control sequence and failed the
  whole formula; the mask now terminates before the following token.

- A formula span now reveals as that formula's piece rather than as its
  source: hiding `\pm` with `<!-- blank: span hidden="\pm" -->` reveals a
  typeset ± where the source characters used to appear. The plain hidden
  text remains the answer, while its display projection carries rendered
  math.

- The example images now show the card as the reader should read it. A
  choice example is photographed answered, because the cursor rests on
  option 1 and a picture of that reads as if option 1 were the answer:
  the table example appeared to pair "to advocate" with "widerlegen".
  The draw example is sketched on, since an empty canvas photographs as
  an empty box. Every image also waited on a fixed pause that expired
  before the header logo finished forming, so all of them were captured
  mid-animation.

- The summary's "Next due in N min" counts down while the page stays open
  instead of freezing at the value it had when the sitting ended.

- A new card whose answer was revealed before the "Seen" acknowledgment no
  longer returns as a new card for the rest of the sitting. It came back
  after every introduction cooldown offering only "Seen" again, so it could
  never reach a graded review. Cards whose Recognize options need no AI
  (table rows, authored option lists) hit this on every introduction, because
  picking an option is what reveals the answer.

- A filesystem error after an atomic rename no longer strands progress or
  augmentation behind a stale in-memory revision: the error still surfaces,
  while retry bookkeeping follows the replacement that already committed.
  Retrying a virtual-card promotion after its deck write also recognizes the
  stable card ID instead of appending a duplicate, preserving its review
  history across the deck/progress failure boundary.

- The kids app behaves on touch screens: a long-press no longer opens the
  browser's context menu, page text cannot be selected or grow a blinking
  insertion cursor, taps skip the double-tap-zoom delay, and the answer
  and rating buttons grow to a child's finger size on coarse-pointer
  devices (the tutor's text box keeps selection and its menu).

- A kids card with a picture asks the question above it, matching the
  authored front order and the adult app, instead of hoisting the image
  over the question.

- A Recognize sitting no longer ends in "you reviewed 0 cards": a
  Recognize grade is an ordinary FSRS review and lands in
  `reviews`/`passed`/`failed` with every other depth, with one `partial`
  counter on `StateDto` for the middle grade, and both web summaries show
  every kind of work done (introduced, reviewed). A sitting with no work
  at all no longer celebrates.

- The `alix deck generate --review` and `alix deck augment` help texts name
  the AI backend neutrally instead of hardcoding Claude, the augment
  progress line names the configured backend, and `alix receive`'s help
  mentions workspaces alongside decks and folders.

- Multiple-choice option text was near-invisible on the gruvbox-light and
  catppuccin-latte themes: ten themes omitted the text/faint/accent-ink/
  brand-text tokens and silently inherited the dark default's light gray.
  Every theme now defines the full token set (dark themes keep their
  current rendering), pinned by a token-parity test.

- The augment dialog's footer no longer places the destructive "Remove
  all" between "Generate selected" and "Close"; it now sits first, so a
  reach for Close cannot land on it.

- Saving a tutor note onto a stamped card appended it after the card's
  closing `<!-- id -->` marker, tripping doctor's misplaced-marker
  warning on every noted card. Notes now land before the card's trailing
  comment markers, keeping the id line last.

- A malformed or edited `alix workspace update` proposal can no longer name
  a Windows root-relative or drive-relative member that escapes the workspace
  on apply. Every member path must contain only normal relative components
  before it can reach an atomic write.

- Ask Tutor on adult web now opens for a card whose answer contains a pipe
  table. The tutor receives the table renderer it calls, so the reference
  renders as a table instead of throwing before the panel opens.

- `alix deck generate` and `alix doctor --repair-source-locators` now stamp
  every citation when card-table rows share one `at:` line or cards arrive
  out of file order. Rewrites address citations by line and count distinct
  physical lines, so a valid deck no longer fails after it is written.

- Web catalog revalidation now counts directory entries, so adding or
  removing a workspace member in the same filesystem timestamp tick
  invalidates the snapshot on every platform instead of remaining invisible.

- `[keys.review] context` can now be rebound as the manual promised. Setting
  it no longer rejects the whole config and takes the decks directory,
  backends, and every other binding with it.

- `alix deck augment --help` now lets each valid `--target` describe itself,
  including `keypoints` and `format`, instead of repeating a stale four-target
  list above the complete set.

- Relative and absolute spellings of the same deck or member directory now
  resolve the same workspace and review store. Running `alix stats d.md`
  inside a workspace's `decks/` directory no longer opens a different store
  and reports an in-progress deck as not started.

- `alix deck init d.md` from a workspace's `decks/` directory now freezes
  source excerpts like the absolute spelling. It no longer stamps card ids
  while leaving live citations in a partially initialized deck that another
  relative `init` cannot finish.

- `alix workspace init`'s manifest template advertises `review:` as the
  commented `[defaults]` scheduling sample. The sample previously named a key
  the current format does not define, so uncommenting it was silently ignored.

- The warning printed when assembled decks disagree on their scheduling
  setting names the `review:` key. It previously pointed the reader at a key
  the current format does not define.

### Release gates

- The semantic documentation audit (`make docs-audit`) did not reach a clean
  sample for this release. Fifteen rounds ran on the candidate; every round
  reported findings, every finding was verified against the code and fixed,
  and the round count was capped at fifteen instead of rerunning to PASS.
  Grader calibration (its matrix is stored under `docs/release-records/`), the
  card-shape evaluation, and the old-format audit ran to PASS on the
  release candidate's production code. Every text surface edited after
  the last audit round went out unaudited: this changelog's rollover, the
  entries moved into the mobile changelog, the version pins in the README,
  `docs/API.md`, and the book's getting-started page, `RELEASING.md`, the
  calibration record under `docs/release-records/`, and the web-app chapter's
  Doctor row list from the last round's own finding.

## [0.7.0] - 2026-08-02

### Added

- Desktop release downloads are now verifiable: every release asset uploads
  with a `.sha256` checksum beside it, and releases are gated on a clean
  RustSec advisory scan of both lockfiles (`make audit`, backstopped by a
  nightly advisory-drift workflow between releases).

- Revealing a new card's answer now counts as the encounter: leave the
  session right there, without pressing Seen, and the card still will not
  re-introduce as new next time (it cools and returns as a regular review).
  Leaving before the reveal keeps the card new. Both web clients report the
  first reveal (and the first pick on a new choice card) via the new
  `POST /api/reveal`, which records the engagement without advancing the
  session. The drained-Recognize summary's Augment chip also gained its `a`
  key binding, matching the picker.

- An exhausted Recognize sitting now says what it was hiding instead of
  "Nothing due — come back later": a deck whose pick-capable cards are all
  recognized reports how many cards wait at Recall and how many have no
  choices yet (`StateDto.recognize_gap`), and the adult summary points at
  both exits, with "Continue at Recall" (Enter) and "Augment" actions.
  Previously a deck with a
  few authored choice cards defaulted to Recognize, served only those, and
  then looked permanently empty while the rest of the deck was untouched.
  The done summary also no longer prints zero-valued stat rows, an
  instant-empty select no longer announces "session complete" for a session
  that never happened, and "N still due" beside a disabled Continue now says
  the cards are cooling and when one opens (`next_due_ms` carries the
  acquire-floor instant, previously absent at Recognize).

- Decks carry a `format-version:` in frontmatter, written above `id:`. `alix
  deck init`
  writes it, it stays `1` before 1.0, and alix refuses any other number with a
  message telling you to upgrade rather than guessing at a format it does not
  know. This is the same detect-and-refuse guard the progress documents already
  had, which decks lacked: a deck from a newer alix previously misparsed into
  confusing lint noise.

- Frontmatter now reads `authors`, `license`, `tags`, and `created-at`.
  `authors` and `tags` accept one value or a list, `license` and `created-at`
  are single strings (an SPDX identifier and an ISO 8601 date by convention).
  They were accepted but discarded before. alix stores and
  never rewrites them.

- `CardDto` now carries the card's `id` on the wire (`card-<token>`, or the
  `-N` / `-r` sub-id for a cloze hole or reversed twin), the same spelling
  `CreateCardResp` returns. Clients could not previously tell whether a served
  card had actually changed except by comparing rendered text. Null for a card
  with no id marker yet.

- `alix generate` now reports calm, live progress from structured Claude and
  Codex events while keeping partial deck text private until validation
  succeeds. Deck-drafting calls have a one-hour absolute safety limit.
  Generation paths using structured events also have a separate five-minute
  inactivity limit that resets whenever the agent emits real activity and can
  be disabled with `idle_timeout_secs = 0`. For Gemini, Copilot, and
  unstructured wrappers, the same setting is a nonrenewing absolute fallback:
  by default they retain the prior five-minute ceiling rather than waiting the
  full hour when wedged. They report generic activity and forward bounded
  stderr diagnostics.

- `alix generate` now accepts `--language`, `--audience`, and `--card-style`
  (`mixed`, `plain`, `cloze`, or `authored-choices`), and applies `--goal` to
  single decks as well as directory plans. The same controls reach generated
  workspaces; card style governs facts-deck items while trace items retain
  their checkpoint shape. Explicit styles are parsed and checked before a deck
  is written, and the optional review pass preserves the requested contract.

- A standalone `orchestrate` research CLI runs Claude Code and Codex against one
  frozen spec in isolated worktrees. Symmetric differential review accepts only
  mechanically reproduced, user-relevant defects; asymmetric runs pair an
  implementation with an independent property suite. Atomic state, raw
  transcripts, live durable heartbeats, concurrent independent agent calls,
  bounded fixes, serialized mutation gates, correctness-gated scoring, and
  test-first landing make every run resumable and inspectable.

- The kids client and the mobile app now show the persistent "progress isn't
  saving" banner the adult web client already had. On mobile a failed
  per-grade save no longer aborts the grade behind the scenes: the review or
  walk continues in memory, the banner names the failure, and the next
  successful save carries every earlier grade (the finished-review payload
  gains an additive `save_error`).

- The picker's focus drawer shows a nested progress funnel pinned to its
  top-right: `N cards` always, then `s seen`, `k learned`, and `r retired`
  appended as each count becomes non-zero, so a fresh deck reads as a plain "N
  cards" and a worked deck fills in. The `/api/deck-drawer` payload gains the
  additive `total`, `seen`, `graduated` (labelled "learned" in the drawer), and
  `retired` counts, which nest `retired <= graduated <= seen <= total`; the
  per-card `heatmap` lists only stamped cards and cannot stand in for them.

- The empty "Nothing due." session screen now shows one quiet line saying when
  the next card is due (for example "Next due in 4 min." during an acquire
  cooldown), so an empty sitting explains itself instead of only reading
  "Nothing due." Adult web and mobile; the finished session payload
  (`StateDto` / `ReviewState`) gains an additive `next_due_ms` instant.

- `alix deck copy <deck> <workspace>` and
  `alix deck move <deck> <workspace>` transfer one initialized workspace member
  with its owned frozen assets and augmentation. Both reuse the same public
  bundle boundary as wormhole sharing; copy excludes progress, while confirmed
  move carries progress between distinct user roots and removes the source only
  after the destination is complete.

- `alix workspace update <dir>` reconciles frozen source-backed members with
  their live local sources. It stages an exact sibling workspace for
  review, then `--apply` publishes those same bytes without another model call
  or `--discard` removes them. Retained IDs require unchanged learning content;
  changed and obsolete cards retire with their IDs, while replacements receive
  fresh IDs during staging.

- Plain fact cards can carry multiple `<!-- at: ... -->` citations. The adult
  source view resolves every locator and stacks the editor-style excerpts in
  authored order inside one scrollable answer region.

- `alix doctor --repair-source-locators` explicitly fingerprints reviewed
  source citations and rebases a uniquely relocated exact excerpt while
  preserving deck and card IDs. Plain doctor remains read-only.

- A private vulnerability-reporting policy and a tracked threat model covering
  local files, LAN pairing, AI providers, sharing, persistence, mobile, and
  release boundaries.

- `alix profile`: define and launch a named alix instance per person (its own
  decks, port, and adult/kids frontend), reachable on your LAN with a stable
  token so phones can bookmark it. `alix profile add/list/remove`, `alix
  profile <name>` to launch, `alix profile default` to pick what bare `alix`
  launches, and `alix --launch-all` to boot every profile at once.

- Multiple-choice cards you author directly: write the answer as a GitHub task
  list (`- [x]` correct, `- [ ]` distractors). It renders as a checklist in any
  Markdown previewer and drives the Recognize quiz from your own options, with
  no AI distractor pass needed. Task lists in notes and card fronts render as
  checkboxes too.

- card text now renders inline Markdown: `**bold**`, `*italic*`/`_italic_`, and
  `` `code` ``.

- LaTeX math in cards: `$...$` renders inline and a whole-line `$$...$$`
  renders as centered display math in adult web, kids web, and mobile. Formula
  clozes support `\blank{...}`, and RaTeX chemistry remains available through
  `\ce{...}`. The Rust core produces one self-contained SVG shared by every
  graphical client while decks, grading, fingerprints, and progress retain only
  the authored source.

- Committed manual-QA examples for graphical math rendering and a
  self-contained workspace with a frozen Rust ownership trace.

- the picker's focus drawer now shows a deck's preamble (the prose written
  under its `#` title), which was parsed but never surfaced before

- `alix doctor` flags a dangling `requires:` (one naming a deck that does not
  exist), so a renamed or deleted prerequisite is reported instead of silently
  dropping the gating edge.

- `alix doctor` warns when a card's `<!-- id: -->` marker is not the card's
  closing line (the position stamping mints at), so a hand-placed marker drifts
  back to the canonical shape instead of scattering through the deck.

### Changed

- Breaking: an initialized deck (one with an `id:`) must now also declare
  `format-version: 1`. A deck without it fails to load and `alix doctor` names
  the
  conversion tool. Decks with no `id:` are unaffected: they are uninitialized,
  and `alix deck init` writes both keys. Pre-1.0, existing decks are converted
  by a disposable external script rather than by a compatibility path in alix.

- Breaking: every card-relative review POST (`/api/grade`, `/api/skip`,
  `/api/acquire`, `/api/check`, `/api/choose`, `/api/remove`,
  `/api/promote`, `/api/restart`, and the four tutor POSTs) must echo the
  `StateDto.study_revision` in an `X-Alix-Study-Revision` header. Missing
  or malformed is 400; stale is 409 and mutates nothing, so retrying a
  grade whose reply was lost cannot grade the next card. Both web clients
  echo it and refetch the state on a 409.

- Breaking: `POST /api/choose` now takes `{index, card}`, where `card` is the
  `card.id` of the card the pick was made on. A pick naming any other card is
  refused with 409 and grades nothing. The revision header proves the client
  saw a transition; the id proves it is answering the card it rendered, which
  the revision alone cannot. Both web clients send it.

- Session pacing is now two `[review]` keys: `max_session` (cards a single
  sitting serves, default 10) and `new_cards_percent` (the new-card share of
  that cap, default 30). The old `max_new` / `limit` keys and the `--new` /
  `--limit` launch flags are gone; `--session N` overrides `max_session` for one
  launch. Each sitting first selects its capped set (new and due each get a
  share, whichever pool is short lets the other backfill to the cap) and only
  then orders that slice for serving, so a deep overdue card no longer starves
  behind shallow ones. Per-card cooldown floors now survive a restart, so a
  chained sitting skips a card that is still cooling. The `/api/select` body
  drops `max_new` / `limit` for a single `session?` field, and the done-phase
  `StateDto` / `ReviewState` gain additive `due_left` / `new_left` backlog
  counts (the summary now says "N still due" or "Start N new"). Testers: delete
  any commented `max_new` / `limit` lines from your config and `alix.local.toml`
  (a stale key is now a loud error naming the replacement, and `alix doctor`
  flags it in a local manifest).

- "Seen" now means the card was shown to you at least once, right or wrong: the
  first time a card becomes the displayed card in any session, the store
  records a one-time presentation stamp (`presented_ms`), so a card you met
  and failed, or merely opened a session on, no longer looks untouched. The
  drawer funnel's `s seen` count follows this meaning. `acquired_ms` is now
  absent until a card is acknowledged or answered correctly at least once.

- The drawer and breadcrumb heatmaps paint five tiers instead of a
  retrievability gradient: neutral untouched, grey seen, white acquired, a
  learned (graduated) card green/yellow/red banded by its current Recall
  retrievability (strong `>= 0.9`, weak `< 0.7`, fading between), and purple
  retired. On the wire, `DeckDrawerDto.heatmap`, its topology `cells`, and
  `CrumbDto.cells` carry tier names (strings) instead of numbers.

- A picker row no longer prints a right-aligned status counter for a new or
  started deck: "new" duplicated the NEW chip, and a started deck's `k/N`
  graduated counter was cryptic and redundant beside it. New and started rows
  now
  show the title and state chip only, so the chip is the row's single state
  signal; finished, mastered, and exam-due rows keep their status word. The
  graduated count moved to the focus drawer's progress funnel (as "learned").

- **Breaking (pre-1.0):** deck ids are now self-describing and prefixed. A deck
  declares `id: "deck-<token>"` (the `id:` frontmatter key replaces `alix-id:`),
  and every card marker is `<!-- id: card-<token> -->` (`card-<token>-N` for a
  cloze hole, `card-<token>-r` for a reversed twin). The same prefixed id names
  the deck's state documents (`progress/deck-<token>.json`,
  `augment/deck-<token>.json`) and asset directory (`assets/deck-<token>/`), and
  `requires:` accepts a `deck-<token>` id so a prerequisite survives a rename.
  Source citations use named fields, `<!-- at: <src>:<lines> fingerprint:
  xxh64-<hex> asset: sha256-<hex>.<ext> -->`, replacing the old ` @ xxh64:`
  form: `at:` is always the real source path, and `asset:` (present only on a
  frozen citation) holds the cited excerpt exactly. Freezing no longer rewrites
  `source:` and stamps nothing; a frozen deck keeps its real source. The
  `origin:` key in deck frontmatter and the workspace manifest merged into the
  multi-valued `source:`, and the card-level `origin:` directive was retired
  with no replacement; a workspace manifest may declare a
  top-level `source` (the material the workspace is about), which the tutor and
  examiner receive as layered supporting context under the deck's own sources
  and which `has_exam` counts. A `source:` value is one expression (a URL, a
  file, or a directory); the `" + "`-joined form is retired and now fails to
  parse with a one-source-per-list-entry hint. Old-format decks fail to load
  loudly and the deck conversion tool rewrites them; there is no runtime reader
  for the old shape. `alix doctor` flags an un-converted bare-token state
  document or a `source:` that points into `assets/`.

- Progress and augmentation documents now reject an unrecognized field instead
  of ignoring it. Before, renaming or removing a field in a future build would
  let old documents load with that field silently dropped, losing that data on
  the next save; now such a document fails to load loudly and is left on disk
  for external conversion, with no format version bump.

- Review progress now persists as it happens: every grade, acquire, exam
  flag, badge, and card mutation writes the deck's progress document before
  the response returns, so closing the browser or killing the server
  mid-session no longer loses the sitting. The former session-batched flush
  (one write per transition) is gone; transition flushes remain as backstops.

- The server drains its workers, flushes any unsaved state, and exits cleanly
  on Ctrl-C or SIGTERM instead of dying mid-request.

- Dependency changes now pass a reviewed duplicate-family gate through
  `make deps-check`, preventing an avoidable second compiled version from
  entering the graph unnoticed.

- **Breaking (pre-1.0):** initializing a source-backed workspace member now
  freezes each cited source excerpt and every local card image before success.
  A citation's frozen object holds exactly its excerpt under
  `assets/deck-<token>/sha256-<digest>.<ext>` (uncited lines never enter an
  asset), and a citation-less member initializes with no freezing at all;
  `source:` stays the deck's real material, and runtime source consumers fail
  closed on live, cross-deck, missing, or corrupted assets. A URL-valued
  `source:` grounds the exam and tutor but holds no freezable bytes; citations
  must land in a local source.

- Single-deck sharing now carries and validates the complete deck-owned asset
  directory plus matching augmentation while continuing to exclude progress.
  Generated workspaces freeze in hidden staging before publication, and merges
  add immutable objects without replacing unrelated decks' assets.

- **Breaking (pre-1.0):** typed `WorkspaceFiles` and `UserFiles` owners now
  separate shareable deck material from private learning state. Assets and
  per-deck augmentation stay with the workspace content; `--store` and a
  workspace `store` setting relocate only progress and recent history. Sharing
  carries matching assets and augmentation while excluding progress and local
  configuration.

- Tutor and exam grounding now combines frozen evidence with the live
  `source:` values, deck and workspace layered apart (deck sources are the
  primary grounding, the workspace source supporting context). URL sources are
  fetched only when the backend and tool grant permit it; local sources still
  require explicit source access. The tutor continues from frozen evidence with
  a visible warning when the full current source is unavailable.
  `alix generate --source-url <URL>` records a portable public URL as an
  additional deck source or the generated workspace's `source`.

- **Breaking (web/mobile APIs):** `CardDto` and the shared mobile `CardView`
  replace the single `at` citation with ordered `citations`; web citation
  entries carry their resolved excerpt or per-locator error. Both views also
  gain `back_units`, the core projection used to render ordinary answer prose
  independently of authored physical line wrapping.

- **Breaking (pre-1.0):** every complete `<!-- at: ... -->` citation now carries
  a named `fingerprint: xxh64-...` field. Review, trace, tutor grounding, and
  grading fail closed when the addressed text does not match, showing a warning
  instead of unrelated source. Generated and frozen citations are stamped at
  creation; hand-authored citations remain incomplete until explicitly
  reviewed and stamped.

- **Breaking (pre-1.0):** workspace member decks now live only under direct
  `decks/*.md` children. Manifests, assets, and augmentation remain at the
  workspace root; private progress is colocated there by default but may use a
  separate user-files root. Relative member sources and images anchor
  at the workspace. Workspace creation and every generation/import/receive
  surface write the new shape, while `alix doctor` reports initialized root
  decks that are not discovered. Existing workspaces must move their deck files
  into `decks/` without changing its `id:` or card ids.

- **Breaking (pre-1.0):** progress and AI augmentation now live in independently
  versioned documents per initialized deck:
  `progress/deck-<token>.json` and `augment/deck-<token>.json`. Renaming a deck
  keeps
  its state, reviewing different decks on different synced devices no longer
  rewrites one shared file, and stale local revisions fail instead of silently
  replacing a newer document. This is a clean pre-1.0 format break: production
  reads only version-1 per-deck documents and contains no runtime converter for
  preceding layouts. Same-deck concurrent offline review is still unsupported;
  use `alix doctor <folder>` to surface incompatible or orphaned documents and
  synchronization conflicts.
  Sharing carries matching per-deck augmentation and recursively excludes all
  progress, temporary, backup, and conflict material.

- **Breaking (pre-1.0):** a hand-authored Markdown file must be explicitly
  initialized with `alix deck init <file>` before it appears in the picker or
  can be reviewed or augmented. `alix deck init` stamps a fresh
  `id: "deck-<token>"`; a frontmatter `id:` whose value is not a `deck-<token>`
  id is rejected rather than adopted. Opening an initialized deck still assigns
  ids to newly added cards, while ordinary `.md` prose with `##` headings is
  ignored and never modified.

- Production CI and release workflows now select exact Rust, Flutter, Java,
  Node, Android NDK, FRB codegen, mdBook, and coverage-tool versions. Every
  directly referenced GitHub Action uses an immutable commit SHA, a blocking
  check prevents movable pins from returning, `make install` explicitly uses
  the repository's exact Rust pin and lockfile, and scheduled drift jobs remain
  the explicit non-publishing path for testing current upstream toolchains.

- **Breaking (pre-1.0):** grounded tutor filesystem access now requires an
  explicitly declared deck or workspace `source`; its root is the deck's first
  local-path source (workspace source as fallback). A citation still supplies
  the card's evidence, but alix no longer guesses a wider project root from
  `Cargo.toml`, `.git`, or other markers. A public URL source can supply current
  context when `WebFetch` is available.

- Trace source excerpts now highlight exact, case-sensitive terms that the
  checkpoint author marked as inline code in its key points.

- **Additive (web API):** card display projection now comes from the shared
  Rust core. `InlineRun` gains optional `math`, `CardDto` gains `context_runs`,
  and `StateDto` gains `choice_runs` and `keypoint_runs`; every run list stays
  in index lockstep with its existing text field. `CardDto` continues to expose
  text fallback for clients that ignore the new fields.

- **Additive (web/mobile APIs):** trace walk state now carries inline-run
  projections for its description, checkpoint prompt, givens, key points, and
  note alongside the existing raw strings.

- Mobile review now consumes the core's shared inline runs for bold, italic,
  code, and LaTeX math instead of rendering raw card strings separately.

- Android release builds now size-optimize the embedded Rust core with fat LTO,
  one codegen unit, and stripped symbols. `make aab` produces the Android App
  Bundle for Google Play while `make apk` remains the GitHub-release and
  phone-smoke artifact.

- Inline code (`` `like this` ``) now renders with a distinct, theme-aware
  color for readability.

- **Breaking (pre-1.0):** inline `*`/`_`/`**` in existing card text now renders
  as emphasis; a deck that used them literally (e.g. `2*3*4`) will render/grade
  with the markers stripped. Escape with a backslash (`\*`) or wrap in inline
  code (`` `2*3*4` ``) to keep them literal. Run `alix doctor <deck>` to find
  affected cards.

- **Breaking (web API):** `CardDto.front` and `CardDto.back` now contain
  inline-marker-stripped content, while the new `front_runs` and `back_runs`
  fields carry display formatting. Sentence-shaped `NoteUnit` values also gain
  `runs`.

- the picker's focus drawer now opens for every deck, not only decks with a
  topology augmentation, and shows a per-card retrievability heatmap: a single
  whole-deck bar for a plain deck, split into named regions when the deck has a
  topology. Cards you have never reviewed render as a neutral cell rather than
  red, so a fresh deck reads as unlearned instead of failing

- **Breaking (web API):** the drawer no longer shows a raw due count. `POST
  /api/deck-topology` is renamed `POST /api/deck-drawer`; its response
  `DeckTopologyDto` becomes `DeckDrawerDto` (gains `preamble` and a flat
  `heatmap`, drops `deck_due`), and `RegionInfoDto` drops its `due` field

- `alix profile list` now shows each profile's config file path, so an
  unexpected
  decks directory or port can be traced to the file that set it.

### Fixed

- `POST /api/choose` read its request body straight off the socket with no
  size cap, the one JSON route that bypassed the central 256 KiB body cap; a
  client could grow the server's memory without bound. It now reads through
  the same cap as every other JSON body.

- Resetting a workspace deck over the API now reaches the deck listing
  immediately. Previously the listing could keep serving the pre-reset
  progress (deck "started", nothing startable) from a retained store
  snapshot until the workspace was next opened, leaving the picker's row
  actions disabled for a deck that had just been cleared.

- `alix --port 0` (OS-assigned port) now announces the port the kernel
  actually bound instead of printing an unreachable `http://127.0.0.1:0`
  URL. Explicitly requested ports are unaffected.

- The blank first load. A connection burst against a fresh or idle server
  (typically a page reload right after the server starts) could leave one
  accepted connection's request unread inside the HTTP layer's task queue,
  stalling a single asset or API call for about two minutes while its
  siblings completed instantly; the page shell rendered but the app never
  booted, and the focus drawer could silently fail the same way. The server
  now pumps its own listener once a second, which releases any stranded
  connection within about a second. Measured before/after: a
  restart-and-reload loop in a real browser stalled on the first cycle
  without the pump and completed 30 consecutive cycles with it.

- `alix deck init` no longer writes a second `format-version:` into a deck that
  already declares one. The duplicate is an invalid YAML mapping key, so the
  deck stopped loading entirely: a file copied from the manual's frontmatter
  example hit this on its first initialization.

- The picker no longer stays blank forever when a start-up request stalls. Boot
  already retried a *failed* request, but a request that never answers is not a
  failure: nothing settled, so nothing retried, and only a manual reload
  recovered. Start-up now gives up on a stalled request after four seconds and
  retries, which is the recovery the existing retry was meant to provide. This
  bounds the symptom; it is not a fix for whatever strands the request.

- Cloze cards read as fill-in-the-blank. The gap you are answering is a chip
  with a single rule on the baseline instead of four separated underscores, the
  other holes are quiet chips instead of `[…]`, and the gapped sentence now
  leads the card while the front line above it steps back to a topic label. The
  sentence is the question, but it was set smaller than the topic. Plain cards
  are untouched: the topic styling applies only to a card that has context
  lines.

- The picker keeps keyboard focus when you click outside the deck list, so the
  row-navigation keys keep responding instead of going silently dead. Only
  clicks inside the stage were handled before; a click anywhere else stranded
  focus on the page body.

- Jumping to the last deck with `G`/`End` now reveals its drawer. The
  drawer is fetched after the jump, so it opened below the fold and looked like
  it had not opened at all.

- A submenu's Cancel now sits where Back does, on the left, instead of trailing
  the depth chips on the right. It is the same "leave this level" action Esc
  performs, so it no longer moves depending on which menu is open.

- The tutor panel names the model that actually answered instead of showing
  `model: default`. When `[ask] model` is unset the backend CLI chooses, and
  alix could not name it; it now reads the model out of the backend's own
  startup event and reports that. Unset stays unset: alix does not pin a model
  on your behalf, it just stops pretending not to know once the backend has
  said. Still shows `default` before the first answer of a session, which is
  the only point at which nothing has been reported yet.

- Reading session state no longer moves you to a different card. Sitting on one
  card for longer than the five-minute acquire cooldown (asking the tutor, for
  example) let an earlier failed card come off its floor, and because the server
  re-picked the first servable card in roster order on every state read, closing
  the tutor landed you on the card before the one you were working on. Polling
  now reports the session rather than reshuffling it: the card you are on is
  kept while it remains servable. Grading, skipping, acquiring, and removing
  still move on exactly as before.

- `alix generate` now checks the output destination before calling the AI
  backend. Pointing it at a workspace that does not exist, or at a deck name
  already taken without `--force`, spent a full generation (minutes, and a paid
  call) before reporting a failure that was knowable up front. Both the deck
  and the `--trace` walk paths resolve the destination first.

- `alix reset --orphans <folder>` now finds orphans when the folder holds
  exactly one live deck. It had opened only that deck's own progress document,
  so a leftover `progress/<id>.json` stayed invisible: the command reported "No
  orphaned progress to reset." while `alix doctor` kept reporting the orphan. A
  folder target now scans its store root's whole aggregate, the same documents
  `doctor` reads; a deck-file target judges only its own document, so it cannot
  reach a sibling's progress. A folder whose last deck was deleted is a valid
  target.

- `alix reset --orphans` now aborts when a deck-like file in the target cannot
  be parsed, instead of judging that deck's live progress orphaned and deleting
  it. Decks still awaiting an `id:` line count as live.

- `alix reset --orphans` names a target that is neither a deck file nor a
  folder instead of reporting it as unlistable.

- The picker no longer reopens an inactive workspace's progress from disk once
  that workspace has been studied this run: the progress owner retains a
  projection of every document it has owned, so a progress file briefly parked
  or replaced by an editor or sync tool cannot resurrect a mid-study deck as
  "new" in the listing.

- A rejected augment open (for example over a duplicate card token) no longer
  swaps in the progress store it validated against: like exam start, select,
  and browse before it, validation runs on a candidate and the store installs
  only when the augment session actually opens, so subsequent grades keep
  saving through the still-active document.

- Cancelling an AI call now kills the backend's whole process tree, not just
  the CLI itself: the child starts as its own process-group leader and cancel
  signals the group, so helpers the backend spawns (node, browsers, git) die
  with it instead of surviving with API quota and source access. On Windows
  only the direct child is killed, as before.

- Shutting down while a paired client's tutor request is in flight now cancels
  that subprocess too: the remote ask path kept no cancellation handle, so the
  server could report shutdown complete while the AI process kept running.

- A rejected exam start, deck selection, or browse no longer swaps in the
  progress store it validated against: validation runs on a candidate and the
  store is installed only when the transition actually happens, so an accepted
  grade after a refusal keeps saving through the still-active document instead
  of silently writing progress into the wrong one.

- The picker no longer reopens progress from disk for the workspace that is
  actively being studied: the listing reads the study owner's own view, so a
  deck mid-review cannot resurface as "new" while an editor or sync tool
  briefly parks or replaces its progress file.

- Shutting the server down now cancels an in-flight tutor call and reaps its
  subprocess (advancing past the card or replacing the question does the
  same), so a Ctrl-C while the AI is thinking no longer leaves an orphaned
  process burning quota with source access.

- A catalog listing can no longer be served from a build whose inputs went
  stale while it ran: a refresh carrying newer progress leads its own build
  instead of joining the in-flight one, and changing the decks folder mid-build
  discards that build instead of publishing a listing of the old root.

- A tutor exchange that finishes after the card has already advanced is now
  discarded: the late answer no longer appears under the next card's
  transcript, and a late note or draft is no longer applied (previously the
  note was written to the earlier card's file even though the screen had
  moved on).

- Two imports of the same deck name no longer race each other (or a
  concurrent receive or generate landing) for the destination: every
  destination write now runs on one owner, so exactly one same-name import
  lands and the landed file is intact.

- A passed or failed exam's progress write no longer saves silently outside
  the save-error accounting: a transient failure now shows the "progress
  isn't saving" state and the result is retried by the next flush instead of
  being lost when the session closes.

- A progress save that keeps failing no longer lets a deck switch silently
  discard the unsaved session: select, browse, deselect, reset, exam start
  and close, walk leave, and augment open and close now answer 500 and keep
  the current session active while the store cannot be flushed. Repairing
  the disk and repeating the same request retries the flush; there is no
  force-discard path.

- `GET /api/doctor` no longer holds the application state lock while it
  probes the backend and wormhole binaries for their versions: the lock is
  held only to snapshot the store path and decks root, so a slow or hung
  version probe cannot freeze every other request (grades, pickers, state
  polls) for its duration.

- An unreadable decks folder (deleted, renamed, or pointing at a plain file)
  no longer masquerades as an empty catalog: `GET /api/decks` now answers 500
  and logs the cause instead of returning "no decks". The adult picker shows a
  calm loading line while fetching and, on failure, a quiet "Couldn't read the
  decks folder." notice with a Retry button; the kids client's existing
  "couldn't find your boxes" notice now actually appears in this case (the
  empty-success response used to show "No boxes yet" instead). Selecting by
  name is unaffected: an unknown name still answers 400.

- The server no longer dies when the consumer of its stdout goes away (for
  example `alix ~/decks | head`, or a supervisor closing the pipe after the
  URL line): the startup announcement lines now tolerate a closed stream
  instead of panicking mid-serve.

- Picker rows (decks and workspaces alike) no longer light their frame on mouse
  hover; keyboard selection is the single frame highlight.

- A multiple-choice card starts with its first option focused, so Enter or the
  nav keys act immediately instead of needing a first keypress to focus.

- A Recognize session now paces first contact like every other depth: at most
  `max_new` never-met cards enter per session, and an explicit `--new` is
  honored there (it was silently ignored). Already-met cards still awaiting
  recognition all enter, uncapped, so the recognition sweep keeps its contract.
  Previously a fresh authored-choice deck, which defaults to Recognize, opened
  its whole deck in one session.

- A cached review order (`alix deck augment --target order`) now applies at
  Recognize; the walk sorts the session before any `limit` truncation, so a
  limit keeps the topologically first cards.

- The multiple-choice quiz no longer highlights a hovered option like the
  keyboard-focused one; keyboard focus is the single highlight and the mouse
  gives no visual state.

- The picker's focus-drawer heatmap no longer renders a card met in an acquire
  pass (seen, not yet graded) the same as a card never touched. Such cards now
  show a dim "seen" cell instead of the neutral no-data cell, so first-pass work
  is visible. The `DeckDrawerDto` heatmap gains a `-2` value for it (the mobile
  crumb heatmap matches).

- A malformed virtual card in a progress document no longer vanishes silently
  (it was decoded best-effort and dropped on failure); the whole document now
  fails to load loudly instead, so a corrupt or out-of-shape card is surfaced
  rather than quietly discarding that card and its progress.

- Saving a document that first has to create its `progress/` or `augment/`
  directory now flushes the new directory entry to disk, closing a window where
  a power loss right after the save could drop the freshly created directory and
  the document inside it even though the save reported success.

- `alix doctor` no longer tells you to "restore from a backup" that Alix does
  not
  make; it now points at moving the file aside or restoring the folder from your
  own backup (see the manual's Backing up section).

- Hard-wrapped Markdown answer prose no longer renders each source line as a
  separate, widely spaced answer line. Ordinary flip and acquire views join
  soft wraps; line reveal, typing, fenced code, and generated lists retain
  their line structure.

- State, deck, and manifest writes now sync the file's data before the atomic
  rename and the directory entry after it, so a power loss right after a save
  can no longer leave the only copy of a document empty; previously the bytes
  could still sit unflushed in the OS cache when the rename was already
  durable.

- A review session whose progress document was replaced by another writer
  (for example a synced device) now reports it: the review state carries a
  `save_error` and the adult web client shows a persistent banner advising to
  reopen the deck, instead of failing every save silently into the server log.

- Adult review notes now use the same content width and text size as the answer
  or choice column instead of shrinking into a narrower, smaller box.

- The adult tutor's unsaved-conversation prompt no longer binds
  <kbd>Enter</kbd>, which remains available for composing a newline;
  <kbd>Escape</kbd> stays in the tutor, and leaving returns to the card that
  opened it without an unnecessary session-state refresh.

- Visible adult-client scrollbars now use slim, theme-aware tracks and thumbs
  instead of the browser's bright native chrome.

- Short fact-card source excerpts now keep the answer region's centered
  vertical alignment; excerpts still top-align when they overflow.

- Fact-card citations and trace walks now share the same editor-style,
  path-labelled source excerpt instead of using two visually inconsistent
  renderers.

- Trace walks now render authored inline Markdown in their description,
  checkpoint prompt, givens, key points, and note on adult web and mobile
  instead of showing raw markers such as backticks.

- Multiple-choice options now receive a fresh shuffle seed for each study
  session, so a card's correct answer does not return to the same memorized
  position every time the app is reopened; repeated state polls still keep the
  current question stable.

- `alix doctor` now reports malformed recognized LaTeX with its deck, card
  line, source snippet, and renderer error. CLI, desktop-server, and
  paired-mobile generation reject malformed math before placement without
  damaging an existing deck; generated text that does not parse as a deck keeps
  the previous lenient saved-draft behavior.

- Authored checkbox answers and distractors now retain their inline formatting
  source for display while duplicate detection and typed grading continue to
  use delimiter-free content.

- A formula that is the only inline run on its logical line now renders larger
  across adult web, kids web, and mobile, while math embedded in prose keeps
  its previous text-sized scale.

- Editing a card's content now invalidates its cached AI augmentations
  (distractors, note, questions, key points, and the reshaped answer).
  Previously a cached output generated from the old content was served until
  you cleared or regenerated it.

## [0.6.0] - 2026-07-20

### Fixed

- promoting a remediation card to a real one no longer risks a duplicate: the
  promotion wrote the card into the deck file but the matching removal from the
  in-session store was not persisted, so the card could reappear as both a real
  and a virtual card; the store change is now saved with the rest of the session

- the web listing no longer re-parses unchanged decks on every request: the
  server keeps a per-file cache keyed on (mtime, size) and re-reads only files
  that actually changed, so a warm `/api/decks` over a large collection stops
  re-reading every deck

- starting a review or walk no longer re-parses the whole collection to resolve
  the deck name: name resolution (`/api/select`, `/api/browse`, `/api/generate`,
  share/receive, exam start, augment open, and more) now reuses the same warm
  deck cache the listing does, instead of rebuilding the catalog from scratch on
  every call

- the picker no longer shows an empty page on the first (cold) load, needing a
  reload to appear: static assets (the page shell, fonts, css, js, and the key
  endpoints) are now served without waiting for the shared server state lock, so
  a slow cold deck listing can no longer stall the fonts the picker text is
  drawn with. The web server also handles connections with a worker pool now, so
  no single slow request blocks the accept loop

- the deck listing was quadratic in collection size (each loose deck probed its
  parent folder as a workspace, and that probe read every sibling deck); a
  325-deck folder took seconds per listing, now milliseconds

- **The session summary no longer reads all zeros after a first pass.** A
  fresh deck's first sitting is acquire-only (attempt-first exposure, no
  grades), but the summary said "Nothing due." with 0 reviews right after
  every card was introduced. The wire state now carries `acquired`
  (`StateDto`), and the summary leads with "New cards planted." and an
  "introduced" count, hiding the grade rows when nothing was graded.

### Added
- **A cloze card's blanks now keep their progress when you edit its gaps.**
  Inserting, deleting, or reordering `\blank{…}` gaps, or rewording the text
  around one, no longer shuffles or resets the review schedules across a card's
  blanks: each schedule follows its hidden word, matching first by word and
  surrounding context, then by word alone. A gap whose word *and* context both
  change starts fresh (it can't be told from a new gap), and a deleted gap's
  progress is discarded rather than inherited by a different word. Any cached
  choice-mode distractors and notes move with their gap.

- **`alix doctor` now lints a decks folder for identity problems, and `alix
  reset --orphans` clears the leftovers it finds.** Over a folder, doctor
  reports duplicate deck and card tokens (naming which copy keeps the earned
  progress), store keys matching no live card or deck (orphans, including
  pre-1.0 numeric ids), a non-canonical token, an unspliceable frontmatter that
  can't be stamped, the entries that are card content still without an id, and
  any stray `.txt`-era file that no longer parses. Orphans are never auto-pruned
  (they are evidence); `alix reset --orphans` is the explicit opt-in that clears
  them, scoped to a folder/workspace or the decks root.

- **A quiet Support line in the About dialog, on both the web and mobile
  clients.** Leads with the free alternative (telling someone who studies),
  a sponsors link second; About only, never on a study surface.

- **A paired phone can borrow the desktop's AI backend for the tutor and the
  exam, over `/api/remote/*`, including a trace deck's compression exam.**
  The client re-sends its own card, transcript, and answers with every call
  and keeps its own progress; the server only computes replies, it never
  writes its own store, session, decks, or recent list. A remote trace
  sitting checks no re-sit cooldown either, since that state is the
  browser's own store, not the phone's (`RemoteExamDto.is_trace` tells a
  trace sitting apart from a fact deck's). This is the server side only:
  the phone app's own pairing screen ships in a later mobile release.

- **A paired phone can also generate a deck from a URL through the desktop's
  AI backend, over `POST /api/remote/generate`.** The server returns the full
  deck text and a suggested file name; placing the file, and any collision
  handling, is the client's job, same iron rule as the tutor and exam. Server
  half only.

- **A paired phone can also condense its tutor conversation into note lines,
  over `POST /api/remote/ask/note`.** The server condenses up to three lines
  the same way the web's own note-save does; appending them to the deck is
  the client's job, same iron rule as the rest of the remote surface. Server
  half only.

- **A tutorial deck on first run.** A brand-new decks directory is seeded
  with "The alix tutorial": ten cards that teach alix by being reviewed —
  honest grading, spacing, depths, where decks come from, the AI features
  and what they send, and that your decks are plain files you own. Its
  last card says to delete it, and a deleted tutorial never comes back
  (seeding happens only when the decks directory itself is first created).
  The mobile app seeds the same deck into a fresh app-private folder.

### Changed
- **Breaking: media embedding is now standard Markdown `![alt](src)`; the
  `\image`/`\audio`/`\video` markers and the `<!-- img: -->`/
  `<!-- img-back: -->` directives are removed.** Write a plain Markdown image
  where you want one to appear: position decides the side (the question
  region for a front image, the answer region for a back image), a card can
  carry more than one per side, and the `src` is a standard Markdown path
  resolved relative to the deck file (the `image-dir:`/`img-dir:` frontmatter
  key is removed). The payoff over the old markers:
  a deck's images now render in any Markdown viewer that opens the file
  directly (GitHub, Obsidian, a plain preview pane), not just alix's own web
  app. The retired `math:` directive is also removed (it never had any
  effect). `\blank{…}` text occlusion is unchanged.

- **Breaking (web API): a card's images are now lists, not single fields.** The
  `CardDto` wire shape drops the scalar `img` / `img_back` strings and replaces
  them with `images` / `images_back`, each an ordered list of `{ src, alt }`
  (`src` the same `/img/<key>` URL as before, `alt` the `![alt](src)` embed's
  alt text or null). This lets a card carry several images per side, in
  source order, with alt text. Empty list when a side has no image. Both web
  clients render every image in the list.

- Grading no longer rewrites the progress store on every answer: in-session
  progress stays in memory and is written once, when the session ends
  (leaving the deck, switching decks, or opening an exam or the augmenter).
  Administrative actions (reset, deadlines) still write immediately. If the
  server process dies mid-session, that session's unwritten grades are lost.

- **Breaking: deck-level `strictness` removed: grading strictness is a learner
  setting (config or workspace defaults); a deck cannot ship grading rigor.**
  A `strictness:` key in a deck's frontmatter is now an ordinary unknown-key
  lint, not a recognized directive; only the global config default and a
  workspace `alix.toml`'s `[defaults]` feed `exam_strictness`.

- **Breaking: decks are now Markdown files (`.md`), and a card's
  identity is a minted token, not a content hash.** A card front is `## `, its
  answer lines follow plainly, a note is `> `, deck metadata (`source:`,
  `requires:`, `link:`, `trace:`, `reveal:`, `direction:`, …) lives in a `---`
  YAML frontmatter block, and a cloze gap is `\blank{…}`. The old `.txt` format
  (`# ` fronts, tab-indented answers, `! ` notes, `% key:` directives, `{{…}}`
  clozes) is **removed**: `.txt` files no longer enumerate or parse. Every
  card and deck carries a minted identity token, written into the file the first
  time it is opened (a per-card `<!-- id: … -->`, a deck `id:` in frontmatter);
  a card's id **is** that token verbatim (`token`, `token-N` for cloze hole *N*,
  `token-r` for the reversed half), so editing a card's front, note, or answer
  no longer changes its id (only re-stamping does). On the wire an id stays a
  JSON string (it always was); its value is now the token, never a decimal
  number, so clients must treat it as opaque (`docs/API.md`). Consequences
  (pre-1.0, no migration): progress stores reset, since their old content-hash
  keys are unreachable under the new token ids; an `augment.json` cache
  regenerates, because a topology-carrying cache fails the stricter load and is
  rebuilt while a topology-free one loads with now-unreachable keys (harmless);
  the internal `% requires:` rewriter (`set_requires`) is gone; and a lone
  whole-answer cloze (`\blank{…}` with no surrounding text) now parses, where
  the
  old format errored. There is no bundled converter: existing decks must be
  regenerated or hand-converted before opening. When alix writes an id it now
  goes on its own line at the end of the card's block (after its last answer
  or note line, before the next card or end of file), and every frontmatter
  block alix emits carries a blank line before its closing `---`; the old
  inline id, below-the-front id, and blank-less closer all stay valid input.

- **A copied deck no longer silently shares one card's progress across two
  files.** When two decks in a folder claim the same identity token (a copied
  file, or a card copied with its `<!-- id: … -->` comment), the undecorated
  original keeps the progress and the copy is re-minted the next time it is
  opened (`deck.md` beats `deck (1).md` / `deck copy.md`); unrelated same-token
  files fall back to scan order. File-sync and backup copies
  (`*.sync-conflict-*`, `* (conflicted copy…)`, `*.bak`/`*.orig`/`*~`) are
  excluded from every deck scan, so they never list, stamp, or error.

- **Breaking: a multiple-choice pick now requires a cached AI augmentation;
  options are never sampled from other cards.** Distractors were previously
  topped up by sampling the rest of the session's answers, which produced junk
  options (unrelated ones that gave the answer away, or near-duplicates). A pick
  now renders only from a deck's cached distractors (`alix deck augment --target
  choices`); without them there is no pick. Run the augment to keep
  multiple-choice on a deck that relied on sampling.

- **Breaking: the Recognize depth is now pick-only.** A Recognize session
  schedules only *recognizable* cards (ones a cached pick can be built for); an
  un-augmented card is no longer served there as a plain flip, which had blurred
  Recognize into Recall. A deck with no recognizable card can't be drilled at
  Recognize at all, so the picker greys the depth out (even under cram) — run
  `alix deck augment --target choices` to enable it. The deck-list API gains
  `can_recognize` (per row; group rows aggregate their members) for the gate.

- **The web app names your configured AI backend instead of assuming
  Claude.** The tutor header and the "working…" progress lines during
  augment and the exam now show the `[ask] backend` you actually use, so a
  Gemini, Codex, or Copilot user no longer reads "Claude is working…"
  (`AskInfoDto` gained a `backend` field).

- The CLI `--help` text is modernized to the Markdown deck wording: a trace
  stub now
  declares `trace:` in its frontmatter (no `% trace:`), replacing the stale
  old-format references.

- **Breaking: the `alix deck augment --target` value `topology` is renamed to
  `order`** (matches the web app's "Order" card); pre-1.0, no alias. This is a
  user-facing rename only: the internal type/field names and the `/api/deck-
  topology` endpoint are unchanged.

## [0.5.0] - 2026-07-15

### Fixed

- **A Recognize card with no buildable multiple-choice question no longer
  strands the review.** A deck too small for distractors (or without cached
  AI ones) reported the choice mode with no options to show, leaving the
  card with no way forward; it now falls back to a plain reveal-and-grade,
  so the reported mode is honest for every client.

- **`alix doctor <dir>` now actually runs its workspace lints** (the
  missing-icon warning, the deadline-key check) for a directory target; a
  routing gap meant they never printed.

- The tutor's **Save note** (and the new **Make this a card**) now stay disabled
  until the tutor has actually answered, instead of looking active and silently
  doing nothing on an empty conversation.

- The formatting augmentation no longer strands already-clean cards as a
  permanent gap: a card the formatter checks and leaves as-is is now recorded as
  done, so coverage completes instead of a Generate that appears to do nothing.

- The exam overlay now hides its scrollbar, matching the augment and review
  surfaces, instead of showing one and reserving a gutter for it.

- Lenient exam grading no longer downgrades an incomplete-but-correct answer
  to partial: the grading criteria now say outright that covering only some
  key points still passes when what is said is right, reserving "partial" for
  an actual error (caught by the grader-calibration suite).

- **The trace walk screen now shares the session chrome.** It still rendered
  pre-re-skin chrome: no ☰ menu in the header, and a footer that packed
  Missed it/Partly/Got it/Ask/Leave into one centered row with a dead
  `0✓ 0◐ 0✗` per-checkpoint counter (that readout was deliberately removed
  from review's footer, but the walk kept its own copy). The walk now gets
  the ☰ menu (Ask Tutor only — Remove/Promote don't apply to a checkpoint),
  a zoned footer (Leave left, grade actions center, Ask tutor right, matching
  review), and the counter is gone.

- A keypoint click on an Explain-mode card that also carries a `% at:`
  citation could silently swap the whole answer region to the cited source
  excerpt instead of marking the point — the click bubbled into the answer
  region's own answer/source toggle. The keypoint `<li>` now stops that
  propagation.

- Opening the web app in the first moments after a server start could paint a
  blank page (the page booted before the server was ready to answer); the boot
  now retries briefly instead of giving up on the first failed fetch.

### Added

- **Multi-device roaming guards in the store.** Every save stamps which
  device wrote `progress.json` (the device name is a plaintext file in the
  data dir, rename it freely), and the library can report a recent
  *foreign* write plus any Syncthing conflict copies sitting next to a
  store. The mobile app surfaces both as banners; the web/CLI surfaces are
  a follow-up. The rule stays one device at a time; these make a slip
  visible instead of silent.

- The library exposes its version as `alix::VERSION` (the mobile About
  screen shows it next to the app's own).

- **Workspaces can carry a personal deadline.** Set `deadline = "YYYY-MM-DD"`
  and `deadline_ramp` in a workspace's `alix.local.toml` (CLI: `alix workspace
  deadline <dir> <date>`; also the API and the web picker's **Ready by…**
  action, key `d`), and scheduling bends toward it: intervals cap at the days
  left, target retention ramps up in the final stretch, and nothing schedules
  past the date, releasing back to normal once it passes. The picker shows a
  chip (date, days left, ready percent) on the workspace row and its drawer;
  `alix doctor` warns about a malformed deadline key.

- The site gains an Impressum, a privacy note, a contact address and a
  sponsor link; personal details are injected at deploy time, not stored in
  the repo.

- **A "What's new" page on the site**: an interactive timeline of releases
  and landed changes (dots with popovers, drawn from this changelog and the
  git history at build time) over the full text record, plus a short teaser
  on the landing page, so it can't go stale on its own the way a
  hand-maintained page would.

- The legal notice and privacy pages are now in English (headings kept as
  "Legal notice (Impressum)" and "Privacy (Datenschutz)" for recognizability).

- The landing page counts visits with GoatCounter, a cookie-less,
  privacy-friendly analytics service; the privacy page explains what it does
  and does not collect.

- **The review header shows a dim "N left" count**: how many cards the session
  still holds, updated after every card. It can honestly tick up when a card
  you missed cools back in for its retry. (The card pile already hinted at
  this but flattens at 3, so a long backlog and a nearly-done session looked
  the same.)

- **The adult theme gallery's Kids group now offers Sunrise, Ocean, and
  Berry** — the same three themes the kids app ships, re-derived as full adult
  palettes (every token the picker needs, contrast-checked for the adult UI's
  denser text), so a kid transitioning to the grown-up app can keep the look
  they learned to love.

- **Tutor: make this a card.** In a review exchange, "Make this a card" asks the
  tutor to distill the conversation into a draft front/back; you edit it, then
  Add
  lands it as a free-standing card on the current deck, drilled like any other
  and
  promotable to the deck file. Adult review only; a non-parseable draft errors
  rather than inventing a card.

- Your decks folder is self-contained: drop it in a cloud drive (Dropbox,
  iCloud,
  Syncthing) for roaming multi-device (one device at a time), no accounts.

- **The Augment screen redesign: one card per target, not a row.** Each of the
  six targets (choices, notes, questions, key points, format, topology) shows
  a plain description of what it does and a small neutral before/after
  preview next to its coverage count and action. You can also tick several
  targets and press "Generate selected" to run them as one
  batch: a rough estimate of how many generations that will take shows up
  front, then each ticked card tracks its own status, queued, generating,
  done, or failed, as the batch runs, and one target failing doesn't stop the
  rest.

- **The Augment screen now opens on a workspace (or folder).** The same six
  target cards run across all member decks at once: Generate fills a target's
  gaps in every member, Remove clears it everywhere, and an Order generated
  here is one workspace-wide pedagogical path that a workspace review session
  picks up. A workspace also gets an **Icon** card that draws (or redraws) the
  emblem shown on its picker row, steered by the card's guidance input.

- **A Select all button on the Augment screen** ticks every target that can
  run, so a full batch is two clicks.

- **Every augment card carries its own guidance input.** Instead of one shared
  guidance box in the footer, each target card has a compact steer field with a
  kind-specific example as its placeholder (choices: "use common
  misconceptions", notes: "add a mnemonic", ...), so you can see per target
  what a steer is good for, and a batch sends each ticked card's own guidance.

- **`alix doctor --grading`: is your model good enough to grade exams?** An
  opt-in spot-check (three real, costed calls) that runs six hand-labeled
  grading probes against the configured backend: wrong, empty, off-topic, and
  incomplete answers that must not pass, and correct answers that should. It
  reports the two directions with different weight, since a model that passes
  a wrong answer makes "mastered" overstate understanding, while one that
  misses a correct answer is only harsher than intended.

- **The review screen's up/down navigation is now rebindable.** The
  multiple-choice and key-point lists move with `k`/`j` by default (the arrow
  keys always work too); rebind them under `[keys.review]` as `up`/`down`, like
  any other review action.

- **An experimental native app now lives in `apps/mobile`**: a Flutter shell
  embedding the lean Rust core to review decks offline on Android (and as a
  Linux desktop window). It has its own release track (`mobile-vX.Y.Z` tags,
  a signed APK on GitHub Releases) and its own changelog
  (`apps/mobile/CHANGELOG.md`); it is not part of the crate's released
  binaries.

- **For library consumers: a `full` cargo feature** (on by default) now gates
  the AI backends and the web server. Depending on `alix` with
  `default-features = false` compiles just the lean core (decks, scheduling,
  sessions, store) with no behavior change for anyone using the defaults; this
  is the half the mobile app embeds.

### Removed

- The placeholder **"Fun" kids theme**, superseded by the three real kids
  themes above.

### Changed

- **A never-drilled deck now defaults to Recognize when it already has AI
  distractors.** Plain Learn used to always start a fresh deck at Recall; now
  it starts at Recognize if the deck's augment cache has cached choices for at
  least one card (a genuine multiple-choice pick is ready), else Recall as
  before. The stricter acquire-time bar already protected an unaugmented
  card from ever seeing a junk multiple-choice, so this only changes which
  depth a well-augmented deck opens at, never what it's allowed to ask.

- **Picker UX pass: quieter refresh, a footer Back chip, a clearer depth
  button.** The window-focus re-scan now repaints only when the catalog
  actually changed, so alt-tabbing back no longer visibly flickers; the header
  back arrow is replaced by a footer **Back** chip (`esc`); the depth split
  button now reads **Depth…** instead of a bare triangle; and refreshing
  (`r`, or the header button) also re-fetches workspace icon images, so a
  regenerated emblem shows without a reload.

- **Augment batches on the Claude backend now share one conversation**: the
  first target sends the cards once, each later target runs as a short
  follow-up that references them by index, cutting prompt cost and latency on
  multi-target (and workspace-wide) batches. Other backends and single-target
  runs keep their self-contained one-shot per call; a failed target starts a
  fresh conversation for the rest of the batch.

- **The acquire cooldown is configurable and defaults to 5 minutes** (was a
  fixed 1 minute): `[review] acquire_cooldown` (`"90s"`, `"10m"`, `"1h"`; a
  bare number is minutes, `"0"` disables it), also overridable per workspace
  in `alix.local.toml`. One knob paces both gaps it always governed: the
  settle before a new card's first graded quiz, and the floor before any
  just-seen card (a miss, a wrong pick) may return. With the longer default
  a short session can now end while a missed card is still cooling; it slots
  back in on its own (the summary keeps polling), or next session.

- **Breaking:** `POST /api/check` no longer reads the client-sent `ordered`
  flag; whether typed lines pair by position (`typeline`) or match in any
  order is derived server-side from the card's mode. Send `{lines}` only;
  an `ordered` field in the body is ignored.

- **The tutor's "Save note" is now "Make this a note"**, matching "Make this a
  card", and both distill actions are rebindable: **Breaking:** the
  `[keys.review]` key `save_note` is renamed `make_note` (still `ctrl-n`), and
  the new `make_card` (default `ctrl-d`) triggers "Make this a card" from the
  keyboard.

- **Leaving the tutor now asks first when the conversation is unsaved**, the
  same pause as leaving a session: the transcript survives on the current
  card, but moving on to the next one would drop it before it became a note
  or a card. Enter leaves, Esc stays.

- While the tutor is thinking, the panel shows the looping alix logo next to
  "Thinking…" (the header logo already looped; this one sits where you're
  looking), and the transcript no longer rebuilds on every poll tick.

- **The review tutor is now offered during a card's first encounter (acquire),
  once you reveal the answer.** It stays hidden during the blind attempt,
  matching the after-reveal rule the rest of review follows, so you can ask
  about
  a brand-new card (and make a card from it) without waiting for its first
  graded
  review.

- **Breaking:** the progress store now lives with your decks
  (`<decks_dir>/progress.json`) instead of the platform data dir
  (`~/.local/share/alix/progress.json`); bare `alix` and `alix <decks_dir>`
  share
  one store. Move an existing store once:
  `mv ~/.local/share/alix/progress.json ~/decks/progress.json`.

- **Breaking:** the `/api/augment/generate` request body now takes a
  `targets` list of `{target, with?}` entries (each with its own optional
  guidance) instead of a single `target`, and the augment poll response
  (`AugmentDto`) also reports `queued`, `done`, and `failed` targets for
  batch progress.

- The topology augmentation now defaults to a pedagogical (foundations-first)
  order when you give no guidance, named `pedagogical order` rather than `auto`;
  a guidance steer still overrides it.

- `alix generate` and its review pass now keep each card's answer to exactly
  what its front asks, moving extra context into the note instead of
  over-answering the question.

- `alix generate` and its review pass now turn a mapping of pairs into one
  cloze card (one line per pair, the recalled half blanked) instead of a
  "match each X to its Y" card that asks to recall the whole table at once.

## [0.4.0] - 2026-07-11

### Added
- **A kids web client** (touch-first, aimed at roughly age 10): a calm,
  consumption-focused frontend over the same engine, served at `/` when
  `[serve] audience = "kids"`. An adult builds and augments a box (workspace)
  of decks in the regular web app, then a kid opens it here: pick a box, pick
  a deck, pick a depth — **Tap the answer** (Recognize) or **Say it yourself**
  (Recall) — and review, with a mascot's short "why" on reveal and a kid-safe
  Ask Alix tutor. v1 is consumption only: augmenting a deck, the AI exam, and
  traces stay adult-only for now. Self-hosts the Baloo 2 font (SIL OFL, see
  `NOTICE`). No API or contract change — it's a second frontend over the same
  `/api/*` endpoints documented in `docs/API.md`.

- **`[serve] audience` config key** (`"adult"` default, or `"kids"`) — which
  frontend `/` serves, and which voice the tutor uses.

- **Ask tutor on Recognize.** The tutor button now appears on a Recognize
  (multiple-choice) card's feedback, the same as Recall and Reconstruct. It's
  most useful after a wrong pick ("why is the highlighted option right, not the
  one I picked?"). The key already worked there; this makes it visible and
  tappable.

- `/api/decks` rows now carry `selectable` — whether the row's `name` can be
  sent to
  `/api/select` (decks: yes; workspace/folder rows: no). Clients no longer have
  to infer
  it from `is_workspace`.

- On a first-seen (acquire) card, `h` (or a tap on the answer) hides / un-hides
  the revealed answer in place, so you can self-test the fresh encoding (conceal
  it, try to recall, show it to check) before "Seen" moves on. It only flips the
  answer's visibility: the note, the footer, and the layout stay put, nothing
  reflows. Shown as a small corner cue like the source⟷answer swap on a cited
  card, not a separate button. A first-encounter aid only: an ordinary review
  drills a card by failing it, which brings it back spaced.

- A multi-line front now renders as centred lines instead of one run-on line, so
  a dual-direction card's reverse side (its several alternatives, shown on the
  question side) reads clearly.

- An end-to-end smoke suite for the alix web clients — both adult and kids
  (`make e2e`, Playwright): a click must produce the expected request,
  response, and screen, with no uncaught page errors, covering session
  select/grade, the picker, and a multi-line answer rendering as separate
  lines rather than one joined string.

- **A live Codecov badge on the README**, backed by a real-server HTTP
  round-trip test suite (`tests/api.rs`) that drives `/api/*` over the wire
  rather than calling handlers in-process — the deterministic half of
  contract hardening. Line coverage crossed 90%; a handful of functions a
  deterministic test can't meaningfully drive (a live OS route lookup,
  print-only QR output, a two-call AI workspace build) are marked
  `#[cfg_attr(coverage_nightly, coverage(off))]`, each excluded one function
  at a time with a stated reason, so the number stays honest.

- **Web picker self-sufficiency: the ☰ menu gains Add deck… (generate from a
  URL, import .tsv/.txt, receive a wormhole code or .zip), Share… (wormhole
  code or .zip download), Reset… (typed-name confirm), Doctor, and Pair a
  device (QR)** — all additive `/api/*` endpoints, pinned in the contract
  suite and documented in `docs/API.md`.

- **`docs/API.md` — the web JSON API is now a written, tested contract.**
  Endpoints, DTO field tables with nullability, the flows (select→state→grade,
  walk, exam, augment, ask), auth, and the stability rules clients may rely on
  (unknown fields must be ignored; enum vocabularies are open sets unless
  marked closed). Every response shape is pinned by full-object snapshot tests
  (`mod contract`), which also emit `tests/contracts/*.json` — canonical
  examples and a codegen corpus for client models.

- **Cram is back — as a tick-box in the picker's Learn ▾ menu** (key `c`,
  rebindable as `[keys.picker] cram`), combining with any depth; plain Learn
  never crams. Its semantics got honest and due-aware: cram only changes
  which cards are queued — a card that was genuinely due grades exactly like
  a normal review (full credit, recorded, Reconstruct→Recall propagation
  included), while a pass on a not-yet-due card only re-anchors its due date,
  so grinding can't inflate intervals; misses always count. At Recognize,
  cram serves every card — the repeatable quiz a badged deck otherwise
  wouldn't offer. `/api/select` accordingly takes `cram` plus optional
  `max_new`/`limit` overrides, closing the thin-client pacing gap. A failed
  session start now also shows a brief notice instead of failing silently.

- **Scoped roots: `alix <dir>` serves that folder as a self-contained
  instance** — its own catalog plus its own `progress.json` and `recent.json`
  kept inside the folder, so several instances run side by side without
  sharing state (one per family member: `alix ~/decks-maria --lan --port
  7781`). A workspace folder opens the picker drilled into it, over its own
  store.

- **`alix doctor` — one health command.** Checks the config parses, the
  progress store is readable, the decks folder scans (broken decks point at
  `alix deck check`), and the backend CLI is installed — each problem with a
  one-line fix. `--backends` adds a real end-to-end probe of the configured
  AI backend (`--all-backends`: all four).

- **A scannable pairing QR in the `--lan` startup output**, alongside the
  pairing URL — which now shows the machine's actual IP instead of a
  placeholder. A phone or tablet pairs by pointing its camera at the
  terminal.

- **`[review] max_new` and `limit` config keys** for session pacing, with
  per-instance `--new`/`--limit` overrides on bare `alix` (precedence:
  flag > config > built-in 10 / no cap).

- **`alix share <path>` and `alix receive <code>` — send decks to someone
  over magic-wormhole** (shells out to the `wormhole` binary; install it
  separately). Share takes a deck, folder, or workspace and stages a copy
  with the personal state left home (progress, recent list, local pacing);
  receive lands a deck in the decks dir (or `--workspace <dir>`) and a
  folder under its own name, stripping any leaked personal files. The code
  mnemonic and transfer progress come straight from wormhole. No wormhole
  installed? `alix share <path> --zip [--output <path>]` writes the same
  staged copy as a `.zip` instead, and `alix receive <file.zip>` integrates
  one. The open picker re-scans its catalog when the browser tab regains
  focus, so a deck received (or generated) from the terminal shows up when
  you switch back — no manual refresh.

- **`alix workspace init <dir>`** scaffolds an empty workspace — an
  `alix.toml`, a personal `alix.local.toml`, and an `assets/` folder, no
  decks. Both TOML files are written fully commented, every key explained
  inline, so they document themselves. Grow the workspace with
  `alix generate … --workspace <dir>` or `alix deck import … --workspace
  <dir>`, which write their deck into the workspace.

- **`stats`, `list`, and `reset` take a deck, a folder, or a workspace.**
  A folder or workspace expands to its member decks against the store that
  serving uses; `reset` on a workspace clears card progress, virtual cards,
  and mastered flags together, under one blast-radius confirmation.

- **The web exam launch pre-flights the backend's ability to reach the
  deck's source**, failing at start instead of mid-exam.

### Fixed
- Group rows in `/api/decks` no longer report `reviewable` unconditionally: a
  workspace/folder
  row now aggregates its members, and a deck that fails to parse reports nothing
  reviewable.
  (The kids app's box line and the adult picker's dim states are honest now.)

- `docs/API.md` described `DeckItemDto.name` as a key you can always send to
  `/api/select`. Only deck rows are selectable: a workspace or folder row is
  a container and `/api/select` rejects it (400) — drill into its `members`.
  A group row's `reviewable_*` flags aggregate its members rather than
  inviting a select. (Found when the kids client believed the doc and shipped
  a button that did nothing.)

- `docs/API.md` documented `/api/walk/grade`'s `delta` keys as `"g"|"p"|"m"`;
  the server and web client have always used `"n"|"p"|"f"`. The doc now
  matches the wire (caught by the new HTTP round-trip suite).

- A wrong Recognize pick now shows which option was right before moving on
  (Continue grades it failed) — the silent instant-demote skipped the
  corrective moment.

- A just-finished card can no longer come straight back: its re-serve clock
  now floors at the card transition, so time spent on the feedback screen or
  the next card never eats the gap.

- The same-card floor now covers Recognize too: a failed pick used to
  resurface instantly (a deliberate exclusion at the time); with one card
  left, that meant an instant boomerang. It now re-queues but stays floored
  like every other depth.

- Multiple-choice options now reshuffle on each appearance of a card, instead
  of sitting in the same positions every time — a retry could otherwise be
  solved by position memory rather than actually recalling the answer.

- The picker's ⟳ now re-reads the config, so a changed `decks_dir` takes
  effect without a restart (scoped `alix <dir>` instances stay pinned to
  their folder).

- A sequence card (`% reveal: line`) at Recognize is now quizzed as one whole
  answer among the cached distractors, instead of a meaningless pick-one-step
  choice built from the card's own lines (falls back to the self-report chips
  when no distractors are cached).

- The acquire view's badge no longer names a check — a brand-new card shows
  just `NEW` (the attempt-first reveal is ungraded).

- The tutor's "couldn't find the source" reply, for a frozen card whose live
  source root is gone, now comes back immediately instead of round-tripping
  through the model to have it echo the same fixed sentence.

- `alix generate <dir>` (workspace build) no longer blocks on, or touches, a
  populated destination. The build always stages into a scratch dir first,
  then merges the new files in one by one: a name already present in the
  destination keeps your original untouched and reports the new version's
  location (in the kept-around staging dir) instead of failing the whole run
  or overwriting anything. `--force` overwrites collisions. A leftover staging
  dir from a previous conflicted build now asks for confirmation before it's
  wiped and rebuilt, and dot-prefixed folders are hidden from the picker's
  scan so a kept-around staging dir never shows up as a bogus workspace.

- A taken port now errors immediately with a `try --port` hint — the server
  binds before printing its URL, so a clash no longer shows a
  success-looking line first.

### Changed
- **Breaking: an ambiguous bare deck name is rejected instead of silently
  resolving.** The same file name occurring in two containers now fails
  with 400 from every name-taking endpoint instead of silently resolving to
  one of them; use the qualified `<workspace>/<file>` name.

- **Breaking (API): three contract shapes normalized before the freeze.**
  `WalkDto.verdict` sends `passed`/`partly`/`failed` machine tokens instead
  of English display labels; `POST /api/walk/leave` returns the picker
  `StateDto` like every other closer (was a bare 204); a trace exam's re-sit
  cooldown is an `ExamDto` in a new `cooldown` phase with `cooldown_ms` set
  (was an untagged `{cooldown_ms}` object).

- **Breaking: one `generate` verb for all AI authoring — `explore`, `trace`,
  `deck generate`, and `deck check` are removed.** `alix generate <source>`
  routes by the source: a URL/file becomes one deck; a directory is explored
  first and the plan's size decides (one item → a deck, more → a workspace,
  shown and confirmed before building; `--plan` previews; `--deck` forces a
  single deck; `--workspace <dir>` names the destination); `--trace` authors
  a trace over a source (`--trace --plan` = the suggestions menu); naming an
  existing `% trace:` stub builds its checkpoints in place. The terminal
  trace walk is gone — traces are walked in the web picker, and the old
  `--grade` flag becomes the `[trace] auto_grade` config key (opt-in AI
  grading per hop, now available in the browser walk too). `alix doctor
  <deck>` lints a single deck (was `deck check`); `import` moves under
  `deck` (`alix deck import`).

- **Breaking: the CLI collapses to `alix [dir]` plus task subcommands —
  every review starts from the picker.** Removed outright (pre-1.0, no
  aliases): `alix <deck>` direct-deck launch, the `review` and `workspace`
  subcommands (`alix <dir>` covers workspaces), `alix backend check` (use
  `alix doctor --backends`), the `--serve` flag (everything is served since
  the terminal UI was removed), and the per-session flags
  `--cram`/`--depth`/`--topology`/`--region`/`--order` — depth, topology,
  and region are picked in the web picker; order is the deck's `% order:`
  directive. Bare `alix` keeps only `--lan`, `--port`, `--token`,
  `--config`, `--new`, `--limit`.

- Redesigned the web UI (IBM Plex typography, borderless/hairline dark theme).

## [0.3.0] - 2026-07-07

### Added
- **Session depths: Recognize, Recall, Reconstruct — replacing the retired
  `% mode:` checks.** Every review now happens at one of three independent
  depths, chosen per session (`--depth`, or the web picker's split **Learn**
  button and its ▾ menu — on the keyboard, `v` opens it and `1`/`2`/`3` pick a
  depth, rebindable in `[keys.picker]`) instead of authored per card or set in
  config; plain
  Learn reuses the deck's own last-used depth (first use: Recall). **Recall** is
  the
  familiar reveal-and-self-grade flashcard. **Reconstruct** keeps its own FSRS
  schedule per card, independent of Recall — no cross-crediting, two separate
  practices — and has you type a short answer or a cloze gap, type each line
  in turn (`% reveal: line`), or explain a longer one. **Recognize** is
  unscheduled and boolean (no FSRS state at all): a multiple-choice pick where
  there's material to build one, the same attempt-then-reveal a first
  encounter gets otherwise. A card no longer climbs or descends between
  depths on its own.

- **A full Reconstruct pass credits a due Recall schedule — downward only,
  pass-only.** Getting a card fully right at Reconstruct (outside cram) now
  counts for its Recall schedule too: full credit if recall was due at that
  moment (recorded in the card's history, marked as propagated), only a
  pushed-out due date if it wasn't (memory untouched, nothing recorded).
  Partial and failed answers never propagate, and a card drilled only at
  Reconstruct never gains a recall schedule from this. Alongside it, any
  full pass at any depth — cram included — marks the card recognized if it
  wasn't yet.

- **Two quiet overrides give the learner the final say.** A typed
  Reconstruct check normalizes both sides (case, whitespace, trailing
  punctuation) and compares exactly, then shows the diff — but *you* grade it,
  so a typo you recognize as one can still be Got it (no edit-distance
  tolerance guessing at "close enough"). A correct Recognize pick can be
  quietly walked back with an **"I guessed"** link, which un-marks the card
  and re-queues it.

- **Per-deck badges for Recognize/Recall/Reconstruct**, shown in the picker.
  A deck earns a depth's badge once every card is currently solid at it
  (recognized; or at/past 21 days of FSRS stability) — solid while it still
  clears the bar, dotted once a card has lapsed below it (a badge keeps its
  earn date once won). Only the highest badged depth shows, and a deck that
  gains cards after being badged gets a small "new" chip. Informational only:
  badges never gate anything — passing the AI exam is still the only thing
  that unlocks a dependent deck.

- **`alix list`/`alix stats` report per depth.** `list` now shows each card's
  Recall and Reconstruct schedule state plus a ✓ once it's recognized;
  `stats` adds a per-depth due count.

- **`% reveal:` — the authored presentation axis.** How a card is *presented*
  is now its own directive (deck or card, default `flip`): `flip`, `cloze`
  (`{{spans}}`), or `line` — while how deeply it's *checked* is the session
  depth above, never authored into a shared deck. The web review UI shows a
  small badge naming the check (`flip` / `line` / `typing` / `explain`) so how
  you'll interact is clear up front. See the **Changed** note for the
  `% mode:`/`#?` break.

- **Remediation cards are now virtual cards in the store.** A failed source
  exam's remediation cards live in alix's store instead of being written into
  your deck file. They drill like normal cards and count toward a deck's *due*
  total (not its card count), dedupe on regeneration, archive when their FSRS
  interval reaches `retire_after`, and revive if the same gap fails again. See
  the **Changed** note below for the behavior break.

- **Promote a virtual card into its deck.** A review-time action appends a
  remediation card to the deck file and drops the virtual copy — "Promote to
  deck" in the web review menu (rebindable `[keys.review]` `promote`, default
  `ctrl-p`). Offered only while reviewing a virtual card. The promoted card
  keeps its review schedule; it doesn't restart.

- **Exam-fail remediation count, and a "remediation card" review label.** The
  post-remediation exam screen now reports how many remediation cards the
  failure created or revived. While drilling a still-virtual card,
  the review screen's existing mode badge reads "remediation card" in place of
  "new card" — it reverts once the card is promoted.

- **`[review]` config section — FSRS pacing.** `retention` (target recall
  probability, 0.70–0.99, default 0.9; higher = shorter intervals) and
  `retire_after` (a duration `"1y"` / `"6m"` / `"2w"` / `"30d"`, or `"never"` to
  disable retirement; default `"1y"`).

- **Per-workspace pacing via `alix.local.toml`.** A workspace can override the
  global `[review]` retention / retire_after in a personal `alix.local.toml`
  beside its `alix.toml` — kept separate from the shared manifest, so it never
  travels when you share the workspace.

- **`alix deck check` warns on a non-gating prerequisite** — when a sourced deck
  `% requires:` a source-less deck, that edge can't gate its exam; the lint
  names
  it and suggests adding a `% source:`.

- **Pairing token for `alix serve --lan`.** Serving to the network now
  auto-generates a token (printed at startup) and requires it on `/api/*`, so
  the
  LAN endpoint is no longer wide open. Pin your own with `--token` or
  `[serve] token`; the browser picks it up from the printed `…/?token=…` URL,
  and
  native clients send it as a bearer token. Opening the web UI without a valid
  token shows a prompt to paste it (then reloads) instead of a blank page.

- An `examples/gh-review-prep.rs` showing how to compose the library into an
  ephemeral, goal-scoped workspace for understanding a change you must read
  closely (a GitHub PR or issue) before acting on it. Read-only; a demonstration
  of composability, not a GitHub feature.

- **`[ask] backend` selector.** All AI calls now route through a pluggable
  backend. Set `backend` in `[ask]` to choose among `claude` (default),
  `gemini`,
  `codex`, or `copilot`. Auth is each CLI's own login — alix stores no API keys.

- **`alix backend check [--all]` health probe.** Sends a trivial tool-free
  request to the configured backend (or all four with `--all`) and reports
  whether each is installed, signed in, and responding. The only reliable way
  to confirm the whole path works end-to-end. Errors are the same actionable
  messages the rest of alix shows (rate limit, not signed in, not installed).

- **Gemini backend (`[ask] backend = "gemini"`).** alix's AI calls can now run
  through the Google Gemini CLI (`gemini -p`, headless). Tool access maps to
  Gemini's read-only tools via an `--allowed-tools` allowlist (the standard
  read-only file tools plus web fetch and search) — no write or shell tool is
  granted, and none is auto-approved. Trace building picks each backend's own
  strong model (Claude
  still defaults to `opus`; other backends inherit the CLI's default), so
  leaving
  `[trace] model` unset does the right thing per backend.

- **Codex backend (`[ask] backend = "codex"`).** alix's AI calls can now run
  through the OpenAI Codex CLI (`codex exec`, headless). Codex takes the prompt
  as a command-line argument rather than on stdin, and its access is governed by
  a sandbox rather than a tool allowlist: it runs `--sandbox read-only` with
  `--ask-for-approval never`, which permits reading local source but blocks
  writes, shell escalation, and the network — so a fetch/search grant can't be
  honoured under this backend (source reading still works).

- **Copilot backend (`[ask] backend = "copilot"`).** alix's AI calls can now
  run through the GitHub Copilot CLI, authenticated via `gh auth login`.

- **Backends degrade gracefully.** An AI feature now checks the selected
  backend's capabilities *before* doing any work and refuses cleanly when they
  don't match — e.g. an exam or `deck generate` over a URL `% source:` under a
  backend that can't fetch the web says so and names the fix (point the source
  at a local file, or switch `[ask] backend`), instead of crashing or
  fabricating a result. Trace `build`/`suggest` and `explore` gate the same
  way. A failed AI CLI now also leads with actionable guidance: a rate-limit or
  quota error suggests waiting or switching backend; an unauthenticated error
  suggests running the CLI's login once (the raw detail is still shown).

- **Pre-flight source-size guard.** Before `deck generate`, `trace --build`,
  `trace --suggest`, and `explore` read a large source, alix measures the
  estimated size and asks for confirmation. Pass `--yes` to skip the prompt in
  non-interactive scripts. `exam` instead truncates the source to 100 KB and
  prints a notice so the exam can still run unattended.

- **Web picker: a workspace's goal shows in its drill-in.** Opening a workspace
  now
  shows its goal (the one-line description) under the title eyebrow, the same
  goal the
  top-level list shows on the workspace row — so the context stays visible while
  you
  pick a member deck.

- **Web picker: a drawer indicator.** A quiet `▾` at the bottom-centre of a
  picker
  row marks a deck that has a focus drawer (a cached topology), so you can see
  at a
  glance which rows expand on focus instead of discovering it only after
  selecting.
  The marker lights to the accent colour on the focused row.

- **Draw input (web).** Answer a `flip`/`explain` card by drawing or
  handwriting on a canvas, then self-grade — either authored per card/deck with
  `% input: draw` (for answers that can't be typed, e.g. diagrams) or via a
  per-device "Draw answers" toggle in the review menu. Web-only; the drawing is
  ephemeral (never persisted or sent to the server).

### Changed
- **Breaking (store): per-depth schedules replace the single `fsrs` field.** A
  card's progress is now stored per depth (`recall`/`reconstruct`), plus a
  `recognized` flag, instead of one shared FSRS state. Pre-1.0, no migration:
  an existing store loads fine, but every card starts with empty schedules at
  every depth — a one-off rewrite for anyone who wants to seed it otherwise.

- **Breaking: `--max-typos` and the `fuzzy` check mode are gone.** A typed
  check now normalizes (case, whitespace, trailing punctuation) and compares
  exactly, then shows the diff and leaves the pass/fail call to you — no
  edit-distance tolerance guessing at "close enough" (it used to let "affect"
  pass for "effect" within tolerance).

- **Breaking (store):** dropped the legacy Leitner `stage`/`stage_entered_ms`
  fields now that FSRS is the sole scheduler; `stage_entered_ms` is renamed
  `acquired_ms`. Pre-FSRS cards lose their stage-derived interval carry-over.
  Pre-1.0 — no migration path. `alix stats` no longer prints a per-stage
  histogram and `alix list` shows the FSRS state instead of a Leitner stage.

- **Breaking: the terminal frontend is removed — alix is web-first.** Bare
  `alix` (or `alix <deck>`) now opens the local web app and prints its URL,
  instead of a `ratatui` TUI; `ratatui` and `crossterm` are dropped as
  dependencies (~129 transitive crates gone). The standalone `alix exam` and
  `alix browse` commands are removed — both are reached through the web
  picker instead (pick an `exam due` deck to sit its exam; press "Browse" on
  a deck to read through it). The `% frontend:` directive (`any`/`tui`/`web`)
  is removed — every card just renders in the web app. `alix reset` and deck
  dependency editing (the old `alix deps`/`alix require`) are now
  non-interactive: name a deck, or pass `--card <id>`/`--all` to `reset`;
  edit `% requires:` lines by hand. `alix trace`'s walk is unaffected — it
  still runs in the terminal (a plain stdin loop, never a TUI).

- **Breaking: `% mode:`, the `#?` cloze marker, and the `--mode` flag are
  removed** — replaced by `% reveal:` and the session depths above. A cloze card
  is now `% reveal: cloze` (was `#?`); a deck's presentation is
  `% reveal: flip|cloze|line` (was `% mode:`); and how deeply you drill is the
  session depth (`--depth` or the split Learn button), not a per-card mode or a
  CLI flag. **Cards once authored `% mode: typing`/`explain` review as
  reveal-and-self-grade in Recall sessions** — start a **Reconstruct** session
  to get the producing (typing/explain) checks. **Card ids are preserved**: the
  retired markers were never part of a
  card's identity hash, so progress carries over. Upgrade an existing deck with
  a
  one-off textual rewrite (`#?` → a `% reveal: cloze` line; `% mode:` → `%
  reveal:`
  where a reveal-method applies, dropping `typing`/`fuzzy`/`choice`/`explain`),
  or
  re-generate it — either way ids and history survive.

- **Breaking: a failed exam no longer appends remediation cards to your deck
  file.** Remediation cards are now created as virtual cards in alix's store, so
  the deck `.txt` stays byte-for-byte unchanged. Drilling, due counts, and the
  exam re-sit are otherwise the same; use the new **promote** action to move a
  remediation card into the deck if you want it there permanently.

- **A virtual (remediation) card's retirement is now fully derived**, matching a
  deck card: purely its FSRS interval vs. `retire_after`, no stored archive
  flag. Raising `retire_after` later un-retires a previously archived virtual
  card whose interval now sits below the new cap, the same as it would for a
  deck card.

- **Breaking: a review session scores each card once per appearance.** A missed
  card is no longer re-drilled immediately in the same sitting; it keeps its
  short spaced step and re-appears once that step has elapsed, interleaved
  behind
  other due cards (so every scored review is genuinely time-separated). When
  nothing is due right now the session ends — a card still cooling is picked up
  the next session, or re-enters on its own if you keep the window open. Fixes
  cards graduating too early from same-session re-drills.

- **Breaking: a card graduates only after two spaced correct recalls.** A single
  Good after a miss no longer promotes a card to the long-term review phase
  faster
  than two clean passes would; two full Goods graduate it, a miss resets that
  progress, and a *partly* is neutral. (A lapsed card still re-graduates on one
  Good.)

- **A just-seen card starts drilling in the same session.** Acquiring a new card
  (the ungraded "Seen" first exposure) now settles for ~1 minute (was ~5) and
  the
  card stays in the sitting, so its first graded quiz comes back interleaved a
  minute later instead of waiting for a new session.

- **Breaking: FSRS is now the only scheduler.** alix schedules with FSRS-5 (via
  the `rs-fsrs` crate) for every review; the Leitner and SM-2 schedulers are
  gone, along with the `% scheduler:` directive and the `--scheduler` flag that
  chose between them. Grades map to FSRS ratings (missed it / partly / got it →
  Again / Hard / Good) and the next interval comes from FSRS, not a fixed stage
  ladder. The old per-card `stage` is kept only as a seed for a card's first
  FSRS
  review, so existing progress isn't reset. No compat shim, pre-1.0.

- **Breaking: `% unlock-stage:` removed** (the directive, the `--unlock-stage`
  flag, and the `[defaults] unlock-stage` key). A deck's exam is now gated on
  **graduation**: it turns *exam due* once every card has reached FSRS's review
  phase (past the initial learning steps), rather than at a configurable stage
  bar.

- **Retirement is now interval-based.** A card retires (rests until `alix
  reset`)
  once its FSRS interval reaches `retire_after` (default 1 year, configurable,
  `never` to disable) — previously it retired at the top Leitner stage.

- **`--cram` refreshes without rewarding.** A correct answer under `--cram` now
  re-anchors the card's due date by its current interval — no FSRS update, no
  reward — so cramming keeps cards fresh without inflating their schedule; a
  cram
  miss still lapses normally. Previously `--cram` fully rescheduled every
  answer.

- **`alix serve --lan` now requires the pairing token** on `/api/*`
  (auto-generated
  unless you set one). The HTML shell, theme assets, and images stay open — only
  the JSON API is guarded; localhost serving is unchanged (open).

- **Breaking: `alix trace --serve` removed.** Trace walking in the browser now
  goes through `alix serve`'s deck picker (pick the trace) — the standalone
  single-trace web server is gone, so there's now exactly one web server. `alix
  trace <deck>` still walks in the terminal.

- **The tutor is now backend-agnostic ("Ask Tutor" / "Tutor").** The in-session
  tutor was labelled "Ask Claude" in the UI and docs. It works with every
  supported backend (Claude, Gemini, Codex, Copilot), so it is now called
  "Tutor" throughout — in the ☰-menu button, the hint text, the README, and
  the book. The `[ask]` config section name is unchanged (it was already
  neutral).

- **Breaking — `alix check` is now `alix deck check`.**  Deck validation moved
  under the `deck` noun-group for consistency with `alix deck generate`/`alix
  deck augment`. The command is identical; only the path changed: `alix check
  <deck>` → `alix deck check <deck>`. No compat shim, pre-1.0.

- **Multi-turn tutoring works on every backend.** Claude keeps a running
  conversation with its session flags (`--session-id`/`--resume`); other CLIs
  don't have those, so alix drops them for a backend without a session
  mechanism.
  To restore cross-turn memory there, the tutor now re-inlines the accumulated
  Q&A transcript into each prompt — a follow-up on a non-Claude backend carries
  the prior questions and answers, so the tutor no longer forgets what you just
  asked. Claude's efficient `--resume` path is unchanged.

- **Breaking — config keybindings are namespaced under `[keys]`.** Every key
  table
  is now a `[keys.*]` subtable: `[keys]` → `[keys.review]`, `[picker]` →
  `[keys.picker]`, and `[browse]` → `[keys.browse]`. This groups all bindings in
  one
  place and disambiguates the shared `remove`/`quit` action names per surface.
  Update
  your `~/.config/alix/config.toml` — the old top-level `[picker]` / `[browse]`
  and a
  bare `[keys]` section now error (no compat shim, pre-1.0). `alix config
  --init`
  writes the new layout.

- **Review cards settle a short answer below the midline.** The answer region
  now
  grows to fill the space between the question and the note and centers its
  content
  when it fits — so a short answer sits just below the card's middle instead of
  clustering under the question, and the lower half no longer reads as empty.
  Long
  answers and cited excerpts still top-align and scroll (using the whole card),
  and
  the question never shifts when the answer is revealed. Applies in browse too.

- **Web picker: cleaner dependency-tree lines.** The workspace drill-in's tree
  connectors (`├─` / `└─` / `│`) are now drawn as subtle dotted CSS guides in
  the row
  border colour — aligned under each parent's label and stopping at each row's
  border
  rather than crossing the gaps between rows — instead of single-line
  box-drawing
  glyphs that broke into disconnected segments on the tall rows.

- **Multi-line review answers left-align by default.** An answer with more than
  one
  line (a list, or several sentences) now renders as a left-aligned block,
  centered
  as a whole, instead of each line being independently centered (which read as
  ragged
  — especially for lists). Single-line answers stay centered, and reshaped-list
  bullets are unchanged.

- **The web UI header shows an animated `alix` wordmark.** The lightning-bolt
  mark in
  the review/picker and trace-walk headers is now a self-contained `<alix-logo>`
  web
  component — a flat orange "mitosis" wordmark that plays a one-time reveal on
  load
  (and on reload / `r`) and loops as a calm loading indicator while a
  Claude/server
  call is in flight. The shared header chrome — the `<head>` boilerplate and the
  brand mark — is now single-sourced (`_head.html` / `_brand.html`, filled in by
  the
  server) so all pages stay consistent.

- **Trace walk is now an in-page mode of the web review UI.** Picking a trace
  from
  the deck-selection screen no longer navigates to a separate `/walk` page — the
  walk
  runs inside `review.html` with no page reload, and trace cards match fact-card
  sizing and layout.

### Fixed
- **The web app can no longer be served stale from the browser cache.** alix
  sent no cache headers, so after an upgrade the browser could keep showing
  the previous version's page on the same address. The app shell and its
  assets now demand revalidation (`no-cache`) and live JSON state is never
  cached (`no-store`).

- **Browse left-aligns multi-line answers like review.** The read-only browser
  decided the left-aligned-block layout from the reshaped-list flag alone, so an
  unaugmented multi-line answer rendered centered (ragged, each line on its own
  axis)
  instead of as a left-aligned block. It now uses the same rule as review — any
  multi-line answer is a left-aligned block centered as a whole; only reshaped
  lists
  get bullets.

- **Web: Backspace leaves the augment view.** The augment screen accepted only
  `Esc`
  to return to the picker, while browse and the picker also honour `Backspace` —
  so
  `Backspace` felt inconsistent across views. It now leaves the augment view
  too, while
  the guidance box still edits its own text with `Backspace`.

- **Web picker: the header buttons are legible on light themes.** The ☰ menu and
  the
  ← / ⟳ nav buttons used the muted `--dim` colour, too low-contrast on some
  light
  themes (e.g. Solarized Light); they now use the main text colour, so they read
  on
  every theme.

- **Web picker: clicking empty space keeps keyboard focus.** A click anywhere in
  the
  picker area that isn't a row or control — including the margins around the
  centered
  list, not just inside it — no longer drops focus to `<body>` (where the
  row-nav keys
  go dead); it re-homes to the current (or first) row so arrow-key navigation
  stays live.

- **`alix explore --build` freezes cited excerpts more reliably.** When a
  generated
  `% at:` locator dropped (or added) a leading subdirectory — e.g. `chapter.md`
  when the file is at `src/chapter.md` — freezing couldn't find it and skipped
  it
  (`cited file not found, not frozen`), leaving a checkpoint without its source.
  Resolution now falls back to a basename search under the source root to
  recover
  the excerpt, and the fill prompt pins every locator to one consistent root so
  the
  mix is less likely to arise.

- **Workspace icons draw fast, without timing out.** The `explore --build` icon
  prompt now caps the emblem at a few compact primitive shapes instead of
  letting
  the model emit long `<path>` coordinate data — the token-heavy part that made
  the
  draw slow enough to time out (`could not draw a workspace icon: 'claude' timed
  out
  after 120s`). The draw also retries once. (Supplying `--icon`, or dropping a
  conventional `assets/icon.*`, still skips generation entirely.)

## [0.2.0] - 2026-06-30

### Added
- **Web picker: browser-style back + refresh buttons in the header**, for people
  who reach for the mouse/touch over keybindings. The **←** button goes back a
  view (disabled at the top level; the keyboard equivalent is `Esc`/`Backspace`,
  since the `←` *key* steps the focus drawer's regions) and `⟳` re-scans the
  deck
  list (also bound to the new `r` key). Refresh moved out of the burger menu,
  and
  the drill-in's footer "Back" chip is gone — the header **←** replaces it.

- `alix deck augment --target format` — a non-destructive pass that reshapes a
  badly-shaped card (e.g. a list crammed into one prose answer) into clean
  display lines, a tidier front/note, and a suggested answer mode, applied at
  review without touching the deck file or card identity. Also available from
  the
  web Augment screen. The reshaped output drops noisy inline backticks and puts
  a
  code snippet in a fenced block, rendered as a monospace code box on the card.

- **Augment decks from the web picker — no CLI needed.** Press **`a`** on a deck
  (or its new **Augment** button) to open a screen of what its augmentation
  cache
  holds: one row per target (choices, notes, questions, key points) with a
  coverage bar, plus its topologies. **Generate** fills only the cards a target
  is
  still missing — a costed background call, with a live spinner — **Remove**
  clears
  one target, and the topology row adds or drops named topologies. A shared
  guidance box feeds the `--with` steer. It writes the same `augment.json` the
  CLI
  does, so review reads it unchanged. Decks only; workspaces don't show it. (The
  terminal surface comes later — the library and server logic are shared.)

- **New cards are introduced as an *attempt*, not a cold quiz (acquire).** A
  never-seen card no longer drops you into a quiz you can't pass — its first
  encounter is a low-stakes try, then the answer, then one key ("Seen") files it
  on
  the ladder at stage 1, *ungraded*, with its first real quiz a later session.
  By
  default it's **recall** (the front shows first — try, then reveal); for a deck
  augmented with AI distractors (`--target choices`), an **atomic** card instead
  greets you as a **multiple-choice** question (pick one, see which was right).
  A
  guess never promotes or punishes — stage 1 either way. Start another session
  to
  drill what you've met (the per-session `--new` cap is unchanged — 10 per
  session).
  Terminal and web. The **acquire** step of the acquire → explain → maintain
  card
  lifecycle (the explain step shipped below).

- **Explain-mode key points — a checklist that derives the grade.** A new
  augmentation, `alix deck augment <deck> --target keypoints`, has Claude break
  each card's answer into the few load-bearing claims a reconstruction must hit
  (cached beside your progress, like distractors/notes). In **explain** mode the
  reveal then becomes a **checklist**: you tick the points you covered and the
  grade is *derived* — all → passed, some → partly, none → failed — turning the
  self-grade from a vibe into a per-claim check (TUI and web). An *atomic*
  answer
  (a single fact/term/date) is left without key points and keeps its plain
  reveal,
  the same way choice mode skips cards with no usable distractor. Tune the
  maximum
  with `[ai] keypoint_count` (default 5). First step toward an acquire → explain
  →
  maintain card lifecycle.

- **Web picker header.** The deck filter moved into the header — a compact box
  centered on the list — and a **burger menu (☰)** there holds **keyboard
  shortcuts**, **refresh decks**, **about** (the version, via a new
  `/api/version`
  endpoint), and **Theme…**. The **Mastered** jump moved to the header too.

- **Workspace icons in the web picker.** A workspace can show a small emblem
  next
  to it in the picker for quick recognition. Generated as an abstract SVG by
  `alix explore --into <dir> --build` (grounded in the workspace's topic), or
  supplied yourself with `--icon <file>` or an `icon = "assets/<file>"` key in
  `alix.toml` (else a conventional `assets/icon.*`). SVGs are tinted to the
  active
  theme; rasters show as-is.

- **Topology-ordered review (experimental).** `alix deck augment <deck> --target
  topology` derives a graph of how a deck's cards relate — labeled edges, a
  suggested walk, and coarse named **regions** — cached beside your progress (a
  deck can hold several, one per `--with` principle, keyed by it). `alix review
  <deck> --topology <name>` then serves the **due** cards in that walk's order
  instead of at random — SRS still decides *which* cards are due, the topology
  only reorders them — and review shows a thin **region breadcrumb** ("where am
  I", current emphasized) so the sequence reads as a path, not a shuffle. A
  single cached topology is picked automatically. Terminal and web; the edge
  labels (which would reveal answers) stay under the hood. The breadcrumb
  doubles as a **strength heatmap** — a per-card bar under each region, red
  (weak) → green (learned) — so a region greens up as you master it.
  `alix review <deck> --region <name>` **drills one region** (SRS still picks
  what's due within it). In the **web picker**, selecting a deck that has a
  topology opens an inline **focus drawer** (sliding open/closed): pick which
  topology orders the session and pick a region to scope the launch — by click
  or
  with **← / →** — with the selection's **due/new count** shown at the right
  end,
  all before the session starts (the in-card breadcrumb stays read-only).

- **The ask-Claude tutor grounds a frozen card in its live source.** For a card
  in a frozen workspace (`alix explore --into --build`), the tutor now reads the
  **original crate** for context — explaining how the cited code fits the
  surrounding source — with the **frozen snapshot excerpt as the anchor** (what
  the learner sees stays the ground truth, so the tutor never reasons about a
  drifted copy). It no longer cites opaque asset names (`01.rs`). The live
  source
  is found via a new `% origin:` directive (below); if it's gone, the tutor
  replies *"I couldn't find the source material of this card to provide a
  grounded
  answer."* so you can update or drop the card. The **trace-walk tutor**, which
  had no grounding at all, gets the same treatment. Gated by the existing
  `[ask] source_access` opt-in.

- **`% origin:` — the live source root a frozen deck's snapshots came from.**
  Written into a workspace's `alix.toml [defaults]` at build time and cascading
  **workspace → deck → card** like every other directive (a card may override it
  for a cross-repo source), it lets the tutor and drift detection find the real
  crate even though `% source:` points at the opaque `assets/`.

- **`alix check` flags drifted frozen cards.** When a frozen card's snapshot no
  longer appears in its live source — the lines changed, or the file is gone —
  it
  warns (`card at line N — frozen excerpt no longer found in the source`), so
  you
  can refresh or remove that card. A snippet that merely *moved* within the file
  is not flagged.

- **Ask Claude during a trace walk.** The web walk now has an **Ask** button on
  each reveal (and the `?` key) — the same tutor a card review offers, scoped to
  the current checkpoint (its question, key points and the live source excerpt).
  Send questions, **Save note** to append a `!` line to that checkpoint, Esc to
  close. The ask machinery is now a shared component used by both the review and
  the walk, so one CLI conversation spans the session. Hosted walks only (the
  picker → walk flow); the standalone `alix trace --serve` is unaffected.

- **A "⌵ N more" marker when a source excerpt overflows the card.** A reveal
  whose excerpt is taller than the card shows a small `⌵ N more lines` pill at
  the
  cut edge (counting the hidden lines), in both the trace walk and a fact card's
  `% at:` citation — and it appears immediately on an overflowing excerpt, not
  only after the first scroll. The subtle edge-fade stays underneath it.

- **A trace's exam is its compression — AI-graded.** A trace's `% trace:` is a
  question ("how X becomes Y"); its **exam** is to answer it — retrace the whole
  path in a sentence or two from memory — and Claude grades that *holistically*
  against the path's checkpoints (no question generation, no source read: the
  checkpoints already paraphrase the source). **Passing masters the trace**
  (unlocking its dependents), exactly like a fact deck. Reached three ways:
  `alix exam <trace>` (which no longer refuses a trace), the **capstone**
  offered
  at the end of a walk (`Take the exam?`), or the picker's **"Take exam"**
  button
  (terminal and web) — and, like a fact deck, you can sit it **early to test
  out**, gated only by `% requires:`. A **failed** trace exam is **re-walked**
  (not remediated into cards — a trace is a path, not a card pile; its weak
  checkpoints already resurface through SRS), and after a fail it **cools down**
  before a re-sit so the graded feedback can't be pasted straight back into the
  one fixed question — `[exam] retry_cooldown_secs` (default 3600; `0` disables
  it). Built on the existing exam engine (`Sitting::start_trace` +
  `grade_compression`), so the TUI `ExamApp` and the web exam overlay drive it
  unchanged.

- **Browse a deck straight from the web picker.** A deck row's primary action is
  now **Review** (Enter), with a new **Browse** button (the go-right key, `l`/→)
  that opens a read-only walk through its cards — the review server hosts the
  browse page at `/browse`, so you no longer need a separate `alix browse`
  server. A workspace/folder still opens (drills in) on `l`/→; leaving a browse
  returns to the picker (and re-opens the launching workspace). Browse-from-the-
  picker is view-only (card removal stays a feature of `alix browse --serve`).

- **Web UI theme gallery — alix's own themes plus popular editor/slide
  palettes.**
  The web frontend (`--serve`) ships a gallery of colour themes: the alix
  **Dark**/**Light** originals and a playful **Kid** theme, plus crowd-favourite
  editor palettes — GitHub, Dracula, Nord, Solarized, Gruvbox, Catppuccin, Tokyo
  Night, Monokai, One Dark, Ayu, Rosé Pine, Everforest (light + dark where they
  have both). Pick one from the **Theme…** popover (the ⋮ menu, or a bar button
  on
  the trace walk): a grid grouped Light/Dark that **previews on a small sample
  card
  as you hover** (the app re-themes only when you click one) and remembers your
  choice per browser. The palette lives in a shared,
  server-served `theme.css` so every screen themes together; the default stays
  the
  original dark, so nothing changes unless you choose.

- **`alix deck augment` — deliberate AI deck augmentation.** A new command that
  enriches an existing deck with Claude and **caches the result** beside your
  progress (`augment.json`, keyed by card id); review reads the cache, so study
  stays instant and fully offline (Claude is never called mid-session). Three
  targets: `--target choices` writes plausible multiple-choice distractors (used
  automatically in choice mode, with the offline sampler as fallback — so choice
  now works even on a deck too thin to sample from); `--target notes` writes a
  short trivia/mnemonic note per card, shown *alongside* the card's own deck
  note
  on reveal (the deck file is never modified); and `--target questions` writes a
  pool of reworded phrasings of each question (same answer), a fresh one of
  which
  review rotates in each time a card comes up so it can't be passed by
  recognizing one fixed wording (plain, non-cloze cards). `--with "<guidance>"`
  steers how. Tuned under
  `[ai]` (`model`, `distractor_count`, `variant_count`, `timeout_secs`).

- **`alix check` rejects a cloze whose entire answer is one hole.** A `#?` card
  whose only hole spans the whole answer (e.g. `` `{{IdentStr}}` ``, with
  nothing
  but formatting around it) is a plain front→back card in disguise — blanking
  the
  lone hole leaves no surrounding text to recall it from. `check` now flags it
  (`cloze answer is one hole with no surrounding text … use a plain '#' card`),
  the sibling of the existing "cloze with no holes" error. Answers with literal
  context around the hole, or with two or more holes (each hole's siblings show
  as `[…]`), are unaffected.

### Changed
- **Web picker: the primary action is Learn, bound to Enter.** The focused row's
  primary action — **Learn** a deck (review or walk), Open a workspace, or Take
  exam — is bound to **Enter**, replacing the old Review/Walk split. `l`/`→` no
  longer launch a deck (they step the focus drawer's regions and enter a
  workspace). The intro prose and the "select decks" label are gone, and the
  list
  fills the space.

- **Browse is now an in-page mode of the web app — no separate `/browse` page.**
  Hitting **Browse** in the web picker (or `alix browse <deck> --serve`) opens a
  read-only overlay right in the main app — step through every card with
  Prev/Next/Leave, seeing the reshaped answers, notes, and images — instead of
  navigating to a separate page with its own older picker. The standalone
  `browse.html` page and the `/browse` route are gone; terminal `alix browse` is
  unchanged. **Breaking:** the web browse is read-only (card removal stays a
  terminal `alix browse` feature).

- **Reshaped list answers show as a left-aligned bullet list.** When the
  `format`
  augment turns a crammed prose answer into a multi-item list, the web review
  and
  browse views render each item with a `•`, **left-aligned** (the list block is
  centered as a whole). Single-line tidies and a card's own authored back lines
  (a
  poem, typing answers) are left as-is.

- **Bigger cards in the web review and browse views.** The card was capped small
  (≤820/720px wide), so it sat in a sea of empty space on a normal screen at
  100%
  zoom and long questions/answers wrapped early. It now caps at ~1200px wide
  (94vw)
  and ~780px tall, filling far more of the viewport.

- **Web picker: `←`/`→` (and `h`/`l`) now step the focus drawer's regions, and
  going back is `Esc`/`Backspace` only.** The drawer needs left/right to move
  between regions, so those keys no longer double as "back out"; with no drawer
  open, `→` still enters a workspace / launches a deck and `←` is inert.

- Browse now shows the same display augmentations as review — the `format`
  reshape and `notes` trivia — so the two views render a card the same way
  instead of browse falling back to the raw deck.

- `alix deck generate` now shapes cards better: it splits enumerations into
  one-idea cards (or uses `% mode: line` for ordered lists) and structures
  answers and notes instead of producing prose blobs — the same shaping now
  applies to `alix explore --build` decks.

- **Breaking:** card identity is now whitespace-insensitive — an answer's id no
  longer depends on line breaks, indentation, or repeated spaces (only its
  words). Cards whose answers span multiple lines or use irregular spacing get a
  new id once and reset their review progress.

- **Leitner stage 1 now has a ~5-minute relearn/settle cooldown** (was 0). A
  newly
  acquired or freshly failed card becomes due ~5 minutes out for the *next*
  session, so starting another session right away no longer re-serves a card you
  just saw or just missed. In-session drilling is unchanged — a failed card
  still
  comes back the same run (the queue is served by position, not by due time).

- **Web picker keys.** Clicking a deck now **selects** it (opening its focus
  drawer when it has a topology) rather than launching outright — **Review** or
  Enter launches. **Browse** moved to **`b`**, freeing **← / →**: they step the
  focus drawer's region selection when one is open, and otherwise enter / leave
  a
  workspace. Up / down still move between decks. (The drawer is new this
  release,
  so only the Browse-key and click-to-select changes affect existing muscle
  memory.)

- **`alix deck augment` says what it's doing.** It now prints which augmentation
  it's generating, for which deck, and with which model before the (foreground,
  possibly slow) Claude call, instead of hanging silently until the result.

- **Breaking — one deck per session.** `alix review` and `alix browse` now take
  exactly one deck *file*: merging several loose decks into a combined session
  is
  gone, and a whole workspace is no longer reviewed at once. Workspaces stay an
  organizing layer — review their members one at a time (the picker drills in;
  `alix workspace <dir>` opens that picker), and a member still inherits the
  workspace's directives and store. `stats`/`list`/`reset` still take multiple
  decks (they're per-deck operations, not a merged session).

- **Breaking — review grades are now `failed` / `partly` / `passed`, replacing
  `again` / `good` / `easy`** (shown in the UI as **Missed it / Partly / Got
  it** —
  an honest self-report of understanding, not a pass/fail verdict; the real
  pass/fail is the AI exam). Fact-deck review and the trace walk now share one
  three-outcome grade: **failed** resets the card to stage 1, **partly** drops
  it
  *one* stage (a soft miss — it returns sooner but you keep most of your
  progress), and **passed** advances one stage. The old `easy` (+2 stage jump)
  is
  gone, and `partly` is a genuinely new middle — previously the trace walk's
  "partial" scheduled identically to a miss (full reset); now it is a distinct,
  gentler outcome on both surfaces. A `partly` does not advance the streak (it
  can't retire a card). **The `[keys]` config keys renamed** — `again`/`good`/
  `easy` → `failed`/`partly`/`passed` (defaults `1`/`f`, `2`/`p`, `3`/`n`); an
  existing config with the old keys is rejected with an error naming the valid
  keys (`alix config --init` shows the new template). Pre-1.0, no shim. Progress
  files are unaffected — grades were never stored by name.

- **Breaking — the freeze format records provenance on the `% at:` line, not a
  note.** Freezing a workspace now writes `% origin:` (the live crate root) and
  appends each card's original location to its locator
  (`% at: 29.rs from src/caching.rs:46-66`), instead of smuggling it into a
  hidden
  `! from …` note that the display then stripped back out. Notes are the
  learner's again. **Existing frozen workspaces keep working for review and the
  exam, but the tutor can't ground them until re-frozen** (re-run
  `alix explore … --build`). Pre-1.0, so no compatibility shim. Card identities
  are unaffected (`% at:`/`% origin:`/notes are not hashed).

- **The review header no longer shows the stage ladder.** The always-on
  `new|s1|s2|…` stage histogram is gone from the review header (TUI and web) —
  it
  was noise; the per-stage breakdown stays in the end-of-session summary.

- **Returning to the picker keeps your place.** After a review/browse/walk/exam,
  the deck picker re-lands the cursor on the deck you just launched (rather than
  jumping to the top), so you can step straight to the next — often dependent —
  deck. Both the terminal picker and the browser picker (the top list and a
  workspace drill-in).

- **The Mastered window shows when a deck was mastered and how much is left to
  drill.** A mastered deck's badge now reads e.g. `mastered 🎉 · 3w ago · 8 to
  drill` — the time since it passed (the `deck_mastered` timestamp was already
  stored) and how many of its cards aren't yet retired (so a deck you *tested
  out* of without drilling shows the work remaining). Both TUI and web.

- **Web picker draws the dependency tree like the TUI.** A workspace's members
  now show `├─`/`└─`/`│` branch lines (muted) instead of plain indentation, and
  the 🕒 "nothing due" glyph moved from the start of the row to the end (with the
  status), so the left gutter is just tree + title. (The server already computed
  the prefix for `depth`; it's now sent to the browser.)

- **`alix explore` generates short, title-cased deck/trace titles.** The plan
  prompt asks for a terse title, but the model ignored it and appended the
  deck's
  contents after a colon — so the title is now **condensed deterministically in
  code** rather than left to the prompt: the enumeration is cut (at the first
  `:`/`;`/dash, or by a word cap when there's no separator), and the result is
  title-cased with code spans (`` `grpc` ``, `snake_case`, `CamelCase`,
  `ACRONYM`s) left intact. Workspace decks read as `The Crate Surface`, not `the
  crate surface: three-part Store/Execute/Inspect model, the three feature flags
  …`, and stop truncating in the picker. The condensed title also drives the
  file
  name, so slugs no longer trail a stray word from the cut enumeration.

- **Web trace walk: the leave button reads "Leave" and confirms an unfinished
  walk.** The hosted walk's return chip was "Decks"; it's now "Leave" (matching
  a
  fact-deck session), and leaving before the last checkpoint shows a "Leave the
  walk before finishing the path?" prompt (Enter leaves, Esc stays) — the same
  guard as review and exam. A finished walk still leaves immediately.

- **Web exam: leaving mid-answer asks to confirm.** Pressing Esc (or Quit) while
  answering now shows a "Quit the exam? Your answers won't be graded" prompt —
  Enter abandons it, Esc keeps going — so a stray Esc no longer throws away an
  in-progress exam, matching the review-session leave guard. (Other phases close
  immediately; the typed answer is preserved if you keep going.)

- **Reviewing a deck no longer pulls in its prerequisites' cards.** A review (in
  the TUI/CLI) now holds exactly the deck(s) you picked — `% requires:` decks
  are
  not auto-added "foundations-first" — matching what the web already did.
  Dependencies are about *order and gating* (the picker tree + the exam gate),
  not what a session contains. (Removed the `resolve_deck_order`/`dep_ranks`
  machinery; book + README updated.)

- **Breaking — a trace masters by passing its exam, not by finishing the walk.**
  Walking a trace is now the *drill*: completing the walk no longer masters it
  (the earlier "mastered once every checkpoint retires" behavior is gone). A
  fully-walked trace becomes **exam due**; passing the new trace exam — the
  compression (see Added) — is what masters it and unlocks its dependents, just
  like a fact deck. The ungraded walk-end "compress" step is removed (and its
  `/api/walk/compress` endpoint), and the progress store bumps to **v2** (an
  older alix now cleanly refuses a v2 store with an "upgrade alix" message
  rather
  than mis-reading the new deck-progress shape).

- **`% requires:` now gates the exam, not drilling.** You can review/drill any
  deck at any time, in any order — a prerequisite-locked deck is no longer
  blocked in the picker (it stays bright and startable; the lock is named
  explicitly when it's focused — the TUI footer says "🔒 Exam locked", the web
  shows its "Take exam" button disabled with a 🔒 — rather than a per-row lock
  glyph that read as "the deck is locked"). The dependency order applies to
  **exams**: to sit a sourced
  deck's exam you must have passed each *sourced* prerequisite's exam. A
  **source-less** prerequisite has no exam, so it never gates — its edge is
  informational in the dependency tree, seen *through* to the nearest sourced
  ancestor. (`is_locked` counts only sourced prereqs; both pickers and the
  exam-due review shortcut respect the new gate.)

- **`alix deck` is now a command group: `alix deck generate` + `alix deck
  augment`.** **Breaking:** `alix deck <source>` is now `alix deck generate
  <source>`.

- **Choice-mode offline distractors are shape-aware.** Number-like answers now
  only compete with the same shape (a 4-digit year vs other years, not a `1,5`
  ratio or a 2-digit count), so an obviously-wrong option no longer slips in.

- **Ask-Claude (web): Enter now inserts a newline and Shift+Enter sends.** The
  ask box is a multi-line textarea, so plain Enter composes freely and a
  deliberate Shift+Enter submits the question (the Send chip and placeholder
  show the hint). Previously Enter sent and Shift+Enter made the newline.

- **Web exam: Shift+Enter advances** to the next question (or submits, on the
  last), matching the ask box — Enter still inserts a newline so multi-line
  answers compose freely, and the Next/Submit button now shows the binding.

### Fixed
- **The picker labels a trace by its description, not its filename.** A trace
  row
  in the picker (web tree and TUI drill-in) showed the raw file stem — a clipped
  kebab slug like `08-how-a-workout-starts-logs-a` — even though the trace
  already
  carries a readable name in `% trace:`. It now labels the row from that
  description (`How a Workout Starts, Logs a Set, and Advances to the Next`),
  condensed to a label-sized head so a long `--build`/hand-written path-question
  doesn't overrun the row. Plain decks (a `% title:` or neither) are unaffected.

- **A trace `--grade` reply that isn't a real verdict now errors instead of
  being
  scored as a miss.** The per-hop grader expects the model to answer
  `NAILED`/`PARTLY`/`FAILED`; an unrecognized reply (a weaker model ignoring the
  instruction) used to silently fall through to a failing grade — fabricating a
  verdict the model never gave. It now surfaces an error and falls back to
  self-grading, so a correct prediction is never quietly marked wrong.

- **`alix explore --into --build` now actually freezes its `assets/`.** The
  generated `% source:` paths were silently doubled: when `--source` is a
  subdirectory (a crate) but the plan writes a scope relative to the project
  root
  above it (`crates/x/src/lib.rs`), the write-time join produced
  `…/crates/x/crates/x/src/lib.rs` — a path that doesn't exist. Every citation
  read failed, so the freeze step copied nothing and the workspace was left with
  no `assets/` **and no warning**. Generation now anchors the scope
  overlap-aware
  (the write-time twin of the `% at:` read fix), so the citations resolve and
  the
  excerpts freeze.

- **A multi-file `% source:` (`a.rs + b.rs`) now freezes every cited file.**
  Snapshotting treated the whole ` + `-joined line as one literal path, so a
  multi-file source froze nothing; it now splits the source exactly as the
  review
  path does (shared `SourceBase`), so freeze and review can't disagree.

- **A missing or stale `% source:` base fails with a clear message.** A
  directory
  `% source:` that no longer exists used to have the locator joined onto it,
  yielding a baffling `…/README.md/src/lib.rs` "no such file"; it now reports
  the
  real cause — the source base doesn't exist (the path is likely stale or
  wrong).

- **A cited deck that can't be frozen is reported, not swallowed.**
  `alix explore --build` now warns which deck's source couldn't be read instead
  of silently leaving an empty `assets/`.

- **A `% at:` locator written relative to a project root above `% source:` now
  resolves.** When a deck scopes `% source:` to a subdirectory or file (e.g.
  `…/crate/src/executor`) but writes its `% at:` paths from the crate root
  (`src/executor/local_vm.rs`), joining them doubled the overlap
  (`…/src/executor/src/executor/local_vm.rs`, "no such file"). Resolution now
  walks up the base directory's ancestors until the cited file is found.

- **Frozen-snapshot excerpts show the original file and line numbers.** A walk
  or
  fact card whose `% source:` is a frozen `assets/` snapshot showed the asset
  (`30.rs`, lines 1-N) instead of the real source; the cited excerpt now
  relabels
  to the original `caching.rs:106-120` (from the location recorded on its `%
  at:`
  line) — in the walk, the fact-card citation and the terminal walk.

- **A long (hand-crafted) deck title no longer reflows the header.** The
  review/browse/walk headers truncate an over-long title with an ellipsis
  instead
  of wrapping to a second line and growing the header's height.

- **No stray blinking caret across the web app.** The caret is suppressed on
  card/slide prose everywhere — review, browse, and the trace walk — appearing
  only inside a real text input or a source-code excerpt (e.g. with the
  browser's
  caret-browsing on).

- **Ask-Claude (web): the input re-focuses when a reply lands**, so you can type
  a follow-up immediately instead of clicking back into the box.

- **A trace/fact citation against a single-file `% source:` no longer doubles
  the
  path.** When `% source:` is one file, every `% at:` reads *that* file; a
  locator
  that repeats the path relative to a different root (e.g. the crate root,
  `% at: src/executor/env.rs:44-64` against `% source: …/src/executor/env.rs`)
  was joined onto the file's own directory, yielding
  `…/src/executor/src/executor/env.rs` ("no such file"). Both the walk reveal
  and
  `alix check` now share one `locator_path` resolver, so they can't disagree.

- **Opening a deck with nothing due no longer bumps it to the top of the recent
  list.** A review now records the deck as "recent" only when the session
  actually has cards to review (`!session.is_finished()`), so merely entering a
  fully-drilled / all-on-cooldown deck leaves the recent order untouched.

- **A fact card's `% at:` citation resolves against a multi-file `% source:`.**
  A
  deck whose `% source:` joins several files with ` + ` (the generator's format,
  e.g. `<crate>/README.md + src/lib.rs`) now reads each card's cited excerpt
  from
  the right file. Previously the whole joined string was treated as one
  directory
  and the `% at:` file appended to it, so the reveal showed `cannot read the
  source …/README.md + src/lib.rs/README.md`. `SourceBase::for_deck` now bases
  on
  the first source file (matching `source_paths`); with several files a
  bare-line
  locator is rejected (ambiguous) rather than silently reading the first.

## [0.1.0] - 2026-06-23

### Changed

- **Renamed the project `flash` → `alix`.** The binary, the crate, the workspace
  manifest (`flash.toml` → `alix.toml`), and the data directory
  (`~/.local/share/flash` → `~/.local/share/alix`) all move to the new name.
  Existing progress is **auto-adopted on first run**: if the legacy `flash` data
  dir exists and the new one doesn't, it's moved across, so your history carries
  over untouched. (The cards are still "flashcards" — only the tool's name
  changed.)

- **You can sit the AI exam early to test out of the drilling.** The exam no
  longer requires every card drilled to the top stage first — it's available as
  soon as a deck has a `% source:` and its `% requires:` are satisfied (drilled
  or not). Passing it **masters** the deck regardless of card progress, which
  **unlocks its dependents** — so a learner who already knows a topic isn't
  forced to grind its cards. Exams still flow in dependency order: a **locked**
  deck stays un-examable until its prerequisites are mastered (pass *their*
  exams
  first). In the browser picker, a focused examable deck gets a **"Take exam"**
  button (and the `x` key); `alix exam <deck>` does the same from the terminal.

- **The web deck-selection screen now mirrors the terminal picker.** It is
  **single-launch** (no checkboxes): click a deck to start it, or open a
  **Workspace** / **Folder** to drill into its **unlock dependency tree** (each
  deck nested under the prerequisite that gates it). Rows are grouped into
  **Workspaces** (each with its last-progress time) · **Recent** loose decks ·
  **Folders**, and the filter searches *every* loose deck. A deck you can't
  start
  is dimmed — 🔒 locked (`% requires:`), 🕒 nothing due — and mastered/done/locked
  decks are kept out of Recent, with a `mastered 🎉` deck tucked into a
  **Mastered
  window** (`m`); navigation honors the `[picker]` config keys (served to the
  page
  at `/api/picker-keys`). A **locked** deck can no longer be *started* for
  review
  (was advisory), but stays fully browsable (`alix browse` ignores locking) and
  resettable; the `alix reset` / `alix deps` pickers keep their plain
  multi-select. The shared badge / lock / dependency-tree logic now lives in the
  library (`picker::deck_status` and the exposed dependency-forest helpers),
  consumed by both frontends. A **trace** picked from the in-browser picker now
  **walks** (predict → verify, just like the terminal), hosted by the review
  server at `/walk`; a **Back to decks** (or `Esc`) returns to the picker.

- **A card that reaches the top Leitner stage now retires** (rests, no longer
  scheduled until `alix reset`) instead of recurring at the stage-5 weekly
  cooldown, so a *finished* deck stays finished.

- The TUI's remaining-card count moved from the header to the bottom-right of
  the footer, shown as `N↓` after the pass/fail tally — matching the web
  frontend's score line (the header now carries only the stage histogram).

- Typing mode grades multi-line answers **order-independently**: a card whose
  answer is several items can be typed in any order, each completed line matched
  to whichever expected line it best fits (TUI and web). Single-line answers are
  unchanged.

- Typing feedback now keeps the typed text on screen and, on a wrong line, shows
  the correct answer underneath with a check mark (the TUI previously discarded
  the input and repainted only the answer; the web already did this).

- "New session" on the summary is disabled when nothing is due: the TUI omits
  the hint and makes the key inert, the web disables the button and shows a
  "nothing due" note — instead of only reacting after the key is pressed.

- **Breaking — cloze hole syntax is now `{{ }}`** (was `{ }`). A lone `{` or `}`
  is literal inside `#?` cards, so code with braces needs no escaping. Cloze
  identity is now hashed from the parsed structure (delimiters removed) rather
  than the raw braced text, so existing cloze cards' progress is reset once —
  but
  future markup changes won't cost progress again. Existing `#?` decks must be
  rewritten `{x}` → `{{x}}` or they fail to load (they'd have no holes).

- Note rendering moved into a frontend-independent `render` module that emits a
  structured model (`NoteUnit`: sentence-split prose or verbatim code blocks);
  the TUI now only paints it. No change to how notes look — this lets a future
  frontend reuse the same note structuring instead of reimplementing it.

- The answer mode is now resolved per card instead of once per session:
  CLI `--mode` > the card's `% mode:` > the deck's `% mode:` > the built-in
  default. `--mode` still forces every card.

- Deck-level directives (`% mode/order/scheduler`) must now sit in the deck
  header, before the first card; a `% key: value` after a card front is treated
  as a per-card override.

- `alix check` no longer fails on warnings: duplicate-answer warnings are
  advisory, so it exits non-zero only when a deck won't parse, and prints a
  `N error(s), M warning(s)` summary.

- Web review now shows the expected answer whenever a typed line differed —
  including a fuzzy pass within tolerance — matching the TUI, so typos aren't
  reinforced.

### Added

- **Fact cards can cite their source (`% at:`), shown on reveal.** A plain fact
  card may now carry a `% at: file:lines` locator into its deck's `% source:`
  (the same form a trace checkpoint uses — `file:lines`, or just `lines` for a
  single-file source). On reveal a `</>` marker appears on the answer; in the
  web you **click the answer** (or press `s`) to swap it for the line-numbered
  source excerpt and back, and in the terminal you press **`s`** — one view at a
  time, so the card stays compact. The excerpt is read live, so a moved/missing
  source shows "source unavailable" rather than a stale quote, and `% at:` is
  not
  part of the card's identity hash (adding it never resets progress). Reuses the
  trace walk's excerpt machinery via a shared `trace::SourceBase`/`excerpt_at`.
  The deck **generator writes these citations for you** — `alix deck` on a local
  source and `alix explore --build` add a `% at:` to each fact that maps to
  specific lines — and **`alix check` validates** a fact deck's citations,
  warning about one that no longer resolves (a moved or shrunk file). A
  workspace
  built with **`alix explore --into --build` freezes** every cited deck's
  excerpts into its `assets/` (fact decks now, not just traces), so the
  citations
  don't drift and the workspace travels without the upstream source; a frozen
  fact deck's `% source:` then points at the excerpts, so its exam grades
  against
  them. (Snippet names are workspace-unique now, so multiple frozen decks no
  longer collide in `assets/`.)

- **`% unlock-stage: N` — unlock a deck before its cards retire.** A `% source:`
  deck becomes *exam due* (its exam opens), and a source-less deck *finished*
  (its dependents unlock), once **every card reaches Leitner stage N** — without
  retiring them, so they keep drilling to the top stage; the directive only
  lowers
  the unlock bar. Default (unset) keeps the old gate: every card retired at the
  top
  stage. Settable per deck, in a workspace `alix.toml`
  `[defaults]`, or via `alix explore --into --unlock-stage <1–5>`. Generalizes
  the completion gate (`Deck::state`).

- **Browse a deck from the session-end summary** (terminal). When a deck turns
  *exam due* at the end of a review, the summary now offers `b` to **browse** it
  (a read-only walk through its cards) right next to `x` to sit the exam —
  useful
  for a last skim before the exam. Both the offer line and the footer show the
  keys. (`App` returns an `AfterReview::{Exam,Browse}` for `main` to launch.)

- **The progress store is now version-checked.** A `progress.json` written by a
  newer alix is refused on open with a clear "upgrade alix" message instead of
  being silently rewritten at the old version (which could drop data the newer
  format added); the file on disk is left untouched. A store with no `version`
  field still loads as the original format. This lays the groundwork for safe
  schema migrations.

- **The ask-Claude tutor can read the card's source to verify its answer
  (opt-in).** A new `[ask] source_access` flag (off by default) lets the tutor
  run with `Read`/`Glob`/`Grep` and its working directory at the deck's
  `% source:` **project root** (resolved up to the nearest `Cargo.toml`/`.git`/
  …), and instructs it to check the real files before answering instead of
  relying on memory — so a question about a generated deck is grounded in the
  same source the deck was built from. Off by default because it grants the
  (possibly LAN-served) tutor file-read access. A **workspace can override it**
  per-folder with `source_access` in its `alix.toml` (so you can enable it for
  one trusted crate without turning it on globally). The web ask panel also now
  shows **which model and effort** are answering (`model: … · effort: …`) — a
  reminder that the tutor uses the CLI default unless `[ask]` pins a stronger
  one.

- **`alix explore --title` shapes the scaffolded workspace; the goal becomes its
  description.** `alix explore --into <dir>` now takes an optional `--title` for
  the workspace's `alix.toml` `title` (omitted, the folder name is used). It
  also
  writes the `--goal` as a new `alix.toml` **`description`** field instead of an
  ignored `goal` key; a
  workspace's `description` shows **dim under its row** in both pickers
  (terminal
  and web).

- **Confirm before abandoning a review; commit the picker filter with Esc**
  (terminal) — quitting a review **mid-session** now asks to confirm (`Enter`
  leaves, any other key stays), so a stray `Esc` no longer drops a queued
  session;
  a finished session or a hard `Ctrl-C` still leaves at once (matching the web
  frontend). In the picker, `Esc` in the filter box now **keeps the filter** and
  drops to the list focused on the first match (a second `Esc` clears it),
  instead
  of discarding what you typed.

- **Picker disables decks with nothing to review** (terminal) — a deck with no
  card due right now (fully drilled, or all on cooldown) is dimmed and badged
  with a 🕒 clock, mirroring how a 🔒 locked (`% requires:`) deck looks, and
  `Enter` on it is a **no-op** — no more starting an empty session that bounces
  you out to a "Nothing to review right now" message. Such decks also can't be
  ticked into a merged review, and (in a workspace drill-in) sink below the
  startable ones. `--cram`, which ignores cooldowns, turns the gating off;
  browse
  never gates (any deck is browsable). New lib helper `session::has_reviewable`.

- **Reworked deck picker + trace walking from the picker** (terminal) — the
  no-argument picker is a clean, **single-launch** list (no checkboxes): `Enter`
  opens the focused row. Its header is just `alix`; rows are grouped into
  **Workspaces** (each showing when it last made progress, from its own store) ·
  **Recent** (loose decks you reviewed lately) · **Folders**, a blank line
  between
  sections, with the filter searching *every* loose deck. A deck that lives
  inside
  a workspace is kept out of Recent — you reach it by opening its workspace.
  Rows
  that share a title (two workspaces named the same) get a path hint to tell
  them
  apart; over-long rows (a trace's `% trace:` sentence) are truncated with `…`.
  Rows you can't start now are dimmed and `Enter` is a no-op: 🔒 locked
  (`% requires:` unfinished), 🕒 nothing due (on cooldown); a mastered deck reads
  `mastered 🎉`. The focus is on the **list** by default with Vim-style keys,
  rebindable in a new `[picker]` config section (`j`/`k` or arrows move,
  `l`/`Enter`
  open, `h`/`Esc`/`Backspace` back, `m` opens the Mastered window, `/` or
  `Ctrl-F`
  filters); jumping to the first/last row is fixed at `g`/`G` (or Home/End),
  like
  the `[browse]` pager. Mastered/done and locked decks are kept out of Recent (a
  quick
  launchpad); **`m` opens a dedicated Mastered window** of the exam-passed
  decks,
  or the filter reaches them. Long `% title:` / `% trace:` labels are capped so
  rows stay short. The picker and the review/walk/exam it launches now share
  **one
  terminal**: opening a deck and returning to the workspace no longer tears the
  TUI down and reopens it.
  Opening a **workspace** or **folder** drills into its members drawn as an
  **unlock dependency tree** — a deck nests under the `% requires:` prerequisite
  that gates it, foundations at the roots, siblings startable-first, each badged
  `· trace ·` / `· deck ·`. Opening a workspace, stepping back
  (`Esc`/`Backspace`),
  and **returning after a review/walk/exam** all happen within **one live
  screen**
  — no TUI teardown/reopen — so you can study a deck and **land back in the
  picker** (the workspace you came from, or the top list) to pick the next; only
  an `Esc` at the picker itself quits. The big gap it closes: a **trace** opened
  from the picker now
  **walks** (predict → reveal) instead of being flattened into a card review —
  both in the top-level drill-in and `alix workspace <dir>`. An explicit
  `alix review <trace.txt>` still flattens it (honoring the literal command).
  The
  multi-select machinery is retained in the code but unused for now. The web
  picker
  follows in a later phase.

- **Per-workspace progress store** — a deck inside a workspace (a folder with a
  `alix.toml`) now tracks its progress in a **`progress.json` inside that
  workspace**, not the one global `~/.local/share/alix/progress.json`. So a
  workspace is a self-contained, portable unit (decks + `assets/` snapshots +
  progress in one folder), its history is isolated, and same-named decks in
  different workspaces no longer collide in one store. Loose decks (and plain
  folders without a manifest) keep the global store; `--store <path>` overrides
  either; a workspace can redirect its store with a `store = "..."` line in the
  `alix.toml`. Resolution: `--store` > the single workspace all the session's
  decks share > global. Applies across the CLI/TUI (`review`, `trace`, `exam`,
  `browse`, `stats`/`list`, `reset`, `alix workspace`); the web frontend follows
  with the picker revamp. (No migration — workspace decks start fresh in the
  workspace store; existing global progress for them is left in place.)

- **Trace source snapshots** — creating a workspace by exploring a source
  (`alix explore --into <dir> --build`) now **freezes the cited excerpts** into
  the workspace as its final step: for each checkpoint it writes a small snippet
  file into the workspace's `assets/` folder (`assets/01.rs`, `02.rs`, …)
  holding
  just the lines that checkpoint reveals, and repoints the `% at:` (and the
  trace's `% source:`) at it. This stops the line-number locators from drifting
  when the upstream source is later edited (the walk reads the source live, so a
  moved line silently shows the wrong excerpt), and makes the workspace
  self-contained — **without copying whole (possibly huge) source files**. A
  re-based snippet loses its original line numbers, so when those matter the
  original `file:lines` is preserved in the card's note (`! from
  scheduler.rs:90-98`). The source is plain text (any file, any topic — no
  version-control assumption). It's automatic for explored workspaces, not a
  command; a loose trace over a live `% source:` is left as-is. Rationale in
  `docs/traces.md`.

- **`alix import <file.tsv>`** — import an Anki "Notes in Plain Text" export
  (tab-separated `front<TAB>back`) into an alix deck, no Claude needed. It skips
  Anki's `#`-prefixed header lines, turns `<br>` tags into separate answer
  lines, decodes the common HTML entities, and backslash-escapes a back line
  that would otherwise read as a `%` comment or `!` note; rows missing a side
  are dropped. The result is validated and written to `~/decks/`
  (`-o`/`--print`/
  `--force`, like `alix deck`). Conversion lives in the lib
  (`import::tsv_to_deck`).

- **`alix check` now validates trace `% at:` locators.** A trace deck is linted
  like any other: `check` resolves each checkpoint's locator against its
  `% source:` and warns (advisory, non-fatal) about any that name a missing
  file,
  run past the end of the file, give bare line numbers without a single-file
  source, or are absent — a quick "does this excerpt still exist?" structural
  check that catches a moved or trimmed source before a walk hits it. (Frozen
  snapshots are validated the same way.) It also prints the deck's `% trace:`
  description. Logic in the lib (`trace::Trace::lint_locators`).

- **`alix deck <source>`** (renamed from `alix generate`, which no longer
  exists as an alias) — generates a facts deck with Claude from a **web page URL
  or a
  local file/directory path**, mirroring `alix trace`. A URL is fetched with
  WebFetch and the deck starts with a `% link:`; a local source is explored
  read-only with `Read`/`Glob`/`Grep` at its root and the deck starts with a
  `% source:` (so `alix exam` can grade against it). This gives a facts-deck
  stub
  from `alix explore --into` a manual fill path (point `alix deck` at its
  `% source:`).

- **Traces (`alix trace`, experimental)** — a guided predict-and-verify walk
  along a *path* through a `% source:`, drilling the connections between facts
  (the edges) rather than isolated facts. A trace deck declares a `% trace:`
  (a path description that marks it a trace) and a sequence of `explain`-style
  checkpoint cards,
  each with a `% at:` locator (`file:lines`, or just `lines` for a single-file
  source) into the real source, and optional `% given:` lines that name
  off-screen symbols the question leans on (shown as a list under the question,
  so a tight excerpt doesn't orphan the names it uses). Walking it goes hop by
  hop: you **predict**
  before anything reveals, the real excerpt is **read live** from the source and
  shown with the key points, you self-judge the **gap** (Got / Partial / Missed
  — a weak edge resets so it resurfaces sooner, via the normal per-checkpoint
  SRS), and after the last hop you **compress** the whole path into two
  sentences. Self-judged and offline (no model call) by default; **`alix trace
  --grade`** instead has Claude judge each typed prediction against the key
  points
  and return the verdict + one line of feedback (a model call per hop, run at
  the
  lightweight `[ask]` tier — not the heavy build defaults below). **`alix
  trace <deck> --serve`** walks it in the **web frontend** (the same
  frontend-agnostic `Walk` state machine the terminal uses): a left **path
  rail**
  whose nodes color in by Got / Partial / Missed, each checkpoint's source shown
  in a line-numbered excerpt, and `--serve --grade` running the live grade on a
  background thread while the page polls; `--port`/`--lan` work as in `review`.
  `alix trace <deck> --map`
  prints the path without quizzing; the generic AI exam refuses a trace (its
  verification is the walk itself). See
  `docs/examples/workspace-showcase/decks/ownership-move.md`.
  **`alix trace --build <deck>`** discovers the path for you: declare just the
  `% trace:` and `% source:`, and Claude explores the source (read-only
  `Read`/`Glob`/`Grep`, with the source root as its working directory — no write
  or shell access), traces the single load-bearing path, and writes the
  checkpoints back into the deck. The build prompt encodes the chain rules from
  `docs/traces.md`, so generated traces are paths, not quizzes. Configurable via
  a new `[trace]` section (model, effort, timeout, extra guidance) — which,
  unlike the other AI features, **defaults to a strong model (`opus`) and high
  effort (`--effort high`)** because building is one-shot, correctness-critical
  and fails silently on a weak model. A new `effort` knob also exists on `[ask]`
  (off by default) and is plumbed through to the CLI's `--effort` flag.
  **`alix trace --suggest <source>`** recons a source (read-only, one pass) and
  prints a ranked menu of candidate traces to author — a path-question, a spine
  sketch, and a suggested scope each, no checkpoints — closing the "what's worth
  tracing?" gap before `--build`.

- **`alix explore <source>` (experimental)** — goal-driven exploration:
  prints an ordered **learning plan** toward a `--goal` (default
  "understand the whole source"), the fact **decks** and **traces** worth
  authoring. Each item is tagged `[trace]`/`[deck]` (chosen by shape — edges
  become traces, node-shaped fact tables become decks), carries its `%
  requires:`
  prerequisites (the list is a valid topological order, foundations first), and
  a
  `% source:` scope. The goal scopes coverage — a broad goal spans every
  subsystem, a narrow one collapses to its slice (and traces it deeper). By
  default read-only (prints the plan); **`--into <dir>`** materializes it into a
  **workspace** folder — an `alix.toml` (the goal) plus a stub deck/trace file
  per
  item, `% requires:`-wired in dependency order with absolute `% source:` paths,
  ready to `alix trace --build` / author (refuses a non-empty dir unless
  `--force`). Add **`--build`** to fill them: `alix explore … --into <dir>
  --build` explores the source **once**, then resumes that same CLI session to
  write the full content of every item — predict-verify checkpoints for traces,
  fact cards for decks — so the workspace is review-ready in one command, with
  the
  items coherent (written from one understanding) and facts decks filled too.
  **`--walk`** instead builds an **explore walk** — a predict-verify
  trace over the source's *shape* (what it is → its domain nouns → entry point →
  spine → the first paths worth tracing), each hop revealing real structural
  evidence (the manifest, the module list, the entry enum). It's written to a
  file
  (`-o`, default `explore.txt`) and walked immediately, reusing the `alix trace`
  walk; re-walk later with `alix trace <file>`.

- **Workspaces** — a folder of decks reviewed together with shared directives.
  A folder is a **workspace** when it has an `alix.toml` manifest (a scoped
  `config.toml`) setting a `title` and a `[defaults]` table of directives that
  fill in what each deck leaves unset (precedence CLI > card > deck > workspace
  >
  default); a folder of decks *without* a manifest is a plain **folder** — still
  reviewable, but not a workspace. Both appear as their own rows in the picker
  (terminal and web, labeled "workspace" vs "folder") and drill into their decks
  (review all, or tick a subset); `alix review`/`browse <folder>` reviews the
  whole cluster. **`alix workspace <dir>`** opens a workspace into its own
  picker
  and routes each member to the right thing — a **facts deck** → review, a
  **trace
  deck** → predict-verify walk — returning to the picker when done. Great for
  clusters like a vocabulary set that should all be `direction = "both"` without
  repeating it per file.

- `% title:` deck directive (also usable in a `workspace.alix` manifest): a
  display name shown in the picker, session header, `alix list` and `alix stats`
  instead of the file name. Display-only and never part of card identity.

- **`alix exam <deck>`** — the AI exam, which *verifies understanding* and
  gates progression (rung 3 of the AI-exam direction). A deck declares its
  ground truth with `% source: <url-or-file>` (repeatable); the exam asks Claude
  for fresh open questions generated **from that source** (never from the cards,
  which would be circular), reads your typed answers, and grades them
  Pass/Partial/Fail against per-question rubric points. Passing marks the deck
  **mastered**, which is what now unlocks dependent decks — drilling a `%
  source:`
  deck to the top stage leaves it *exam due* (a new deck state, shown in the
  picker and `alix stats`) rather than finished; source-less decks keep the
  mechanical "finished = drilled" unlock. On a fail, the missed concepts can be
  turned into remediation cards appended to the deck — the card type is chosen
  per gap (cloze/plain for a missed fact, `% mode: explain` for a missed
  concept), and overlapping gaps are consolidated into a single card — then
  re-drill, re-sit. **Grading strictness is per deck** —
  `% strictness: strict | balanced | lenient` (or `alix exam --strictness`, or
  the `[exam]` default) — because some material needs every point recalled while
  other is about grasping the idea: `strict` treats an omitted rubric point as a
  gap, `balanced` (default) judges understanding and forgives terse phrasing,
  `lenient` only flags clearly wrong answers (orthogonal to `pass_threshold`,
  which sets how many answers must pass). New `[exam]` config section (`model`,
  `timeout_secs`, `num_questions`, `pass_threshold`, `strictness`, `extra`);
  reuses the `[ask]` command/permission/tools (WebFetch reads a source URL).
  `alix reset` of a deck also clears its mastered state. A URL `% source:` also
  doubles as an ask-Claude reference link (no duplicate `% link:` needed); a
  `% link:` never becomes an exam source.
  The exam is **fully interactive in both frontends** (rung 3b): answer one
  question at a time (Back/Next), then see a per-question breakdown — `alix
  exam`
  and `alix serve` share one engine (`exam::Sitting`) that runs Claude on a
  background thread and polls, so neither blocks. You reach it by **picking an
  `exam due` deck** (it launches the exam instead of an empty review) or from
  the
  **session-end summary** when a deck you were drilling just became exam-due.
  Exam-due decks aren't tickable into a merged review (they have no due cards).

- `% mode: explain` — **understanding cards**. The front is an open prompt and
  the back lines are the *key points* a good answer should cover (not a string
  to
  reproduce). You optionally type your explanation, reveal the points, and
  self-grade (Again/Good/Easy) on whether you covered them — for cards aimed at
  understanding over recall. The typing is optional and unchecked (a self-graded
  mode can't verify it); the web shows your answer beside the points. Works in
  both frontends and pairs with ask-Claude. (Daily tier of the planned AI exam.)

- Ask-Claude in the **web frontend** (`--serve`): an "Ask" button / the `?` key
  on an answered card opens a chat panel (Send / Save note / Close), mirroring
  the TUI feature. The server runs `claude -p` on a background thread and the
  page polls for the reply, so the single-threaded server stays responsive; one
  conversation spans the session (`--session-id`/`--resume`), and Save note
  appends a condensed note to the deck file. Reachable wherever you serve,
  including `--lan`.

- Deck completion states and unlocks. Each deck has a state derived from its
  cards' stages — not started / started / finished (all cards at the top stage)
  — shown in the deck picker (terminal and web) and `alix stats`. A deck is
  **locked** while any of its `% requires:` prerequisites isn't finished
  (finishing a foundation unlocks what builds on it); locked decks are dimmed
  with a 🔒 but stay selectable (advisory). Derived live from progress, with no
  new directive or storage.

- Repeated `TAB` in typing mode progressively reveals the answer: each press
  uncovers two more characters until the line is fully shown (still counts the
  card as failed); typing or deleting resets the reveal.

- In-browser deck selection: `alix --serve` (and `alix browse --serve`) with no
  deck files now opens a deck-selection screen in the browser instead of the
  terminal picker — a checklist of the same decks (recent first), with a Start
  button that builds the session in place. Passing decks on the CLI still skips
  it. A running web session can return to the picker via "Choose other decks"
  (on the summary or the menu) to study a different deck without restarting.
  Selection only accepts deck names from the live catalog, so no path is built
  from request input.

- Mark a card for removal during review or browse with the new `remove` key
  (default `Ctrl-X` in review, `x` in browse, `x`/Remove button in the web UI).
  It is dropped without being asked again (cloze siblings too); the marked
  cards are deleted from their deck files and their progress is pruned — at
  the end of the session in the TUI, immediately in the web UI (which has no
  end-of-session).

- Local web frontend: add `--serve` to `review` or `browse` to run it in the
  browser instead of the terminal, reusing the same session logic and writing
  to the same progress store, so browser and CLI share one history. All answer
  modes work (flip, line-by-line, typing, fuzzy, multiple choice); controls are
  touch-friendly and mirror the configured `[keys]` bindings. Binds to localhost
  by default; `--lan` exposes it to the network (no auth), `--port`/`[serve]`
  set the port (both `--port` and `--lan` require `--serve`). Built on
  `tiny_http`.

- Per-card answer mode: a `% mode:` directive placed after a card's front
  overrides the deck's `% mode:` for that card only, so one deck can mix modes
  (e.g. a `line` lyrics card among `flip` cards). Cloze sub-cards inherit their
  source card's mode.

- A mode badge at the top of the answer section on every card, in both the TUI
  and the web app — `flip`, `typing exact`, `typing fuzzy`, `choice`,
  `line by line` — so typing vs fuzzy (otherwise identical input prompts) is
  clear at a glance.

- Dual-direction cards: a `% direction:` directive (per card or deck-wide,
  `forward`/`reverse`/`both`) reviews a card both ways — `both` generates the
  card and its swap (e.g. `purported → angeblich` and back). The two get
  distinct progress, are kept apart in the queue, and are removed together;
  cloze cards are unaffected.

- Image cards: `% img:` (question side) and `% img-back:` (answer side, revealed
  with the back) attach an image to a card; a deck-level `% img-dir:` sets the
  folder filenames resolve against (else the deck file's folder; absolute card
  paths are used as-is). Images render in the web frontend only, so an image
  card
  is automatically web-only — the TUI skips such cards (and refuses, pointing at
  `--serve`, if a whole deck is web-only). A general `% frontend: any|tui|web`
  directive (per card or deck-wide) controls this explicitly; `alix check` warns
  about missing image files. `/img/<key>` URLs are opaque hashes of registered
  deck paths, so the server never joins request input to a filesystem path.

- `alix reset` clears stored progress: for one or more decks, a single card
  (`--card <id-or-front-text>`), or everything (`--all`). With no decks it opens
  the same checkbox picker as `review`/`browse` to choose them; `--cards` opens
  a picker over a deck's cards (those with progress). Confirms first unless
  `-y`/`--yes`, and refuses to act without a terminal rather than wiping
  silently.

### Fixed

- **Generated decks now put a blank line between cards.** `alix deck`'s output
  cleaner (`generate::clean_output`) inserts a blank line before each card front
  (`#`) after the first, so a generated/`--review`ed deck is readable instead of
  cards running together. The first card stays attached to its `%` header, and
  an
  already-separated deck is left untouched.

- **A note saved from the ask tutor shows on the card right away.** Saving a
  note appended it to the deck file but left the in-memory card unchanged, so
  the
  new note only appeared after the deck was re-read (a later session). The just-
  saved lines are now mirrored onto the in-memory card (`Card::append_note`) —
  no
  deck re-read — so returning to the card shows the note immediately, on both
  the
  web and the terminal (the web previously never reflected it; the terminal only
  updated the ask view's recap, not the card on return). On the web, closing the
  ask panel now re-pulls the card state (keeping the reveal position) so the
  saved note appears on return instead of only after a manual page reload.

- **The web ask panel shows the card above the conversation, matching the
  terminal.** The card under discussion (its front + answer) now sits at the top
  as the reference, with Claude's conversation flowing below it (answer under
  question), instead of the card being tucked beneath the conversation — so the
  question you're studying reads above the answer, the same order the TUI
  already
  used. The card and conversation now share one scroll region and the card
  **sticks to the top**, staying in view as a long conversation scrolls under
  it.

- **The grounded tutor no longer breaks the conversation with "No conversation
  found with session ID".** Claude scopes its conversation history by working
  directory, but the grounded tutor (`[ask] source_access`) runs each card's
  questions with the working directory set to that card's `% source:` root. A
  follow-up `--resume` that ran in a *different* directory than the
  `--session-id` that created the session — moving between cards grounded in
  different roots, switching a grounded and an ungrounded deck, or the
  "save note" condense (which ran ungrounded) after a grounded question — landed
  in the wrong project and failed. The CLI session is now **cwd-aware**
  (`CliSession::args_in`): a working-directory change starts a fresh
  conversation there (a clean first prompt) instead of a doomed resume, and a
  card's condense uses the **same grounding** as its questions so the directory
  stays stable. Same-directory follow-ups still resume as before.

- **Exam remediation is faster, can't fail silently, and shows progress.** Three
  problems when "Add remediation cards" was slow or produced nothing: (1) the
  remediation call inherited the tutor's `WebFetch`/`WebSearch` tools and could
  wander off researching the gaps — it now runs tool-free (it only needs the gap
  list), so it's a quick, deterministic text-generation call; (2) if the model
  replied in prose instead of cards, the prose was appended to the deck as a
  bogus "card" (so "no new cards" appeared on re-drill) — the reply must now
  contain at least one `#` card front or remediation fails with a clear message
  instead; (3) a failed call (timeout, empty/unparseable reply, write error) was
  easy to miss — both the web and terminal exam views now show a **prominent
  error banner at the top** (web offers "Try remediation again"; the terminal
  scrolls it back into view), and every in-flight Claude call (generating,
  grading, remediating) shows a **live "Claude is working… Ns" counter** so a
  long call no longer looks frozen.

- **A `% source:` that names several files no longer breaks the exam.** The deck
  generator sometimes writes a multi-file source as `<root>/README.md +
  src/lib.rs`
  (first a full path, the rest relative to it). The exam read the whole string
  as
  one path and failed with "cannot read source file …"; sources are now split on
  ` + `, each part resolved (relative parts anchored to the first file's
  directory) and read, with unreadable parts skipped rather than aborting the
  exam. The grounded tutor's project-root resolution handles the same format.

- **You can start the AI exam on a deck inside a workspace from the browser.**
  `POST /api/exam/start` only resolved top-level deck names, so the "Take exam"
  action silently failed (a 400) for a workspace **member**; it now resolves
  members by their qualified `<workspace>/<file>` name too, like `/api/select`.

- **The web ask-Claude panel now shows only the current card's exchanges.** It
  was rendering the whole session's conversation, so every former card's Q&A
  piled up on screen. The display is now scoped to the card you're on (and so is
  the "save note" condense), while the CLI conversation still spans the session
  —
  Claude keeps the full context. The card's front + answer are pinned just above
  the input, for easy reference while you type a question. (The terminal ask
  view
  already scoped per card.)

- **The TUI reflows immediately on a terminal resize.** The event loops redrew
  from a size query that could be momentarily stale right after a resize, so the
  screen sometimes stayed unchanged until the next keypress refreshed it. They
  now
  resize with the dimensions the resize event itself carries — picker, review,
  exam, and browse.

## [flash 0.1.0] - 2026-06-16

First release of `alix`: a terminal spaced-repetition flashcard trainer with
a ratatui TUI, plain-text decks, two schedulers, several answer modes, cloze
cards, deck dependencies, an ask-Claude helper, and AI deck generation.

### Deck format
- Plain text: `#` card front at column 0, indented answer lines, `! ` notes
  (multiple `!` lines form one multi-line note), `% ` comments, `\` to escape
  a leading markup character. Indented `#` lines are answer content, not new
  cards.

- **Cloze cards**: a `#?` front with `{holes}` in the answer expands into one
  sub-card per hole; sibling holes are masked and spaced apart in the queue.

- **Directives** (`% key: value`): `mode`, `order`, `scheduler` set per-deck
  defaults; read from the requested deck(s) only, overridden by CLI flags.

- **Dependencies** (`% requires: <deck>`): prerequisite decks are pulled in
  transitively and ordered foundations-first; cycles and missing prerequisites
  are reported. Prerequisites contribute cards only, not directives.

- **Reference links** (`% link: <url>`) are offered to the ask-Claude feature.

### Review
- Answer modes: **flip** (default, self-graded), **typing** (char-by-char),
  **fuzzy** (whole-line, typo-tolerant), **choice** (multiple choice with
  distractors sampled from the session), and **line** (reveal the back one
  line at a time — for lyrics, poems, ordered lists).

- Schedulers: **Leitner** (the original 6-stage boxes, compatibility-verified)
  and **SM-2** (per-card ease factors), interchangeable.

- Session controls: `--new` (new-card cap), `--limit`, `--cram`,
  `--order sequential`, restart from the summary screen, failed cards requeued
  within the run.

- Notes render as a quoted block, split into sentences, with fenced code shown
  verbatim (indentation preserved).

### Ask Claude
- Press `?` on an answered card to ask the Claude Code CLI about it without
  leaving the session; one conversation spans the run. `Ctrl-N` condenses the
  exchange into note lines appended to the deck. The input line supports cursor
  movement and editing. Runs headless with a safe permission model (`dontAsk`
  + an exclusive `WebFetch`/`WebSearch` allowlist).

### AI deck generation
- `alix generate <url>` builds a deck from a web page via Claude (WebFetch),
  with a prompt that spreads cards across four layers of understanding, uses
  cloze and notes, and self-reviews for redundancy; `--review` adds a second
  refinement pass. Output is validated and saved (or `--print`ed); `--cards`
  and `[generate]` config tune it. Claude only returns text — alix writes the
  file — so no extra tool permissions are needed.

### Other commands
- `alix browse` — read-only walk through cards (no grading, no writes).

- `alix deps` (alias `require`) — edit a deck's prerequisites with a checkbox
  picker.

- `alix stats`, `alix list`, `alix check`, `alix config`.

- Startup **deck picker** (recent decks + the decks directory) when run with no
  arguments.

### Configuration
- `~/.config/alix/config.toml` with `[keys]`, `[browse]`, `[ask]`,
  `[generate]` sections and `decks_dir`. `alix config --init` writes a
  self-documenting template (every option commented at its default);
  `alix config` prints the active settings. Key bindings are rebindable.

### Storage
- Card identity is a stable XxHash64 over the deck file name plus the back
  lines (a test pins the value so upgrades never orphan progress). Progress is
  stored at `~/.local/share/alix/progress.json`, created on first use.

### Desktop
- `assets/install-desktop.sh` installs an icon, launcher, and `.desktop` entry.
