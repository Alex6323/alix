# 4 · Reveal & session depths

How a card is checked isn't one setting you pick per card. It falls out of two
independent things:

- **Reveal-method** (*how the answer is uncovered*): authored per card (or
  deck-wide) with `reveal:`, because only the author knows the answer's shape.
- **Session depth** (*how deeply you're asked to retrieve it*): chosen per
  session (Recognize, Recall, or Reconstruct), because only you know how well you
  want to know this material right now. It isn't a deck directive, and not
  personal config either: it's a property of the session you start.

alix derives the concrete check from the pair, so you never hand-write "type this
one" or "explain that one." Keeping them separate keeps *presentation* (the
author's job) apart from *how deep you're drilling* (your call, per session).

## The reveal-method axis: `reveal:`

Two ways to uncover an answer. Set it deck-wide with a `reveal:` line in the
frontmatter, or per card with a `<!-- reveal: ... -->` directive (default `flip`):

- **flip** *(default)*: the whole answer is revealed at once.
- **line**: the answer is revealed one line at a time, for ordered material
  (lyrics, a sequence of steps). Pair it with `review: sequential` in the
  frontmatter to walk the deck top to bottom.

A card becomes **cloze** (a gap to fill) when a `blank:` directive hides a
span of the text directly above it; the directive is the trigger, never a `reveal:` value.
See [cloze cards](06-cloze-direction-images.md).

```
## Stage every change in git, including deletions?
git add -A

## Recite the opening.
Now is the winter of our discontent
Made glorious summer by this sun of York
<!-- reveal: line -->
```

A per-card `<!-- reveal: -->` overrides the deck's; the deck's overrides the
default. It's a review property, not content, so it's not part of a card's
identity: adding or changing it never resets progress.

## Session depths: Recognize, Recall, Reconstruct

Every review session runs at one of three independent depths, picked when you
start it with the web picker's **Depth…** button, which opens a menu
of the three (on the keyboard: `v`, then `1`/`2`/`3`; `Esc` cancels; rebindable in
[`[keys.picker]`](16-configuration.md)). The menu also carries the **cram**
tick-box (`c`); see [Cramming](05-scheduling.md), the **confidence** tick-box
(`f`; [Confidence tracking](15-the-web-app.md#confidence-tracking)), a **skip intro**
tick-box (`s`) that grades never-seen cards at once instead of introducing
them first (for this launch only), **Walk** (`w`), a
review without the scheduler ([Walking a deck](15-the-web-app.md#walking-a-deck)).
A deck's exam is started from the picker footer's exam chip (`x`; **Generate
exam**, then **Take exam** once it is written), not from this menu ([The AI exam](12-the-ai-exam.md)). The main button repeats the
deck's last launch, remembered per deck: **Learn** at its last depth, or
**Walk** after a walk. The first time you ever open a
deck, that default is Recognize only when every card has a genuine
multiple-choice pick ready to go: authored choice options (an invoked task
list), AI-generated distractors (`alix deck augment --target choices`, or the
web Augment screen), or a [card table's](03-the-deck-format.md) own column. If
even one card has no buildable pick, the default is Recall.

- **Recognize**: **pick-only**, and scheduled on its own FSRS state at a laxer
  desired retention (`recognize_retention`, default 0.85), because recognition
  holds far longer than production. It's a genuine multiple-choice
  pick, built from a card's authored choice options (an invoked task list;
  `choices: multiple` asks for every correct option, graded all-or-nothing), the
  deck's cached AI distractors (`alix deck augment --target choices`), or, for
  a [card table's](03-the-deck-format.md) rows, the other rows of the same
  column: a cloze card asks you to pick its gap, a line card to pick the whole
  sequence in the right order. Only recognizable cards (the ones with a buildable
  pick) are scheduled, so a Recognize session never falls back to a plain reveal,
  which would just be a Recall in disguise. Options are never sampled across
  unrelated cards; a table column is the one sanctioned pool, because its rows
  answer the same question by construction. A deck with no authored options, no
  cached distractors, and no table has nothing to recognize: the picker greys
  the Recognize depth out until a card carries options or you run the augment.
  A correct
  pick grades the card at Recognize; a quiet **"I guessed"** link right after lets
  you undo that, re-queuing it. A wrong pick shows which option was right, then
  **Continue** re-queues it too.
- **Recall** *(the default)*: the classic flashcard. Bring the answer to mind,
  reveal it, and self-grade. Its own FSRS schedule.
- **Reconstruct**: produce the answer in full, on its **own independent FSRS
  schedule** per card. Recall and Reconstruct are two separate practices, so a
  card can be due for one and not the other; the pass-only downward credit
  that flows to every shallower schedule is covered in
  [Scheduling](05-scheduling.md).

Nothing climbs or descends between depths on its own: a card's Recall and
Reconstruct schedules just sit there side by side, and which one you exercise is
entirely your call each time you start a session.

## What you actually get: reveal + depth combined

The check derives from the reveal-method and the depth:

- **At Recall**, a `flip` or `cloze` card **reveals** and you self-grade; a `line`
  card reveals line by line, then you self-grade.
- **At Reconstruct**, you **produce** it: a `cloze` card has you **type** the gap
  in place; a card with a short, single-line answer has you **type** it; a
  `line`-reveal card has you **type each line in turn**; a card with a richer,
  multi-line answer becomes an **explain** prompt whose back lines are the **key
  points** you self-grade against.

A typed check normalizes both sides (case, whitespace, trailing punctuation) and
compares exactly, with no edit-distance tolerance, then shows the diff. The
automated comparison is evidence, not the verdict: grading is still yours, so a
mismatch you recognize as a typo (not a wrong answer) can still be graded Got it.

Grading is always the same three (**missed it** / **partly** / **got it**),
feeding FSRS *Again* / *Hard* / *Good*. A grade is picked first and stored
by **Next**, on the web and on the phone. See the [scheduling
chapter](05-scheduling.md) for how Recall and Reconstruct's independent schedules
work, and how badges summarize a deck's progress at each depth.

## Math during review

The adult web app, kids web app, and mobile app all display the same
Rust-rendered SVG for authored [LaTeX math](03-the-deck-format.md#latex-math).
Inline formulas follow the text baseline and display formulas are centered and
scaled to the card width. They inherit the current text color and add no
background rectangle.

A cloze marker may sit inside math:

```markdown
## Complete the identity.
$$a^2 - b^2 = (a-b)(a+b)$$
<!-- blank: span hidden="(a-b)" -->
<!-- blank: span hidden="(a+b)" -->
```

During review, the active hole renders as a boxed question mark and another
hidden hole as a boxed ellipsis inside the formula. The substitution is display
only and never reveals either answer. If RaTeX rejects a recognized formula,
review shows its source plus "math could not render" rather than a blank or a
plausible substitute.

### explain: the self-graded Reconstruct check

The Reconstruct check for a rich (multi-line) answer is an open prompt: the back
lines are the **key points** a good answer should cover, not a string to
reproduce. You optionally type an explanation (never checked, just there to make
you commit before you peek), reveal the points, and grade whether you hit them.
It's for cards aimed at *understanding* rather than exact recall, and it's the
everyday, self-graded tier beneath the AI exam (a later chapter).

```
## Explain why spaced repetition beats massed review.
Retrieval just before forgetting strengthens memory the most.
Spacing forces effortful recall; cramming lets you coast on short-term memory.
```

The reveal is a **checklist** by default: every multi-line explain card ticks
against its own answer lines as the rubric, and the grade is *derived* from the
coverage (all covered → got it, some → partly, none → missed it), a per-claim
check rather than a gut call. `alix deck augment <deck> --target keypoints`
replaces that rubric with model-written claims distilled from the card, which
usually tick more cleanly than prose lines. Atomic-answer cards get no key
points and keep the plain reveal.

A different augment target, `alix deck augment <deck> --target format`, instead
*reshapes* a badly-shaped card (a list crammed into one prose answer, say) into
clean display lines, non-destructively: it changes how the card is shown, not the
deck file or how it's graded.

## The check badge

In the web frontend a small badge at the top of the card, above the question,
names the check you're doing right now (`flip`, `line`, `typing`, `typing · line`, `choice`, or
`explain`), so how you'll
interact is clear before you commit. It badges the *present* interaction, not
the depth: a Recognize pick shows `choice` whatever the card's own mode is.

A brand-new (introduction) card is prefixed `new · ` and names its on-ramp rather
than a check, because no check is happening yet on a card you're only meeting:
`new · choice` when it offers options, `new · draw` on a sketch card, and
`new · reveal` otherwise.

## Draw instead of type: `input: draw`

`input:` is a third, separate axis: it changes how you *produce* an answer, not
how it's graded. `draw` swaps the usual typed/reveal input for a canvas: instead
of typing (or just reading) the answer, you draw or handwrite it, then self-grade
against the card's normal reveal.

Two ways to reach it:

- **Draw-only cards.** Set it deck-wide with `input: draw` in the frontmatter, or
  per card with `<!-- input: draw -->`, when the answer *can't* be typed (a
  diagram, a circuit, a piece of notation). The reveal is whatever the card
  already uses: a `![](...)` image on the answer side, or an explain card's
  key points. An authored draw card uses the canvas, and the per-device toggle
  below can't turn it off (you can't type a diagram). The one exception is a
  cloze card in the desktop web app, which ignores both the directive and the
  toggle and serves the typed check.
- **The per-device toggle.** For a card that *can* be typed, the web ☰ menu's
  **Draw answers** switch lets you answer on the canvas anyway, for the retention
  of writing by hand, without changing the deck file. It's remembered per browser.

Grading a draw card is entirely **self-reported**: there's no OCR or vision model
reading the canvas, so it works like a self-graded flip/explain card. You judge
your own drawing against the reveal. In this version `input:` is honored on
**self-graded** checks only (a `flip` reveal or an explain); it's ignored
elsewhere, and the desktop web app also ignores `input: draw` on any cloze
card, authored or defaulted. One case needs no directive on mobile: a cloze
hole cut out of a formula defaults to the sketch canvas there.

---

To drop a card mid-session, choose **Remove card** in the review menu (or a
`remove` key, if you bind one) instead of grading it: it leaves the session and
is deleted from the deck file right away.
