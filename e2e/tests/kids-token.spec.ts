import { test, testWithoutPageErrors as probe, expect, openApp, kidsDeckRow } from "./helpers";

test("a reload in a new tab needs no token in the address", async ({ page, context }) => {
  await openApp(page);
  await expect(page.locator(".box", { hasText: "Animals" }), "tab 1 opens with the pairing link").toBeVisible();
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
  await expect(second.locator(".box", { hasText: "Animals" }), "tab 2 opens the bare address").toBeVisible();
  await expect(second.locator("#tokengate"), "tab 2 asks for no token").toBeHidden();
  expect(refused, "tab 2 sends the stored token").toEqual([]);
  await second.close();
});

probe("smart quotes pasted by mistake still allow another pairing attempt", async ({ page }) => {
  await page.goto("/");
  await page.locator("#gateInput").fill("“example”");
  await page.locator("#gateBtn").click();
  await expect(page.locator("#gateRefused"), "the prompt says the value is refused").toBeVisible();
  expect(await page.evaluate(() => localStorage.getItem("alix.token")), "nothing is stored").toBeNull();
  await page.reload();
  await expect(page.locator("#tokengate")).toBeVisible({ timeout: 2000 });
  await page.evaluate(() => localStorage.setItem("alix.token", "“example”"));
  await page.reload();
  await expect(page.locator("#tokengate"), "a stored value of a bad shape is dropped at start").toBeVisible({ timeout: 2000 });
  expect(await page.evaluate(() => localStorage.getItem("alix.token"))).toBeNull();
});

probe("a shortcut typed into the pairing code field during a session types and does nothing else", async ({ page }) => {
  await openApp(page);
  await page.locator(".box", { hasText: "Animals" }).click();
  await kidsDeckRow(page, "wild").click();
  await Promise.all([
    page.waitForResponse((response) => response.url().includes("/api/select")),
    page.getByRole("button", { name: "Tap the answer" }).click(),
  ]);
  await page.route("**/api/choose", (route) => route.fulfill({ status: 401 }));
  await page.locator(".opt-btn").first().click();
  const input = page.locator("#gateInput");
  await expect(input).toBeFocused();
  for (const key of ["?", "Escape"]) await input.press(key);
  await expect(input, "the key types into the field").toHaveValue("?");
  await expect(page.locator("#tokengate"), "Escape leaves the prompt open").toBeVisible();
  await expect(page.locator("#askOverlay"), "the tutor stays closed").toBeHidden();
});
