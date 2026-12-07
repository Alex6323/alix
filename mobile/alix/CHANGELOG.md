# Changelog (alix mobile)

The Android app's own stream, independent of the crate's `CHANGELOG.md`:
`mobile-vX.Y.Z` tags release it (see RELEASING.md). Keep a Changelog shape;
the release workflow lifts the tagged version's section into the GitHub
Release notes, so a release without its section fails loud.

## [Unreleased]

### Added

- The menu's **Tutorial**, and a **Tutorial** button on an empty deck list,
  open the tutorial as a walk. It keeps its files and progress in a
  `tutorial` folder beside the decks folder and is never listed among the
  decks. Its tutor offers Ask but not notes or cards.

- The release attaches `alix-arm64-v8a.apk.sha256` beside the APK, so a
  download can be verified with `sha256sum -c` like the desktop archives.

- A draw card is answerable on the mobile client. It asked for typed text
  before, including for a formula's piece, because the client dropped the
  card's input kind on the way in from the core. Pen, eraser, undo, and
  clear; a stylus locks out touch so a resting palm cannot draw; the
  sketch survives a rotation and stays on screen beside the answer.

- A paired desktop is shown by name (`rust@anna-laptop`, or the machine
  name alone without a launch profile) in the picker heading and the desktop
  switcher, also while the desktop does not answer; its address shows only
  until it has reported a name.

- Settings → About names the commit the app was built from.

- Every item in the picker's bottom bar has its name under its
  glyph, and search is also available inside a workspace or folder, where it
  covers the rows that screen lists.

- The phone shows a cited card's source. Tapping a revealed answer on a card
  with `<!-- at: ... -->` citations opens the Hide sheet with a Hide / Source
  switch; Source lists each cited path with numbered lines, or the reason the
  excerpt is unavailable; code never wraps, and a line wider than the screen
  scrolls sideways.

- The phone's deck list shows a strip of card tiers under each deck and
  workspace member, one cell per card like the web drawer's heatmap, with the
  deck's card count at its end. Strips fill in after the list appears. A search
  field in the top bar finds decks, workspaces, and workspace members across
  the phone's own decks and the pulled desktop copy. Deck rows no longer show
  a placeholder icon.

- The phone can walk a deck: **Walk** in a deck's launch sheet, set off by a
  short centered hairline because Cram and Skip introduction do not apply to
  it. Walk answers are graded and hints open as on the web.

- The phone can cram. The launch sheet (below) starts with a **Cram** switch
  above the three depths: switch it on, then pick a depth. Cram belongs to
  that one launch and is never saved.
  A crammed session also serves cards that are not due, under the same rules
  as the web app's cram: a due card grades as a normal review, an early pass
  only re-anchors the due date and records nothing, a miss lapses normally,
  and retired cards stay out. Useful for loading material shortly before it
  is needed rather than when the schedule says so.

- The picker heads the paired desktop's section with the name of the launch
  profile serving it instead of the address it dialled, and falls back to
  the address when there is no profile to name.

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

### Removed

- **Breaking:** the phone's shared-folder decks root and its
  `MANAGE_EXTERNAL_STORAGE`
  permission, and the review screen's "another device wrote the store"
  notice; decks reach the phone through the paired desktop instead.

### Changed

- **Breaking:** pairing no longer checks the desktop's version. A desktop of
  any version pairs when its replies are valid, and an older desktop is not
  named as such any more: a version reply without a root id reads as no
  reply (`no alix answered at <host>:<port>`), and a route the desktop lacks
  fails like any other request.

- Context and hints each open their own sheet. On a card with both, one
  sheet used to carry a "Context | Hint" selector under its title; the
  selector is gone, **Context** shows the topic alone and **Hint** shows
  the hints alone. The opened hints are still there when the hint sheet is
  opened again.

- A fresh install no longer copies in the tutorial, `basics.md`, or the
  sample workspace, so its deck list starts empty. The empty list's "Add the
  tutorial deck" button is replaced by **Tutorial**, which opens the tutorial
  instead of copying it. Copies an earlier version put in the decks folder
  stay there as ordinary decks.

- A trace deck's session is called a trace, not a walk: the done screen
  reads "TRACE COMPLETE", "Trace finished.", "Trace again", and "Trace it
  again before re-sitting", and leaving mid-way asks "Leave the trace?" with
  "Keep tracing".

- The deck list shows workspaces first, then loose decks, each in the
  order of the titles shown, ignoring case. Rows used to follow file and
  folder names, which the list does not show, with workspaces and decks
  mixed.

- A topic you meet for the first time is no longer a sheet that opens
  by itself over its first card. It is shown once as a page in the card's
  place, in a review and in a walk: the heading where the question stands,
  the prose where the answer stands, an empty bar, and "Next", which shows
  the card. When the prose is longer than the screen, "Next" is switched off
  until it was scrolled to its end. "Context" still opens the sheet.

- A tap on the path above a source excerpt shows the whole path in a
  small box, wrapped when it is long; the next tap closes it. A long path is
  still cut at the start in the header itself.

- A cloze blank in a sentence is as wide as the word it hides, at
  least eight characters, and the revealed word is drawn centred inside the
  blank on one line. The blank keeps its width hidden and revealed, so
  Reveal and Hide no longer reflow the sentence. A hidden text too long for
  one line, and blanks in lists, tables, quotations and code, look as before.

- The speaking-person glyph on a card waiting for Reveal is smaller
  and fainter, and a line-by-line card now shows it too, until its first
  line is revealed.

- Inline code in a question is set at 17 px on the baseline of the
  23 px question text around it, instead of at the question's own size.

- Once a card is answered (revealed, checked, or a choice picked) its
  question is drawn at 62% strength, so the answer stands out against it.
  The gaps at the line between the two are rebalanced: 20 px under the
  question, 16 px over the answer.

- A code block on a card, in a note, in the context sheet or in a
  tutor answer has no box any more: no panel, no rounded corners, no side
  padding. Code and prose share the left edge, and the code takes the colour
  of inline code.

- While a plain card waits for Reveal, its empty answer area shows a
  quiet glyph of a person speaking, a cue to say the answer before revealing
  it. A question that needs the room keeps it and the glyph stays away.

- A sync that cannot reach the paired desktop says "Sync failed: the
  server is unreachable." in the status line and the report, and any other
  failure nothing else names says "Sync failed. Try again."; the technical
  error text is no longer shown.

- Hide on an answered cloze card empties its blanks again instead of
  opening a sheet under the sentence, which left the answer readable. A
  second tap on Hide, or a tap on the card, fills them again. Other cards
  keep the Hide sheet.

- The notice after a sync ("Synced: 3 received, ...") leaves by itself
  after four seconds. It used to stay until it was swiped away.

- The list's bottom bar has five fixed places (Search, Switch or
  Configure, Continue, Sync, Add) on the main list and inside a workspace,
  with Continue always in the middle. A control that cannot be used is
  dimmed in its place; it used to be left out, which moved Continue. Sync
  inside a workspace from the paired desktop pulls that workspace alone.

- The Hide sheet has a "Close" button at its bottom edge, like the
  Source sheet. A tap on the sheet or on the question above it no longer
  brings the answer back; "Close" or a swipe down does.

- On a choice card with one answer, a tap on an option selects it
  and no longer answers the card; a tap on another option moves the
  selection, and a "Check" button under the card commits it, in a review and
  in a walk. Check is dimmed until an option is selected; a tap on it
  then shows "Pick an option first." in a small box above it. A select-all card
  keeps its Submit button.

- Once a hint was opened on a card, "Got it" under it is dimmed and
  switched off, in a review and in a walk: it keeps its place, and a tap on
  it shows "A hint was opened, so the top grade is off for this card." in a
  small box above the button, which closes on the next tap or after a few
  seconds, and grades nothing. "Got it" was offered there before and was stored
  as
  Partly. The next card offers all three again.

- In a code block on a card, in a note, in the context sheet or in a
  tutor answer, a line too long for the block still wraps, and each wrapped
  continuation now starts with a small dim arrow, so it is not read as a new
  line. A block in which no line wraps looks as before. Code blocks with
  cloze blanks are not marked yet.

- The notes sheet shows one note at a time instead of all of them
  stacked. The sheet's title is the kind of the note on screen ("Note",
  "Tip", "Important", "Warning" or "Caution") in that kind's colour, in
  place of the "Notes" title, the badge word above the note and the coloured
  bar at its left; the note starts at the title's left edge. The tabs sit
  below the note, in reach of the thumb, and a tap on a tab shows its note
  and its title. The sheet closes with a Close button at its bottom
  edge and has no close mark.

- The context and hints sheet closes with a Close button at its
  bottom edge, in reach of the thumb, and has no close mark; its text scrolls
  above the button.

- On a choice card that is not answered yet, the question comes
  first: it takes the height it needs and the options keep at least 38% of
  the card, each scrolling in its own space. After the pick (or Submit on a
  select-all card) the answer has the room again and the question keeps 38%.

- A tap on the hide sheet brings the answer back; its close mark is
  gone. Hide and Source each open their own sheet, and the switch between
  them in the sheet's header is gone. The Source sheet closes with a Close
  button at its bottom edge, in reach of the thumb, and has no close mark.

- The review and the walk get a bar of labelled glyphs under the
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

- Inline code on a review card is no longer broken in the middle. A
  span that fits on one line moves to the next line whole; a span longer than
  one line is shown as a code block between the text around it. This holds
  for questions, answers and notes.

- A long question is no longer cut at 38% of the review card while the
  room below it is empty. It takes what the answer and note are not using,
  and keeps 38% only beside a long answer. A card region that hides content
  now fades at that edge, with a small chevron while there is more below;
  the "more" pill that sat on top of the text is gone.

- A sync that needs nothing from you no longer leaves a "Synced:"
  line above the deck list. When it changed what the phone holds, its
  result shows as a brief notice with a Details button, in plain words
  ("Synced: 3 received, 2 sent, 1 removed, 1 renamed"); a sync that only
  sent progress to the desktop shows nothing. The line stays only for a sync
  that needs attention (an
  error, a conflict, a deck the server left out, or a replaced, refused or
  orphaned entry). A running sync no longer shows a "Syncing" line either:
  the Sync glyph in the bottom bar is dimmed until it ends.

- The main list's top bar has the app's name at the left and a
  three-dot menu at the right holding Theme, Tutorial, Support Alix and
  Settings, each with its glyph. The Settings page keeps Connected devices and
  About; its
  "Paired server" row is gone (the bottom bar's Switch item opens the same
  sheet) and "Generate deck" is now the bottom bar's "Add" item, shown while
  a pairing is saved and dimmed while the server is out of reach. The bar's
  labels are verbs: "Switch" (was "Server", with a swap glyph) and, inside
  a workspace, "Configure" (was "Settings").

- Mastered decks are listed in place like any other deck; the
  separate Mastered row and screen are gone. Workspace rows have no border.
  The sync item is no longer tinted. The back button closes an open search.
  The paired desktop's heading stays under the top bar while its rows scroll.

- The app no longer calls the paired machine a desktop, since it may
  be any machine that runs alix. Messages say "the server", or the server's
  name in the picker's own notices once it has reported one; the switcher
  sheet is titled "Decks from", and the Settings row and the bottom-bar
  control are "Paired server".

- The picker's common controls moved to a bottom bar within thumb
  reach. Search and sync (an icon button) sit there, joined by a paired-desktop
  switch once two
  desktops are paired; the menu stays in the top bar. A workspace's deadline
  is now set from a workspace settings button in the opened workspace's
  bottom bar; the long press on a workspace row is gone. A workspace nested
  inside one pulled from a paired desktop offers no deadline control, since
  the desktop takes a deadline only for a top-level workspace.

- Exam: each question fills the screen above a one-line answer box that
  grows to four lines, and a hairline under the question marks where it ends,
  as on review cards; the question counter moves into the header, and Back
  and Next sit under the box, hidden while the keyboard is open (a tap on the
  question closes it). Continue later is gone: the close button and the
  system back gesture ask before leaving, and leaving keeps the exam where it
  was left.

- While paired, the home screen no longer says the phone's own folder
  has no decks; the desktop's decks are the listing. The Tutorial stays in
  Settings.

- **End exam** under each exam question is now **Continue later**. It
  leaves the exam open with its answers kept, so **Take exam** on the deck's
  sheet resumes where you left off; it no longer discards the exam. The answer
  being typed is saved as an editable draft when you leave (Continue later,
  close, back) or when the app goes to the background, so a paused or killed
  app no longer loses it. The exam's file on the phone keeps a `locked` flag
  per answer.

- Exam: **Generate exam** prepares the exam from the deck's launch sheet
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

- The phone's sync conflict choice reads "Keep the phone's progress" and
  "Keep the desktop's progress", each naming what it keeps (the phone side
  says when it holds no card progress), with the later save marked newer and
  one line saying the other side is lost.

- Phone launch sheet: Walk reads "every card once, unscheduled" and Recognize
  "pick the answer from options" (they claimed no grading and four options).

- On the phone, a short vertical hairline separates the deck title from the
  "X left" counter in the review and walk bars, so a cut-off title no longer
  runs into the count.

- On the phone, tapping a deck opens the launch sheet (depth, Cram, Skip
  introduction, Walk) instead of starting a review at the last depth, and a
  long-press on a deck does nothing. The sheet no longer marks the last depth
  used, and its launches are framed rows like the deck list's.

- The phone's review bar names the deck instead of the check mode, a new card
  no longer shows a `new` tag or a hint line, and a cram session's summary
  marks **New session** as cram.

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

- The phone's sync report labels a loose deck by reading that one deck
  file instead of listing the whole paired root first.

- The phone keeps parsed decks in memory across picker listings. Every
  listing used to parse every deck again; a repeat listing over unchanged
  decks now parses none, so returning from a review to the picker costs the
  row derivation only. Entries are validated by the file's modification time
  and size, as the web server's cache already did, and the cache drops whole
  once it holds more than 1024 paths.

- **Breaking:** the mobile app now stores pairings keyed by the paired desktop's
  root
  identity, keeping one entry per root instead of a single overwritten
  config, and refuses a desktop whose `/api/version` predates that identity.
  Pre-1.0: re-pair once after upgrading.

### Fixed

- A tutor note taken on a fill-in-the-blank card landed on the block's
  first blank regardless of which one was under review: notes were
  addressed by source line, which every blank of one block shares. The
  tutor now addresses the exact card id. Found by Codex with a red
  bridge-level reproduction.

- An Explain reveal and a reshaped flip walked raw answer lines, so a card
  carrying a supporting quotation read correctly line by line and then showed
  its `>` markers the moment the whole answer appeared. The full answer now
  walks the same steps the reveal does.

- Mobile asks for every blank of a grouped cloze. Two blanks sharing a name
  are one card asking both spans, and the mobile client sized its typed fields
  as "one, unless the card reveals line by line", so it drew a single field and
  the second span had nowhere to go: the card could not be passed on a phone at
  all. Field count now follows the answer's own lines, as the web clients
  already did. Found while checking a pre-work item Codex raised during a
  design review.

- The mobile app now closes longer code fences by the CommonMark
  closing-length rule like the parser and both web clients, found by
  Codex during reciprocal review: its walks had collapsed every opener
  to three markers and required an exact three-marker closer, so a
  four-backtick fence quoting a literal triple-backtick line closed
  early and silently swallowed the display-math block after it.

- A cloze blank inside subscript or superscript keeps its raised or
  lowered position on the phone, found by Codex during reciprocal
  review: marker-bearing script runs had skipped the baseline placement
  to keep their hole coloring, putting scripted blanks back on the
  normal baseline; placement and coloring now compose.

- A checked option row on a choice card speaks its verdict to a
  screen reader ("Correct", "Wrong", "Correct, not picked") together with
  the option's text. The check, cross and "!" glyphs used to be silent.
  (Found by Codex.)

- A review that is restarted shows the page of its first topic
  again when that topic is met for the first time. The restarted sitting
  used to skip the page if the sitting before had shown it. (Found by
  Codex.)

- With a desktop paired, the main list is read again when you come
  back from a workspace or folder, so "Continue" and its mark name the
  workspace you just studied in. The list used to keep what it showed before,
  and "Continue" could lead to a workspace studied earlier.

- Search results on the main list follow the titles shown
  (workspaces first, then decks, each by title). A deck inside a workspace
  used to stand right after its workspace, so it could precede a loose deck
  with an earlier title.

- In the paired desktop's list, an entry the phone has never pulled
  now stands where its kind and name put it (workspaces first, then decks,
  each by the name shown). All never-pulled entries used to follow all
  pulled ones, so a workspace could sit below a deck.

- A card picture that cannot be loaded says "Picture missing" in its
  place. The card used to keep the picture's room and draw nothing, and a
  masked picture or a diagram vanished without a word. The alt text is not
  shown there, since it can give the answer away.

- A long context, a stack of hints, or a long source excerpt no longer
  ends hard at the sheet's lower edge above Close. The edge that hides part
  of it fades out, with the chevron while there is more below, as on the card
  and in the notes sheet. A table or code line that scrolls sideways no
  longer switches that chevron on or off.

- With large system text the picker bar's labels are drawn whole and at
  one size (their scaling stops at 1.2x) instead of being cut off.

- A deck list whose rows all fit on the screen no longer scrolls by a
  few pixels, which let the first row slide under the server's heading.

- A deadline set or cleared on a workspace pulled from a paired
  desktop is no longer lost on the next pull. The phone now sets it on the
  desktop first and changes its own copy only once the desktop saved it; if
  the desktop does not answer, nothing changes and a message says why.

- A plain folder of decks no longer offers a deadline control. Only
  a workspace has a deadline; the list never showed a date set on a plain
  folder.

- The tutor sheet no longer rises under the status bar when a long
  answer fills it, and its title shows the card's inline code and other
  styling as the card does, instead of raw backticks.

- The exam row on the deck sheet now shows why the paired desktop
  could not generate an exam (`failed: <reason>`), and a Why it failed button
  opens the whole text, instead of only saying that it failed.

- The exam's Continue later sits between Back and Next instead of on
  a row of its own, leaving more room for the question, above all in
  landscape.

- An exam being prepared on the paired desktop no longer vanishes from
  the deck sheet when one status check goes unanswered (for example while the
  phone sleeps); the sheet keeps showing the preparation and offers Take exam
  once it is ready.

- When the paired desktop refuses an exam, or the phone cannot prepare
  or cancel one, the deck sheet's exam row says so; the message used to appear
  beneath the open sheet, where it could not be seen.

- The review bar keeps one height whether or not the tutor's Ask
  button is offered, so the card above it no longer shifts by two pixels.

- "Exam ready" shows once, when the exam arrives on the phone, and names
  the deck by its title; it no longer reappears each time a workspace opens.

- Exam: code blocks number their lines, as on the web, so a question
  citing "line 3" can be followed. A hairline separates a question from the
  answer, and each question opens at its top instead of the previous
  question's scroll position. A long question scrolls without a scrollbar.

- Exam: leaving a prepared exam on a deck inside a workspace folder no
  longer hides it. The picker offered "Generate exam" instead of "Take exam",
  and the desktop refused the new exam while the old one stayed open.

- Exam: a long question scrolls within its own area and the answer field
  stays on screen; a question's code blocks and formatting render instead of
  showing raw Markdown fences. Each result row shows the question it grades,
  formatted feedback, and, below a pass, what a complete answer covers and
  what was missed.

- A deck whose file fails to load is marked `error` in the deck list
  and does not open, instead of showing as a quiet deck with nothing due.

- The phone's exam screen shows the error when saving a remediation's cards
  fails, and its button then reads `Remediate again`, instead of failing
  silently.

- The phone's sync status no longer counts one conflicted deck twice when
  its push and the pull right after it both find the conflict.

- The phone's exam screen now shows the desktop's reason when grading fails,
  as the web does.

- On the phone, a screen reader reads inline code as written; the invisible
  line-break points that let long code wrap no longer enter its text.

- On the phone, a topic context too long for the screen no longer pushes its
  sheet
  under the status bar, where its close mark could not be reached; the sheet
  now stops at the top of the review or walk header.

- On the phone, a tutor draft that duplicates a cloze card (or any other
  block that yields several cards) is now refused as a duplicate, as on the
  desktop: the phone's dedup compared the wrong fingerprint, so such a draft
  was minted twice. Remediation cards after a failed exam are checked the
  same way.

- On the phone, a question typed into the tutor sheet but not yet sent
  survives closing the sheet: reopening it on the same card shows the text
  again. Sending it, or moving to another card, clears it.

- A phone sync no longer stops at a deck whose progress file on the phone
  cannot be read: that file is not pushed, the pull replaces it with the
  desktop's copy, and the sync report lists the deck as replaced.

- On the phone, a sync conflict that a background sync records during a trace
  on a paired deck now opens the conflict choice when the trace ends, finished
  or left early, so progress graded on the unresolved side is resolved before
  it is pushed. A review left early now asks the same way; a finished review
  already did.

- On the phone, tapping a paired trace deck that has an unresolved sync
  conflict opens the conflict choice instead of the trace session, so grading
  no longer writes progress on the unresolved side.

- The phone refuses to pair with a desktop whose root id is not `root-`
  plus 26 lowercase Crockford base32 characters, and it never joins an
  unchecked root id into its paired directory path, so a malformed or
  path-shaped id cannot place the paired tree outside `paired/`.

- Listing the picker no longer freezes the phone. The bridge ran the listing
  on the UI thread, so a large workspace held the app for the whole parse;
  it now runs on a worker while the screen stays responsive, the local
  decks appear as soon as they are listed, and the paired desktop's follow.
  Until the first listing answers the screen shows nothing in place of the
  list rather than the empty-folder hint.

- Inline code on the phone is painted in the theme's code colour, so a code
  span stands out from the text around it; it was distinguished by font
  family alone.

## [0.3.0] - 2026-08-03

### Fixed

- A Recognize sitting's summary no longer reads "reviewed 0": the session
  summary now shows every kind of work done (introduced, recognized,
  almost, missed, reviewed), never prints a zero-valued row, and the
  headline celebrates any work rather than only FSRS reviews.

- A drained Recognize sitting's summary note (cards waiting at Recall,
  cards needing answer choices) now reaches the app; the counts
  previously never crossed the bridge.

- Readable text on the Gruvbox Light and Catppuccin Latte themes: both
  inherited the dark palette's light-gray text and faint colors, which
  washed out against their light backgrounds; they now carry their own.

- The pairing-expired message pointed at "the deck list menu", which no
  longer exists; it now says Settings → Connected devices, where pairing
  actually lives.

- The bundled starter deck taught a grade called "Pass" that no client
  shows; the card now answers with the real labels (Partly or Got it,
  only Missed it brings the card back).

- A fresh install's seeded decks (tutorial, basics, the sample workspace)
  are stamped with minted ids at seed time, like the desktop seeder does;
  without ids nothing listed, so a first launch showed an empty library.
  The picker's "Add the tutorial deck" button stamps too, and heals a
  copy a pre-stamping build left stranded instead of skipping it.

- Generating a deck for a topic you already have lands it beside the
  existing file (topic-2.md) as promised, instead of erroring with
  "already exists": the bridge's collision check tested a filename shape
  the server never sends.

- After a reveal grows the card past the fold (a note especially), a
  quiet "more" pill at the card's bottom edge says so, mirroring the web
  client's hint; it fades once you reach the bottom.

### Added

- The empty "Nothing due." session summary now shows one quiet line saying when
  the next card is due (for example "Next due in 4 min." during an acquire
  cooldown), instead of only reading "Nothing due."

### Changed

- The review breadcrumb's per-card cells paint the shared five-tier lifecycle
  (neutral untouched, grey seen, white acquired, green/yellow/red learned by
  current retrievability, purple retired) instead of a red-to-green strength
  gradient, and opening or reviewing a deck records each card's first
  presentation like the desktop app does.

- **Breaking:** synced progress and AI augmentation now use one versioned JSON
  document per initialized deck under `progress/` and `augment/`. This is a
  clean pre-1.0 format break with no runtime compatibility path. Two devices
  may review different decks in the same synced folder without competing for
  one file; reviewing the same deck concurrently remains unsupported and
  synchronization conflict copies are preserved for deliberate recovery.

- Settings' Support, Connected devices, Theme, and About rows now stay in
  Settings (their sheet opens over it) instead of returning to the deck list;
  Decks folder and Generate deck still take you back to the list so you see the
  result.

- The region breadcrumb's per-card heatmap now paints a card met but not yet
  graded as a dim "seen" cell, and a card never met as a fainter neutral cell,
  matching the desktop; both previously clamped to the weakest red.

- Old deck formats are no longer specially recognized by the embedded core:
  a file with retired keys or un-prefixed ids reads as ordinary invalid or
  uninitialized input, with no dedicated messages. The bundled tutorial's
  wording is also synced with the desktop copy.

## [0.2.0] - 2026-07-21

### Added

- **Pair with your desktop's alix for the tutor and the AI exam.** Settings'
  "Connected devices" sheet takes the URL `alix --lan`
  prints; a bad paste, an unreachable desktop, a too-old server, and a
  rejected token each show one inline line instead of failing silently.
  Once paired, review gains an Ask chip once you've attempted the current
  card, opening the same tutor conversation as the desktop (including
  "Make a card"), and the session summary gains a "Take the exam" chip for
  any deck with a `source:`. Both borrow the desktop's AI backend over
  your LAN; the phone keeps its own decks and progress, the desktop only
  computes answers. The same row reopens the sheet with an Unpair button.

- The app now declares the INTERNET permission and allows cleartext HTTP,
  both only for talking to a paired desktop on your LAN.

- **A trace deck now opens a walk on the phone, fully offline, instead of
  being refused.** Predict a checkpoint, reveal it against the real
  gutter-numbered source excerpt, then self-grade: no desktop involved.
  Once paired, the walk's done screen offers "Take the exam" for the
  trace's compression question, graded on the desktop the same way a fact
  deck's exam already is; a pass (or a fail, which is re-walked rather than
  turned into remediation cards) lands in the phone's own progress store.

- **The tutor sheet gained "Make a note" beside "Make a card".** Condenses
  the open conversation into up to three lines on the paired desktop, then
  appends them to the deck file on the phone; an empty result says
  "nothing to save" instead of doing nothing silently.

- **"Generate deck" in Settings, shown when a paired desktop is reachable.**
  Give it a URL and optional guidance; the desktop generates the deck text
  the same way `alix generate` does, then the phone asks where to save it and
  writes it under a collision-free file name. The item probes the paired
  server for liveness (as review's Ask chip does), so a paired-but-offline
  desktop hides it rather than offering a button that would only fail.

- **A theme gallery: 18 named themes**, the alix originals plus the web
  app's editor and slide palettes, picked live from Settings' "Theme"
  row. The whole app re-themes without a restart.

- **The deck picker grew:** workspace rows show their emblem and the
  dependency tree's branch prefix, a due exam gets its own marker, mastered
  decks tuck behind a "Mastered · N" row, and a deck now opens straight at
  the depth you last used instead of asking every time (long-press still
  re-picks it).

- **A region breadcrumb above a topology-ordered review**, naming the
  current region and coloring each region by strength, mirroring the web
  client.

- **A "Re-pair" action on the pairing-expired notice**, wherever the app can
  show one: it reopens the pairing sheet directly instead of sending you
  back to Settings.

- A quiet Support row in Settings ("Support alix"): the free alternative
  first, a sponsors link second.

- **The empty deck list offers to add the tutorial deck.** A folder that never
  got the first-run tutorial (a shared folder, or one you emptied) shows an
  "Add the tutorial deck" button that copies the bundled deck in.

- **Workspace deadlines, on the phone too.** A workspace's "ready by" date
  shows on its row (date, days left, ready percent, colored when near or
  past) and again once you drill in; long-press the row to set, move, or
  clear it. The date lives in the workspace's own `alix.local.toml`, so a
  synced folder carries it between phone and desktop, and the phone's
  offline sessions bend their scheduling toward the date exactly as the
  desktop does.

### Changed

- **Breaking: decks are now Markdown `.md` files.** The app reads the new
  Markdown deck format (`## ` fronts, `> ` notes, `\blank{}` gaps, YAML
  frontmatter) and no longer lists old `.txt` decks, so any `.txt` decks in a
  synced folder stop appearing until you convert them (regenerate or
  hand-convert; there is no bundled converter). The first time you open a deck
  for review, alix writes a stable id into each card in the file, which is how
  your review progress now survives edits.

- **Breaking: the Recognize depth is greyed out on a deck without an
  augmentation.** Recognize is now pick-only (it builds its multiple-choice
  from cached AI distractors, never sampled options), so a deck with none can't
  be drilled at Recognize; the depth sheet disables it, and a deck whose
  remembered depth was Recognize opens at Recall instead of an empty session.
  Augment the deck on the desktop (`alix deck augment --target choices`) and
  sync it to enable Recognize.

- The deck list's controls now live in a Settings page that slides up from a
  hamburger (☰) at the top left (replacing a corner 3-dot menu): Support and
  Connected devices up top, then decks folder, generate, theme, and about,
  each with an icon.

### Fixed

- **The `alix` wordmark stays put, in the picker and across screens.**
  Drilling into a workspace added a back arrow that shoved the wordmark to the
  right, and moving between the picker, review, and walk screens shifted it
  too; every wordmark-bearing screen now positions it identically and pins it
  in place during transitions, so it sits at the same spot with or without a
  back arrow and no longer slides when a screen changes.

- **Leaving a trace walk mid-way now asks to confirm, like a fact review.**
  The leave-confirmation only guarded review sessions, so a stray back-swipe
  abandoned a walk silently; both screens now share one guard, so the two
  deck kinds behave the same.

- The session summary no longer shows all zeros after a first pass over a
  fresh deck: it now says how many new cards were introduced, and hides
  the passed/failed rows when nothing was graded.

- The trace walk's "Take the exam" button no longer offers itself when the
  paired desktop is unreachable: it now probes liveness the same way
  review's Ask chip does, hiding the button instead of surfacing "the
  desktop refused" after a dead tap. Predict/reveal/grade stay fully
  offline either way.

- A region breadcrumb with no regions no longer renders an empty strip; a
  few visual-parity fixes (tutor chip wording, exam working/result colors)
  now match the web client.

## [0.1.1] - 2026-07-16

### Added

- The alix tutorial deck: a fresh install's app-private decks folder now
  starts with a small deck that teaches alix while you review it. Deleting
  it is the graduation; it only seeds into a brand-new folder, so it never
  comes back.

### Fixed

- **A trace deck no longer white-screens the review.** Trace decks
  (`% trace:`, guided source walks) live in the web app; the phone refused
  to open them but rendered the refusal as a blank screen. The picker now
  marks trace rows and explains on tap, and any deck the session cannot
  open shows the reason with a way back instead of going white.

## [0.1.0] - 2026-07-15

The first published build: the review loop on your own phone, against the
same core the desktop runs. Early software; expect rough edges.

### Added

- The full review loop with the embedded alix core: every check mode
  (flip, choice, typing, type-line, line-by-line, the Explain keypoint
  checklist), attempt-first acquisition for new cards, FSRS scheduling,
  and workspace-aware progress stores.

- A user-chosen shared decks folder (Android 11+, via All Files Access):
  point alix at a folder another tool already syncs (e.g. Syncthing) from
  the picker menu; decks and progress roam with the folder. App-private
  storage stays the default and the fallback.

- Roaming guards: a banner when another device wrote the progress store
  moments ago, and a loud warning when a sync conflict file sits next to
  it. One device at a time is the rule; these make slips visible.

- The alix look: the web app's dark palette (its default identity), the
  orange wordmark, IBM Plex faces, bordered deck rows, and the brand-orange
  primary action. A light palette exists; the app opens dark to match the
  web out of the box.

- The review surface mirrors the web client closely: a mono mode-tag, a
  bold question over a faded divider, monospace numbered multiple-choice
  options that lock and tint green/red on a pick, monospace answers, the
  keypoint checklist, a warm boxed note, and the web's chip legend (Missed
  it / Partly / Got it, Next, Continue, Knew it / Not yet, Reveal, Seen).

- About (in the picker menu): the app version and the embedded core
  version side by side.

- The alix launcher icon and app name.
