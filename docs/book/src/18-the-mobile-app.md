# 18 · The mobile app

There is a native Android app: the same review loop as the web app, running
the same core (parser, scheduler, progress store) compiled into the app, so
it works entirely offline, including a [trace deck](13-trace-decks.md)'s
predict/reveal/self-grade trace. It is early software with a deliberately
small surface: reviewing decks. Pairing it with a running `alix` server on
your network lends it the tutor, the AI exam, deck generation, and note-taking: see
[Pairing a device](19-pairing.md).

The main list's menu (the ⋮ button, top right) holds **Theme**,
**Tutorial**, **Support Alix** and **Settings**. **Theme** picks from the web gallery’s 18 non-kids
themes (the three Kids palettes are web-only; see
[Themes](15-the-web-app.md#themes)); the app re-themes live, no restart.

## Install

Grab `alix-arm64-v8a.apk` from the project's GitHub Releases (the
`alix mobile vX.Y.Z` releases) and install it. Android will warn about
installing outside a store; that is expected for now. The release also
carries `alix-arm64-v8a.apk.sha256` and a build provenance attestation; to
check a download, run `sha256sum -c alix-arm64-v8a.apk.sha256` beside both
files and `gh attestation verify alix-arm64-v8a.apk --repo Alex6323/alix`.
The app works on
Android 7+ and keeps its decks in private app storage. A fresh install's deck
list is empty and offers a **Tutorial** button (see
[The tutorial](#the-tutorial)); pairing with a desktop server (see
[Pairing a device](19-pairing.md)) makes the bottom bar's **Add** usable for
generating a deck from a URL.

The menu's Settings → **About** shows two versions, the app's own and the embedded
core's, and the commit the app was built from. The app has its own release stream; it does not track the CLI's
version.

## The deck list

The first screen lists the phone's own decks and, once paired, the pulled
copy of the desktop's below them. The two are listed separately and the
phone's own appear first. Each list shows its workspaces first and its
loose decks after them, both in the order of the titles shown, ignoring
case; the screen stays responsive while a large
workspace is still being read, and shows nothing in place of the list until
the first answer arrives. A deck read once stays parsed in memory for as
long as the app runs, so coming back to the list after a review does not
read every deck again; a deck whose file changed on disk is read fresh.

Each deck row, at the top level and inside a workspace, carries a thin strip
under its title with one cell per card in file order, colored by that card's
learning tier: the same signal as the web picker's deck drawer heatmap. The
number at the strip's end is the deck's card count. A workspace row has no
strip. Rows appear as soon as the list is read; the strips fill in a moment
later, so a large deck never holds the list back. A deck has no icon unless it
declares one; a workspace shows its own icon or its initial.

The picker keeps its common controls in a **bottom bar**, within reach of
the thumb, each with its name under its glyph; the menu stays in the top
bar. The bar has five fixed places. On the main list they are **Search**,
**Switch**, **Continue**, **Sync** and **Add**; inside a workspace or a
folder the second place is **Configure** (the workspace's settings) and the
rest stay where they are, so Continue is always the middle one. A control
that cannot be used now is dimmed in its place, never left out: Switch
until two desktops are paired, Sync and Add until a desktop is paired (Add
also while the server is out of reach; it generates a deck on the server
from a URL), Configure in a plain folder, and Sync inside anything that
did not come from the paired desktop. A mastered deck is listed
like any other, its exam line naming the standing.

The row you last worked on among those the screen shows has its title in
orange and a line `last review (1 Dec)` under it: the one with the latest
review, introduced or walked card, or exam sitting. A row a search has
filtered out is not shown, so it is never that row. It comes from the
progress files, so after a sync it can be a deck studied on another device.
A launch sheet opened and closed does not count, and neither does a cram
pass over cards that were not due.

**Continue** opens that row. A workspace opens, and Continue there acts on
the workspace's own last deck. A deck starts at once, without the launch
sheet, the way it was last studied: the same depth, or a walk after a walk
(cram and skipping introductions are chosen per launch and are off).
Continue is dimmed when that depth has no cards now, even if another depth
has; tap the row to choose another. It is also dimmed while nothing has
been studied. When the last thing you did on a deck was answering an exam
the phone holds, its line reads `exam in progress (1 Dec)` and Continue
reopens that exam with your answers so far; an exam that already has its
result does not count. The phone's back button closes an open search.

On the main list, **Search** opens a search field over everything on
the phone: its own decks and workspaces, the pulled desktop copy, and every
deck inside a workspace. Inside a workspace or folder it searches the rows
that screen lists. A row matches when its name contains the query,
ignoring case. While a query is active the matching rows are listed flat,
without the workspace tree: workspaces first, then decks, each in the order
of the titles shown, wherever a deck lives. "No decks match." shows when
nothing does.
Tapping a result opens it exactly as tapping it in the list would.

**Tapping a deck** opens the launch sheet: pick the depth for this session,
and the review starts there. A long-press on a deck does nothing. The sheet
opens with a **Cram** switch above the depths. Switch it on, then pick a
depth: that one session also serves cards that are not due yet, under exactly
the rules the web app applies (see [Cramming](05-scheduling.md#cramming)).
Cram belongs to the launch and is never saved, so the switch is off again the
next time the sheet opens.

Below Cram sits **Skip introduction**. Switched on, that one session grades
every new card on first sight instead of showing it first, waiting for the
settle gap and only then asking (see
[New cards](05-scheduling.md#new-cards-an-attempt-before-theyre-tested)). The two
switches are independent: a cram over a deck you already know usually wants
both, a first pass over new material wants neither. Like Cram, it belongs to
the launch and is off again the next time the sheet opens.

Below a short centered hairline sits **Walk**, followed by a deck's exam rows
when it has an exam: Skip introduction does not apply to a walk, and Cram changes which cards it serves
(below). A walk is a review without the scheduler: you are
quizzed card by card and grade each answer, and nothing is scheduled. It is
the same walk the web app runs (see
[Walking a deck](15-the-web-app.md#walking-a-deck)). Tapping a trace deck
opens the trace itself, never this sheet. Each item shows its front; pick an
authored choice and tap **Check**, or **Reveal** (one line at a time on a
`reveal: line` card),
then grade it as in a session: **Missed it**, **Partly** or **Got it** and
then **Next** after a reveal, **Next** or **I guessed** after a correct pick, **Continue** after a
wrong one. The bar under the card is the review's (see
[Reviewing](#reviewing)): **Hint** opens a card's authored hint before the
answer, and **Skip** moves an unanswered item to the end of the walk
ungraded; on the walk's last item it is dimmed. Missed and
partly cards come back in the next walk, after the cards not yet walked. With
**Cram** on, **Walk** serves every card instead, starting after the one you
walked last. The topic's page comes before its first card the first time
each walk reaches a topic, **Ask** reaches the tutor once an answer shows (when paired
with a desktop that can run it), and the done screen's **Next walk** starts
the next pass.

## The tutorial

The menu's **Tutorial**, or the **Tutorial** button on an empty deck list,
opens the same tutorial as the web app (see
[The tutorial](15-the-web-app.md#the-tutorial)) as a walk; leaving it returns
to the deck list. It teaches the phone's own controls too: **Hide** in the
bar under a revealed answer, and **Source** on a cited card.
The tutorial and its progress live in a `tutorial` folder in the app's
private storage, beside the decks folder, and are never listed among your
decks. Its tutor offers **Ask** (when paired) but not notes or cards.

## Reviewing

The review screen is the web app's loop on a phone: reveal, then grade, or
pick a choice. A tap on an option of a choice card only selects it, and
another tap moves the selection; **Check** under the card commits the
selected option and is dimmed until one is selected, when a tap on it shows
"Pick an option first." in a small box above it (a select-all card
commits its set with **Submit**). Under the card sits the row with the
primary action (Reveal), and under that a bar of glyphs with labels for
everything else. Once the answer shows, **Missed it**, **Partly** and
**Got it** take the bar's place as three equal buttons. A tap on one picks
that grade without ending the card: the bar's glyphs come back, **Next**
stands alone in the row above them, and the pick cannot be changed.
**Next** stores the picked grade and serves the next card; the web app
grades in the same two steps. The card shows the question at the top and the answer below it; while
a plain card waits for Reveal, a small faint glyph of a person speaking
stands in the empty answer area as a cue to say the answer first; a
line-by-line card shows it until its first line is revealed. Once the card is
answered the question is drawn fainter, so the answer is what the eye lands
on. A long
question takes the room the answer is not using, so before the reveal it can
fill the card; beside a long answer it keeps 38% of the card. A choice card
that is not answered yet turns this around, because its options are on
screen with the question: the question takes the room it needs and the
options keep 38% of the card, until you check your pick (or submit a
select-all card).
Each of the two
scrolls on its own past its space: an edge that hides something fades out,
with a small chevron under the fade while there is more below. Inline code
in a question, an answer or a note is never broken across lines when it fits
on one: it moves to the next line whole. Inline code longer than one line is
shown as a code block between the text before and after it. Inline code in
the large question text is set smaller than the words around it, on the same
baseline. A fenced code
block wraps a line too long for the card, and every wrapped continuation
starts with a small dim arrow so that it is not read as a new line; a code
block with cloze blanks, and inline code shown as a block, wrap without the
arrow. A code block has no box around it: it starts at the left edge of the
text around it, in the monospace face and the colour of inline code. Question and
answer prose follows the web's alignment rule: left-aligned inside a block
that shrinks to its content and is centred in the card, so a short question
or answer sits in the middle and a wrapped paragraph reads as a left-aligned
block. A tap on the question or on the answer does nothing.

### The bar under the card

Before the answer the bar holds **Context**, **Hint** and **Skip**; once the
card is answered it holds **Context**, **Source**, **Hide**, **Ask** and
**Notes**. A glyph the current card cannot offer is dimmed in its place, so
the others do not move; a glyph no card of the sitting has offered so far is
left out. The bar is hidden while the keyboard is open, so close the
keyboard to reach it on a typing card; the grades then stand in the row
under the card.

**Context** opens the topic of a card that sits under a `#` topic in its
deck (see [Topics and sub-cards](03-the-deck-format.md#topics-and-sub-cards)):
the heading and its prose, in a sheet. The card face names the topic nowhere
else. Before the first card you ever meet from a topic, the topic is shown
once as a page in the card's place: its heading where the question stands,
its prose where the answer stands, and an empty bar. **Next** shows the card;
when the prose is longer than the screen, **Next** is switched off until
you have scrolled to its end. Every later card from the topic waits for the
glyph.

**Hint** opens the first of a card's [hints](03-the-deck-format.md#hints)
in a sheet of its own, titled **Hints**; **Next hint** adds each later hint
below the earlier ones, and reopening restores the hints already shown. The
context sheet holds no hint and the hint sheet no context: each glyph opens
its own sheet. In both, the sheet's text scrolls above a **Close** button
that stays at the bottom edge, and an edge that hides part of the text fades
out, with the chevron while there is more below. Opening a hint turns a pass on the card into Partial, so once the
card is answered the context sheet no longer offers hints, and **Got it**
under such a card is dimmed and switched off: a tap on it grades nothing
and shows, in a small box above the button, that a hint was opened. The box
closes on the next tap or after a few seconds.
Introductions
offer no hints, and the reverse half of a two-direction card carries none.

**Skip** sets an unanswered card aside for later in the session.

**Hide** covers a revealed answer so you can produce it yourself after
failing to: a sheet
rises from the answer's top edge to the bottom of the screen while the
question stays in view. On a choice card it covers the options, on a typed
check your text and its correction, on a drawing card the sketch and the
answer. **Close** at the sheet's bottom edge, or a swipe down, brings the
answer back; a tap anywhere else leaves the sheet up. A
cloze card shows its answer inside its sentence, so there **Hide** opens no
sheet: the blanks look as they did before the answer, anything revealed
under the sentence goes too, and a second tap on **Hide** or a tap on the
card fills them again. Nothing is graded differently, and the next card
starts with nothing hidden. A blank in the sentence is as wide as the word
it hides (at least eight characters), and the revealed word stands centred
inside it on one line, so revealing and hiding move nothing else. A hidden
text too long for one line keeps the short blank and wraps as text once
revealed.

**Source**, on a cited card, opens a sheet that stacks every cited path and
numbered excerpt, or its error when the excerpt is unavailable, using the
same editor-style presentation as a trace. A path is shown as the deck
cites it, and one too long for its line is cut at the start, so the file
name stays in view; a tap on the path shows it whole in a small box that
closes on the next tap. It reaches the bottom of the
session header so long lines have more room, and closes with **Close** at
its bottom edge or a swipe down. When the excerpts are longer than the
sheet, the edge that hides part of them fades out, with the chevron while
there is more below. An
excerpt from a code file never wraps, and a line wider than the screen
scrolls sideways; an excerpt from a prose file (`.md`, `.markdown`, `.txt`,
`.rst`, `.adoc`, `.org`, `.tex`) wraps its long lines under themselves
instead, as it does in the web app.

**Ask** reaches the tutor when a paired desktop answers.

**Notes** opens a card's notes in a sheet; the card itself no longer shows
them under the answer. The sheet shows one note at a time, the first when
it opens, and its title is that note's kind (Note, Tip, Important, Warning
or Caution) in the kind's colour; a long note scrolls on its own, and an edge
that hides part of it fades out, with the chevron while there is more
below. A card with
several notes gets one tab per note below the note, in reach of the thumb,
drawn as the badge's glyph in the badge's colour: a tap on a tab shows its
note, and the underlined tab is the note on screen. **Close** at the bottom
edge, or a swipe down, closes the sheet.

Only one of these sheets is open at a time.

The bar at the top names the deck, cut to one line, and counts the cards
left. **New session** on the summary starts the next sitting with the same
launch settings; after a cram launch it carries a small "cram" caption.

## Syncing with the desktop

Once paired (see [Pairing a device](19-pairing.md)), the bottom bar
carries a **sync** button: it pushes every local deck whose progress
changed, then pulls every entry the desktop lists, including entries not yet
on the phone, skipping an entry whose copy on the phone already matches the
desktop's. An entry the phone lacks the free space for is refused, and one
whose download the phone cannot apply is reported; either way the rest
still land. The app also runs one cycle in the background each time
it opens, for every entry already on the phone, once the paired desktop
answers and still serves the same root; an entry whose files did not
change on the desktop is left as it is. A
review session's summary silently pushes that deck's progress too, with
no visible step on a normal pass.

A pull replaces the files the desktop owns for that entry (its decks,
their augment, asset, and frozen exam source files) with the desktop's
current copies, verifying every source copy before anything lands; anything
the phone added on its own inside the entry is left alone and reported as
phone-only. A deck's `sources/deck-<token>/manifest.local.toml` is this
phone's own (see [Pairing a device](19-pairing.md)): it is never pulled,
survives a pull, and is not counted as phone-only. Every card arrives with its id: a card you added on the desktop
gets one there before it travels, so reviews and exam results the phone
records for it stay attached after the next pull. A member the desktop deleted stays on the phone while its
progress is not yet pushed, listed as kept, so nothing you reviewed is
lost before it reached the desktop. A conflicting deck, one whose progress changed on both sides
since the last sync, stops review of that deck and asks: keep the phone's
progress or keep the server's. Each choice names what it keeps (the
phone side's number of cards with progress, or which desktop saved it, and
when), marks the side that saved last as newer, and the side you don't keep
is lost. A
conflict that a background sync records while a review or a trace is
running does not interrupt it: the choice opens when that session ends,
whether you finish it or leave early. An entry
the desktop no longer serves stays on the phone, reviewable, listed as
orphaned, with a Remove action once you're done with it. A deck whose
progress file on the phone cannot be read is not pushed, and the next pull
puts the desktop's copy in its place, listed as replaced.

A desktop entry the phone has never pulled shows among the pulled ones, in
the same order (workspaces first, then decks, each by the name shown): its
name and size only, in a subdued row with no `⋮` menu and no review action. Tapping it pulls just that entry for the first time (**sync**
pulls it along with the rest); once it lands it becomes an ordinary entry,
reviewable like any other.

A cycle that changed what the phone holds (decks were received, removed or
renamed) and ends without needing you shows its one-line result as a brief
notice at the bottom of the screen, with a **Details** button: for example
"Synced: 3 received, 2 sent, 1 removed". A cycle that only sent your
progress to the desktop shows nothing. A cycle that
needs you (an error, a conflict, a deck the server left out, or a replaced,
refused or orphaned entry) leaves a status line above the deck list until
you open it. While the desktop cannot be reached that line reads "Sync
failed: the server is unreachable." The notice belongs to the list: it goes when you open a deck
or leave the list. While a cycle runs nothing is added to the screen: the
**Sync** glyph in the bottom bar is dimmed until it ends. Inside a
workspace that came from the paired desktop, **Sync** pushes the same
changed decks and then pulls that workspace alone. Tapping
**Details** or the status line opens the
full report: received, sent, kept,
phone-only, removed, replaced, renamed, and refused categories, plus **left out on
the server** (members inside an entry the desktop could not load) and
**not on this phone** (entries the desktop serves that this phone has
never pulled, the same ones shown as rows below the deck list).

With two or more desktops paired, the bottom bar's **Switch** opens a
sheet to choose which paired desktop's entries the picker shows below the
phone's own; the phone's own decks stay listed whichever desktop is active.
Choosing another desktop also runs the background cycle against it, as
opening the app does.

The heading over a desktop's entries and the rows of that sheet name each
desktop the way it last named itself: its profile and machine, as in
`rust@anna-laptop`, or the profile alone when the server reports no machine
name. The
phone keeps the name, so it also shows while the desktop does not answer. A
pairing whose desktop has not yet reported a name shows its address. The
heading, with the sync status line under it, stays below the top bar while
that desktop's rows scroll past.

## Workspace deadlines

A workspace's personal "ready by" date shows on its row (date, days left,
and ready percent, colored to flag urgency inside the last week or past
due) and again once you drill in, the same readout as the web picker.
Open the workspace and tap **Configure** in the bottom
bar to set, move, or clear it; the sheet holds the deadline alone today. A
plain folder of decks has no deadline, so Configure is dimmed there. It is
dimmed too in a workspace nested inside one pulled from a paired desktop,
whose desktop takes a deadline only for a top-level workspace. The date lives
in the workspace's own `alix.local.toml` (see [Workspaces](08-workspaces.md));
the phone's own offline sessions bend their scheduling toward the date
exactly as the desktop does.

A workspace pulled from a paired desktop takes its deadline from there: a
pull replaces the phone's `alix.local.toml` with the desktop's. So for such
a workspace the phone sets the date on the desktop first and writes its own
copy only once the desktop has saved it. If the desktop does not answer, the
deadline is left unchanged and a message says so. The phone's own
workspaces need no desktop.
