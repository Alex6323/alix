// A mastered deck is an ordinary row of the picker: it shows without a
// search, and there is no separate Mastered window to reach it through.
import { test, expect } from "./helpers";
import { adultDeckRow, openApp } from "./helpers";

test.beforeEach(async ({ page, request }) => {
  await request.post("/api/deselect", { data: {} });
  await openApp(page);
});

test("a mastered loose deck is listed without a search and no Mastered window is offered", async ({ page }) => {
  // The row is fabricated by intercepting /api/decks, so no exam has to be
  // passed and no store on disk is touched.
  await page.route("**/api/decks", async (route) => {
    const response = await route.fetch();
    const catalog = await response.json();
    const loose = catalog.recent.find((row) => row.name.endsWith("loose-facts.md"));
    Object.assign(loose, {
      state: "finished",
      mastered: true,
      reviewable: false,
      reviewable_recognize: false,
      reviewable_recall: false,
      reviewable_reconstruct: false,
    });
    await route.fulfill({ response, json: catalog });
  });

  await page.locator("#navRefresh").click();
  await expect(adultDeckRow(page, "Animals")).toBeVisible();

  await expect(adultDeckRow(page, "Loose Facts")).toBeVisible();
  await expect(page.locator("#masteredBtn")).toHaveCount(0);
  await page.keyboard.press("m");
  await expect(adultDeckRow(page, "Animals")).toBeVisible();
});
