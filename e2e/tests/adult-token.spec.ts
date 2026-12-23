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

probe("a shortcut typed into the pairing field during a review types and does nothing else", async ({ page }) => {
  await openApp(page);
  await adultDeckRow(page, "Animals").click();
  await adultDeckRow(page, "wild").click();
  await page.getByTitle("choose a depth").click();
  await page.getByRole("button", { name: /cram/i }).click();
  await page.getByRole("button", { name: /^Recall/ }).click();
  await expect(page.locator(".region.q")).toBeVisible();
  await page.route("**/api/skip", (route) => route.fulfill({ status: 401 }));
  await page.locator("#kebab").click();
  await page.locator("#mSkip").click();
  const input = page.locator("#tokengate-input");
  await expect(input).toBeFocused();
  const stage = await page.locator("#stage").innerHTML();
  const asked: string[] = [];
  page.on("request", (r) => { if (new URL(r.url()).pathname.startsWith("/api/")) asked.push(r.url()); });
  for (const key of ["c", "i", " ", "Enter", "Escape"]) await input.press(key);
  await expect(input, "the keys type into the field").toHaveValue("ci ");
  await expect(page.locator("#tokengate-refused"), "Enter submits the field").toBeVisible();
  await expect(page.locator("#tokengate"), "Escape leaves the prompt open").toBeVisible();
  expect(await page.locator("#stage").innerHTML(), "the card underneath is unchanged").toBe(stage);
  expect(asked, "no request leaves the page").toEqual([]);
});
