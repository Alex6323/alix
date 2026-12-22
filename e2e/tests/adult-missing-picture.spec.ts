import fs from "node:fs";
import path from "node:path";
import type { Page, Response } from "@playwright/test";
import { testWithoutPageErrors as test, expect, adultDeckRow, openApp } from "./helpers";

const DECKS = path.join(__dirname, "..", ".tmp", "adult", "decks");
const BROWSE_DECK = path.join(DECKS, "gone-browse.md");
const REVEAL_DECK = path.join(DECKS, "gone-reveal.md");

test.beforeEach(async ({ request }) => {
  await request.post("/api/deselect", { data: {} });
  fs.writeFileSync(
    BROWSE_DECK,
    '---\nid: "deck-000000000000000000000000g1"\n---\n\n' +
      "## First card\nOne\n<!-- id: card-gone1 -->\n\n" +
      "## Second card\n![gone](gone.png)\n\n---\nTwo\n<!-- id: card-gone2 -->\n",
  );
  fs.writeFileSync(
    REVEAL_DECK,
    '---\nid: "deck-000000000000000000000000g2"\n---\n\n' +
      "## Which picture is gone?\nThe broken one\n![gone](gone.png)\n<!-- id: card-gone3 -->\n",
  );
  expect((await request.get("/api/decks")).ok()).toBeTruthy();
});

test.afterEach(async ({ request }) => {
  await request.post("/api/deselect", { data: {} });
  fs.rmSync(BROWSE_DECK, { force: true });
  fs.rmSync(REVEAL_DECK, { force: true });
});

function watch(page: Page) {
  const stateReads: string[] = [];
  const uncaught: string[] = [];
  page.on("response", (response) => {
    if (new URL(response.url()).pathname === "/api/state") stateReads.push(response.url());
  });
  page.on("pageerror", (error) => uncaught.push(error.message));
  const firstReaction = () =>
    page.waitForResponse(
      (response: Response) =>
        new URL(response.url()).pathname === "/api/state" ||
        (new URL(response.url()).pathname.startsWith("/img/") && response.request().resourceType() === "fetch"),
    );
  return { stateReads, uncaught, firstReaction };
}

test("a deck with a missing picture keeps its browse position", async ({ page }) => {
  await openApp(page);
  await adultDeckRow(page, "gone-browse").click();
  await page.getByRole("button", { name: /^Browse/ }).click();
  const question = page.locator(".region.q");
  await expect(question, "browse opens on card 1").toContainText("First card");
  const seen = watch(page);

  const reaction = seen.firstReaction();
  await page.keyboard.press("ArrowRight");
  const first = await reaction;
  expect(
    new URL(first.url()).pathname,
    "the page asks the picture's address, it does not re-read the state",
  ).toMatch(/^\/img\//);
  expect(first.status(), "a current key whose file is missing").toBe(404);
  await page.evaluate(() => fetch("/health"));

  await expect(question, "browse stays on card 2").toContainText("Second card");
  expect(seen.stateReads, "no state re-read").toEqual([]);
  expect(seen.uncaught).toEqual([]);
});

test("a card with a missing picture keeps its reveal", async ({ page, request }) => {
  expect(
    (
      await request.post("/api/select", {
        data: { deck: "gone-reveal.md", depth: "recall", cram: true, session: 1 },
      })
    ).ok(),
  ).toBeTruthy();
  await openApp(page);
  const reveal = page.getByRole("button", { name: /^Reveal/ });
  await expect(reveal).toBeVisible();
  const seen = watch(page);

  const reaction = seen.firstReaction();
  await reveal.click();
  const first = await reaction;
  expect(
    new URL(first.url()).pathname,
    "the page asks the picture's address, it does not re-read the state",
  ).toMatch(/^\/img\//);
  expect(first.status(), "a current key whose file is missing").toBe(404);
  await page.evaluate(() => fetch("/health"));

  await expect(page.getByText("The broken one"), "the answer stays revealed").toBeVisible();
  expect(seen.stateReads, "no state re-read").toEqual([]);
  expect(seen.uncaught).toEqual([]);
});
