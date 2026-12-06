// Grading in two steps in the adult client: a grade is a pick that sends
// nothing, and "Next" sends the pick and serves the next card. The temporary
// workspace is rewritten per test and removed afterwards, progress store
// included.
import fs from "node:fs";
import path from "node:path";
import type { Page } from "@playwright/test";
import { test, expect } from "./helpers";
import { adultDeckRow, openApp } from "./helpers";

const WORKSPACE = path.join(__dirname, "..", ".tmp", "adult", "decks", "grade-lab");

const DECKS: Record<string, string> = {
  "flip.md": `---
format-version: 1
id: "deck-00000000000000000000000081"
title: "Flip"
---
## Capital of Norway?
Oslo
<!-- id: card-gradeflip001 -->
`,
  "steps.md": `---
format-version: 1
id: "deck-00000000000000000000000082"
title: "Steps"
---
## The first two planets, in order
Mercury
Venus
<!-- reveal: line -->
<!-- id: card-gradesteps01 -->
`,
  "pair.md": `---
format-version: 1
id: "deck-00000000000000000000000083"
title: "Pair"
---
## Capital of Denmark?
Copenhagen
<!-- id: card-gradepair001 -->

## Capital of Finland?
Helsinki
<!-- id: card-gradepair002 -->
`,
  "hinted.md": `---
format-version: 1
id: "deck-00000000000000000000000084"
title: "Hinted"
---
## Capital of France?
> [!TIP]
> A river city.

---
Paris
<!-- id: card-gradehint001 -->
`,
  "pick.md": `---
format-version: 1
id: "deck-00000000000000000000000085"
title: "Pick"
---
## Capital of Sweden?
- [x] Stockholm
- [ ] Gothenburg
- [ ] Malmo
<!-- choices: single -->
<!-- id: card-gradepick001 -->
`,
};

test.beforeEach(async ({ page, request }) => {
  await request.post("/api/deselect", { data: {} });
  fs.mkdirSync(path.join(WORKSPACE, "decks"), { recursive: true });
  fs.writeFileSync(path.join(WORKSPACE, "alix.toml"), 'title = "Grade Lab"\n');
  for (const [name, body] of Object.entries(DECKS)) {
    fs.writeFileSync(path.join(WORKSPACE, "decks", name), body);
    const reset = await request.post("/api/reset", { data: { deck: `grade-lab/${name}` } });
    expect(reset.ok(), `reset ${name}: ${await reset.text()}`).toBeTruthy();
  }
  await openApp(page);
  await page.locator("#navRefresh").click();
  await adultDeckRow(page, "Grade Lab").click();
});

test.afterEach(async ({ request }) => {
  await request.post("/api/deselect", { data: {} });
  fs.rmSync(WORKSPACE, { recursive: true, force: true });
});

type Depth = "Recognize" | "Recall" | "Reconstruct";

// Skipping the introduction makes a never-seen card a graded one at once.
async function start(page: Page, deck: string, depth: Depth) {
  await adultDeckRow(page, deck).click();
  await page.getByTitle("choose a depth").click();
  await page.keyboard.press("s");
  await expect(page.getByRole("button", { name: /skip intro/i }), "s ticks the box").toContainText("☑");
  await Promise.all([
    page.waitForResponse((response) => response.url().includes("/api/select")),
    page.getByRole("button", { name: new RegExp(`^${depth}`) }).click(),
  ]);
  await expect(page.locator(".front-text")).toBeVisible();
}

// Every grade request the page sends, review and walk alike, as its JSON body.
function gradeRequests(page: Page): unknown[] {
  const seen: unknown[] = [];
  page.on("request", (request) => {
    if (/\/api\/(walk\/)?grade$/.test(request.url())) seen.push(request.postDataJSON());
  });
  return seen;
}

const legendLabels = (page: Page) =>
  page.locator("#legend .chip").evaluateAll((chips) => chips.map((chip) => (chip.firstChild?.textContent ?? "").trim()));

const TRIO = ["Missed it", "Partly", "Got it"];
const chipNamed = (page: Page, name: string) => page.locator("#legend .chip", { hasText: new RegExp(`^${name}`) });
const ask = (page: Page) => page.getByRole("button", { name: /^Ask/ });

async function sendWith(page: Page, send: () => Promise<unknown>) {
  const [response] = await Promise.all([
    page.waitForResponse((r) => /\/api\/(walk\/)?grade$/.test(r.url()) && r.request().method() === "POST"),
    send(),
  ]);
  expect(response.status(), "the grade request is accepted").toBe(200);
  return response;
}

const SURFACES: { name: string; deck: string; depth: Depth; open: (page: Page) => Promise<void> }[] = [
  {
    name: "a revealed plain card",
    deck: "Flip",
    depth: "Recall",
    open: async (page) => {
      await page.getByRole("button", { name: "Reveal" }).click();
    },
  },
  {
    name: "a line card with its last line revealed",
    deck: "Steps",
    depth: "Recall",
    open: async (page) => {
      await page.getByRole("button", { name: "Reveal" }).click();
      expect(await legendLabels(page), "one line of two is not gradeable yet").toEqual(["Reveal next"]);
      await page.getByRole("button", { name: "Reveal next" }).click();
    },
  },
  {
    name: "a checked typed card",
    deck: "Flip",
    depth: "Reconstruct",
    open: async (page) => {
      const field = page.locator("#ansRegion input.field");
      await Promise.all([
        page.waitForResponse((response) => response.url().includes("/api/check")),
        field.fill("Oslo").then(() => field.press("Enter")),
      ]);
    },
  },
];

for (const surface of SURFACES) {
  test(`${surface.name}: a clicked grade sends nothing and Next sends it once`, async ({ page }) => {
    const sent = gradeRequests(page);
    await start(page, surface.deck, surface.depth);
    await surface.open(page);
    expect(await legendLabels(page), `${surface.name}: the three grades come first`).toEqual(TRIO);

    await chipNamed(page, "Partly").click();
    expect(await legendLabels(page), `${surface.name}: the pick leaves one button`).toEqual(["Next"]);
    await expect(chipNamed(page, "Next"), `${surface.name}: Next is the primary action`).toHaveClass(/primary/);
    await expect(ask(page), `${surface.name}: the tutor stays offered after the pick`).toBeEnabled();
    expect(sent, `${surface.name}: the pick sent ${JSON.stringify(sent)}`).toEqual([]);

    await sendWith(page, () => chipNamed(page, "Next").click());
    expect(sent, `${surface.name}: Next sent ${JSON.stringify(sent)}`).toEqual([{ grade: "partly" }]);
    await expect(page.getByText("session complete", { exact: true }), `${surface.name}: the card ended`).toBeVisible();
  });
}

test("a grade key picks, Enter or Space sends the pick, and the next card starts unpicked", async ({ page }) => {
  const sent = gradeRequests(page);
  await start(page, "Pair", "Recall");
  const firstFront = await page.locator(".front-text").textContent();

  await page.keyboard.press("Space");
  expect(await legendLabels(page), "revealed: the three grades").toEqual(TRIO);
  await page.keyboard.press("Enter");
  expect(await legendLabels(page), "Enter before a pick changes nothing").toEqual(TRIO);

  await page.keyboard.press("3");
  expect(await legendLabels(page), "3 picks").toEqual(["Next"]);
  await expect(page.locator("#ansRegion .reveal"), "the answer stays on screen after the pick").toContainText(/Copenhagen|Helsinki/);
  await page.keyboard.press("1");
  await page.keyboard.press("2");
  expect(await legendLabels(page), "a grade key after the pick changes nothing").toEqual(["Next"]);
  expect(sent, `keys before Next sent ${JSON.stringify(sent)}`).toEqual([]);

  await sendWith(page, () => page.keyboard.press("Enter"));
  expect(sent, `Enter sent ${JSON.stringify(sent)}`).toEqual([{ grade: "passed" }]);
  await expect(page.locator(".front-text"), "the next card is served").not.toHaveText(firstFront ?? "");

  expect(await legendLabels(page), "the next card opens on its question").toEqual(["Reveal"]);
  await page.keyboard.press("Space");
  expect(await legendLabels(page), "no pick is carried over").toEqual(TRIO);
  await page.keyboard.press("Enter");
  expect(sent, `Enter on the unpicked next card sent ${JSON.stringify(sent)}`).toEqual([{ grade: "passed" }]);

  await page.keyboard.press("f");
  expect(await legendLabels(page), "f picks").toEqual(["Next"]);
  await sendWith(page, () => page.keyboard.press("Space"));
  expect(sent, `Space sent ${JSON.stringify(sent)}`).toEqual([{ grade: "passed" }, { grade: "failed" }]);
});

test("after a hint Got it picks nothing, and a picked Partly is sent as picked and recorded as Partial", async ({ page }) => {
  const sent = gradeRequests(page);
  await start(page, "Hinted", "Recall");
  await Promise.all([
    page.waitForResponse((response) => response.url().includes("/api/hint") && response.status() === 204),
    chipNamed(page, "Hint").click(),
  ]);
  await page.keyboard.press("Escape");
  await expect(page.locator(".topic-drawer")).toHaveCount(0);

  await page.keyboard.press("Space");
  await expect(chipNamed(page, "Got it"), "Got it is switched off after a hint").toBeDisabled();
  await page.keyboard.press("n");
  expect(await legendLabels(page), "the Got it key after a hint").toEqual(["Missed it", "Partly", "Got it"]);
  await chipNamed(page, "Partly").click();
  expect(sent, `the hinted pick sent ${JSON.stringify(sent)}`).toEqual([]);
  const response = await sendWith(page, () => chipNamed(page, "Next").click());
  expect(sent).toEqual([{ grade: "partly" }]);
  const graded = await response.json();
  expect(graded.partial, `grade response after a hint: ${JSON.stringify(graded)}`).toBe(1);
});

test("a choice card's Next still grades at once", async ({ page }) => {
  const sent = gradeRequests(page);
  await start(page, "Pick", "Recognize");
  await Promise.all([
    page.waitForResponse((response) => response.url().includes("/api/choose")),
    page.locator(".options .option", { hasText: "Stockholm" }).click(),
  ]);
  expect(await legendLabels(page), "a correct pick").toEqual(["Next", "I guessed"]);
  await sendWith(page, () => chipNamed(page, "Next").click());
  expect(sent, `the choice card sent ${JSON.stringify(sent)}`).toEqual([{ grade: "passed" }]);
});

test("a walked answer is graded by a pick and then Next", async ({ page }) => {
  const sent = gradeRequests(page);
  await adultDeckRow(page, "Flip").click();
  await page.getByRole("button", { name: /^Depth…/ }).click();
  await Promise.all([
    page.waitForResponse((r) => r.url().endsWith("/api/walk") && r.request().method() === "POST" && r.ok()),
    page.locator(".legend .chip.walk").click(),
  ]);
  await expect(page.locator(".front-text")).toHaveText("Capital of Norway?");
  await Promise.all([
    page.waitForResponse((r) => r.url().endsWith("/api/walk/reveal") && r.ok()),
    page.keyboard.press("Space"),
  ]);
  expect(await legendLabels(page), "walk answer: the three grades").toEqual(TRIO);

  await chipNamed(page, "Got it").click();
  expect(await legendLabels(page), "walk: the pick leaves one button").toEqual(["Next"]);
  await expect(ask(page), "walk: the tutor stays offered after the pick").toBeEnabled();
  await page.keyboard.press("1");
  expect(sent, `walk: the pick sent ${JSON.stringify(sent)}`).toEqual([]);

  await sendWith(page, () => page.keyboard.press("Space"));
  expect(sent, `walk: Space sent ${JSON.stringify(sent)}`).toEqual([{ grade: "passed" }]);
  await expect(page.locator(".summary .lede")).toHaveText("walk complete");
});
