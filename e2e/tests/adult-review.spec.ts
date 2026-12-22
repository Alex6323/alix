// End-to-end smoke suite for the ADULT web client (web/alix/review.html),
// run against the real `alix` binary (see ../playwright.config.ts) over the
// same frozen fixture workspace the kids suite uses
// (../fixtures/decks/animals/). See kids-review.spec.ts for the bug class
// this exists to catch (a click that never reaches the server, or reaches it
// with the wrong data) and `pageErrors` (helpers.ts) for the auto-fixture
// that fails any test which logged an uncaught page error or console.error.
//
// Unlike the kids client, the adult client resumes whatever session the
// server still has selected on page load (`load()` calls GET /api/state and
// renders wherever it left off), so a previous test's unfinished review
// would otherwise leak into the next one. `beforeEach` forces a clean slate.
import type { Page } from "@playwright/test";
import { test, expect } from "./helpers";
import { AUTHORIZATION, adultDeckRow, openApp, pickGrade } from "./helpers";

async function skipCard(page: Page) {
  await page.locator("#kebab").click();
  await page.locator("#mSkip").click();
}

test.beforeEach(async ({ page, request }) => {
  await request.post("/api/deselect", { data: {} });
  await openApp(page);
});

async function openWildCram(page: Parameters<typeof openApp>[0], depth: "Recall" | "Recognize") {
  await adultDeckRow(page, "Animals").click();
  await adultDeckRow(page, "wild").click();
  await page.getByTitle("choose a depth").click();
  await page.getByRole("button", { name: /cram/i }).click();
  await Promise.all([
    page.waitForResponse((res) => res.url().includes("/api/select")),
    page.getByRole("button", { name: new RegExp(`^${depth}`) }).click(),
  ]);
}

async function mockCompletedTutor(page: Parameters<typeof openApp>[0]) {
  await page.route("**/api/ask", (route) =>
    route.fulfill({
      json: {
        transcript: [{ q: "Why?", a: "Because the source says so." }],
        thinking: false,
        status: null,
        error: null,
        draft: null,
      },
    }),
  );
}

async function answerCurrentWildCard(page: Parameters<typeof openApp>[0]) {
  const reveal = page.getByRole("button", { name: "Reveal" });
  if (await reveal.isVisible()) {
    await reveal.click();
    return;
  }

  // The front and its options render together, but a caller arriving right
  // after a transition response can read the OLD front while the new card is
  // being painted (the answer for the stale front then never appears, and the
  // click retries forever on a detached button). Wait until the front and the
  // visible options agree before answering.
  let answer = "";
  await expect(async () => {
    const front = await page.locator(".front-text").textContent();
    answer = front?.includes("tallest") ? "Giraffe" : "Cheetah";
    await expect(page.getByRole("button", { name: new RegExp(answer) })).toBeVisible({
      visible: true,
    });
  }).toPass({ timeout: 10_000 });
  await Promise.all([
    page.waitForResponse((res) => res.url().includes("/api/choose")),
    page.getByRole("button", { name: new RegExp(answer) }).click(),
  ]);
}

function longContentState({
  answerLines,
  choices = null,
  note = [],
  citations = [],
  front = "What should remain visible when an authored answer is long?",
  topicLines = [],
  topicFirst = false,
  studyRevision = 1,
}: {
  answerLines: string[];
  choices?: string[] | null;
  // Note UNITS: the builder wraps them in the one NoteDto the wire carries,
  // so a wire-shape change lands here rather than in every caller.
  note?: Array<{ kind: string; text: string }>;
  citations?: Array<{
    locator: string;
    excerpt: { path: string; lines: Array<{ n: number; text: string }>; truncated: boolean };
    error: null;
  }>;
  front?: string;
  topicLines?: string[];
  topicFirst?: boolean;
  studyRevision?: number;
}) {
  return {
    kind: "review",
    study_revision: studyRevision,
    phase: "review",
    card: {
      front,
      front_runs: [{ text: front }],
      front_units: null,
      topic_context: topicLines,
      topic_context_runs: topicLines.map((text) => [{ text }]),
      topic_context_units: topicLines.map((text) => ({ kind: "sentence", text })),
      back: answerLines,
      back_runs: answerLines.map((text) => [{ text }]),
      back_units: answerLines.map((text) => ({ kind: "sentence", text })),
      answer_steps: answerLines.map((_line, index) => ({
        kind: "line",
        back_from: index,
        back_to: index + 1,
      })),
      reshaped: false,
      note: note.length === 0 ? [] : [{ badge: "note", units: note }],
      images: [],
      images_back: [],
      citations,
      crumb: null,
    },
    choices,
    choice_runs: choices?.map((text) => [{ text }]) ?? null,
    topic_first: topicFirst,
    keypoints: null,
    keypoint_runs: null,
    introducing: false,
    mode: choices ? "choice" : "flip",
    depth: "recall",
    input: "type",
    remaining: 1,
    initial: 1,
    reviews: 0,
    passed: 0,
    failed: 0,
    introduced: 0,
    can_restart: false,
    next_due_ms: null,
    due_left: 0,
    new_left: 0,
    label: "long-content.md",
    save_error: null,
  };
}

async function mockExamPickerRows(
  page: Page,
  states: Record<string, { state: string; examable_now: boolean }>,
) {
  await page.route("**/api/decks", async (route) => {
    const response = await route.fetch();
    const catalog = await response.json();
    const rows = [
      ...catalog.recent,
      ...catalog.workspaces.flatMap((row) => row.members),
      ...catalog.folders.flatMap((row) => row.members),
    ];
    const shared = {
      examable: true,
      exam_prepared: true,
      is_trace: false,
      reviewable: true,
      reviewable_recognize: true,
      reviewable_recall: true,
      reviewable_reconstruct: false,
      last_launch: "recall",
    };
    for (const [suffix, state] of Object.entries(states)) {
      const row = rows.find((candidate) => candidate.name.endsWith(suffix));
      expect(row, `mock row ${suffix}`).toBeDefined();
      Object.assign(row, shared, state);
    }
    await route.fulfill({ response, json: catalog });
  });
}

async function captureAssignment24(page: Page, stem: string) {
  const directory = process.env.ALIX_A24_RENDER_DIR;
  if (!directory) return;
  for (const viewport of [
    { width: 390, height: 844 },
    { width: 1200, height: 800 },
  ]) {
    await page.setViewportSize(viewport);
    await page.screenshot({
      path: `${directory}/${stem}-${viewport.width}.png`,
      fullPage: true,
      animations: "disabled",
    });
  }
}

test("the picker lists the fixture workspace and its decks", async ({ page }) => {
  const animals = adultDeckRow(page, "Animals");
  await expect(animals).toBeVisible();
  await animals.click();

  await expect(adultDeckRow(page, "wild")).toBeVisible();
  await expect(adultDeckRow(page, "cats")).toBeVisible();
});

test("the exam chip stays put when focus moves between ready and locked exams", async ({ page }) => {
  // A normal workspace can contain both an exam a learner may take early and
  // one that is still locked. Pin every footer-relevant field to the same
  // value except `examable_now`, so moving between the rows isolates the x/lock
  // hint swap that used to resize the centered action group.
  await page.route("**/api/decks", async (route) => {
    const response = await route.fetch();
    const catalog = await response.json();
    const rows = [
      ...catalog.recent,
      ...catalog.workspaces.flatMap((row) => row.members),
      ...catalog.folders.flatMap((row) => row.members),
    ];
    const wild = rows.find((row) => row.name.endsWith("wild.md"));
    const cats = rows.find((row) => row.name.endsWith("cats.md"));
    const shared = {
      state: "learning",
      examable: true,
      exam_prepared: true,
      is_trace: false,
      reviewable: true,
      reviewable_recognize: true,
      reviewable_recall: true,
      reviewable_reconstruct: false,
      last_launch: null,
    };
    Object.assign(wild, shared, { examable_now: true });
    Object.assign(cats, shared, { examable_now: false });
    await route.fulfill({ response, json: catalog });
  });

  await page.locator("#navRefresh").click();
  await adultDeckRow(page, "Animals").click();

  const exam = page.locator("#legend .chip").filter({ hasText: "Take exam" });
  const browse = page.getByRole("button", { name: "Browse" });

  await adultDeckRow(page, "wild").click();
  await expect(exam.locator(".k")).toHaveText("x");
  const readyExam = await exam.boundingBox();
  const readyBrowse = await browse.boundingBox();

  await adultDeckRow(page, "cats").click();
  await expect(exam.locator(".k")).toHaveText("🔒");
  const lockedExam = await exam.boundingBox();
  const lockedBrowse = await browse.boundingBox();

  expect(readyExam).not.toBeNull();
  expect(readyBrowse).not.toBeNull();
  expect(lockedExam).not.toBeNull();
  expect(lockedBrowse).not.toBeNull();
  expect(lockedExam!.width).toBeCloseTo(readyExam!.width, 1);
  expect(lockedBrowse!.x).toBeCloseTo(readyBrowse!.x, 1);
});

test("the drawer keeps one exam entry and accents only a due unlocked exam", async ({ page }) => {
  await mockExamPickerRows(page, {
    "wild.md": { state: "examdue", examable_now: true },
    "cats.md": { state: "examdue", examable_now: false },
    "source-fact.md": { state: "learning", examable_now: true },
  });
  await page.locator("#navRefresh").click();
  await adultDeckRow(page, "Animals").click();

  const takeExam = page.getByRole("button", { name: /^Take exam/ });

  await adultDeckRow(page, "wild").click();
  await expect(page.getByRole("button", { name: /^Learn/ })).toBeVisible();
  await expect(takeExam).toHaveCount(1);
  await expect(takeExam).toBeEnabled();
  await expect(takeExam).toHaveClass(/\bexam-due\b/);
  await captureAssignment24(page, "drawer");

  await adultDeckRow(page, "cats").click();
  await expect(takeExam).toHaveCount(1);
  await expect(takeExam).toBeDisabled();
  await expect(takeExam).not.toHaveClass(/\bexam-due\b/);

  await adultDeckRow(page, "Source Fact").click();
  await expect(takeExam).toHaveCount(1);
  await expect(takeExam).toBeEnabled();
  await expect(takeExam).not.toHaveClass(/\bexam-due\b/);
  await page.getByTitle("choose a depth").click();
  await expect(page.getByRole("button", { name: "Exam", exact: true })).toHaveCount(0);
});

test("Enter drills an exam-due deck and never starts its exam", async ({ page }) => {
  await mockExamPickerRows(page, {
    "wild.md": { state: "examdue", examable_now: true },
  });
  let selectRequests = 0;
  let examRequests = 0;
  await page.route("**/api/select", async (route) => {
    selectRequests += 1;
    await route.fulfill({ json: longContentState({ answerLines: ["Selected for review."] }) });
  });
  await page.route("**/api/exam/start", async (route) => {
    examRequests += 1;
    await route.fulfill({
      json: {
        phase: "generating",
        deck: "wild.md",
        strictness: "balanced",
        total: 0,
        current: 0,
        answer: "",
        on_last: false,
        grades: [],
        passed: null,
        gaps: [],
        can_remediate: false,
        remediated_count: null,
        unlocks: [],
        thinking: false,
        error: "blocked by the routing test",
        elapsed: null,
      },
    });
  });

  await page.locator("#navRefresh").click();
  await adultDeckRow(page, "Animals").click();
  await adultDeckRow(page, "wild").click();
  await page.keyboard.press("Enter");

  await expect.poll(() => selectRequests + examRequests).toBe(1);
  expect(selectRequests).toBe(1);
  expect(examRequests).toBe(0);
});

test("clicking a deck row fires POST /api/select, and a card front renders", async ({ page }) => {
  await adultDeckRow(page, "Animals").click();
  await adultDeckRow(page, "wild").click(); // focuses the row; doesn't launch it yet

  const [request, response] = await Promise.all([
    page.waitForRequest((req) => req.url().includes("/api/select") && req.method() === "POST"),
    page.waitForResponse((res) => res.url().includes("/api/select")),
    page.getByRole("button", { name: "Learn" }).click(),
  ]);

  expect(request.postDataJSON()).toEqual(expect.objectContaining({ deck: "animals/wild.md" }));
  expect(response.status(), await response.text().catch(() => "")).toBe(200);

  await expect(page.locator(".front-text")).toBeVisible();
  // The header carries the one in-session readout: the "N left" token.
  await expect(page.locator("#hist .left-token")).toHaveText(/^\d+ left$/);
});

test("a task-list front renders as static checkboxes", async ({ page }) => {
  await adultDeckRow(page, "Animals").click();
  await adultDeckRow(page, "fronts").click();
  await Promise.all([
    page.waitForResponse((res) => res.url().includes("/api/select")),
    page.getByRole("button", { name: "Learn" }).click(),
  ]);

  await expect(page.locator(".region.q .checklist-row")).toHaveCount(2);
  await expect(page.locator(".region.q .checklist-box")).toHaveText(["☑", "☐"]);
});

test("locking in a choice redraws only the answer, not the question", async ({ page }) => {
  await adultDeckRow(page, "Animals").click();
  await adultDeckRow(page, "wild").click();
  await page.getByTitle("choose a depth").click();
  await Promise.all([
    page.waitForResponse((res) => res.url().includes("/api/select")),
    page.getByRole("button", { name: /^Recall/ }).click(),
  ]);
  await expect(page.locator(".front-text")).toHaveText("Which animal is the tallest in the world?");

  // Mark the live question node. If answering rebuilds the card the marker is
  // gone with it, which is the flicker: the question is destroyed and recreated
  // even though only the answer changed.
  await page.locator(".region.q").evaluate((node) => { node.dataset.probe = "kept"; });

  await Promise.all([
    page.waitForResponse((res) => res.url().includes("/api/choose")),
    page.getByRole("button", { name: /Giraffe/ }).click(),
  ]);

  await expect(page.locator(".option.correct")).toHaveCount(1); // the answer did update
  await expect(
    page.locator('.region.q[data-probe="kept"]'),
    "the question region was rebuilt when only the answer changed"
  ).toHaveCount(1);
});

test("revealed inline formatting renders as safe DOM elements", async ({ page }) => {
  // Isolation: earlier tests answered and graded wild's cards, which
  // reshapes this session's queue, so start from a clean wild.
  const resetResponse = await page.request.post("/api/reset", {
    data: { deck: "animals/wild.md" },
    headers: AUTHORIZATION,
  });
  expect(resetResponse.ok(), "the isolation reset must land").toBeTruthy();
  // Reload after the out-of-band reset: the picker listing gates the row
  // actions and was fetched before the reset landed.
  await openApp(page);
  await adultDeckRow(page, "Animals").click();
  await adultDeckRow(page, "wild").click();
  await page.getByTitle("choose a depth").click();
  await Promise.all([
    page.waitForResponse((res) => res.url().includes("/api/select")),
    page.getByRole("button", { name: /^Recall/ }).click(),
  ]);

  await expect(page.locator(".front-text")).toHaveText("Which animal is the tallest in the world?");
  await Promise.all([
    page.waitForResponse((res) => res.url().includes("/api/choose")),
    page.getByRole("button", { name: /Giraffe/ }).click(),
  ]);
  await expect(page.locator(".note .checklist-row")).toHaveCount(2);
  await expect(page.locator(".note .checklist-box")).toHaveText(["☑", "☐"]);
  await Promise.all([
    page.waitForResponse((res) => res.url().includes("/api/introduce")),
    page.getByRole("button", { name: "Seen" }).click(),
  ]);

  await expect(page.locator(".front-text")).toHaveText("What is the fastest animal on land?");
  await Promise.all([
    page.waitForResponse((res) => res.url().includes("/api/choose")),
    page.getByRole("button", { name: /Cheetah/ }).click(),
  ]);
  await Promise.all([
    page.waitForResponse((res) => res.url().includes("/api/introduce")),
    page.getByRole("button", { name: "Seen" }).click(),
  ]);

  await expect(page.getByText("session complete", { exact: true })).toBeVisible();
  await Promise.all([
    page.waitForResponse((res) => res.url().includes("/api/deselect")),
    page.getByRole("button", { name: /^Leave/ }).click(),
  ]);

  await adultDeckRow(page, "wild").click();
  await page.getByTitle("choose a depth").click();
  await page.getByRole("button", { name: /cram/i }).click();
  await Promise.all([
    page.waitForResponse((res) => res.url().includes("/api/select")),
    page.getByRole("button", { name: /^Recall/ }).click(),
  ]);

  await expect(page.locator(".front-text")).toHaveText("Which animal is the tallest in the world?");
  await Promise.all([
    page.waitForResponse((res) => res.url().includes("/api/skip")),
    skipCard(page),
  ]);
  await expect(page.locator(".front-text")).toHaveText("What is the fastest animal on land?");
  await page.getByRole("button", { name: "Reveal" }).click();

  const answer = page.locator(".reveal .answer");
  await expect(answer.locator("strong")).toHaveText("Cheetah");
  await expect(answer).toHaveText("Cheetah");
});

test("long answer variants start at the first line and show scroll hints", async ({ page }) => {
  const answerLines = Array.from(
    { length: 36 },
    (_, index) => `Answer line ${index + 1} stays reachable in authored study material.`,
  );
  const sourceLines = Array.from(
    { length: 48 },
    (_, index) => ({ n: index + 1, text: `source line ${index + 1}: reachable evidence` }),
  );
  const longAnswerState = longContentState({
    answerLines,
    front: "This long card follows a short card.",
    studyRevision: 2,
  });
  const variants = [
    {
      name: "long answer after a short card",
      state: longContentState({
        answerLines: ["Short answer."],
        front: "This short card comes first.",
      }),
      firstContent: ".reveal .answer",
      open: async () => {
        await page.getByRole("button", { name: "Reveal" }).click();
        await expect(page.locator(".region.a")).toHaveClass(/balanced/);
        await page.route("**/api/grade", (route) => route.fulfill({ json: longAnswerState }));
        await (await pickGrade(page, "Got it")).click();
        await expect(page.locator(".front-text")).toHaveText("This long card follows a short card.");
        await page.getByRole("button", { name: "Reveal" }).click();
      },
    },
    {
      name: "authored choices",
      state: longContentState({
        answerLines: ["The first choice is correct."],
        choices: Array.from(
          { length: 18 },
          (_, index) => `Choice ${index + 1} is a deliberately substantial authored option.`,
        ),
      }),
      firstContent: ".option",
      open: async () => {},
    },
    {
      name: "answer with note",
      state: longContentState({
        answerLines,
        note: [{ kind: "sentence", text: "The note remains pinned below the scrollable answer." }],
      }),
      firstContent: ".reveal .answer",
      open: async () => page.getByRole("button", { name: "Reveal" }).click(),
    },
    {
      name: "source panel",
      state: longContentState({
        answerLines: ["A short answer that starts centered."],
        citations: [{
          locator: "source.txt:1-48",
          excerpt: { path: "source.txt", lines: sourceLines, truncated: false },
          error: null,
        }],
      }),
      firstContent: ".source-line",
      open: async () => {
        await page.getByRole("button", { name: "Reveal" }).click();
        await expect(page.locator(".region.a")).toHaveClass(/balanced/);
        await page.keyboard.press("s");
      },
    },
  ];

  for (const variant of variants) {
    await page.unroute("**/api/state");
    await page.unroute("**/api/grade");
    await page.route("**/api/state", (route) => route.fulfill({ json: variant.state }));
    await openApp(page);
    await variant.open();

    const answer = page.locator(".region.a");
    const below = page.locator(".answer-hint:not(.top)");
    const above = page.locator(".answer-hint.top");
    await expect(answer, variant.name).toHaveClass(/filled/);
    expect(await answer.evaluate((element) => ({
      scrollTop: element.scrollTop,
      overflows: element.scrollHeight > element.clientHeight + 2,
    })), variant.name).toEqual({ scrollTop: 0, overflows: true });
    const answerBox = await answer.boundingBox();
    const firstContentBox = await answer.locator(variant.firstContent).first().boundingBox();
    expect(answerBox, variant.name).not.toBeNull();
    expect(firstContentBox, variant.name).not.toBeNull();
    expect(firstContentBox?.y ?? -1, variant.name).toBeGreaterThanOrEqual((answerBox?.y ?? 0) - 1);
    await expect(below, variant.name).toHaveClass(/show/);
    await expect(above, variant.name).not.toHaveClass(/show/);
    await expect(page.locator(".region.q"), variant.name).toBeVisible();
    await expect(page.locator(".legend"), variant.name).toBeVisible();

    await answer.evaluate((element) => {
      element.scrollTop = element.scrollHeight;
      element.dispatchEvent(new Event("scroll"));
    });
    await expect(above, variant.name).toHaveClass(/show/);
  }
});

test("an unbreakable code path wraps inside the question, answer and note", async ({ page }) => {
  const path = "iota_sdk_types::checkpoint::CheckpointSummary::new_with_a_long_tail";
  const front = `Why did ${path} stop existing?`;
  const state = {
    ...longContentState({
      answerLines: [`Because ${path} moved.`],
      note: [{ kind: "sentence", text: `See ${path} upstream.` }],
      front,
    }),
  };
  state.card.front_runs = [{ text: "Why did " }, { text: path, code: true }, { text: " stop existing?" }];
  const answerRuns = [{ text: "Because " }, { text: path, code: true }, { text: " moved." }];
  state.card.back_runs = [answerRuns];
  state.card.back_units = [{ kind: "sentence", text: `Because ${path} moved.`, runs: answerRuns }];
  state.card.note = [{
    badge: "note",
    units: [{ kind: "sentence", text: `See ${path} upstream.`, runs: [{ text: "See " }, { text: path, code: true }, { text: " upstream." }] }],
  }];
  await page.route("**/api/state", (route) => route.fulfill({ json: state }));
  for (const width of [1600, 400]) {
    await page.setViewportSize({ width, height: 900 });
    await openApp(page);
    await page.getByRole("button", { name: "Reveal" }).click();
    for (const holder of [".front-text", ".reveal .answer", ".note"]) {
      const box = await page.locator(holder).first().boundingBox();
      const code = await page.locator(`${holder} code`).first().boundingBox();
      expect(box, `${holder} at ${width}px`).not.toBeNull();
      expect(code, `${holder} code at ${width}px`).not.toBeNull();
      expect(
        (code?.x ?? 0) + (code?.width ?? 0),
        `${holder} code right edge at ${width}px stays inside its box ending at ${(box?.x ?? 0) + (box?.width ?? 0)}`,
      ).toBeLessThanOrEqual((box?.x ?? 0) + (box?.width ?? 0) + 1);
    }
  }
});

test("a long introduction note shows overflow hints at both edges", async ({ page }) => {
  const state = {
    ...longContentState({
      answerLines: ["The revealed answer remains above the note."],
      note: Array.from(
        { length: 16 },
        (_, index) => ({
          kind: "sentence",
          text: `Note paragraph ${index + 1} remains reachable in the authored explanation.`,
        }),
      ),
    }),
    introducing: true,
  };
  await page.unroute("**/api/state");
  await page.route("**/api/state", (route) => route.fulfill({ json: state }));
  await openApp(page);
  await page.getByRole("button", { name: "Reveal" }).click();

  const note = page.locator("#noteRegion");
  const below = page.locator(".note-hint:not(.top)");
  const above = page.locator(".note-hint.top");
  await expect(page.getByRole("button", { name: "Seen" })).toBeVisible();
  expect(await note.evaluate((element) => ({
    scrollTop: element.scrollTop,
    overflows: element.scrollHeight > element.clientHeight + 2,
  }))).toEqual({ scrollTop: 0, overflows: true });
  await expect(note).toHaveClass(/fade-bottom/);
  await expect(below).toHaveClass(/show/);
  await expect(above).not.toHaveClass(/show/);

  await note.evaluate((element) => {
    element.scrollTop = element.scrollHeight;
    element.dispatchEvent(new Event("scroll"));
  });
  await expect(note).toHaveClass(/fade-top/);
  await expect(note).not.toHaveClass(/fade-bottom/);
  await expect(above).toHaveClass(/show/);
  await expect(below).not.toHaveClass(/show/);
});

test("the note region takes only the room the answer is not using, down to a third of the card, at the card bottom", async ({ page }) => {
  const paragraphs = (count: number) =>
    Array.from({ length: count }, (_, index) => ({
      kind: "sentence",
      text: `Note paragraph ${index + 1} explains one more thing the learner asked about.`,
    }));
  const shortAnswer = ["A short answer."];
  const longAnswer = Array.from(
    { length: 40 },
    (_, index) => `Answer line ${index + 1} keeps the explanation long enough to overflow its region.`,
  );
  // How the room under the divider is shared: the note takes what it needs
  // out of the space the answer is not using; the answer yields only down to
  // a third of the card when its own content needs more.
  type Rule = "answerContent" | "noteFitsFreedRoom" | "floor" | "noteContent";
  for (const viewport of [{ width: 1200, height: 800 }, { width: 390, height: 844 }]) {
    await page.setViewportSize(viewport);
    const fitting = viewport.width > 600 ? 5 : 6;
    const cases: Array<{ name: string; answerLines: string[]; note: ReturnType<typeof paragraphs>; rule: Rule }> = [
      { name: "short answer, long note", answerLines: shortAnswer, note: paragraphs(16), rule: "answerContent" },
      { name: "short answer, note that fits the freed room", answerLines: shortAnswer, note: paragraphs(fitting), rule: "noteFitsFreedRoom" },
      { name: "long answer, long note", answerLines: longAnswer, note: paragraphs(16), rule: "floor" },
      { name: "long answer, short note", answerLines: longAnswer, note: paragraphs(1), rule: "noteContent" },
      { name: "short answer, short note", answerLines: shortAnswer, note: paragraphs(1), rule: "noteContent" },
    ];
    for (const item of cases) {
      const state = {
        ...longContentState({ answerLines: item.answerLines, note: item.note }),
        introducing: true,
      };
      await page.unroute("**/api/state");
      await page.route("**/api/state", (route) => route.fulfill({ json: state }));
      await openApp(page);
      await page.getByRole("button", { name: "Reveal" }).click();
      await expect(page.getByRole("button", { name: "Seen" })).toBeVisible();
      await page.evaluate(() => Promise.all(document.getAnimations().map((animation) => animation.finished)));

      const boxes = await page.evaluate(() => {
        const card = document.querySelector("#card");
        const question = document.querySelector("#card .region.q");
        const answer = document.querySelector("#ansRegion");
        const note = document.querySelector("#noteRegion");
        if (![card, question, answer, note].every((node) => node instanceof HTMLElement)) {
          throw new Error("missing card geometry");
        }
        const rect = (node: Element) => node.getBoundingClientRect();
        const padding = (node: Element) => {
          const style = getComputedStyle(node);
          return parseFloat(style.paddingTop) + parseFloat(style.paddingBottom);
        };
        // The content's own height: the flow children's extent plus the
        // region's padding, independent of how the region is sized.
        const contentHeight = (region: HTMLElement) => {
          const flow = [...region.children].filter((child) => getComputedStyle(child).position !== "absolute");
          const top = Math.min(...flow.map((child) => rect(child).top));
          const bottom = Math.max(...flow.map((child) => rect(child).bottom));
          return bottom - top + padding(region);
        };
        const noteHint = document.querySelector("#card .note-hint:not(.top)");
        return {
          cardInner: rect(card).height - padding(card),
          cardBottom: rect(card).bottom - parseFloat(getComputedStyle(card).paddingBottom),
          questionHeight: rect(question).height,
          answer: {
            top: rect(answer).top,
            bottom: rect(answer).bottom,
            height: rect(answer).height,
            content: contentHeight(answer as HTMLElement),
            overflows: answer.scrollHeight > answer.clientHeight + 2,
          },
          note: {
            top: rect(note).top,
            bottom: rect(note).bottom,
            height: rect(note).height,
            content: note.scrollHeight,
            overflows: note.scrollHeight > note.clientHeight + 2,
            hint: noteHint instanceof HTMLElement && noteHint.classList.contains("show"),
          },
        };
      });
      const label = `${item.name} at ${viewport.width}x${viewport.height}`;
      const floor = boxes.cardInner / 3;
      const rest = boxes.cardBottom - boxes.answer.top;
      expect(
        Math.abs(boxes.note.bottom - boxes.cardBottom),
        `${label}: the note bottom ${boxes.note.bottom} sits at the card bottom ${boxes.cardBottom}`,
      ).toBeLessThanOrEqual(2);
      expect(
        Math.abs(boxes.note.top - boxes.answer.bottom),
        `${label}: no band between the answer bottom ${boxes.answer.bottom} and the note top ${boxes.note.top}`,
      ).toBeLessThanOrEqual(2);
      switch (item.rule) {
        case "answerContent":
          expect(
            Math.abs(boxes.answer.height - boxes.answer.content),
            `${label}: the answer region ${boxes.answer.height}px is its content ${boxes.answer.content}px, no free room kept`,
          ).toBeLessThanOrEqual(3);
          expect(boxes.note.overflows, `${label}: a long note still scrolls inside its region`).toBe(true);
          expect(boxes.note.hint, `${label}: the scrolling note shows its more hint`).toBe(true);
          break;
        case "noteFitsFreedRoom":
          expect(
            boxes.note.content,
            `${label}: fixture: the note ${boxes.note.content}px does not fit the fixed cap ${rest - floor}px (rest ${rest}, floor ${floor})`,
          ).toBeGreaterThan(rest - floor + 3);
          expect(
            boxes.note.content,
            `${label}: fixture: the note ${boxes.note.content}px fits the room the answer frees ${rest - boxes.answer.content}px`,
          ).toBeLessThanOrEqual(rest - boxes.answer.content);
          expect(
            Math.abs(boxes.note.height - boxes.note.content),
            `${label}: the note region ${boxes.note.height}px equals its content ${boxes.note.content}px`,
          ).toBeLessThanOrEqual(3);
          expect(boxes.note.hint, `${label}: a note that fits shows no more hint`).toBe(false);
          break;
        case "floor":
          expect(
            Math.abs(boxes.answer.height - floor),
            `${label}: a long answer under a long note keeps a third of the card: region ${boxes.answer.height}px, floor ${floor}px`,
          ).toBeLessThanOrEqual(3);
          expect(boxes.note.overflows, `${label}: the note scrolls inside its region`).toBe(true);
          expect(boxes.answer.overflows, `${label}: the answer scrolls inside its region`).toBe(true);
          break;
        case "noteContent":
          expect(
            Math.abs(boxes.note.height - boxes.note.content),
            `${label}: a short note region ${boxes.note.height}px equals its content ${boxes.note.content}px`,
          ).toBeLessThanOrEqual(3);
          expect(
            Math.abs(boxes.answer.height - (rest - boxes.note.height)),
            `${label}: the answer region ${boxes.answer.height}px fills the rest ${rest - boxes.note.height}px`,
          ).toBeLessThanOrEqual(3);
          break;
      }
    }
  }
});

test("a tall review window keeps the card close to both shell edges", async ({ page }) => {
  await page.setViewportSize({ width: 1800, height: 1200 });
  const state = {
    ...longContentState({
      answerLines: ["The card should use the height available between shell bars."],
      front: "Where should the study card sit in a tall review window?",
      note: Array.from(
        { length: 5 },
        (_, index) => ({
          kind: "sentence",
          text: `Authored explanation paragraph ${index + 1}.`,
        }),
      ),
    }),
    introducing: true,
  };
  await page.unroute("**/api/state");
  await page.route("**/api/state", (route) => route.fulfill({ json: state }));
  await openApp(page);
  await page.getByRole("button", { name: "Reveal" }).click();
  await expect(page.getByRole("button", { name: "Seen" })).toBeVisible();

  const gaps = await page.evaluate(() => {
    const deck = document.querySelector(".bar .deck");
    const mode = document.querySelector(".mode-tag");
    const note = document.querySelector("#noteRegion");
    const footer = document.querySelector(".legend");
    if (![deck, mode, note, footer].every((node) => node instanceof HTMLElement)) {
      throw new Error("missing review shell geometry");
    }
    const deckBox = deck.getBoundingClientRect();
    const modeBox = mode.getBoundingClientRect();
    const noteBox = note.getBoundingClientRect();
    const footerBox = footer.getBoundingClientRect();
    return {
      top: modeBox.top - deckBox.bottom,
      bottom: footerBox.top - noteBox.bottom,
    };
  });
  expect(
    { topFits: gaps.top <= 72, bottomFits: gaps.bottom <= 48 },
    `mode gap ${gaps.top}px must be <= 72px; note gap ${gaps.bottom}px must be <= 48px`,
  ).toEqual({ topFits: true, bottomFits: true });
});

test("keyboard-focused choices stay clear of both overflow hints", async ({ page }) => {
  const choices = Array.from(
    { length: 18 },
    (_, index) => `Choice ${index + 1} is a deliberately substantial authored option.`,
  );
  await page.unroute("**/api/state");
  await page.route("**/api/state", (route) => route.fulfill({
    json: longContentState({
      answerLines: ["The first choice is correct."],
      choices,
    }),
  }));
  await openApp(page);

  await expect(page.locator(".option")).toHaveCount(18);
  await expect(page.locator(".option.focused .num")).toHaveText("1");
  for (let step = 0; step < 10; step += 1) await page.keyboard.press("ArrowDown");
  for (let step = 0; step < 6; step += 1) await page.keyboard.press("ArrowUp");

  const answer = page.locator(".region.a");
  const focused = page.locator(".option.focused");
  const above = page.locator(".answer-hint.top");
  await expect(focused.locator(".num")).toHaveText("5");
  await expect(answer).toHaveClass(/fade-top/);
  await expect(above).toHaveClass(/show/);
  const upperEdge = await focused.evaluate((element) => {
    const focusedBox = element.getBoundingClientRect();
    const hint = document.querySelector(".answer-hint.top");
    if (!(hint instanceof HTMLElement)) throw new Error("missing upper overflow hint");
    return {
      focusedTop: focusedBox.top,
      safeTop: hint.getBoundingClientRect().bottom,
    };
  });
  expect(
    upperEdge.focusedTop,
    `focused row top ${upperEdge.focusedTop} must clear hint bottom ${upperEdge.safeTop}`,
  ).toBeGreaterThanOrEqual(upperEdge.safeTop);

  for (let step = 0; step < 6; step += 1) await page.keyboard.press("ArrowDown");
  const below = page.locator(".answer-hint:not(.top)");
  await expect(focused.locator(".num")).toHaveText("11");
  await expect(answer).toHaveClass(/fade-bottom/);
  await expect(below).toHaveClass(/show/);
  const lowerEdge = await focused.evaluate((element) => {
    const focusedBox = element.getBoundingClientRect();
    const hint = document.querySelector(".answer-hint:not(.top)");
    if (!(hint instanceof HTMLElement)) throw new Error("missing lower overflow hint");
    return {
      focusedBottom: focusedBox.bottom,
      safeBottom: hint.getBoundingClientRect().top,
    };
  });
  expect(
    lowerEdge.focusedBottom,
    `focused row bottom ${lowerEdge.focusedBottom} must clear hint top ${lowerEdge.safeBottom}`,
  ).toBeLessThanOrEqual(lowerEdge.safeBottom);
});

test("wrapping keyboard choice focus returns the first option above the top fade", async ({ page }) => {
  await page.setViewportSize({ width: 700, height: 430 });
  const choices = Array.from(
    { length: 18 },
    (_, index) => `Choice ${index + 1} is a deliberately substantial authored option.`,
  );
  await page.unroute("**/api/state");
  await page.route("**/api/state", (route) => route.fulfill({
    json: longContentState({
      answerLines: ["The first choice is correct."],
      choices,
    }),
  }));
  await openApp(page);

  const focused = page.locator(".option.focused");
  const above = page.locator(".answer-hint.top");
  await expect(focused.locator(".num")).toHaveText("1");
  await page.keyboard.press("ArrowUp");
  await expect(focused.locator(".num")).toHaveText("18");
  await page.waitForTimeout(300);
  await page.keyboard.press("ArrowDown");
  await expect(focused.locator(".num")).toHaveText("1");
  await page.waitForTimeout(300);
  const png = (await page.screenshot()).toString("base64");
  const firstLine = await focused.locator(".opt").evaluate((element) => {
    const range = document.createRange();
    range.selectNodeContents(element);
    const line = range.getClientRects()[0];
    return { top: line.top, bottom: line.bottom, left: line.left, right: line.right };
  });
  const pillBox = (await above.boundingBox())!;
  const contrast = await page.evaluate(async ({ png, firstLine, pillBox }) => {
    const image = new Image();
    image.src = `data:image/png;base64,${png}`;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = image.width;
    canvas.height = image.height;
    const context = canvas.getContext("2d")!;
    context.drawImage(image, 0, 0);
    const scale = image.width / window.innerWidth;
    let bright = 0;
    let sampled = 0;
    for (let y = Math.ceil(firstLine.top); y < Math.floor(firstLine.bottom); y++) {
      for (let x = Math.ceil(firstLine.left); x < Math.floor(firstLine.right); x++) {
        if (x >= pillBox.x - 4 && x <= pillBox.x + pillBox.width + 4) continue;
        const [r, g, b] = context.getImageData(Math.round(x * scale), Math.round(y * scale), 1, 1).data;
        const luma = Math.round(0.299 * r + 0.587 * g + 0.114 * b);
        if (luma >= 80) bright += 1;
        sampled += 1;
      }
    }
    return { bright, sampled, ratio: bright / sampled };
  }, { png, firstLine, pillBox });
  expect(
    contrast.ratio,
    `first choice's first line must remain readable after wrap: ${JSON.stringify(contrast)}`,
  ).toBeGreaterThan(0.02);
});

test("a short overflowing note keeps readable text between both fade bands", async ({ page }) => {
  await page.setViewportSize({ width: 700, height: 430 });
  const note = Array.from({ length: 12 }, (_, index) => ({
    kind: "sentence",
    text: `Note paragraph ${index + 1} remains authored guidance for the learner.`,
  }));
  await page.unroute("**/api/state");
  await page.route("**/api/state", (route) => route.fulfill({
    json: longContentState({
      answerLines: ["The answer stays readable."],
      note,
    }),
  }));
  await openApp(page);
  await page.getByRole("button", { name: "Reveal" }).click();

  const region = page.locator("#noteRegion");
  expect(await region.evaluate((element) => element.scrollHeight > element.clientHeight + 2)).toBe(true);
  await region.evaluate((element) => {
    element.scrollTop = 30;
    element.dispatchEvent(new Event("scroll"));
  });
  await page.waitForTimeout(300);
  const png = (await page.screenshot()).toString("base64");
  const regionBox = (await region.boundingBox())!;
  const pillBoxes = await page.locator(".note-hint.show").evaluateAll((pills) => pills.map((pill) => {
    const box = pill.getBoundingClientRect();
    return { x: box.x, width: box.width };
  }));
  const contrast = await page.evaluate(async ({ png, regionBox, pillBoxes }) => {
    const image = new Image();
    image.src = `data:image/png;base64,${png}`;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = image.width;
    canvas.height = image.height;
    const context = canvas.getContext("2d")!;
    context.drawImage(image, 0, 0);
    const scale = image.width / window.innerWidth;
    let bright = 0;
    let sampled = 0;
    for (let y = Math.ceil(regionBox.y); y < Math.floor(regionBox.y + regionBox.height); y++) {
      for (let x = Math.ceil(regionBox.x + 42); x < Math.floor(regionBox.x + regionBox.width - 42); x++) {
        if (pillBoxes.some((pill) => x >= pill.x - 4 && x <= pill.x + pill.width + 4)) continue;
        const [r, g, b] = context.getImageData(Math.round(x * scale), Math.round(y * scale), 1, 1).data;
        const luma = Math.round(0.299 * r + 0.587 * g + 0.114 * b);
        if (luma >= 80) bright += 1;
        sampled += 1;
      }
    }
    return { bright, sampled, ratio: bright / sampled };
  }, { png, regionBox, pillBoxes });
  expect(
    contrast.ratio,
    `the short note needs a readable line between fades: ${JSON.stringify(contrast)}`,
  ).toBeGreaterThan(0.02);
});

test("a source answer and its note read as separate blocks", async ({ page }, testInfo) => {
  const sourceLines = Array.from(
    { length: 24 },
    (_, index) => ({ n: index + 1, text: `source line ${index + 1}: evidence for the answer` }),
  );
  const state = longContentState({
    answerLines: ["The source establishes the expected answer."],
    citations: [{
      locator: "source.rs:1-24",
      excerpt: { path: "source.rs", lines: sourceLines, truncated: false },
      error: null,
    }],
    note: [
      { kind: "sentence", text: "This note explains why the evidence matters." },
      { kind: "sentence", text: "It must read as a separate section from the source answer." },
    ],
  });
  await page.route("**/api/state", (route) => route.fulfill({ json: state }));
  await openApp(page);
  await page.getByRole("button", { name: "Reveal" }).click();
  await page.keyboard.press("s");

  const card = page.locator("#card");
  await expect(card.locator(".source-excerpt")).toBeVisible();
  const note = card.locator(".note");
  await expect(note).toBeVisible();
  // No hairline between the answer and the note: the note's own bar and badge
  // word mark it off, so the bar must visibly contrast with the ground beside
  // it, measured on the rendered pixels rather than on a style value.
  await expect(card.locator("#noteDivider")).toHaveCount(0);
  await expect(note).toHaveCSS("border-left-width", "1px");
  const cardBox = await card.boundingBox();
  const noteBox = await note.boundingBox();
  expect(cardBox).not.toBeNull();
  expect(noteBox).not.toBeNull();
  const screenshot = await card.screenshot({ path: testInfo.outputPath("source-note-bar.png") });
  const contrast = await page.evaluate(async ({ png, barXs, groundX, y }) => {
    const image = new Image();
    image.src = `data:image/png;base64,${png}`;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = image.naturalWidth;
    canvas.height = image.naturalHeight;
    const context = canvas.getContext("2d", { willReadFrequently: true });
    if (!context) return 0;
    context.drawImage(image, 0, 0);
    const row = Math.round(y * canvas.height);
    const sample = (x: number) => {
      const pixels = context.getImageData(Math.round(x * canvas.width), row, 1, 1).data;
      return [pixels[0], pixels[1], pixels[2]];
    };
    const ground = sample(groundX);
    const distance = (bar: number[]) =>
      Math.hypot(...bar.map((value, index) => value - ground[index]));
    return Math.max(...barXs.map((barX: number) => distance(sample(barX))));
  }, {
    png: screenshot.toString("base64"),
    // A 1px bar lands on the note's first or second device pixel, depending
    // on where its fractional left edge rounds.
    barXs: [0, 1].map((offset) => ((noteBox?.x ?? 0) - (cardBox?.x ?? 0) + offset) / (cardBox?.width ?? 1)),
    groundX: ((noteBox?.x ?? 0) - (cardBox?.x ?? 0) + 9) / (cardBox?.width ?? 1),
    y: ((noteBox?.y ?? 0) - (cardBox?.y ?? 0) + (noteBox?.height ?? 0) / 2) / (cardBox?.height ?? 1),
  });
  expect(contrast, "the note's bar must visibly contrast with the ground beside it").toBeGreaterThan(50);
});

// A second fence AFTER the reveal boundary must consume the SECOND fence
// unit. Rendering the answer in two passes used to restart fence pairing at
// zero, so the later fence rendered the earlier unit; `answer_steps` threads a
// running fence index through both passes. Codex asked for this to be kept
// deliberately rather than as an incidental repair.
test("line reveal pairs a fence after the boundary with its own unit", async ({ page }) => {
  const back = [
    "```mermaid",
    "first",
    "```",
    "```mermaid",
    "second",
    "```",
  ];
  const original = longContentState({ answerLines: back });
  const state = {
    ...original,
    mode: "line",
    card: {
      ...original.card,
      back_units: [
        {
          kind: "diagram",
          src: "/img/1111111111111111",
          width: 188,
          height: 114,
          alt: "first",
        },
        {
          kind: "diagram",
          src: "/img/2222222222222222",
          width: 188,
          height: 114,
          alt: "second",
        },
      ],
    },
  };
  await page.route("**/api/state", (route) => route.fulfill({ json: state }));
  const png = Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGBgAAAABQABXvMqOgAAAABJRU5ErkJggg==",
    "base64",
  );
  for (const key of ["1111111111111111", "2222222222222222"]) {
    await page.route(`**/img/${key}`, (route) =>
      route.fulfill({ body: png, contentType: "image/png" }),
    );
  }
  await openApp(page);

  // Reveal past the first fence only: the second is still in the reserve, so
  // the render is split exactly at the fence boundary.
  const reveal = page.getByRole("button", { name: /^Reveal/ });
  for (let step = 0; step < 3; step++) await reveal.click();

  const diagrams = page.locator(".region.a img.diagram");
  await expect(diagrams).toHaveCount(2);
  await expect(diagrams.nth(0)).toHaveAttribute("alt", "first");
  await expect(diagrams.nth(1)).toHaveAttribute(
    "alt",
    "second",
  );
});

test("line reveal replaces a complete Mermaid fence with its rendered diagram", async ({ page }) => {
  const back = ["```mermaid", "flowchart LR", " A-->B", "```"];
  const original = longContentState({ answerLines: back });
  const state = {
    ...original,
    mode: "line",
    card: {
      ...original.card,
      back_units: [{
        kind: "diagram",
        src: "/img/0123456789abcdef",
        width: 188,
        height: 114,
        alt: "flowchart LR\n A-->B",
      }],
    },
  };
  await page.route("**/api/state", (route) => route.fulfill({ json: state }));
  // The fabricated key must serve bytes once the swap works, or the img's
  // fetch 404s and trips the no-console-errors harness invariant.
  const png = Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGBgAAAABQABXvMqOgAAAABJRU5ErkJggg==",
    "base64",
  );
  await page.route("**/img/0123456789abcdef", (route) =>
    route.fulfill({ body: png, contentType: "image/png" }),
  );
  await openApp(page);

  const reveal = page.getByRole("button", { name: /^Reveal/ });
  await reveal.click();
  await reveal.click();
  await reveal.click();
  await expect(page.locator(".region.a img.diagram")).toHaveCount(0);

  await reveal.click();
  const diagram = page.locator(".region.a img.diagram");
  await expect(diagram).toHaveAttribute("src", "/img/0123456789abcdef");
  await expect(diagram).toHaveAttribute("alt", "flowchart LR\n A-->B");
});

test("a load warning surfaces once as a notice at session open", async ({ page }) => {
  const original = longContentState({ answerLines: ["Answer"] });
  const state = {
    ...original,
    load_warnings: [
      "1 frozen diagram(s) did not resolve and fall back to source; run `alix doctor` for details",
    ],
  };
  await page.route("**/api/state", (route) => route.fulfill({ json: state }));
  await openApp(page);

  const notice = page.locator("#notice");
  await expect(notice).toHaveClass(/show/);
  await expect(notice).toContainText("did not resolve");
});

test("a masked context diagram lifts its asked mask and swaps alt on reveal", async ({ page }) => {
  // A raster-sized fixture: mask geometry clips against naturalWidth, so a
  // 1x1 stand-in would hide every region as out-of-source.
  const rasterPng = Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAXgAAADkCAIAAAAdLKh9AAACMUlEQVR42u3UIQEAAADCMPonJQYpcFuEi6cAZ5EAMBrAaACMBjAawGgAjAYwGgCjAYwGMBoAowGMBjAaAKMBjAbAaACjAYwGwGgAowGMBsBoAKMBMBrAaACjATAawGgAowEwGsBoAIwGMBrAaACMBjAawGgAjAYwGgCjAYwGMBoAowGMBjAaAKMBjAbAaACjAYwGwGgAowGMBsBoAKMBMBrAaACjATAawGgAowEwGsBoAIwGMBrAaACMBjAawGgAjAYwGgCjAYwGMBoAowGMBjAaAKMBjAbAaACjAYwGwGgAowGMBsBoAKMBMBrAaACjATAawGgAowEwGsBoAIwGMBrAaACMBjAawGgAjAYwGgCjAYwGMBoAowGMBjAaAKMBjAbAaACjAYwGwGgAowGMBsBoAKMBMBrAaACjATAawGgAowEwGsBoAIwGMBrAaACMBjAaAKMBjAYwGgCjAYwGMBoAowGMBsBoAKMBjAbAaACjAYwGwGgAowEwGsBoAKMBMBrAaACjATAawGgAjAYwGsBoAIwGMBrAaACMBjAaAKMBjAYwGgCjAYwGMBoAowGMBsBoAKMBjAbAaACjAYwGwGgAowEwGsBoAKMBMBrAaACjATAawGgAjAYwGsBoAIwGMBrAaACMBjAaAKMBjAYwGgCjAYwGMBoAowGMBsBoAKMBjAbAaACjAYwGwGgAowEwGsBoAKMBMBrAaACjATAawGgAjAYwGsBoAIwGMBrAaABeBuh/plOqpXZgAAAAAElFTkSuQmCC",
    "base64",
  );
  const original = longContentState({ answerLines: ["Cache"] });
  const state = {
    ...original,
    card: {
      ...original.card,
      front: "the request path\n```mermaid\nflowchart LR\n  C[store] --> B[Cache]\n```",
      front_runs: [{ text: "the request path" }],
      front_units: [{ kind: "sentence", text: "the request path", runs: [{ text: "the request path" }] }, {
        kind: "diagram",
        src: "/img/0123456789abcdef",
        width: 188,
        height: 114,
        alt: "diagram labels: …, …",
        regions: [
          { role: "asked", reveal_on_answer: true, x: 10, y: 50, width: 100, height: 40, unit: "px" },
          { role: "mask", reveal_on_answer: false, x: 10, y: 10, width: 100, height: 40, unit: "px" },
        ],
        revealed_alt: "diagram labels: …, Cache",
      }],
    },
  };
  await page.route("**/api/state", (route) => route.fulfill({ json: state }));
  await page.route("**/img/0123456789abcdef", (route) =>
    route.fulfill({ body: rasterPng, contentType: "image/png" }),
  );
  await openApp(page);

  const question = page.locator(".region.q");
  const diagram = question.locator("img.diagram");
  await expect(diagram).toHaveAttribute("alt", "diagram labels: …, …");
  const masks = question.locator(".img-mask");
  await expect(masks).toHaveCount(2);
  await expect(masks.first()).toBeVisible();

  await page.getByRole("button", { name: /^Reveal/ }).click();
  await expect(diagram).toHaveAttribute(
    "alt",
    "diagram labels: …, Cache",
    { timeout: 5000 },
  );
  await expect(question.locator(".img-mask.reveals")).toBeHidden();
  await expect(question.locator(".img-mask:not(.reveals)")).toBeVisible();
});

test("concealing a new card restores its diagram mask and masked alt", async ({ page }) => {
  const original = longContentState({ answerLines: ["Cache"] });
  const state = {
    ...original,
    introducing: true,
    card: {
      ...original.card,
      front: "the request path\n```mermaid\nflowchart LR\n  C[store] --> B[Cache]\n```",
      front_runs: [{ text: "the request path" }],
      front_units: [{ kind: "sentence", text: "the request path", runs: [{ text: "the request path" }] }, {
        kind: "diagram",
        src: "/img/0123456789abcdef",
        width: 188,
        height: 114,
        alt: "diagram labels: …, …",
        regions: [
          { role: "asked", reveal_on_answer: true, x: 10, y: 50, width: 100, height: 40, unit: "px" },
          { role: "mask", reveal_on_answer: false, x: 10, y: 10, width: 100, height: 40, unit: "px" },
        ],
        revealed_alt: "diagram labels: …, Cache",
      }],
    },
  };
  await page.route("**/api/state", (route) => route.fulfill({ json: state }));
  await page.route("**/img/0123456789abcdef", (route) =>
    route.fulfill({
      body: '<svg xmlns="http://www.w3.org/2000/svg" width="376" height="228"></svg>',
      contentType: "image/svg+xml",
    }),
  );
  await openApp(page);

  const question = page.locator(".region.q");
  const diagram = question.locator("img.diagram");
  const askedMask = question.locator(".img-mask.reveals");
  await page.getByRole("button", { name: /^Reveal/ }).click();
  await expect(askedMask).toBeHidden();
  await expect(diagram).toHaveAttribute("alt", "diagram labels: …, Cache");

  await page.locator("#ansRegion .hide-toggle").click();
  await expect(page.locator("#ansRegion")).toHaveClass(/concealed/);
  await expect(askedMask).toBeVisible();
  await expect(diagram).toHaveAttribute("alt", "diagram labels: …, …");
});

test("every revealed answer hides for a self-test under a cover: the answer covered, the note invisible, nothing moves", async ({ page }) => {
  const answerLines = ["An immutable binding: the name cannot be reassigned.", "Shadow it with `let` instead."];
  const base = longContentState({
    answerLines,
    note: [{ kind: "sentence", text: "Immutability is the default so a reader knows a name keeps its value." }],
    citations: [{
      locator: "source.md:1",
      excerpt: { path: "source.md", lines: [{ n: 1, text: "source evidence" }], truncated: false },
      error: null,
    }],
  });
  const state = {
    ...base,
    card: {
      ...base.card,
      back_units: [
        { kind: "sentence", text: answerLines[0], runs: [{ text: answerLines[0] }] },
        {
          kind: "sentence",
          text: answerLines[1],
          runs: [{ text: "Shadow it with " }, { text: "let", code: true }, { text: " instead." }],
        },
      ],
    },
  };
  await page.route("**/api/state", (route) => route.fulfill({ json: state }));
  await openApp(page);
  const answer = page.locator("#ansRegion");
  const note = page.locator("#noteRegion");
  const hideCue = answer.locator(".hide-toggle");
  const geometry = () =>
    page.evaluate(async () => {
      await Promise.all(document.getAnimations().map((animation) => animation.finished));
      const rect = (selector: string) => {
        const node = document.querySelector(selector);
        if (!node) throw new Error(`missing ${selector}`);
        const box = node.getBoundingClientRect();
        return [box.left, box.top, box.width, box.height].map((value) => Math.round(value * 2) / 2);
      };
      return {
        question: rect("#card .region.q"),
        answer: rect("#ansRegion"),
        reveal: rect("#ansRegion .reveal"),
        code: rect("#ansRegion code"),
        note: rect("#noteRegion"),
        noteBlock: rect("#noteRegion .note"),
      };
    });
  const cover = answer.locator(".hide-cover");
  const covering = () =>
    page.evaluate(() => {
      const region = document.querySelector("#ansRegion")!.getBoundingClientRect();
      const top = document.elementFromPoint(region.left + region.width / 2, region.top + region.height / 2);
      const box = document.querySelector("#ansRegion .hide-cover")?.getBoundingClientRect();
      return {
        onTop: top ? Boolean(top.closest(".hide-cover")) : false,
        region: [region.left, region.top, region.width, region.height].map(Math.round),
        cover: box ? [box.left, box.top, box.width, box.height].map(Math.round) : null,
      };
    });

  await expect(hideCue, "before reveal: nothing to hide").toHaveCount(0);
  await page.getByRole("button", { name: /^Reveal/ }).click();
  await expect(page.getByRole("button", { name: /^Got it/ }), "a seen card, not an introduction").toBeVisible();
  await expect(hideCue, "a seen card offers the hide cue").toHaveCount(1);
  await expect(answer.locator(".cite-toggle"), "beside the source cue on a cited card").toHaveCount(1);
  await expect(hideCue, "the cue names what the next press does").toHaveAttribute("title", "hide the answer to self-test");
  const shown = await geometry();
  await expect(note.locator(".note p").first(), "shown: the note reads").toBeVisible();

  await page.keyboard.press("h");
  await expect(answer, "h hides").toHaveClass(/concealed/);
  await expect(hideCue).toHaveAttribute("title", "show answer");
  await expect(cover, "hidden: one cover").toHaveCount(1);
  await expect(cover, "hidden: the cover names the way back").toContainText("click to reveal");
  const hidden = await covering();
  expect(hidden.onTop, `hidden: the cover is what the answer's centre shows: ${JSON.stringify(hidden)}`).toBe(true);
  expect(hidden.cover, `hidden: the cover fills the answer region: ${JSON.stringify(hidden)}`).toEqual(hidden.region);
  await expect(hideCue, "hidden: the corner cue stays above the cover").toBeVisible();
  await expect(note.locator(".note p").first(), "hidden: the note is invisible").toBeHidden();
  expect(await geometry(), "hidden: question, answer, code and note boxes are where they were").toEqual(shown);

  await page.keyboard.press("h");
  await expect(answer, "h again shows").not.toHaveClass(/concealed/);
  await expect(cover, "shown: the cover is gone").toHaveCount(0);
  await expect(note.locator(".note p").first(), "shown: the note is back").toBeVisible();
  expect(await geometry(), "shown again: nothing moved").toEqual(shown);

  await answer.click({ position: { x: 12, y: 12 } });
  await expect(answer, "a click on the answer hides").toHaveClass(/concealed/);
  await hideCue.click();
  await expect(answer, "the cue shows").not.toHaveClass(/concealed/);
});

test("a revealed new card does not repeat when it will be quizzed", async ({ page }) => {
  const state = {
    ...longContentState({ answerLines: ["Read this answer once."] }),
    introducing: true,
  };
  await page.route("**/api/state", (route) => route.fulfill({ json: state }));
  await openApp(page);

  await expect(
    page.getByText("new card: try to recall it, then reveal.", { exact: true }),
  ).toBeVisible();
  await page.getByRole("button", { name: "Reveal" }).click();

  await expect(page.getByRole("button", { name: "Seen" })).toBeVisible();
  await expect(
    page.getByText("new card: you'll be quizzed on it in about a minute.", { exact: true }),
  ).toHaveCount(0);
});

test("a cloze front fence renders its diagram in the question region", async ({ page }) => {
  const original = longContentState({ answerLines: ["Answer"] });
  const state = {
    ...original,
    card: {
      ...original.card,
      front: "Topic\n```mermaid\nflowchart LR\n A-->B\n```\na sentence with a gap",
      front_runs: [{ text: "Topic" }],
      front_units: [
        { kind: "sentence", text: "Topic", runs: [{ text: "Topic" }] },
        {
          kind: "diagram",
          src: "/img/0123456789abcdef",
          width: 188,
          height: 114,
          alt: "flowchart LR\n A-->B",
        },
        { kind: "sentence", text: "a sentence with a gap", runs: [{ text: "a sentence with a gap" }] },
      ],
    },
  };
  await page.route("**/api/state", (route) => route.fulfill({ json: state }));
  const png = Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGBgAAAABQABXvMqOgAAAABJRU5ErkJggg==",
    "base64",
  );
  await page.route("**/img/0123456789abcdef", (route) =>
    route.fulfill({ body: png, contentType: "image/png" }),
  );
  await openApp(page);

  const question = page.locator(".region.q");
  const diagram = question.locator("img.diagram");
  await expect(diagram).toHaveAttribute("src", "/img/0123456789abcdef");
  await expect(diagram).toHaveAttribute("alt", "flowchart LR\n A-->B");
  await expect(question.getByText("a sentence with a gap")).toBeVisible();
  await expect(question.getByText("```")).toHaveCount(0);
});

test("explain reveal renders the resolved diagram in the authored answer", async ({ page }) => {
  const back = ["```mermaid", "flowchart LR", " A-->B", "```"];
  const original = longContentState({ answerLines: back });
  const state = {
    ...original,
    mode: "explain",
    keypoints: ["A reaches B"],
    keypoint_runs: [[{ text: "A reaches B" }]],
    card: {
      ...original.card,
      back_units: [{
        kind: "diagram",
        src: "/img/0123456789abcdef",
        width: 188,
        height: 114,
        alt: "flowchart LR\n A-->B",
      }],
    },
  };
  await page.route("**/api/state", (route) => route.fulfill({ json: state }));
  const png = Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGBgAAAABQABXvMqOgAAAABJRU5ErkJggg==",
    "base64",
  );
  await page.route("**/img/0123456789abcdef", (route) =>
    route.fulfill({ body: png, contentType: "image/png" }),
  );
  await openApp(page);

  await page.getByRole("button", { name: "Reveal" }).click();
  const diagram = page.locator(".region.a img.diagram");
  await expect(diagram).toHaveAttribute("src", "/img/0123456789abcdef");
  await expect(diagram).toHaveAttribute("alt", "flowchart LR\n A-->B");
});

test("explain reveal renders a supporting quotation as a quote block", async ({ page }) => {
  const back = ["the claim", "> supporting quotation", "> continued quotation"];
  const original = longContentState({ answerLines: back });
  const state = {
    ...original,
    mode: "explain",
    depth: "reconstruct",
    keypoints: ["the claim"],
    keypoint_runs: [[{ text: "the claim" }]],
    card: {
      ...original.card,
      back_units: [
        { kind: "sentence", text: "the claim" },
        {
          kind: "quote",
          units: [{ kind: "sentence", text: "supporting quotation continued quotation" }],
        },
      ],
      answer_steps: [
        { kind: "line", back_from: 0, back_to: 1 },
        {
          kind: "quote",
          back_from: 1,
          back_to: 3,
          units: [{ kind: "sentence", text: "supporting quotation continued quotation" }],
        },
      ],
    },
  };
  await page.route("**/api/state", (route) => route.fulfill({ json: state }));
  await openApp(page);

  await page.getByRole("button", { name: "Reveal" }).click();
  const answer = page.locator(".region.a");
  await expect(answer.locator("blockquote.quote")).toHaveCount(1);
  await expect(answer.getByText("> supporting quotation", { exact: true })).toHaveCount(0);
});

test("a reshaped flip still renders a supporting quotation as a quote block", async ({ page }) => {
  const back = ["the claim", "> supporting quotation", "> continued quotation"];
  const original = longContentState({ answerLines: back });
  const state = {
    ...original,
    card: {
      ...original.card,
      reshaped: true,
      back_units: [
        { kind: "sentence", text: "the claim" },
        {
          kind: "quote",
          units: [{ kind: "sentence", text: "supporting quotation continued quotation" }],
        },
      ],
      answer_steps: [
        { kind: "line", back_from: 0, back_to: 1 },
        {
          kind: "quote",
          back_from: 1,
          back_to: 3,
          units: [{ kind: "sentence", text: "supporting quotation continued quotation" }],
        },
      ],
    },
  };
  await page.route("**/api/state", (route) => route.fulfill({ json: state }));
  await openApp(page);

  await page.getByRole("button", { name: "Reveal" }).click();
  const answer = page.locator(".region.a");
  await expect(answer.locator("blockquote.quote")).toHaveCount(1);
  await expect(answer.getByText("> supporting quotation", { exact: true })).toHaveCount(0);
});

test("a reshaped introduction renders a supporting quotation as a quote block", async ({ page }) => {
  const back = ["the claim", "> supporting quotation", "> continued quotation"];
  const original = longContentState({ answerLines: back });
  const state = {
    ...original,
    introducing: true,
    card: {
      ...original.card,
      reshaped: true,
      back_units: [
        { kind: "sentence", text: "the claim" },
        {
          kind: "quote",
          units: [{ kind: "sentence", text: "supporting quotation continued quotation" }],
        },
      ],
      answer_steps: [
        { kind: "line", back_from: 0, back_to: 1 },
        {
          kind: "quote",
          back_from: 1,
          back_to: 3,
          units: [{ kind: "sentence", text: "supporting quotation continued quotation" }],
        },
      ],
    },
  };
  await page.route("**/api/state", (route) => route.fulfill({ json: state }));
  await openApp(page);
  // An introduction shows its answer on the FIRST reveal, so asserting before
  // this click reads the pre-reveal hint rather than the answer.
  await page.getByRole("button", { name: "Reveal" }).click();

  const answer = page.locator(".region.a");
  await expect(answer.locator("blockquote.quote")).toHaveCount(1);
  await expect(answer.getByText("> supporting quotation", { exact: true })).toHaveCount(0);
});

test("browse renders a reshaped supporting quotation as a quote block", async ({ page }) => {
  const back = ["the claim", "> supporting quotation", "> continued quotation"];
  const original = longContentState({ answerLines: back });
  const card = {
    ...original.card,
    reshaped: true,
    back_units: [
      { kind: "sentence", text: "the claim" },
      {
        kind: "quote",
        units: [{ kind: "sentence", text: "supporting quotation continued quotation" }],
      },
    ],
    answer_steps: [
      { kind: "line", back_from: 0, back_to: 1 },
      {
        kind: "quote",
        back_from: 1,
        back_to: 3,
        units: [{ kind: "sentence", text: "supporting quotation continued quotation" }],
      },
    ],
  };
  await page.route("**/api/browse", (route) =>
    route.fulfill({ json: { cards: [card], label: "quoted deck" } }),
  );
  await openApp(page);
  await adultDeckRow(page, "Animals").click();
  await adultDeckRow(page, "cats").hover();
  await page.keyboard.press("b");

  const answer = page.locator(".region.a");
  await expect(answer.locator("blockquote.quote")).toHaveCount(1);
  await expect(answer.getByText("> supporting quotation", { exact: true })).toHaveCount(0);
});

// The empty "Nothing due." summary (nothing reviewed or introduced) shows one
// quiet line saying when the next scheduled card comes due. The server-side
// production of `next_due_ms` on the done payload is covered by tests/api.rs;
// here the payload is mocked (as the tutor tests mock /api/ask) so the exact
// reviews==0/introduced==0 screen renders regardless of fixture scheduling, and
// the real embedded review.html JS is exercised against a fresh build.
test("an empty session says when the next card is due", async ({ page }) => {
  const done = {
    kind: "review",
    phase: "done",
    card: null,
    choices: null,
    choice_runs: null,
    keypoints: null,
    keypoint_runs: null,
    introducing: false,
    mode: "flip",
    depth: "recall",
    input: "type",
    remaining: 0,
    initial: 0,
    reviews: 0,
    passed: 0,
    failed: 0,
    introduced: 0,
    can_restart: false,
    next_due_ms: Date.now() + 5 * 60 * 1000,
    label: "solo.md",
  };
  await page.route("**/api/state", (route) => route.fulfill({ json: done }));
  await openApp(page);

  await expect(page.getByRole("heading", { name: "Nothing due.", exact: true })).toBeVisible();
  await expect(page.locator(".summary .remark")).toHaveText(/^Next due in \d+ min\.$/);
});

test("the session summary offers no exam", async ({ page }) => {
  const done = {
    kind: "review",
    phase: "done",
    card: null,
    choices: null,
    choice_runs: null,
    keypoints: null,
    keypoint_runs: null,
    introducing: false,
    mode: "flip",
    depth: "recall",
    input: "type",
    remaining: 0,
    initial: 1,
    reviews: 1,
    passed: 1,
    failed: 0,
    introduced: 0,
    partial: 0,
    exam_due: ["animals/wild.md"],
    can_restart: false,
    next_due_ms: null,
    due_left: 0,
    new_left: 0,
    label: "wild.md",
  };
  await page.route("**/api/state", (route) => route.fulfill({ json: done }));
  await openApp(page);

  await expect(page.locator(".exam-ready")).toHaveCount(0);
  await expect(page.getByRole("button", { name: /exam/i })).toHaveCount(0);
  await captureAssignment24(page, "summary");
});

test("the tutor leave prompt owns Enter and Escape from the chat box", async ({ page }) => {
  await openWildCram(page, "Recall");
  await answerCurrentWildCard(page);
  await mockCompletedTutor(page);
  await page.getByRole("button", { name: /^Ask/ }).click();
  await expect(page.locator(".ask-q")).toHaveText("Why?");

  const input = page.locator(".ask-input");
  await expect(input).toBeFocused();
  await input.press("Escape");
  const leave = page.getByRole("button", { name: /^Leave anyway/ });
  await expect(leave).toBeVisible();
  await expect(leave.locator(".k")).toHaveText("enter");
  await expect(input).not.toBeFocused();

  await page.keyboard.press("Enter");
  await expect(page.locator(".ask-panel")).toHaveCount(0);

  await page.getByRole("button", { name: /^Ask/ }).click();
  await expect(input).toBeFocused();
  await input.press("Escape");
  await expect(leave).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(leave).toHaveCount(0);
  await expect(page.locator(".ask-panel")).toBeVisible();
  await expect(page.getByRole("button", { name: /^Close/ })).toBeVisible();
  await expect(input).toBeFocused();
});

test("the theme sheet's sample note is drawn like a real note", async ({ page }) => {
  // The sample card previews a palette without touching the app; its note
  // must read the same tokens the review card's note reads, or a retired
  // variable leaves it unstyled while every real note looks right.
  await openApp(page);
  await page.evaluate(() => (document.getElementById("theme-open") as HTMLElement).click());
  const note = page.locator(".theme-sample .ts-note");
  await expect(note).toBeVisible();
  await expect(note).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
  // The default palette is dark, so the NOTE badge colour is GitHub's dark blue.
  await expect(note).toHaveCSS("border-left-color", "rgb(68, 147, 248)");
  await expect(note.locator(".ts-badge")).toHaveText("Note");
});

test("a long tutor conversation never squeezes the card box at its top", async ({ page }) => {
  await openWildCram(page, "Recall");
  await answerCurrentWildCard(page);
  const long = "The cheapest form is a compile-time check, not a separate pipeline. ".repeat(14);
  await page.route("**/api/ask", (route) =>
    route.fulfill({
      json: {
        transcript: [1, 2, 3].map((n) => ({ q: `Follow-up question ${n}?`, a: long })),
        thinking: false,
        status: null,
        error: null,
        draft: null,
      },
    }),
  );
  await page.getByRole("button", { name: /^Ask/ }).click();
  await expect(page.locator(".ask-q").first()).toHaveText("Follow-up question 1?");
  const card = page.locator(".ask-card");
  const sizes = await card.evaluate((element) => ({
    shown: element.clientHeight,
    content: element.scrollHeight,
    cap: Math.floor(window.innerHeight * 0.3),
  }));
  expect(
    sizes.shown,
    `card box shows ${sizes.shown}px of ${sizes.content}px content (cap ${sizes.cap}px)`,
  ).toBeGreaterThanOrEqual(Math.min(sizes.content, sizes.cap) - 2);
});

test("a fenced tutor answer renders as a code block", async ({ page }) => {
  await openWildCram(page, "Recall");
  await answerCurrentWildCard(page);
  await page.route("**/api/ask", (route) =>
    route.fulfill({
      json: {
        transcript: [{
          q: "Show the function.",
          a: "```rust\nfn answer() {\n    println!(\"yes\");\n}\n```",
          units: [{
            kind: "code",
            lines: ["fn answer() {", "    println!(\"yes\");", "}"],
          }],
        }],
        thinking: false,
        status: null,
        error: null,
        draft: null,
      },
    }),
  );

  await page.getByRole("button", { name: /^Ask/ }).click();

  const code = page.locator(".ask-a pre code");
  await expect(code).toHaveText("fn answer() {\n    println!(\"yes\");\n}");
  await expect(page.locator(".ask-a")).not.toContainText("```");
});

test("leaving an unsaved tutor returns to its originating card without pulling state", async ({ page }) => {
  await openWildCram(page, "Recall");
  const firstState = await (await page.request.get("/api/state", { headers: AUTHORIZATION })).json();
  const beforeSkip = await page.locator(".front-text").textContent();
  await Promise.all([
    page.waitForResponse((res) => res.url().includes("/api/skip")),
    skipCard(page),
  ]);
  // The response arriving is not the render: wait for the card to change
  // before reading the origin front (a two-card session always swaps on skip).
  await expect(page.locator(".front-text")).not.toHaveText(beforeSkip ?? "");
  const originFront = await page.locator(".front-text").textContent();
  await answerCurrentWildCard(page);
  await mockCompletedTutor(page);
  await page.getByRole("button", { name: /^Ask/ }).click();
  await expect(page.locator(".ask-q")).toHaveText("Why?");
  await page.getByRole("button", { name: /^Close/ }).click();

  let statePulls = 0;
  await page.route("**/api/state", (route) => {
    statePulls += 1;
    return route.fulfill({ json: firstState });
  });
  await page.getByRole("button", { name: /^Leave anyway/ }).click();

  await expect(page.locator(".ask-panel")).toHaveCount(0);
  expect(statePulls).toBe(0);
  await expect(page.locator(".front-text")).toHaveText(originFront ?? "");
});

test("a revealed note matches its choice column width and text size", async ({ page }, testInfo) => {
  // Fresh deck: queue order is deck order, so the giraffe card (the only one
  // with a note) serves first regardless of what earlier tests engaged.
  const resetResponse = await page.request.post("/api/reset", {
    data: { deck: "animals/wild.md" },
    headers: AUTHORIZATION,
  });
  expect(resetResponse.ok(), "the isolation reset must land").toBeTruthy();
  // Reload after the out-of-band reset: the picker listing gates the row
  // actions and was fetched before the reset landed.
  await openApp(page);
  await openWildCram(page, "Recognize");
  await answerCurrentWildCard(page);

  const choices = page.locator(".options");
  const note = page.locator(".note");
  await expect(note).toBeVisible();
  const choicesBox = await choices.boundingBox();
  const noteBox = await note.boundingBox();
  await page.screenshot({ path: testInfo.outputPath("note-layout.png"), fullPage: true });
  expect(choicesBox).not.toBeNull();
  expect(noteBox).not.toBeNull();
  expect(Math.abs((choicesBox?.width ?? 0) - (noteBox?.width ?? 0))).toBeLessThanOrEqual(1);

  const choicesFontSize = await choices.locator(".option").first().evaluate((node) => getComputedStyle(node).fontSize);
  const noteFontSize = await note.evaluate((node) => getComputedStyle(node).fontSize);
  expect(noteFontSize).toBe(choicesFontSize);
});

test("focusing a deck opens the drawer with its description, size and heatmap, no due count", async ({ page }, testInfo) => {
  await adultDeckRow(page, "Animals").click();
  await adultDeckRow(page, "wild").click(); // focuses the row → opens the drawer

  // A sibling row's drawer stays in the DOM for its close animation, and
  // filtering by "2 cards" matched it too whenever the runner was slow enough:
  // the text is not unique. The open drawer is the one after the FOCUSED row,
  // which the closing one no longer is.
  const drawer = page.locator(".deckrow:focus + .drawer-wrap .drawer");
  await expect(drawer).toHaveCount(1);
  await expect(drawer.locator(".drawer-description")).toHaveText(/wild animals/i);
  // The progress funnel, top-right: both wild cards counted lib-side. The
  // note-layout test above reset wild and answered one card without ever
  // leaving it, and an abandoned sitting persists nothing (ADR 0035), so
  // both cells stay empty.
  await expect(drawer.locator(".drawer-size")).toHaveText("2 cards");
  await expect(drawer.locator(".crumb-cell")).toHaveCount(2); // one per stamped card
  await expect(drawer.locator(".crumb-cell.learning")).toHaveCount(0);
  await expect(drawer.locator(".crumb-cell.seen")).toHaveCount(0);
  await expect(drawer.locator(".crumb-cell.empty")).toHaveCount(2);
  await expect(page.locator(".drawer-due")).toHaveCount(0); // the old due count is gone
  await drawer.screenshot({ path: testInfo.outputPath("drawer.png") });
});

test("filtering a focused deck out closes its drawer", async ({ page }) => {
  await adultDeckRow(page, "Animals").click();
  await adultDeckRow(page, "wild").click();
  await expect(page.locator(".deckrow:focus + .drawer-wrap .drawer")).toHaveCount(1);

  await page.locator("#barFilter").fill("no deck has this name");

  await expect(page.getByText("No decks match.", { exact: true })).toBeVisible();
  await expect(page.locator(".drawer")).toHaveCount(0);
});

test("jumping to the last deck with G reveals its drawer, not just opens it", async ({ page }) => {
  // A viewport short enough that the last row sits at the bottom edge: the
  // drawer opens *below* it, so merely existing is not enough. This is the
  // reported case, and a tall viewport cannot reproduce it.
  await page.setViewportSize({ width: 900, height: 340 });
  await adultDeckRow(page, "Animals").click();
  await adultDeckRow(page, "cats").click();
  await page.keyboard.press("Shift+G");

  const focused = page.locator(".deckrow:focus");
  await expect(focused).toHaveCount(1);
  const drawer = page.locator(".drawer-wrap");
  await expect(drawer).toHaveCount(1);
  // The drawer is animated open, so give it its height before asking where it is.
  await expect(drawer).toBeInViewport();
});

test("a repeat G-jump keeps the drawer clear of the footer", async ({ page }) => {
  // The cached-drawer path renders synchronously inside the focus handler, so
  // the browser's own scroll-the-focused-row runs afterwards and can drop the
  // drawer behind the footer legend (user report 2026-08-01: first jump
  // works, repeats hide the drawer). Same short viewport as the reveal test.
  await page.setViewportSize({ width: 900, height: 340 });
  await adultDeckRow(page, "Animals").click();
  await adultDeckRow(page, "cats").click();
  await page.keyboard.press("Shift+G");
  // Two wraps can coexist briefly (the old drawer animating closed); the live
  // one is the later in document order.
  await page.locator(".drawer-wrap").last().waitFor();
  await page.keyboard.press("g");
  await page.waitForTimeout(400);
  await page.keyboard.press("Shift+G");
  await page.waitForTimeout(400);

  const overlap = await page.evaluate(() => {
    const wraps = document.querySelectorAll(".drawer-wrap");
    const wrap = wraps[wraps.length - 1];
    const legend = document.querySelector("#legend");
    if (!wrap || !legend) return "missing";
    const w = wrap.getBoundingClientRect();
    const l = legend.getBoundingClientRect();
    return { wrapBottom: Math.round(w.bottom), legendTop: Math.round(l.top) };
  });
  expect(overlap, "drawer and legend present").not.toBe("missing");
  expect(
    (overlap as { wrapBottom: number }).wrapBottom,
    `repeat-jump drawer must sit fully above the footer: ${JSON.stringify(overlap)}`,
  ).toBeLessThanOrEqual((overlap as { legendTop: number }).legendTop);
});

test("a card merely shown in an earlier session stays an untouched empty cell", async ({ page }) => {
  // The task-list test above selected `fronts` and rendered its only card
  // without acknowledging or grading it: presented, nothing more.
  // Presentation persists nothing (ADR 0035), so the drawer must show it as
  // untouched, not as seen.
  await adultDeckRow(page, "Animals").click();
  await adultDeckRow(page, "fronts").click();

  // A sibling drawer can linger mid-close, and its card count is no more
  // unique than any other deck's. The open drawer is the one after the
  // FOCUSED row, which the closing one no longer is.
  const drawer = page.locator(".deckrow:focus + .drawer-wrap .drawer");
  await expect(drawer).toHaveCount(1);
  await expect(drawer.locator(".drawer-size")).toHaveText("1 card");
  await expect(drawer.locator(".crumb-cell.seen")).toHaveCount(0);
  await expect(drawer.locator(".crumb-cell.empty")).toHaveCount(1);
  await expect(drawer.locator(".crumb-cell.learning")).toHaveCount(0);
});

// KNOWN GAP: the learned green/yellow/red heatmap bands are unreachable in
// e2e: a learned cell needs a GRADUATED card (two spaced Goods across the
// 10-minute learning hold), and the fixture contract (../README.md) bans both
// sleeps and synthesised progress. The banding itself is pinned lib-side
// (src/session.rs learned_tiers_band_current_retrievability_not_history) and
// on the wire (src/serve/contract.rs, tests/api.rs); only the CSS-class hookup
// for the three learned strings lacks browser coverage.
test.fixme("a graduated deck shows green/yellow/red learned cells in the drawer", () => {});

test("the ☰ menu opens without error", async ({ page }) => {
  await page.locator("#kebab").click();
  await expect(page.locator("#menu")).toHaveClass(/open/);
  await expect(page.locator("#mAdd")).toBeVisible(); // a picker-context item, since nothing is selected
  await expect(page.locator("#mDelete")).toBeVisible();
  await page.locator("#kebab").click(); // close it again
});

test("the shortcuts sheet opens and Escape closes it", async ({ page }) => {
  await page.locator("#kebab").click();
  await page.locator("#mShortcuts").click();

  await expect(page.locator("#sheet")).toBeVisible();
  await expect(page.locator("#sheetPanel")).toContainText("Picker shortcuts");

  await page.keyboard.press("Escape");

  await expect(page.locator("#sheet")).toBeHidden();
});

test("library removal requires the exact focused name before posting", async ({ page }) => {
  await expect(adultDeckRow(page, "Animals")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  const workspace = adultDeckRow(page, "Removal Target");
  await expect(workspace).toBeFocused();
  await page.locator("#kebab").click();
  await page.locator("#mDelete").click();

  await expect(page.locator("#sheetPanel")).toContainText("1 deck, 0 cards with progress");
  const confirm = page.locator("#removeConfirm");
  const remove = page.getByRole("button", { name: "Remove permanently" });
  await confirm.fill("removal-targe");
  await expect(remove).toBeDisabled();
  await confirm.fill("removal-target");
  await expect(remove).toBeEnabled();

  const [response] = await Promise.all([
    page.waitForResponse((res) =>
      res.url().endsWith("/api/library/remove") && res.request().method() === "POST"
    ),
    remove.click(),
  ]);

  expect(response.status()).toBe(200);
  expect(response.request().postDataJSON()).toEqual({ name: "removal-target" });
  await expect(page.locator("#sheet")).toBeHidden();
  await expect(page.locator("#notice")).toHaveText(
    "removed workspace 'removal-target'; folder kept: it contains files Alix doesn't own"
  );
  await expect(adultDeckRow(page, "Removal Target")).toHaveCount(0);
});

// A never-seen card is introduced, never graded (POST /api/introduce), and the
// introduction cooldown then keeps it out of an ordinary session for minutes,
// which the fixture contract forbids waiting for. Cram queues cards that are
// not due, so an introduced card comes back inside the cooldown as a real quiz
// and the grade path is reachable in one run on the ordinary server (checked
// against the binary first: a cram select after two introductions serves
// `introducing: false`, and POST /api/grade answers 200 and advances).
test("grading fires POST /api/grade and advances the session", async ({ page, request }) => {
  const reset = await request.post("/api/reset", { data: { deck: "animals/wild.md" } });
  expect(reset.ok(), await reset.text()).toBeTruthy();
  await openApp(page);

  // Pass one: introduce both cards through the UI (a pick acknowledges, Seen
  // posts /api/introduce), until the session ends.
  await adultDeckRow(page, "Animals").click();
  await adultDeckRow(page, "wild").click();
  await page.getByTitle("choose a depth").click();
  await Promise.all([
    page.waitForResponse((res) => res.url().includes("/api/select")),
    page.getByRole("button", { name: /^Recall/ }).click(),
  ]);
  for (let introduced = 0; introduced < 2; introduced += 1) {
    await answerCurrentWildCard(page);
    const [introduceResponse] = await Promise.all([
      page.waitForResponse((res) => res.url().includes("/api/introduce") && res.request().method() === "POST"),
      page.getByRole("button", { name: "Seen" }).click(),
    ]);
    expect(introduceResponse.status()).toBe(200);
  }
  await expect(page.locator(".summary")).toBeVisible();

  // Pass two: cram serves the introduced cards as real quizzes.
  await request.post("/api/deselect", { data: {} });
  await openApp(page);
  await openWildCram(page, "Recall");
  await expect(page.locator(".front-text")).toBeVisible();
  const firstFront = await page.locator(".front-text").textContent();
  await expect(page.getByRole("button", { name: "Seen" })).toHaveCount(0);

  // Reveal (Space), pick passed ("n"), then send it (Enter): the
  // [keys.review] defaults in src/config.rs Bindings::default.
  await page.keyboard.press("Space");
  await page.keyboard.press("n");
  await expect(page.getByRole("button", { name: /^Next/ }), "n picks Got it").toBeVisible();
  const [gradeRequest, gradeResponse] = await Promise.all([
    page.waitForRequest((req) => req.url().includes("/api/grade") && req.method() === "POST"),
    page.waitForResponse((res) => res.url().includes("/api/grade") && res.request().method() === "POST"),
    page.keyboard.press("Enter"),
  ]);
  expect(gradeRequest.postDataJSON()).toEqual({ grade: "passed" });
  expect(gradeResponse.status()).toBe(200);
  const graded = await gradeResponse.json();
  expect(graded.reviews, "the grade is a real review, not an introduction").toBe(1);
  expect(graded.passed).toBe(1);
  await expect(page.locator(".front-text")).not.toHaveText(firstFront ?? "");
});

test("the first topic introduction auto-opens without inline and the next topic card stays closed", async ({ page, request }) => {
  const reset = await request.post("/api/reset", { data: { deck: "animals/sectioned.md" } });
  expect(reset.ok(), `reset fresh deck with topics: status=${reset.status()}`).toBeTruthy();
  await openApp(page);

  await adultDeckRow(page, "Animals").click();
  await adultDeckRow(page, "Topics").click();
  await Promise.all([
    page.waitForResponse((response) => response.url().includes("/api/select")),
    page.getByRole("button", { name: "Learn" }).click(),
  ]);

  const drawer = page.locator(".topic-drawer");
  await expect(drawer, "first topic card: drawer opens by itself").toBeVisible();
  await expect(
    drawer.getByRole("heading", { name: "Ocean depths" }),
    "first topic card: line zero is a heading",
  ).toBeVisible();
  await expect(
    drawer.getByText("Sunlight reaches only the top layer.", { exact: true }),
    "first topic card: prose follows the heading",
  ).toBeVisible();
  await expect(page.locator(".topic-inline"), "first topic card: inline context is absent").toHaveCount(0);
  await expect(page.locator(".topic-title"), "first topic card: no heading on the card face").toHaveCount(0);
  await page.evaluate(async () => {
    await Promise.all(document.getAnimations().map((animation) => animation.finished.catch(() => undefined)));
  });
  const autoBounds = await page.evaluate(() => {
    const rect = (selector: string) => {
      const value = document.querySelector(selector)?.getBoundingClientRect();
      return value ? { bottom: value.bottom, top: value.top } : null;
    };
    return { panel: rect(".topic-drawer-panel"), question: rect("#card .region.q"), height: window.innerHeight };
  });
  expect(
    Math.abs((autoBounds.panel?.bottom ?? Number.MAX_SAFE_INTEGER) - autoBounds.height),
    `automatic sheet rests on the page bottom once the card has dealt in: ${JSON.stringify(autoBounds)}`,
  ).toBeLessThanOrEqual(1);
  expect(
    autoBounds.panel?.top,
    `automatic sheet leaves the question visible above it: ${JSON.stringify(autoBounds)}`,
  ).toBeGreaterThanOrEqual((autoBounds.question?.bottom ?? Number.MAX_SAFE_INTEGER) - 1);
  if (process.env.TOPIC_CONTEXT_SCREENSHOTS) {
    await page.screenshot({ path: `${process.env.TOPIC_CONTEXT_SCREENSHOTS}/topic-drawer-auto-open.png` });
  }
  const firstFront = await page.locator(".front-text").textContent();

  await page.keyboard.press("Escape");
  await expect(drawer, "first topic card: Escape closes the automatic drawer").toHaveCount(0);
  await page.getByRole("button", { name: /^Context/ }).click();
  await expect(drawer, "first topic card: the Context chip reopens the drawer").toBeVisible();
  await page.keyboard.press("Escape");
  await expect(drawer, "first topic card: Escape closes the reopened drawer").toHaveCount(0);
  await page.getByRole("button", { name: "Reveal" }).click();
  await expect(drawer, "first topic card after reveal: drawer stays closed").toHaveCount(0);
  await Promise.all([
    page.waitForResponse((response) => response.url().includes("/api/introduce")),
    page.getByRole("button", { name: "Seen" }).click(),
  ]);

  await expect(
    page.locator(".front-text"),
    `second topic card: front advances from ${JSON.stringify(firstFront)}`,
  ).not.toHaveText(firstFront ?? "");
  await expect(page.locator(".topic-inline"), "second topic card: inline context is absent").toHaveCount(0);
  await expect(drawer, "second topic card: drawer does not auto-open").toHaveCount(0);
  await expect(page.locator(".topic-title"), "second topic card: no heading on the card face").toHaveCount(0);
  await page.getByRole("button", { name: /^Context/ }).click();
  await expect(drawer, "second topic card: the Context chip opens the drawer").toBeVisible();
  await expect(drawer.getByRole("heading", { name: "Ocean depths" }), "second topic card: the sheet names the topic").toBeVisible();
  await page.keyboard.press("Escape");
  await expect(drawer, "second topic card: Escape closes the drawer").toHaveCount(0);
});

test("same-heading same-prompt topics each auto-open once by exact topic identity", async ({ page }) => {
  const first = {
    ...longContentState({
      answerLines: ["Answer one"],
      front: "same?",
      topicFirst: true,
      topicLines: ["Shared", "First topic prose."],
      studyRevision: 71,
    }),
    introducing: true,
  };
  const second = {
    ...longContentState({
      answerLines: ["Answer two"],
      front: "same?",
      topicFirst: true,
      topicLines: ["Shared", "Second topic prose."],
      studyRevision: 72,
    }),
    introducing: true,
  };
  await page.route("**/api/state", (route) => route.fulfill({ json: first }));
  await page.route("**/api/introduce", (route) => route.fulfill({ json: second }));
  await openApp(page);

  const drawer = page.locator(".topic-drawer");
  await expect(drawer, "first Shared topic: drawer opens by itself").toBeVisible();
  await expect(drawer.getByText("First topic prose.", { exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(drawer, "first Shared topic: drawer closes").toHaveCount(0);

  await page.getByRole("button", { name: "Reveal" }).click();
  await expect(drawer, "first Shared topic after reveal: drawer stays closed").toHaveCount(0);
  await page.getByRole("button", { name: "Menu" }).click();
  await page.getByRole("menuitem", { name: /^Draw answers/ }).click();
  await expect(drawer, "first Shared topic after same-card rerender: drawer stays closed").toHaveCount(0);

  await Promise.all([
    page.waitForResponse((response) => response.url().includes("/api/introduce")),
    page.getByRole("button", { name: "Seen" }).click(),
  ]);
  await expect(page.locator(".front-text"), "second Shared topic: the prompt is deliberately identical").toHaveText("same?");
  await expect(drawer, "second Shared topic: distinct prose opens a fresh drawer").toBeVisible();
  await expect(drawer.getByRole("heading", { name: "Shared" })).toBeVisible();
  await expect(drawer.getByText("Second topic prose.", { exact: true })).toBeVisible();
  await expect(page.locator(".topic-inline"), "both Shared topics: inline context stays absent").toHaveCount(0);
});

test("an open topic drawer swallows every review key", async ({ page }) => {
  const state = longContentState({
    answerLines: ["The answer must remain concealed."],
    citations: [{
      locator: "source.md:1",
      excerpt: { path: "source.md", lines: [{ n: 1, text: "source evidence" }], truncated: false },
      error: null,
    }],
    topicLines: ["Key isolation", "The card stays inert while this drawer is open."],
    studyRevision: 41,
  });
  const mutations: string[] = [];
  await page.route("**/api/state", (route) => route.fulfill({ json: state }));
  await page.route(/\/api\/(skip|grade|choose|introduce|remove|ask|restart)$/, (route) => {
    mutations.push(`${route.request().method()} ${new URL(route.request().url()).pathname}`);
    return route.fulfill({ json: state });
  });
  await openApp(page);

  await page.getByRole("button", { name: /^Context/ }).click();
  await expect(page.locator(".topic-drawer"), "key sweep start: drawer is open").toBeVisible();
  const before = await page.evaluate(
    (headers) => fetch("/api/state", { headers }).then((response) => response.json()),
    AUTHORIZATION,
  );
  for (const key of ["Space", "Control+s", "1", "2", "3", "a", "Control+x", "r", "s", "h"]) {
    await page.keyboard.press(key);
    await expect(page.locator(".topic-drawer"), `key sweep ${key}: drawer stays open`).toBeVisible();
  }
  const after = await page.evaluate(
    (headers) => fetch("/api/state", { headers }).then((response) => response.json()),
    AUTHORIZATION,
  );

  expect(
    after.study_revision,
    `key sweep revision: before=${before.study_revision} after=${after.study_revision}`,
  ).toBe(before.study_revision);
  expect(mutations, `key sweep mutations: ${JSON.stringify(mutations)}`).toEqual([]);
  await expect(page.locator("#ansRegion .reveal"), "key sweep reveal: answer stays concealed").toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(page.locator(".topic-drawer"), "key sweep Escape: drawer closes").toHaveCount(0);
});

test("a card without a topic shows no topic title, no Context chip, and ignores a click on the question", async ({ page }) => {
  await page.route("**/api/state", (route) => route.fulfill({
    json: longContentState({ answerLines: ["Answer"] }),
  }));
  await openApp(page);

  await expect(page.locator(".topic-title"), "card without a topic: title is absent").toHaveCount(0);
  await expect(page.getByRole("button", { name: /^Context/ }), "card without a topic: no Context chip").toHaveCount(0);
  const question = page.locator("#card .region.q");
  await expect(question, "card without a topic: the question is not marked as an opener").not.toHaveClass(/has-topic/);
  expect(
    await question.evaluate((element) => window.getComputedStyle(element).cursor),
    "card without a topic: the question does not read as clickable",
  ).not.toBe("pointer");
  await question.click();
  await expect(page.locator(".topic-drawer"), "card without a topic: a click on the question opens nothing").toHaveCount(0);
});

test("the Context chip, the c key and the review menu open the drawer before the reveal; the question does not, and none of them after it", async ({ page }) => {
  await page.route("**/api/state", (route) => route.fulfill({
    json: longContentState({
      answerLines: ["Answer"],
      topicLines: ["Drawer routes", "Selectable drawer prose."],
    }),
  }));
  await openApp(page);

  await expect(page.locator(".topic-drawer"), "non-first topic: drawer starts closed").toHaveCount(0);
  await expect(page.locator(".topic-title"), "non-first topic: no heading on the card face").toHaveCount(0);
  expect(
    await page.locator("#card .region.q").evaluate((element) => window.getComputedStyle(element).cursor),
    "card under a topic: the question does not read as clickable",
  ).not.toBe("pointer");
  await page.locator("#card .region.q").click();
  await expect(page.locator(".topic-drawer"), "a click on the question opens nothing").toHaveCount(0);
  const contextChip = page.getByRole("button", { name: /^Context/ });
  await page.evaluate(() => {
    const animated: string[] = [];
    const original = Element.prototype.animate;
    Element.prototype.animate = function (this: Element, ...args: Parameters<Element["animate"]>) {
      animated.push(this.className);
      return original.apply(this, args);
    };
    (window as unknown as { animated: string[] }).animated = animated;
  });
  await contextChip.click();
  const drawer = page.locator(".topic-drawer");
  await expect(drawer, "chip route: drawer opens").toBeVisible();
  const panel = drawer.locator(".topic-drawer-panel");
  await expect(panel, "chip route: focus enters the drawer").toBeFocused();
  await expect(panel.getByRole("heading", { name: "Drawer routes" }), "chip route: heading renders").toBeVisible();
  await drawer.evaluate(async (element) => {
    await Promise.all(element.getAnimations({ subtree: true }).map((animation) => animation.finished));
  });
  expect(
    await page.evaluate(() => (window as unknown as { animated: string[] }).animated),
    "only the panel slides in; the dim appears at once",
  ).toEqual(["topic-drawer-panel"]);
  const bounds = await page.evaluate(() => {
    const rect = (selector: string) => {
      const value = document.querySelector(selector)?.getBoundingClientRect();
      return value ? { bottom: value.bottom, left: value.left, right: value.right, top: value.top } : null;
    };
    const covering = (selector: string) => {
      const box = document.querySelector(selector)!.getBoundingClientRect();
      return document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2)?.className ?? null;
    };
    return {
      closer: rect(".topic-drawer-close"),
      drawer: rect(".topic-drawer"),
      overBar: covering(".bar"),
      overQuestion: covering("#card .region.q"),
      panel: rect(".topic-drawer-panel"),
      question: rect("#card .region.q"),
      viewport: { height: window.innerHeight, width: window.innerWidth },
    };
  });
  const near = (actual: number | undefined, wanted: number, law: string) =>
    expect(Math.abs((actual ?? Number.MAX_SAFE_INTEGER) - wanted), `${law}: ${JSON.stringify(bounds)}`).toBeLessThanOrEqual(1);
  near(bounds.drawer?.top, 0, "the dim starts at the page top");
  near(bounds.drawer?.left, 0, "the dim starts at the page's left edge");
  near(bounds.drawer?.right, bounds.viewport.width, "the dim reaches the page's right edge");
  near(bounds.drawer?.bottom, bounds.viewport.height, "the dim reaches the page bottom");
  expect(bounds.overBar, `the header sits behind the dim: ${JSON.stringify(bounds)}`).toBe("topic-drawer-scrim");
  expect(bounds.overQuestion, `the question sits behind the dim: ${JSON.stringify(bounds)}`).toBe("topic-drawer-scrim");
  near(bounds.panel?.bottom, bounds.viewport.height, "the sheet rests on the page bottom");
  expect(
    bounds.panel?.top ?? -1,
    `a short topic takes only the room it needs: ${JSON.stringify(bounds)}`,
  ).toBeGreaterThan(bounds.viewport.height / 2);
  near(
    (bounds.panel?.left ?? 0) - 0,
    bounds.viewport.width - (bounds.panel?.right ?? 0),
    "the sheet is centred on the page",
  );
  expect(
    (bounds.panel?.right ?? 0) - (bounds.panel?.left ?? 0),
    `the sheet is no wider than the page: ${JSON.stringify(bounds)}`,
  ).toBeLessThanOrEqual(bounds.viewport.width);
  expect(bounds.closer, `the sheet carries a close mark: ${JSON.stringify(bounds)}`).not.toBeNull();
  expect(
    (bounds.panel?.right ?? 0) - (bounds.closer?.right ?? 0),
    `the close mark sits at the sheet's right edge: ${JSON.stringify(bounds)}`,
  ).toBeLessThanOrEqual(24);
  expect(
    (bounds.closer?.top ?? 0) - (bounds.panel?.top ?? 0),
    `the close mark sits at the sheet's top edge: ${JSON.stringify(bounds)}`,
  ).toBeLessThanOrEqual(24);
  await page.getByRole("button", { name: "Close topic context" }).click();
  await expect(drawer, "close mark route: the sheet closes").toHaveCount(0);
  await contextChip.click();
  await expect(drawer, "chip route after the close mark: the sheet reopens").toBeVisible();
  if (process.env.TOPIC_CONTEXT_SCREENSHOTS) {
    await page.screenshot({ path: `${process.env.TOPIC_CONTEXT_SCREENSHOTS}/topic-drawer.png` });
  }
  const selection = await drawer.locator(".topic-prose").evaluate((element) => {
    const range = document.createRange();
    range.selectNodeContents(element);
    const selected = window.getSelection();
    selected?.removeAllRanges();
    selected?.addRange(range);
    return String(selected);
  });
  expect(selection, `drawer selection: ${JSON.stringify(selection)}`).toContain("Selectable drawer prose.");

  await page.keyboard.press("c");
  await expect(drawer, "context key route: drawer closes").toHaveCount(0);
  await page.keyboard.press("c");
  await expect(drawer, "context key route: the key reopens it with focus on the page").toBeVisible();
  await page.keyboard.press("Escape");
  await expect(drawer, "context key route: Escape closes it again").toHaveCount(0);
  await contextChip.click();
  await expect(drawer, "chip route again: drawer reopens").toBeVisible();
  const dimmedQuestion = (await page.locator("#card .region.q").boundingBox())!;
  await page.mouse.click(dimmedQuestion.x + dimmedQuestion.width / 2, dimmedQuestion.y + dimmedQuestion.height / 2);
  await expect(drawer, "a click on the dimmed question closes the drawer").toHaveCount(0);
  await page.getByRole("button", { name: "Menu" }).click();
  await page.getByRole("menuitem", { name: /^Context/ }).click();
  await expect(drawer, "menu route: drawer opens").toBeVisible();
  await page.locator(".topic-drawer-scrim").click({ position: { x: 4, y: 4 } });
  await expect(drawer, "scrim route: drawer closes").toHaveCount(0);

  await page.getByRole("button", { name: /^Reveal/ }).click();
  await expect(contextChip, "after the reveal: no Context chip").toHaveCount(0);
  await page.keyboard.press("c");
  await expect(drawer, "after the reveal: the c key opens nothing").toHaveCount(0);
  await page.getByRole("button", { name: "Menu" }).click();
  await expect(page.getByRole("menuitem", { name: /^Context/ }), "after the reveal: no menu entry").toBeHidden();
});

test("a state applied while the sheet is open tears the sheet down", async ({ page }) => {
  const first = longContentState({
    answerLines: ["Answer"],
    front: "Sheet survives nothing.",
    topicLines: ["Teardown", "Prose behind the sheet."],
  });
  const second = longContentState({
    answerLines: ["Answer two"],
    front: "The next card arrives.",
    topicLines: ["Teardown", "Prose behind the sheet."],
    studyRevision: 2,
  });
  await page.route("**/api/state", (route) => route.fulfill({ json: first }));
  await openApp(page);

  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  await page.route("**/api/skip", async (route) => {
    await gate;
    await route.fulfill({ json: second });
  });
  await skipCard(page);
  await page.keyboard.press("c");
  await expect(page.locator(".topic-drawer"), "skip in flight: the sheet opens").toBeVisible();
  release();
  await expect(page.locator(".front-text"), "skip lands: the next card renders").toHaveText("The next card arrives.");
  await expect(page.locator(".topic-drawer"), "skip lands: the sheet is torn down with the old card").toHaveCount(0);
  await expect(page.getByRole("button", { name: /^Context/ }), "skip lands: the new card offers its Context chip").toBeVisible();
  await page.keyboard.press("c");
  await expect(page.locator(".topic-drawer"), "context key after the apply: exactly one sheet").toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(page.locator(".topic-drawer"), "Escape: the sheet closes").toHaveCount(0);
});

test("the sheet overlays the card at the page bottom and stays put when the question grows", async ({ page }) => {
  await page.route("**/api/state", (route) => route.fulfill({
    json: longContentState({
      answerLines: ["Answer"],
      topicLines: ["Follows", "Prose behind the sheet."],
    }),
  }));
  await page.setViewportSize({ width: 390, height: 844 });
  await openApp(page);
  await page.locator("#card .region.q").waitFor();
  await page.evaluate(async () => {
    await Promise.all(document.getAnimations().map((animation) => animation.finished.catch(() => undefined)));
  });
  const questionRect = () =>
    page.evaluate(() => {
      const box = document.querySelector("#card .region.q")!.getBoundingClientRect();
      return { bottom: box.bottom, left: box.left, right: box.right, top: box.top };
    });
  const closed = await questionRect();
  await page.getByRole("button", { name: /^Context/ }).click();
  const drawer = page.locator(".topic-drawer");
  await expect(drawer, "sheet opens").toBeVisible();
  await drawer.evaluate(async (element) => {
    await Promise.all(element.getAnimations({ subtree: true }).map((animation) => animation.finished));
  });
  expect(await questionRect(), "open: the sheet overlays the card, the question does not move").toEqual(closed);
  const sheetRect = () =>
    page.evaluate(() => {
      const box = document.querySelector(".topic-drawer-panel")!.getBoundingClientRect();
      return { bottom: box.bottom, left: box.left, right: box.right, top: box.top, width: window.innerWidth, height: window.innerHeight };
    });
  const before = await sheetRect();
  expect(Math.abs(before.bottom - before.height), `phone width: the sheet rests on the page bottom ${JSON.stringify(before)}`).toBeLessThanOrEqual(1);
  expect(Math.abs(before.left), `phone width: the sheet starts at the left edge ${JSON.stringify(before)}`).toBeLessThanOrEqual(1);
  expect(Math.abs(before.right - before.width), `phone width: the sheet reaches the right edge ${JSON.stringify(before)}`).toBeLessThanOrEqual(1);
  await page.evaluate(() => {
    const question = document.querySelector<HTMLElement>("#card .region.q")!;
    question.style.paddingBottom = "150px";
  });
  const grown = await questionRect();
  expect(grown.bottom, `after: the question grew ${JSON.stringify({ closed, grown })}`).toBeGreaterThan(closed.bottom + 40);
  const after = await sheetRect();
  expect(after, "after: a taller question leaves the sheet where it was").toEqual(before);
});

test("topic prose joins hard wraps and preserves paragraph breaks", async ({ page }) => {
  const original = longContentState({
    answerLines: ["Answer"],
    topicFirst: true,
    topicLines: [
      "Paragraph structure",
      "A hard-wrapped first",
      "paragraph joins here.",
      "",
      "A second paragraph stays separate.",
    ],
  });
  const state = { ...original, introducing: true };
  await page.route("**/api/state", (route) => route.fulfill({ json: state }));
  await openApp(page);

  await expect(page.locator(".topic-inline"), "topic prose: inline rendering is absent").toHaveCount(0);
  const drawerParagraphs = page.locator(".topic-drawer .topic-prose");
  await expect(drawerParagraphs, "automatic drawer paragraphs: blank line creates two blocks").toHaveCount(2);
  await expect(drawerParagraphs.first(), "automatic drawer paragraph one: hard wrap joins with a space").toHaveText(
    "A hard-wrapped first paragraph joins here.",
  );
  await expect(drawerParagraphs.last(), "automatic drawer paragraph two: remains separate").toHaveText(
    "A second paragraph stays separate.",
  );

  await page.keyboard.press("c");
  await expect(page.locator(".topic-drawer"), "context key: automatic drawer closes").toHaveCount(0);
  await page.keyboard.press("c");
  await expect(drawerParagraphs, "context key: drawer reopens on demand").toHaveCount(2);
});

test("a gated sub-card's cell is outlined, not filled, and its parent's is not", async ({ page }) => {
  await adultDeckRow(page, "Animals").click();
  await adultDeckRow(page, "gated").click(); // focuses the row -> opens the drawer

  const drawer = page.locator(".deckrow:focus + .drawer-wrap .drawer");
  // Assert the drawer itself first: without this, a lost focus resolves the
  // locator to zero and the crumb-cell count below reports "0, expected 2",
  // which names the wrong cause.
  await expect(drawer).toHaveCount(1);
  await expect(drawer.locator(".crumb-cell")).toHaveCount(2);
  // Neither card has been reviewed, so both are `unseen`. Locked is a
  // SEPARATE axis: the sub-card waits on its parent graduating, and folding
  // that into the tier would make "never shown to you" and "withheld from
  // you" the same colour.
  await expect(drawer.locator(".crumb-cell.empty")).toHaveCount(2);
  await expect(drawer.locator(".crumb-cell.locked")).toHaveCount(1);
  await expect(drawer.locator(".crumb-cell").first()).not.toHaveClass(/locked/);
  await expect(drawer.locator(".crumb-cell").last()).toHaveClass(/locked/);
});

// ADR 0056: a note still condensing when the learner moves on settles on the
// card it was asked on; the panel says so while the slot is held, and the
// leave prompt no longer promises that a note being made is lost.
test("the tutor names the previous card while its note settles and the leave prompt says a note still lands", async ({ page }) => {
  await openWildCram(page, "Recall");
  await answerCurrentWildCard(page);
  await page.route("**/api/ask", (route) =>
    route.fulfill({
      json: {
        transcript: [{ q: "Why?", a: "Because the source says so." }],
        thinking: true,
        previous_card: true,
        can_distill: false,
        status: null,
        error: null,
        draft: null,
      },
    }),
  );
  await page.getByRole("button", { name: /^Ask/ }).click();
  await expect(page.locator(".ask-thinking")).toHaveText(/Claude is still working on the previous card/);

  await page.getByRole("button", { name: /^Close/ }).click();
  await expect(page.locator(".leave-msg")).toHaveText(/a note being made still lands on this card/);
  await expect(page.locator(".leave-msg")).toHaveText(/drops this conversation and any answer still coming/);
  await page.getByRole("button", { name: /^Stay/ }).click();
  await expect(page.locator(".ask-thinking")).toBeVisible();
});

test("ctrl-s in the tutor makes the conversation a note, and the button shows the key", async ({ page }) => {
  await openWildCram(page, "Recall");
  await answerCurrentWildCard(page);
  const exchange = {
    transcript: [{ q: "Why?", a: "Because the source says so." }],
    thinking: false,
    previous_card: false,
    can_distill: true,
    status: null,
    error: null,
    draft: null,
  };
  await page.route("**/api/ask", (route) => route.fulfill({ json: exchange }));
  await page.route("**/api/ask/note", (route) => route.fulfill({ json: { ...exchange, status: "note saved" } }));
  await page.getByRole("button", { name: /^Ask/ }).click();
  const note = page.locator("#legend .chip.distill", { hasText: /^Make this a note/ });
  await expect(note, "note button: shows its default key").toContainText("ctrl-s");
  const noteRequest = page.waitForRequest((r) => r.url().endsWith("/api/ask/note") && r.method() === "POST");
  await page.keyboard.press("Control+s");
  await noteRequest;
});

// Question and answer prose are left-aligned text inside a block that is
// centred while its natural width is under the column; a block as wide as the
// column fills it. A note stays left-aligned at its full measure.
test("question and answer prose sit in a centred block, left-aligned inside it; a note keeps its measure", async ({ page }) => {
  const long =
    "Which of the statements an expression statement may hold is complete by itself, without any trailing expression, in the grammar of the language as the reference describes it?";
  const longAnswer = [
    "The empty statement, a lone semicolon, is complete by itself; everything else in the statement grammar needs an expression, a declaration or a block to carry it.",
  ];
  const cases = [
    { name: "one-word question, one-glyph answer", front: "Why?", answerLines: [";"], code: true, wide: false },
    { name: "three-line question, three-line answer", front: long, answerLines: longAnswer, code: false, wide: true },
  ];
  const renderDir = process.env.ALIX_RENDER_DIR;
  for (const viewport of [{ width: 1200, height: 800 }, { width: 390, height: 844 }]) {
    await page.setViewportSize(viewport);
    for (const item of cases) {
      const state = {
        ...longContentState({
          answerLines: item.answerLines,
          front: item.front,
          note: [{ kind: "sentence", text: "A note stays at the left edge of its region, whatever its width." }],
        }),
        introducing: true,
      };
      if (item.code) {
        state.card.back_runs = [[{ text: ";", code: true }]];
        state.card.back_units = [{ kind: "sentence", text: ";", runs: [{ text: ";", code: true }] }];
      }
      await page.unroute("**/api/state");
      await page.route("**/api/state", (route) => route.fulfill({ json: state }));
      await openApp(page);
      await page.getByRole("button", { name: "Reveal" }).click();
      await expect(page.getByRole("button", { name: "Seen" })).toBeVisible();
      if (renderDir) {
        await page.screenshot({ path: `${renderDir}/web-${viewport.width}-${item.wide ? "wide" : "narrow"}.png` });
      }

      const boxes = await page.evaluate(() => {
        const pick = (selector: string) => {
          const node = document.querySelector(selector);
          if (!(node instanceof HTMLElement)) throw new Error(`missing ${selector}`);
          return node;
        };
        const column = (node: HTMLElement) => {
          const rect = node.getBoundingClientRect();
          const style = getComputedStyle(node);
          const left = rect.left + parseFloat(style.paddingLeft);
          const right = rect.right - parseFloat(style.paddingRight);
          return { left, right, width: right - left, centre: (left + right) / 2 };
        };
        const block = (node: HTMLElement) => {
          const rect = node.getBoundingClientRect();
          return {
            width: rect.width,
            centre: (rect.left + rect.right) / 2,
            textAlign: getComputedStyle(node).textAlign,
          };
        };
        const probe = document.createElement("div");
        probe.style.width = "var(--measure)";
        document.body.append(probe);
        const measure = probe.getBoundingClientRect().width;
        probe.remove();
        return {
          measure,
          question: { column: column(pick("#card .region.q")), block: block(pick("#card .region.q .front-text")) },
          answer: { column: column(pick("#ansRegion")), block: block(pick("#ansRegion .reveal")) },
          note: { column: column(pick("#noteRegion")), block: block(pick("#noteRegion .note")) },
          noteAlign: getComputedStyle(pick("#noteRegion .note > p")).textAlign,
        };
      });
      const label = `${item.name} at ${viewport.width}px`;
      expect(boxes.measure, `${label}: the measure resolves`).toBeGreaterThan(0);
      for (const [side, geometry] of [["question", boxes.question], ["answer", boxes.answer]] as const) {
        expect(geometry.block.textAlign, `${label}: the ${side} text is start-aligned`).toBe("start");
        expect(
          Math.abs(geometry.block.centre - geometry.column.centre),
          `${label}: the ${side} block centre ${geometry.block.centre} sits on the column centre ${geometry.column.centre}`,
        ).toBeLessThanOrEqual(2);
        if (item.wide) {
          const expected = Math.min(geometry.column.width, boxes.measure);
          expect(
            Math.abs(geometry.block.width - expected),
            `${label}: the ${side} block ${geometry.block.width} fills its column ${expected}`,
          ).toBeLessThanOrEqual(2);
        } else {
          expect(
            geometry.block.width,
            `${label}: the ${side} block ${geometry.block.width} is narrower than half the column ${geometry.column.width}`,
          ).toBeLessThan(geometry.column.width / 2);
        }
      }
      expect(boxes.noteAlign, `${label}: the note is start-aligned`).toBe("start");
      const noteWidth = Math.min(boxes.note.column.width, boxes.measure);
      expect(
        Math.abs(boxes.note.block.width - noteWidth),
        `${label}: the note ${boxes.note.block.width} keeps its full measure ${noteWidth}`,
      ).toBeLessThanOrEqual(2);
    }
  }
});

test("the review card keeps equal side gutters at every viewport width", async ({ page }) => {
  await openWildCram(page, "Recall");
  for (const width of [390, 600, 760, 1200]) {
    await page.setViewportSize({ width, height: 844 });
    const box = await page.locator("#card").boundingBox();
    if (!box) throw new Error(`no card box at ${width}px`);
    const left = box.x;
    const right = width - (box.x + box.width);
    expect(right, `${width}px: the card ends inside the viewport (right gutter ${right})`).toBeGreaterThan(0);
    expect(
      Math.abs(left - right),
      `${width}px: left gutter ${left} equals right gutter ${right}`,
    ).toBeLessThanOrEqual(1);
  }
});
