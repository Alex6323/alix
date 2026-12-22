// The picker's root-error state, driven through the real server: while the
// scratch decks dir is renamed away, GET /api/decks answers 500 (the root
// read_dir error is no longer swallowed into an empty catalog), and the
// picker shows a calm retryable notice instead of "No decks found". Renaming
// the dir back and clicking Retry recovers without a reload.
import fs from "node:fs";
import path from "node:path";
import { test, expect } from "./helpers";
import { E2E_TOKEN, adultDeckRow, openApp } from "./helpers";

const DECKS_DIR = path.join(__dirname, "..", ".tmp", "adult", "decks");
const HIDDEN_DIR = `${DECKS_DIR}-hidden`;

test.beforeEach(async ({ page, request }) => {
  await request.post("/api/deselect", { data: {} });
  await openApp(page);
});

// Restore the fixture dir even when an assertion mid-test fails: later specs
// share this server and its decks dir.
test.afterEach(() => {
  if (fs.existsSync(HIDDEN_DIR)) fs.renameSync(HIDDEN_DIR, DECKS_DIR);
});

test("a boot request that never answers still loads the picker", async ({ page }) => {
  // Not a rejection: the response never arrives at all. That is the shape the
  // keep-alive stall produces, and the one boot's retry used to miss, because
  // Promise.all never settles so .catch never fires. Hangs once, so the retry
  // has something to succeed with.
  let hang = true;
  await page.route("**/api/ask-info", async (route) => {
    if (hang) {
      hang = false;
      await new Promise(() => {}); // never fulfilled: the request just stalls
      return;
    }
    await route.continue();
  });

  await page.goto(`/?token=${E2E_TOKEN}`);
  await expect(adultDeckRow(page, "Animals")).toBeVisible({ timeout: 20000 });
});

test("an unreadable decks root shows a calm retryable notice, and retry recovers", async ({ page, pageErrors }) => {
  await expect(adultDeckRow(page, "Animals")).toBeVisible();

  fs.renameSync(DECKS_DIR, HIDDEN_DIR);
  const [errorResponse] = await Promise.all([
    page.waitForResponse((res) => res.url().includes("/api/decks")),
    page.locator("#navRefresh").click(),
  ]);
  expect(errorResponse.status()).toBe(500);

  await expect(page.locator(".msg")).toHaveText("Couldn't read the decks folder.");
  const retry = page.getByRole("button", { name: "Retry" });
  await expect(retry).toBeVisible();
  // The wrong state would be the empty-catalog lie; pin its absence.
  await expect(page.getByText("No decks found", { exact: false })).toHaveCount(0);

  fs.renameSync(HIDDEN_DIR, DECKS_DIR);
  const [okResponse] = await Promise.all([
    page.waitForResponse((res) => res.url().includes("/api/decks")),
    retry.click(),
  ]);
  expect(okResponse.status()).toBe(200);
  await expect(adultDeckRow(page, "Animals")).toBeVisible();

  // The 500 is this test's expected outcome; scrub exactly its console
  // entries so the pageErrors teardown still catches everything else.
  const expected = pageErrors.filter((e) => e.includes("Failed to load resource"));
  expect(expected.length).toBeGreaterThan(0);
  for (const entry of expected) pageErrors.splice(pageErrors.indexOf(entry), 1);
});

test("an unreadable progress row offers no browse action", async ({ page }) => {
  // A deck whose progress document cannot be read serves as state "error"
  // with every reviewable flag false, and the server refuses select AND
  // browse for it, so neither may render as an enabled action. The row is
  // fabricated by intercepting /api/decks, so no store on disk is damaged.
  await page.route("**/api/decks", async (route) => {
    const response = await route.fetch();
    const catalog = await response.json();
    const rows = [
      ...catalog.recent,
      ...catalog.workspaces.flatMap((row) => row.members),
      ...catalog.folders.flatMap((row) => row.members),
    ];
    const wild = rows.find((row) => row.name.endsWith("wild.md"));
    Object.assign(wild, {
      state: "error",
      meta: "progress for this deck cannot be read; run alix doctor",
      reviewable: false,
      reviewable_recognize: false,
      reviewable_recall: false,
      reviewable_reconstruct: false,
      examable_now: false,
      mastered: false,
      new_cards: false,
    });
    await route.fulfill({ response, json: catalog });
  });

  await page.locator("#navRefresh").click();
  await adultDeckRow(page, "Animals").click();
  await adultDeckRow(page, "wild").click();

  await expect(page.getByRole("button", { name: "Learn" })).toBeDisabled();
  await expect(page.getByRole("button", { name: "Browse" })).toBeDisabled();
});
