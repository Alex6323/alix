// The picker marks the row last worked on (review, introduction, walk or exam) and starts
// the cursor on it. The timestamps are patched into the real `/api/decks`
// reply, so the page logic is tested against the server's own row shape; the
// rule that produces the timestamps is covered by the library's tests.
import { test, expect } from "./helpers";
import { adultDeckRow, openApp } from "./helpers";

test.beforeEach(async ({ request }) => {
  await request.post("/api/deselect", { data: {} });
});

test("the last row is marked and focused, on the top list and inside a workspace", async ({ page }) => {
  await page.route("**/api/decks", async (route) => {
    const response = await route.fetch();
    const decks = await response.json();
    for (const row of [...decks.workspaces, ...decks.recent, ...decks.folders]) {
      row.last_activity_ms = row.label === "Animals" ? 500 : null;
      for (const member of row.members) {
        member.last_activity_ms = /wild/.test(member.name) ? 900 : /cats/.test(member.name) ? 300 : null;
      }
    }
    await route.fulfill({ response, json: decks });
  });
  await openApp(page);

  const animals = adultDeckRow(page, "Animals");
  await expect(animals).toBeFocused();
  await expect(animals.locator(".meta")).toHaveText(/^last · /);
  await expect(page.locator(".deckrow .meta", { hasText: /^last/ })).toHaveCount(1);

  await animals.click();
  const wild = adultDeckRow(page, "wild");
  await expect(wild).toBeFocused();
  await expect(wild.locator(".meta")).toHaveText(/^last/);
  await expect(page.locator(".deckrow .meta", { hasText: /^last/ })).toHaveCount(1);
});
