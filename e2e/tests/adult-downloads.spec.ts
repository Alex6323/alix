import type { Page } from "@playwright/test";
import { test, testWithoutPageErrors as probe, expect, openApp } from "./helpers";

test.beforeEach(async ({ request }) => {
  await request.post("/api/deselect", { data: {} });
});

async function downloadFrom(page: Page, menuItem: string, link: string, route: string) {
  await page.evaluate((id) => (document.getElementById(id) as HTMLElement).click(), menuItem);
  const [download, response] = await Promise.all([
    page.waitForEvent("download"),
    page.waitForResponse((r) => new URL(r.url()).pathname === route),
    page.locator(link).click(),
  ]);
  return { download, response };
}

test("share zip and bug report download with no token in any api address", async ({ page }) => {
  const addresses: string[] = [];
  page.on("request", (request) => addresses.push(request.url()));
  await openApp(page);
  await expect(page.locator(".deckrow").first()).toBeVisible();

  for (const [menuItem, link, route] of [
    ["mShare", "#shareZip", "/api/share/zip"],
    ["mAbout", "#bugReport", "/api/bug-report"],
  ]) {
    const { download, response } = await downloadFrom(page, menuItem, link, route);
    expect(response.status(), `${route}: answered`).toBe(200);
    const disposition = response.headers()["content-disposition"] ?? "";
    const named = /filename="([^"]+)"/.exec(disposition)?.[1];
    expect(named, `${route}: the server names the file`).toBeTruthy();
    expect(download.suggestedFilename(), `${route}: the download keeps the server's name`).toBe(named);
    expect(await download.failure(), `${route}: the download completes`).toBeNull();
    await page.keyboard.press("Escape");
  }

  const tokened = addresses.filter((address) => new URL(address).pathname.startsWith("/api/") && address.includes("token"));
  expect(tokened, "no /api address carries a token").toEqual([]);
});

probe("a download refused after restart leaves the pairing field reachable", async ({ page }) => {
  await openApp(page);
  await expect(page.locator(".deckrow").first()).toBeVisible();
  await page.route("**/api/share/zip*", route => route.fulfill({ status: 401 }));
  await page.evaluate(() => document.getElementById("mShare")!.click());
  await page.locator("#shareZip").click();
  await expect(page.locator("#notice.show")).toContainText("download failed");
  await page.locator("#tokengate-input").click({ trial: true, timeout: 2000 });
});

probe("the bug report failure is visible on a landscape phone", async ({ page }) => {
  await page.setViewportSize({ width: 640, height: 280 });
  await openApp(page);
  await expect(page.locator(".deckrow").first()).toBeVisible();
  await page.route("**/api/bug-report", route => route.fulfill({ status: 500 }));
  await page.evaluate(() => document.getElementById("mAbout")!.click());
  await page.locator("#bugReport").click();
  const notice = page.locator("#notice.show");
  await expect(notice).toHaveCSS("opacity", "1");
  const covered = await notice.evaluate(n => {
    const panel = document.getElementById("sheetPanel")!;
    const p = panel.getBoundingClientRect(), r = n.getBoundingClientRect();
    const sheet = document.getElementById("sheet")!;
    return p.left <= r.left && r.right <= p.right && p.top <= r.top && r.bottom <= p.bottom
      && Number(getComputedStyle(sheet).zIndex) > Number(getComputedStyle(n).zIndex)
      && getComputedStyle(panel).backgroundColor.startsWith("rgb(");
  });
  expect(covered, "opaque About panel covers the entire failure notice").toBe(false);
});

probe("Backspace edits the pairing field above Share without navigating the picker", async ({ page }) => {
  await openApp(page);
  await page.locator(".deckrow .name", { hasText: "Animals" }).click();
  const wild = page.locator(".deckrow .name", { hasText: "wild" });
  await expect(wild).toBeVisible();
  await page.route("**/api/share/zip*", r => r.fulfill({ status: 401 }));
  await page.locator("#kebab").click();
  await page.locator("#mShare").click();
  await page.locator("#shareZip").click();
  const input = page.locator("#tokengate-input");
  await input.fill("001a");
  await input.press("Backspace");
  await expect.soft(input).toHaveValue("001", { timeout: 1500 });
  await expect(wild).toBeVisible({ timeout: 1500 });
  await input.press("Escape");
  await expect(page.locator("#tokengate"), "Escape leaves the prompt open").toBeVisible();
  await expect(page.locator("#sheet"), "Escape leaves the Share sheet beneath open").toBeVisible();
});
