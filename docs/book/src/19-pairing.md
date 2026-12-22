# 19 · Pairing a device

alix's web server can lend a paired phone its AI backend for the tutor, the
exam, deck generation, and
note-taking, over `/api/remote/*`, and sync with it over `/api/sync/*`. The
phone keeps its own decks and progress. The desktop mostly computes answers;
what a paired phone can make it write is listed under
[What the remote surface does](#what-the-remote-surface-does).

## The pairing token

Every server requires its profile's pairing token and prints it at startup,
inside the pairing URL. The token lives in a file of its own,
`tokens/<profile>` in the platform's data directory (on Linux
`~/.local/share/alix/tokens/<profile>`), never in the decks folder or the
profile file. The first start of a profile, after its port is bound, mints
the token: 32 lowercase hex characters (128 random bits), in a file only your
user can read. Every later start reads the same file, so a pairing made once
keeps working across restarts.

alix writes the file as one line, `token = "<32 lowercase hex characters>"`,
readable and writable by your user only (mode 0600). When it reads the file,
the file must be TOML whose only key is `token`, holding exactly 32
lowercase hex characters; comments and blank lines are fine. The mode may
grant nothing to group or others (0600 is what alix creates; a read-only
0400 also passes). A file that breaks either rule stops the start with an
error naming the file; alix does not repair or replace it. To replace a token (for example after it leaked), delete the file
and start the profile again: the start mints a new one, and every paired
device pairs again. There is no command that changes a token.

## What the remote surface does

Nothing under `/api/remote/*` writes the server's own progress store,
session, decks, or recent list. It computes an answer and hands it back,
with three exceptions: a note or a card made from a tutor answer is also
appended to the deck's personal sidecar (`<deck>.local.md`) on the desktop
when the desktop serves that deck, and a generated exam is kept in the
served folder's `.alix/exam/remote.json` until the phone closes or replaces
it. Separately, the same token lets the phone sync: it reads the served
entries (deck files, sources, progress, and personal sidecars) and pushes
its progress documents back, which replaces the desktop's copy of that
deck's progress. A tutor question re-sends the whole conversation with every call,
since the server keeps no session for a remote client. When the stable deck
and card ids match what the desktop serves, the tutor uses the desktop's
assembled card, notes, links, frozen evidence, and allowed live source root,
just like the desktop tutor. When either id cannot be matched, the reply is
marked `card_only` and uses only the card text the phone sent; the phone names
that limit as "Answered from the card alone: the paired server could not
match this card." An AI exam is written on the desktop and fetched once to the
phone, which holds it and takes it without the desktop; the desktop only grades
the answers it is sent, and the result, any remediation cards, and what counts
as mastered stay the phone's to keep. A deck generation call hands back the
full deck text and a suggested file name; a note condense hands back up to
three lines. The phone decides where a generated deck lands on the phone;
the desktop does not save it.

See `docs/API.md`, sections 4.11 and 4.12, for the wire contract if you're
building against it.

## Pairing the mobile app

On your computer, run `alix` (or `alix profile <name>`) without `--local` and
note the pairing URL it prints. `alix profile pair <name>` prints the same
URL, QR code, and token again from the token file, whether or not the
profile is running. When the computer has no LAN address to offer, both
print `<this-machine's-IP>` in the URL instead and no QR code; put the
computer's address there yourself. On the [mobile app](18-the-mobile-app.md):

1. Open the deck list's menu (the ⋮ button), then **Settings**, and tap
   **Connected devices**.
2. Paste the printed URL into the sheet and tap **Pair**.

The app checks the server before saving anything, so a bad paste or an
unreachable desktop never gets stored silently. It shows one inline line
naming what went wrong:

- an unparseable paste: `that does not look like an alix pairing URL`
- a desktop it can't reach, or one whose reply is not a valid one:
  `no alix answered at <host>:<port>`. The app needs the desktop's version
  reply to carry both `version` and `root_id`; a reply without either is
  treated as no answer.
- a desktop that answers but rejects the token (most often a profile whose
  token file was deleted, so its next start minted a new token):
  `alix answered but refused this token. Copy a fresh pairing URL from the server.`
- a desktop whose root id the app cannot use:
  `this server's root id is malformed`

On success the sheet closes with a note of which server you paired with. The
same **Connected devices** row reopens the sheet later, now showing the
server's name (`host:port` when it reports none) and an **Unpair** button; unpairing only clears the
saved config, nothing else on the phone changes.

## What's borrowed once paired

Once paired, review gains things it doesn't have offline:

- An **Ask** button, a speech bubble in the bottom bar,
  shown once you've attempted the current card (revealed
  it, picked a choice, submitted a typed answer, or walked all its lines)
  but not before: the same attempt-first rule the web tutor follows. It opens
  the same question/answer flow as the desktop tutor: replies render with the
  card's own content grammar (code blocks, checklists, tables, quotations),
  and **Make this a card** and **Make this a note** enable once an answer
  exists that nothing was made from yet. A note condenses the exchanges
  since the last note into key points and appends them to the deck's
  personal sidecar, `<deck>.local.md`, on the phone and, when the desktop
  serves that deck, on the desktop too, so the next sync pull carries the
  same note back rather than a sidecar without it (an empty result says so
  rather than doing nothing silently). A card you add from a draft is
  minted on the desktop the same way when it serves the deck, and the phone
  records it under the id the desktop hands back, so the next pull keeps
  it. Pressing **Add** locks the draft's fields. A refusal (a duplicate,
  or a malformed card) adds nothing on the phone, says so, and unlocks the
  draft for editing. When no answer arrives, the phone says the card may
  already be on the desktop and keeps the fields locked: tapping **Add**
  again sends the same card, and if the desktop already kept it, it hands
  that card back and the phone records it. For
  a deck the desktop does not serve, the card is minted on the phone alone
  and stays there. Every question re-sends the whole
  exchange to the paired desktop (the server keeps no session of its own
  for a remote turn). The
  conversation belongs to the card, not the sheet: closing the sheet while
  the desktop is still working loses nothing, the answer or note lands
  anyway, a note saved with the sheet closed is announced on the review
  screen, and reopening the sheet shows the whole transcript and a question
  you had typed but not yet sent. Moving to
  another card starts a fresh conversation; while the previous card's note
  or card draft is still being made, the new card's tutor says so and
  waits, since the desktop makes one thing at a time. A desktop restarted
  mid-call forgets the call; the phone reports it as failed (the question
  goes back into the chat box) rather than waiting for a result that will
  never come.
- An exam row on a deck's launch sheet, for a fact deck that declares
  exam material, with an **Only what needs work** switch (on by default,
  disabled once every topic has passed). **Generate exam** has the desktop
  write the exam; the app fetches it while it is open and can reach the
  desktop, or the next time it starts there, and the row then reads **Take
  exam**. The exam opens full-screen from the phone's own copy, with no desktop:
  one question at a time. Submitting sends the answers to the desktop for
  grading, which shows the points count, each topic's count, a
  Pass/Partial/Fail breakdown per question and, when an answer missed key
  points, a **Turn the gaps into cards** button. Every result and any
  remediation cards land in the phone's own progress store, exactly like an
  offline grade: the desktop grades, the phone keeps the result.
  [The exam chapter](12-the-ai-exam.md#sitting-the-exam) lists what the rows say,
  how to discard an exam, and what happens when the deck changed since the exam
  was written (a stale exam is not graded and can only be discarded; a
  deck that changes while the desktop grades gives a result that is shown
  and not recorded).

A [trace deck](13-trace-decks.md) runs entirely on-device: predict, reveal,
and self-grade each checkpoint. It has no AI exam or paired-only capstone.

The bottom bar's **Add** becomes usable: give it a URL and
optional guidance, the desktop generates the deck text the same way
`alix deck generate` does, then the phone asks where to save it (an in-app
folder browser) and writes it under a collision-free file name. Add is always in the bar and
stays dimmed until the phone has confirmed the paired desktop is reachable.

The Ask button and writing an exam both depend on the phone having confirmed
the paired desktop is reachable; there is no
retry chrome for a dead server: the Ask button simply is not there,
and the **Generate exam** row is disabled with a short hint (an exam already
fetched stays open, and only grading it and turning its gaps into cards need
the desktop; one still waiting on the desktop is fetched the next time the app
is open and reaches it). The phone checks the desktop when the deck list opens,
and again when you return to it from a folder or after the pairing sheet. The
desktop writes the exam from its own copy of the deck's frozen sources; the
phone reads the copy a pull carried to it (`sources/deck-<token>/`) to tell
which topics have sources and whether a result still matches the material. The
roots file beside them, `manifest.local.toml`, names folders on one machine and
is never synced in either direction.

If the desktop answers but rejects the token partway through a review, an
exam, a note, or a generation (the restart case above, caught mid-session
instead of at pairing time), the phone shows one SnackBar: "Pairing expired.
Pair again from Settings → Connected devices." On the review screen it
carries a **Re-pair** action that reopens the pairing sheet directly; the
exam screen and the tutor sheet show the same line inside the screen instead,
so there you follow the message's own instruction. An exam already fetched and
your answers stay on the phone and you can keep answering; grading it needs the
new pairing. Because the token file survives restarts, this happens only
after the token was replaced.

## Security posture

This is plain HTTP on your local network. The bearer token guards against
someone stumbling onto the server by accident, not against a hostile
network: anyone already on your LAN who gets hold of the token can use it.
The token is not scoped to the phone's calls: it authorizes the whole
`/api/*` surface, including reading the served decks, progress, and personal
sidecars through sync and replacing a deck's progress with a pushed document.
For anything beyond your own LAN, put alix behind a VPN or a reverse proxy;
alix itself will not grow TLS or accounts.

An `/api/*` request whose `Origin` header does not name the request's own
`Host` is refused with 403, so a reverse proxy must forward the browser's
`Host` header unchanged. This check does not stop DNS rebinding: a site that
tricks your browser into treating its name as your machine's address can load
the page, but every `/api/*` request still needs the token, which that site
does not have.
