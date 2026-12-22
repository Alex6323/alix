import { test, testWithoutPageErrors as probe, expect, adultDeckRow, openApp } from "./helpers";

test.beforeEach(async ({ request }) => {
  await request.post("/api/deselect", { data: {} });
});

test("a reload in a new tab needs no token in the address", async ({ page, context }) => {
  await openApp(page);
  await expect(adultDeckRow(page, "Animals"), "tab 1 opens with the pairing link").toBeVisible();
  expect(new URL(page.url()).search, "the link's token leaves the address").toBe("");
  const stored = await page.evaluate(() => ({
    local: localStorage.getItem("alix.token") !== null,
    session: sessionStorage.getItem("alix.token"),
  }));
  expect(stored, "the token lives in local storage, never in session storage").toEqual({ local: true, session: null });

  const second = await context.newPage();
  const refused: string[] = [];
  second.on("response", (response) => {
    if (response.status() === 401) refused.push(new URL(response.url()).pathname);
  });
  await second.goto("/", { waitUntil: "domcontentloaded" });
  await expect(adultDeckRow(second, "Animals"), "tab 2 opens the bare address").toBeVisible();
  await expect(second.locator("#tokengate"), "tab 2 asks for no token").toBeHidden();
  expect(refused, "tab 2 sends the stored token").toEqual([]);
  await second.close();
});

test("the pairing link leaves no tokened entry in the page's history", async ({ page }) => {
  await openApp(page);
  await expect(adultDeckRow(page, "Animals")).toBeVisible();
  await page.goto("/?elsewhere=1", { waitUntil: "domcontentloaded" });
  await page.goBack({ waitUntil: "domcontentloaded" });
  expect(new URL(page.url()).search, "back returns to the address without the token").toBe("");
});

probe("smart quotes pasted by mistake still allow another pairing attempt", async ({ page }) => {
  await page.goto("/");
  await page.locator("#tokengate-input").fill("“example”");
  await page.locator("#tokengate-connect").click();
  await expect(page.locator("#tokengate-refused"), "the prompt says the value is refused").toBeVisible();
  expect(await page.evaluate(() => localStorage.getItem("alix.token")), "nothing is stored").toBeNull();
  await page.reload();
  await expect(page.locator("#tokengate")).toBeVisible({ timeout: 2000 });
  await page.evaluate(() => localStorage.setItem("alix.token", "“example”"));
  await page.reload();
  await expect(page.locator("#tokengate"), "a stored value of a bad shape is dropped at start").toBeVisible({ timeout: 2000 });
  expect(await page.evaluate(() => localStorage.getItem("alix.token"))).toBeNull();
});
