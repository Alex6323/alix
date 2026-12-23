import { test, testWithoutPageErrors as probe, expect, adultDeckRow, openApp, E2E_TOKEN } from "./helpers";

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

for (const [action, keys] of [
  ["Enter on Refresh", ["Tab", "Tab", "Enter"]],
  ["a deck row shortcut", ["Tab", "Tab", "Tab", "ArrowDown", "r"]],
] as const) {
  probe("pairing above Share keeps the picker safe from " + action, async ({ page }) => {
    await openApp(page);
    await adultDeckRow(page, "Animals").click();
    const wild = adultDeckRow(page, "wild");
    await expect(wild).toBeVisible();
    await page.route("**/api/share/zip*", r => r.fulfill({ status: 401 }));
    await page.locator("#kebab").click();
    await page.locator("#mShare").click();
    await page.locator("#shareZip").click();
    await expect(page.locator("#tokengate-input")).toBeFocused();
    for (const key of keys) await page.keyboard.press(key);
    await expect(page.locator("#tokengate")).toBeVisible();
    await expect(page.locator("#sheet")).toBeVisible();
    await expect(wild, "the Animals picker has not been replaced by a failed refresh").toBeVisible({ timeout: 1500 });
  });
}

probe("focus stays in the pairing prompt above Share", async ({ page }) => {
  await openApp(page);
  await expect(adultDeckRow(page, "Animals")).toBeVisible();
  await page.route("**/api/share/zip*", r => r.fulfill({ status: 401 }));
  await page.locator("#kebab").click();
  await page.locator("#mShare").click();
  await page.locator("#shareZip").click();
  await expect(page.locator("#tokengate-input")).toBeFocused();
  const focused = () => page.evaluate(() => {
    const a = document.activeElement;
    return a && a !== document.body ? a.id || a.tagName : "none";
  });
  const seen: string[] = [];
  for (const key of ["Tab", "Tab", "Tab", "Shift+Tab", "Shift+Tab", "Shift+Tab"]) {
    await page.keyboard.press(key);
    seen.push(await focused());
  }
  expect(seen.filter(id => !["tokengate-input", "tokengate-connect", "none"].includes(id)), "focus never leaves the prompt").toEqual([]);
  expect(seen.slice(0, 1), "Tab goes from the field to its button").toEqual(["tokengate-connect"]);
  expect(await page.evaluate(() => [...document.body.children].filter(e => !["tokengate", "notice"].includes(e.id) && !(e as HTMLElement).inert).map(e => e.tagName + "#" + e.id)),
    "everything beside the prompt is inert, but the notice line created after it opened, which holds no control").toEqual([]);
});

probe("a successful pairing leaves nothing inert", async ({ page }) => {
  await page.goto("/");
  await expect(page.locator("#tokengate-input")).toBeFocused();
  expect(await page.evaluate(() => document.querySelectorAll("[inert]").length), "the open prompt makes the page inert").toBeGreaterThan(0);
  await page.locator("#tokengate-input").fill(E2E_TOKEN);
  await page.locator("#tokengate-connect").click();
  await expect(page.locator(".deckrow").first()).toBeVisible();
  expect(await page.evaluate(() => document.querySelectorAll("[inert]").length), "nothing is inert after the reload").toBe(0);
});

probe("Escape in pairing leaves an already open theme picker alone", async ({ page }) => {
  await openApp(page);
  await expect(adultDeckRow(page, "Animals")).toBeVisible();
  let release!: () => void;
  const held = new Promise<void>(resolve => { release = resolve; });
  await page.route("**/api/decks", async route => {
    await held;
    await route.fulfill({ status: 401 });
  });
  try {
    const refresh = page.waitForRequest("**/api/decks");
    await page.locator("#navRefresh").click();
    await refresh;
    await page.locator("#kebab").click();
    await page.locator("#theme-open").click();
    await expect(page.locator(".theme-panel.show")).toBeVisible();
    release();
    await expect(page.locator("#tokengate-input")).toBeFocused();
    await expect(page.locator(".theme-panel.show")).toHaveCount(1);
    await page.keyboard.press("Escape");
    await expect(page.locator("#tokengate")).toBeVisible();
    expect(await page.locator(".theme-panel").evaluate(p => p.classList.contains("show"))).toBe(true);
  } finally {
    release();
  }
});

probe("a click in pairing leaves an already open menu alone", async ({ page }) => {
  await openApp(page);
  await expect(adultDeckRow(page, "Animals")).toBeVisible();
  let release!: () => void;
  const held = new Promise<void>(resolve => { release = resolve; });
  await page.route("**/api/decks", async route => {
    await held;
    await route.fulfill({ status: 401 });
  });
  try {
    const refresh = page.waitForRequest("**/api/decks");
    await page.locator("#navRefresh").click();
    await refresh;
    await page.locator("#kebab").click();
    await expect(page.locator(".menu.open")).toHaveCount(1);
    release();
    await expect(page.locator("#tokengate-input")).toBeFocused();
    await page.locator("#tokengate-input").click();
    await expect(page.locator("#tokengate")).toBeVisible();
    expect(await page.locator(".menu.open").count(), "the menu beneath stays as it was").toBe(1);
  } finally {
    release();
  }
});
