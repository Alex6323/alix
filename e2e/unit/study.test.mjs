import assert from "node:assert/strict";
import test from "node:test";

import {
  applyStudyState,
  createModel,
  currentScreen,
  enterPicker,
  filledSteps,
  questionAt,
  revealStepCount,
} from "../../web/alix/review/model.js";
import { createStudy, modeTag } from "../../web/alix/review/study.js";
import { hit, hitOutsideField, label } from "../../web/alix/review/dom.js";

function harness() {
  const traces = [];
  let renders = 0;
  const study = createStudy({
    api: async () => ({}),
    post: (body) => ({ method: "POST", body }),
    storage: { getItem: () => null, setItem: () => {} },
    model: { create: createModel, applyStudyState, currentScreen, enterPicker, filledSteps, questionAt, revealStepCount },
    rerender: () => renders++,
    traceData: () => null,
    replaceTraceSession: (trace) => traces.push(trace),
    openTutor: () => {},
    startExam: () => {},
    closeMenu: () => {},
    timers: {},
    ui: {},
  });
  return { renders: () => renders, study, traces };
}

function node(tag = "div", cls = null, text = "") {
  return {
    tag,
    cls,
    textContent: text,
    innerHTML: "",
    hidden: false,
    disabled: false,
    children: [],
    style: {},
    dataset: {},
    classList: { add() {}, remove() {} },
    appendChild(child) {
      this.children.push(child);
      return child;
    },
  };
}

// Enough of the DOM surface for the summary screen, plus a hand-cranked
// interval so the due poll fires exactly when the test says so.
function summaryHarness(state, pending) {
  const stage = node();
  const chips = [];
  const ticks = [];
  const calls = [];
  const posts = [];
  let study;
  study = createStudy({
    api: async (path, init) => {
      calls.push(path);
      posts.push(init);
      return pending;
    },
    post: (body) => ({ method: "POST", body }),
    storage: { getItem: () => null, setItem: () => {} },
    model: { create: createModel, applyStudyState, currentScreen, enterPicker, filledSteps, questionAt, revealStepCount },
    rerender: () => study.render(),
    traceData: () => null,
    replaceTraceSession: () => {},
    openTutor: () => {},
    startExam: () => {},
    closeMenu: () => {},
    lastDeck: () => "deck.md",
    timers: {
      setInterval: (fn) => {
        ticks.push(fn);
        return ticks.length;
      },
      clearInterval: () => {},
    },
    ui: {
      el: (tag, cls, text) => node(tag, cls, text),
      chip: (text, cls, onClick) => {
        const c = node("button", cls, text);
        c.onClick = onClick;
        chips.push(c);
        return c;
      },
      stage,
      deckEl: node(),
      histEl: node(),
      scoreEl: node(),
      menuWrap: node(),
      headerBreadcrumb: () => {},
      setMenuContext: () => {},
      label: () => "",
      document: { querySelector: () => null },
      window: {},
    },
  });
  study.apply(state);
  const note = () => stage.children[0].children.find((c) => c.cls === "remark");
  const rows = () =>
    stage.children[0].children
      .filter((c) => c.cls === "row")
      .map((r) => ({ label: r.children[0].textContent, value: r.children[1].textContent }));
  const continueChip = () => chips.find((c) => c.textContent === "Continue");
  return { study, note, rows, continueChip, chips, tick: () => ticks[0](), calls, posts };
}

const DONE = {
  kind: "review",
  phase: "done",
  label: "Facts",
  card: null,
  reviews: 0,
  passed: 0,
  failed: 0,
  introduced: 3,
  due_left: 2,
  new_left: 5,
  met_total: 24,
  deck_total: 88,
  can_restart: false,
  next_due_ms: Date.now() + 240_000,
};

test("the summary reports the deck's standing beside the sitting's count", () => {
  const run = summaryHarness(DONE, null);
  const rows = run.rows();

  assert.equal(rows[0].label, "introduced (24 of 88 in the deck)");
  assert.equal(rows[0].value, "3", "the value column stays this sitting's count");
});

test("an expired settle gap arms the summary instead of starting the card", async () => {
  const ready = { ...DONE, phase: "review", card: { id: "card-1" }, remaining: 1 };
  const run = summaryHarness(DONE, ready);

  assert.match(run.note().textContent, /Next due in 4 min\./, "the countdown renders first");
  assert.equal(run.continueChip().disabled, true, "nothing is servable yet");

  run.tick();
  await new Promise((resolve) => setImmediate(resolve));

  assert.equal(run.study.screen(), "summary", "the summary must not navigate on a timer");
  assert.equal(run.study.state().phase, "done", "the found card is not applied");
  assert.equal(run.continueChip().disabled, false, "Continue is armed instead");
  assert.equal(run.note().textContent, "Ready when you are.");
});

test("study owns accepted state publication and screen selection", () => {
  const run = harness();
  const review = {
    kind: "review",
    phase: "review",
    label: "Facts",
    remaining: 3,
    card: { id: "card-1" },
  };

  run.study.apply(review);

  assert.equal(run.study.state(), review);
  assert.equal(run.study.screen(), "study");
  assert.deepEqual(run.traces, [null]);
  assert.equal(run.renders(), 1);

  const done = { ...review, phase: "done", card: null };
  run.study.apply(done);

  assert.equal(run.study.state(), done);
  assert.equal(run.study.screen(), "summary");
  assert.equal(run.renders(), 2);
});

test("the same load warning surfaces again for a later deck", () => {
  const notices = [];
  const document = { getElementById: () => null, querySelectorAll: () => [] };
  const window = { removeEventListener: () => {} };
  const study = createStudy({
    api: async () => ({}),
    post: (body) => ({ method: "POST", body }),
    storage: { getItem: () => null, setItem: () => {} },
    model: { create: createModel, applyStudyState, currentScreen, enterPicker, filledSteps, questionAt, revealStepCount },
    rerender: () => {},
    traceData: () => null,
    replaceTraceSession: () => {},
    openTutor: () => {},
    startExam: () => {},
    closeMenu: () => {},
    notice: (message) => notices.push(message),
    timers: {},
    ui: { document, window },
  });
  const warning =
    "1 frozen diagram(s) did not resolve and fall back to source; run `alix doctor` for details";
  const state = (label, loadWarnings) => ({
    kind: "review",
    phase: "done",
    label,
    load_warnings: loadWarnings,
    save_error: null,
  });

  study.apply(state("first.md", [warning]));
  study.prepareRender();
  study.apply(state("picker", []));
  study.prepareRender();
  study.apply(state("second.md", [warning]));
  study.prepareRender();

  assert.deepEqual(
    notices,
    [warning, warning],
    "each newly opened deck gets its own one-shot warning even when the text matches",
  );
});

test("the badge names provenance and the interaction actually on screen", () => {
  const cases = [
    [{ mode: "flip" }, "flip"],
    [{ mode: "typeline" }, "typing · line"],
    [{ mode: "flip", choices: true }, "choice"],
    // An introduction card never runs the depth's check: it picks, draws, or reveals.
    [{ mode: "flip", introducing: true }, "new · reveal"],
    [{ mode: "typing", introducing: true }, "new · reveal"],
    [{ mode: "flip", introducing: true, choices: true }, "new · choice"],
    [{ mode: "flip", introducing: true, draw: true }, "new · draw"],
  ];
  for (const [state, want] of cases) {
    assert.equal(modeTag(state), want, `badge for ${JSON.stringify(state)}`);
  }
});

test("the Recall chip carries the sitting's scope so a re-select cannot widen it", async () => {
  const run = summaryHarness(
    {
      ...DONE,
      topology: "order",
      region: "intro",
      recognize_gap: { recall: 4 },
    },
    DONE,
  );

  const recall = run.chips.find((c) => c.textContent === "Continue at Recall");
  assert.ok(recall, "a drained sitting with a Recall gap offers the chip");

  recall.onClick();
  await new Promise((resolve) => setImmediate(resolve));

  assert.equal(run.calls[run.calls.length - 1], "/api/select");
  assert.deepEqual(run.posts[run.posts.length - 1].body, {
    deck: "deck.md",
    topology: "order",
    region: "intro",
    depth: "recall",
  });
});

test("a finished walk offers Next walk, which restarts the walk", async () => {
  const done = { kind: "walk", phase: "done", label: "Facts", card: null, position: 2, total: 2 };
  const run = summaryHarness(done, done);
  const labels = run.chips.map((c) => c.textContent);
  assert.deepEqual(labels, ["Next walk", "Leave"], `done-screen chips: ${labels.join(", ")}`);
  assert.equal(run.chips[0].cls, "primary", "Next walk is the primary action");
  assert.equal(run.rows().length, 1, "one walked row");
  assert.deepEqual(run.rows()[0], { label: "walked", value: "2" });

  run.chips[0].onClick();
  await Promise.resolve();
  assert.deepEqual(run.calls, ["/api/walk/restart"], `calls: ${run.calls.join(", ")}`);
});

function keyHarness(state, keys, browseKeys, replies = {}) {
  const calls = [];
  let chips = [];
  const study = createStudy({
    api: (path, opts) => {
      calls.push(opts?.body?.grade ? `${path} ${opts.body.grade}` : path);
      if (path in replies) return Promise.resolve(replies[path]);
      return path === "/api/browse"
        ? Promise.resolve({ cards: [{}, {}], label: "Facts" })
        : new Promise(() => {});
    },
    fetchApi: (path) => { calls.push(path); return Promise.resolve({}); },
    post: (body) => ({ method: "POST", body }),
    storage: { getItem: () => null, setItem: () => {} },
    model: { create: createModel, applyStudyState, currentScreen, enterPicker, filledSteps, questionAt, revealStepCount },
    rerender: () => {},
    traceData: () => null,
    replaceTraceSession: () => {},
    openTutor: () => {},
    startExam: () => {},
    closeMenu: () => {},
    timers: {},
    ui: {
      hit,
      hitOutsideField,
      label,
      chip: (text, cls, onClick) => {
        const c = { text, cls, onClick, disabled: false };
        chips.push(c);
        return c;
      },
      clearLegendSides: () => { chips = []; },
      setMenuContext: () => {},
      document: { getElementById: () => null, querySelector: () => null, querySelectorAll: () => [] },
      legend: { innerHTML: "" },
      legendLeft: {},
      legendRight: {},
    },
  });
  study.setKeys(keys);
  if (browseKeys) study.setBrowseKeys(browseKeys);
  study.apply(state);
  const press = (key, target = { tagName: "BODY" }) =>
    study.handleKey({ key, ctrlKey: false, target, preventDefault() {} });
  const offered = () => chips.map((c) => c.text).filter((t) => !["Ask", "Leave"].includes(t));
  const click = (text) => chips.find((c) => c.text === text).onClick();
  const chipNamed = (text) => chips.find((c) => c.text === text);
  return { calls, press, study, offered, click, chipNamed };
}

const plain = (k) => [{ k, ctrl: false }];

test("a rebound quit leaves the session on its key and Escape no longer does", () => {
  const run = keyHarness({ kind: "review", phase: "done", label: "Facts", card: null }, { quit: plain("q") });

  run.press("Escape");
  assert.deepEqual(run.calls, [], "Escape is not the quit key any more");

  run.press("q");
  assert.deepEqual(run.calls, ["/api/deselect"], "q leaves");
});

test("a plain-character quit key typed into an answer field stays text", () => {
  const typing = {
    kind: "review",
    phase: "review",
    label: "Facts",
    mode: "typing",
    card: { id: "card-1", answer_steps: [{ kind: "line" }] },
  };
  const run = keyHarness(typing, { quit: plain("q") });

  run.press("q", { tagName: "INPUT" });
  assert.deepEqual(run.calls, [], `q in a field left the session: ${run.calls.join(", ")}`);
});

test("a walked answer takes the grade keys its pick allows, and continue only after a pick", () => {
  const keys = { reveal: plain(" "), cont: plain("z"), failed: plain("1"), partly: plain("2"), passed: plain("3") };
  const answer = (pick) => ({ kind: "walk", phase: "answer", label: "Facts", card: { id: "card-1" }, position: 1, total: 2, ...(pick ? { pick } : {}) });
  const rows = [
    [undefined, ["Enter", "z", "2", "1", "3", "z"], ["/api/walk/grade partly"]],
    ["correct", ["Enter", "2", "3", "z", "1"], ["/api/walk/grade passed", "/api/walk/grade failed"]],
    ["wrong", ["Enter", "1", "2", "3", "z"], ["/api/walk/grade failed"]],
  ];
  for (const [pick, presses, expected] of rows) {
    const run = keyHarness(answer(pick), keys);
    for (const key of presses) run.press(key);
    assert.deepEqual(run.calls, expected, `pick=${pick}: ${presses.join(" ")} -> ${run.calls.join(", ")}`);
  }
});

const settled = () => new Promise((resolve) => setTimeout(resolve, 0));
const GRADE_KEYS = { reveal: plain("r"), cont: plain("z"), failed: plain("1"), partly: plain("2"), passed: plain("3") };
const TRIO = ["Missed it", "Partly", "Got it"];
const flipCard = { id: "card-1", answer_steps: [{ kind: "line" }] };
const lineCard = { id: "card-1", answer_steps: [{ kind: "line" }, { kind: "line" }] };
const reviewOf = (extra = {}) => ({ kind: "review", phase: "review", label: "Facts", mode: "flip", card: flipCard, study_revision: 1, ...extra });
const walkAnswer = (extra = {}) => ({ kind: "walk", phase: "answer", label: "Facts", mode: "flip", card: flipCard, position: 1, total: 2, ...extra });
// Each row brings one surface to its three grades and names the request a
// grade travels on there.
const GRADED_SURFACES = [
  ["a revealed plain card", async () => { const run = keyHarness(reviewOf(), GRADE_KEYS); run.press("r"); return run; }, "/api/grade"],
  ["a line card with its last line revealed", async () => {
    const run = keyHarness(reviewOf({ mode: "line", card: lineCard }), GRADE_KEYS);
    run.press("r");
    assert.deepEqual(run.offered(), ["Reveal next"], "one line of two is not gradeable yet");
    run.press("r");
    return run;
  }, "/api/grade"],
  ["a walked answer", async () => {
    const run = keyHarness(walkAnswer({ phase: "front" }), GRADE_KEYS, null, { "/api/walk/reveal": walkAnswer() });
    run.press("r");
    await settled();
    run.calls.length = 0;
    return run;
  }, "/api/walk/grade"],
];

test("a clicked grade is a pick that sends nothing, and Next sends that pick", async () => {
  for (const [surface, open, path] of GRADED_SURFACES) {
    for (const [chipText, grade] of [["Missed it", "failed"], ["Partly", "partly"], ["Got it", "passed"]]) {
      const run = await open();
      assert.deepEqual(run.offered(), TRIO, `${surface}: the three grades are offered first`);

      run.click(chipText);
      assert.deepEqual(run.calls, [], `${surface}: a click on ${chipText} sent ${run.calls.join(", ")}`);
      assert.deepEqual(run.offered(), ["Next"], `${surface}: ${chipText} left ${run.offered().join(", ")}`);

      run.click("Next");
      assert.deepEqual(run.calls, [`${path} ${grade}`], `${surface}: Next after ${chipText} sent ${run.calls.join(", ")}`);
    }
  }
});

test("a grade key picks, the continue key sends the pick, and a later grade key changes nothing", async () => {
  for (const [surface, open, path] of GRADED_SURFACES) {
    const run = await open();
    run.press("z");
    assert.deepEqual(run.calls, [], `${surface}: the continue key before a pick sent ${run.calls.join(", ")}`);
    assert.deepEqual(run.offered(), TRIO, `${surface}: the continue key before a pick changed the row`);

    run.press("2");
    assert.deepEqual(run.calls, [], `${surface}: the grade key sent ${run.calls.join(", ")}`);
    assert.deepEqual(run.offered(), ["Next"], `${surface}: the grade key left ${run.offered().join(", ")}`);

    run.press("3");
    run.press("1");
    assert.deepEqual(run.calls, [], `${surface}: a grade key after the pick sent ${run.calls.join(", ")}`);

    run.press("z");
    assert.deepEqual(run.calls, [`${path} partly`], `${surface}: the continue key sent ${run.calls.join(", ")}`);
  }
});

test("a pick is not carried to the next served card", async () => {
  for (const [surface, open] of GRADED_SURFACES) {
    const run = await open();
    run.press("3");
    assert.deepEqual(run.offered(), ["Next"], `${surface}: picked`);

    const walking = run.study.state().kind === "walk";
    run.study.apply(walking ? walkAnswer({ phase: "front", card: { ...flipCard, id: "card-2" }, position: 2 }) : reviewOf({ card: { ...flipCard, id: "card-2" }, study_revision: 2 }));
    run.press("r");
    await settled();
    run.calls.length = 0;
    assert.deepEqual(run.offered(), TRIO, `${surface}: the next card opened with ${run.offered().join(", ")}`);
    run.press("z");
    assert.deepEqual(run.calls, [], `${surface}: the old pick was sent for the next card: ${run.calls.join(", ")}`);
  }
});

const HINT_REASON = "A hint was opened, so the top grade is off for this card.";
const hintedCard = { ...flipCard, hints: [[{ text: "Think north." }]] };
// Each row opens a hint (or not) before the answer, then brings the surface
// to its three grades.
const hintedSurface = (walking, withHint) => async () => {
  const front = walking ? walkAnswer({ phase: "front", card: hintedCard }) : reviewOf({ card: hintedCard });
  const run = keyHarness(front, GRADE_KEYS, null, { "/api/walk/reveal": walkAnswer({ card: hintedCard }) });
  if (withHint) { run.study.openHints(); await settled(); }
  run.press("r");
  await settled();
  run.calls.length = 0;
  return run;
};

test("after a hint Got it is switched off with its reason, by click and by key, and the other two still pick", async () => {
  for (const [surface, walking, path] of [["a reviewed card", false, "/api/grade"], ["a walked card", true, "/api/walk/grade"]]) {
    const off = await hintedSurface(walking, true)();
    assert.deepEqual(off.offered(), TRIO, `${surface}: the row after a hint is ${off.offered().join(", ")}`);
    assert.equal(off.chipNamed("Got it").disabled, true, `${surface}: Got it stayed live after a hint`);
    assert.equal(off.chipNamed("Got it").title, HINT_REASON, `${surface}: the off button says "${off.chipNamed("Got it").title}"`);
    assert.equal(off.chipNamed("Partly").disabled, false, `${surface}: Partly went off too`);
    assert.equal(off.chipNamed("Missed it").disabled, false, `${surface}: Missed it went off too`);

    off.click("Got it");
    off.press("3");
    assert.deepEqual(off.offered(), TRIO, `${surface}: Got it picked after a hint, row is ${off.offered().join(", ")}`);
    off.press("z");
    assert.deepEqual(off.calls, [], `${surface}: after a hint Got it sent ${off.calls.join(", ")}`);

    for (const [key, grade] of [["2", "partly"], ["1", "failed"]]) {
      const run = await hintedSurface(walking, true)();
      run.press(key);
      assert.deepEqual(run.offered(), ["Next"], `${surface}: key ${key} after a hint left ${run.offered().join(", ")}`);
      run.press("z");
      assert.deepEqual(run.calls, [`${path} ${grade}`], `${surface}: key ${key} after a hint sent ${run.calls.join(", ")}`);
    }

    const bare = await hintedSurface(walking, false)();
    assert.equal(bare.chipNamed("Got it").disabled, false, `${surface}: Got it is off without a hint`);
    bare.press("3");
    bare.press("z");
    assert.deepEqual(bare.calls, [`${path} passed`], `${surface}: without a hint Got it sent ${bare.calls.join(", ")}`);
  }
});

test("a hint's switched-off Got it is not carried to the next attempt", async () => {
  const graded = await hintedSurface(false, true)();
  graded.press("2");
  graded.press("z");
  graded.study.apply(reviewOf({ card: hintedCard, study_revision: 2 }));
  graded.press("r");
  assert.equal(graded.chipNamed("Got it").disabled, false, "the same card served again after its grade: Got it is still off");

  const left = await hintedSurface(false, true)();
  left.study.apply(reviewOf({ card: { ...hintedCard, id: "card-2" }, study_revision: 2 }));
  left.press("r");
  assert.equal(left.chipNamed("Got it").disabled, false, "the next card: Got it is off without a hint there");
  left.study.apply(reviewOf({ card: hintedCard, study_revision: 3 }));
  left.press("r");
  assert.equal(left.chipNamed("Got it").disabled, false, "the first card after another card came between: Got it is still off");
});

test("Recognize's two grades still grade at once", () => {
  for (const [key, chipText, grade] of [["3", "Knew it", "passed"], ["1", "Not yet", "failed"]]) {
    const byKey = keyHarness(reviewOf({ depth: "recognize" }), GRADE_KEYS);
    byKey.press("r");
    assert.deepEqual(byKey.offered(), ["Knew it", "Not yet"], "the Recognize fallback row");
    byKey.press(key);
    assert.deepEqual(byKey.calls, [`/api/grade ${grade}`], `key ${key} sent ${byKey.calls.join(", ")}`);

    const byClick = keyHarness(reviewOf({ depth: "recognize" }), GRADE_KEYS);
    byClick.press("r");
    byClick.click(chipText);
    assert.deepEqual(byClick.calls, [`/api/grade ${grade}`], `${chipText} sent ${byClick.calls.join(", ")}`);
  }
});

test("the submit key sends a selected multi-choice answer and Enter alone does not", () => {
  const choice = {
    kind: "review",
    phase: "review",
    label: "Facts",
    mode: "choice",
    card: { id: "card-1" },
    choices: ["one", "two"],
    choices_multiple: true,
  };
  const rebound = keyHarness(choice, { submit: plain("z") });
  rebound.press("1");
  rebound.press("z");

  const legacy = keyHarness(choice, { submit: plain("z") });
  legacy.press("1");
  legacy.press("Enter");

  assert.deepEqual(
    { rebound: rebound.calls, legacyEnter: legacy.calls },
    { rebound: ["/api/choose"], legacyEnter: [] },
    "the rebound key alone submits",
  );
});

test("a Space submit binding sends a selected multi-choice answer", () => {
  const choice = {
    kind: "review",
    phase: "review",
    label: "Facts",
    mode: "choice",
    card: { id: "card-1" },
    choices: ["one", "two"],
    choices_multiple: true,
  };
  const run = keyHarness(choice, { submit: plain(" ") });
  run.press("1");
  run.press(" ");

  assert.deepEqual(run.calls, ["/api/choose"], "Space submits the selection");
});

test("the advertised submit binding wins over choice navigation", () => {
  const choice = {
    kind: "review",
    phase: "review",
    label: "Facts",
    mode: "choice",
    card: { id: "card-1" },
    choices: ["one", "two"],
    choices_multiple: true,
  };
  const run = keyHarness(choice, { submit: plain("k"), up: plain("k") });
  run.press("1");
  run.press("k");

  assert.deepEqual(run.calls, ["/api/choose"], "the key shown on Submit submits");
});

test("the Skip menu offer matches every former footer branch", () => {
  const card = { id: "card-1", answer_steps: [{ kind: "line" }, { kind: "line" }] };
  const review = (extra = {}) => ({
    kind: "review",
    phase: "review",
    label: "Facts",
    mode: "flip",
    card,
    ...extra,
  });
  const offered = (state) => Boolean(keyHarness(state, {}).study.skipOffered());

  assert.equal(offered({ kind: "review", phase: "done", card: null }), false, "done");
  assert.equal(offered({ ...review(), kind: "walk" }), false, "walk");
  assert.equal(offered(review({ introducing: true })), true, "introduction before reveal");
  assert.equal(offered(review({ introducing: true, mode: "choice", choices: ["a", "b"] })), true, "introduction choice");
  assert.equal(offered(review({ input: "draw" })), true, "draw before reveal");
  assert.equal(offered(review({ mode: "typing" })), true, "typing");
  assert.equal(offered(review({ mode: "typeline" })), true, "line typing");
  assert.equal(offered(review({ mode: "explain" })), true, "explain before reveal");
  assert.equal(offered(review({ depth: "recognize" })), true, "Recognize fallback before reveal");

  const introLine = keyHarness(review({ introducing: true, mode: "line" }), { reveal: plain("r") });
  introLine.press("r");
  assert.equal(introLine.study.skipOffered(), false, "a partially revealed introduction line");

  const revealed = keyHarness(review(), { reveal: plain("r") });
  revealed.press("r");
  assert.equal(revealed.study.skipOffered(), false, "an answered flip card");

  const pendingChoice = keyHarness(
    review({ mode: "choice", choices: ["a", "b"] }),
    {},
  );
  pendingChoice.press("1");
  assert.deepEqual(pendingChoice.calls, ["/api/choose"], "the choice response remains pending");
  assert.equal(Boolean(pendingChoice.study.skipOffered()), true, "the old footer Skip also stayed during the pending response");
});

test("a pending hint from an old revision does not block the same card's fresh attempt", () => {
  const calls = [];
  const study = createStudy({
    api: async () => ({}),
    fetchApi: (path) => {
      calls.push(path);
      return new Promise(() => {});
    },
    post: (body) => ({ method: "POST", body }),
    storage: { getItem: () => null, setItem: () => {} },
    model: { create: createModel, applyStudyState, currentScreen, enterPicker, filledSteps, questionAt, revealStepCount },
    rerender: () => {},
    traceData: () => null,
    replaceTraceSession: () => {},
    openTutor: () => {},
    startExam: () => {},
    closeMenu: () => {},
    timers: {},
    ui: {},
  });
  const attempt = (studyRevision) => ({
    kind: "review",
    phase: "review",
    label: "Facts",
    mode: "flip",
    study_revision: studyRevision,
    card: { id: "card-1", answer_steps: [{ kind: "line" }], hints: [[{ text: "Think north." }]] },
  });

  study.apply(attempt(41));
  study.openHints();
  study.apply(attempt(42));
  study.openHints();

  assert.deepEqual(calls, ["/api/hint", "/api/hint"], "the new attempt owns an independent request");
});

test("a rejected hint request releases the same attempt for retry", async () => {
  const calls = [];
  const study = createStudy({
    api: async () => ({}),
    fetchApi: (path) => {
      calls.push(path);
      return calls.length === 1 ? Promise.reject(new Error("offline")) : new Promise(() => {});
    },
    post: (body) => ({ method: "POST", body }),
    storage: { getItem: () => null, setItem: () => {} },
    model: { create: createModel, applyStudyState, currentScreen, enterPicker, filledSteps, questionAt, revealStepCount },
    rerender: () => {},
    traceData: () => null,
    replaceTraceSession: () => {},
    openTutor: () => {},
    startExam: () => {},
    closeMenu: () => {},
    timers: {},
    ui: {},
  });
  study.apply({
    kind: "review",
    phase: "review",
    label: "Facts",
    mode: "flip",
    study_revision: 41,
    card: { id: "card-1", answer_steps: [{ kind: "line" }], hints: [[{ text: "Think north." }]] },
  });

  study.openHints();
  await Promise.resolve();
  study.openHints();

  assert.deepEqual(calls, ["/api/hint", "/api/hint"], "the rejection clears the same scope");
});

test("an old hint settlement cannot clear the fresh attempt's pending request", async () => {
  const calls = [];
  const releases = [];
  const study = createStudy({
    api: async () => ({}),
    fetchApi: (path) => {
      calls.push(path);
      return new Promise((resolve) => releases.push(resolve));
    },
    post: (body) => ({ method: "POST", body }),
    storage: { getItem: () => null, setItem: () => {} },
    model: { create: createModel, applyStudyState, currentScreen, enterPicker, filledSteps, questionAt, revealStepCount },
    rerender: () => {},
    traceData: () => null,
    replaceTraceSession: () => {},
    openTutor: () => {},
    startExam: () => {},
    closeMenu: () => {},
    timers: {},
    ui: {},
  });
  const attempt = (studyRevision) => ({
    kind: "review",
    phase: "review",
    label: "Facts",
    mode: "flip",
    study_revision: studyRevision,
    card: { id: "card-1", answer_steps: [{ kind: "line" }], hints: [[{ text: "Think north." }]] },
  });

  study.apply(attempt(41));
  study.openHints();
  study.apply(attempt(42));
  study.openHints();
  releases[0]();
  await Promise.resolve();
  study.openHints();

  assert.deepEqual(calls, ["/api/hint", "/api/hint"], "the fresh scope remains single-flight");
});

test("a rebound browse quit leaves the browser and Backspace always does", async () => {
  const picker = { kind: "review", phase: "select", label: "picker", card: null };
  const browse = { next: plain("l"), prev: plain("h"), quit: plain("q") };
  for (const [key, leaves] of [["Escape", false], ["q", true], ["Backspace", true]]) {
    const run = keyHarness(picker, {}, browse);
    await run.study.openBrowse({ name: "deck.md" });

    run.press(key);
    assert.equal(run.calls.includes("/api/deselect"), leaves, `${key} leaves browse: ${leaves}`);
  }
});

test("a state read that is not a browse ends the browse the page still holds", async () => {
  const replies = {
    "/api/browse": { phase: "browse", label: "pictures", cards: [{ id: "card-a" }] },
    "/api/state": { kind: "review", phase: "select" },
  };
  const study = createStudy({
    api: async (path) => replies[path],
    post: (body) => ({ method: "POST", body }),
    storage: { getItem: () => null, setItem: () => {} },
    model: { create: createModel, applyStudyState, currentScreen, enterPicker, filledSteps, questionAt, revealStepCount },
    rerender: () => {},
    traceData: () => null,
    replaceTraceSession: () => {},
    openTutor: () => {},
    startExam: () => {},
    closeMenu: () => {},
    timers: {},
    ui: {},
  });

  await study.openBrowse({ name: "pictures.md" });
  assert.equal(study.isBrowsing(), true, "the browse opened");
  await study.load();
  assert.equal(study.isBrowsing(), false, "a server with no browse ends it");
});
