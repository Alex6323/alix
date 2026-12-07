# 1 · Why `alix` exists

Most study tools are built to help you **remember**. `alix` is built to help you
**understand**, and the gap between those two is the reason it exists.

Spaced repetition is one of the few genuinely proven ideas in learning: review a
fact just as you're about to forget it, and it sticks. Tools like Anki turned
that into a daily habit for millions. But they share a blind spot. They optimize
the *retention of isolated facts*, and they quietly accept a failure mode every
serious user eventually feels: you can answer every card correctly and still not
understand the thing. Recognizing an answer is not the same skill as being able
to derive it, explain it, or see why it follows. You can have a deck at 100% and
a head full of trivia you can't actually use.

`alix` starts from that gap. It keeps the proven core (drilling facts on a spaced
schedule) but treats it as only the first step: the part that *loads* the raw
material. On top of it sit two things ordinary flashcards can't do.

**Traces** teach you to follow a mechanism, not just recall a fact. A trace is a
path along a real chain of reasoning through a real source (a data flow through
code, the steps of a proof, the clauses of a contract) where at each step you
predict what comes next *before* it's revealed. It trains the thing experts
actually have: not a bag of facts, but the chain of *because this, therefore
that*.

**The exam** checks that you understood, not that you memorized. Once you've
drilled a topic, `alix` examines you with fresh questions generated from the
source material itself, never from your cards, because grading you on your own
cards is circular and trivially passable. An AI examiner reads your answers
against the source and decides whether you've actually got it. Only then does the
topic count as *passed*, and once every topic of a deck has passed, the deck
unlocks what depends on it; a
full exam with every answer right marks it *mastered*.

That last word is load-bearing. **`alix` only calls something mastered when your
understanding has been tested against the ground truth and held up.** A green
checkmark you didn't earn is worse than none (it's false confidence) so the
examiner is built to be a real examiner, not a flatterer.

## Who this is for

`alix` asks more of you than a flashcard app, and gives more back. It removes the
tedious part (an AI can generate decks, build traces, and lay out a whole
curriculum from sources you point it at) but the work it asks of *you* is
harder: predicting, explaining, deriving, being examined. It's a power tool for
people who want to understand something difficult on purpose and want proof that
they do: a new codebase, a field, a hard paper. If you mainly want to cram names
and dates, a simpler tool will serve you better.

## The bet

There's a wager underneath all of this. As AI gets better at holding and
retrieving facts, the scarce thing for a human mind shifts: away from
*retention*, toward *understanding and judgment*. The facts you can always look
up. What you can't outsource is the structure in your own head: reasoning through
a problem, knowing when an answer is wrong, moving fast because you genuinely
grasp the terrain. `alix` is a tool for deliberately building that structure, and
for using AI not to do your thinking, but to teach and to test it.

The rest of this book is how.
