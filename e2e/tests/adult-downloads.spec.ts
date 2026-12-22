import type { Page } from "@playwright/test";
import { test, expect, openApp } from "./helpers";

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
