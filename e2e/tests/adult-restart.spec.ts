// Playwright's fixed web servers cannot restart, so this test starts its own.
import type { Page } from "@playwright/test";
import { testWithoutPageErrors as test, expect, E2E_TOKEN, adultDeckRow } from "./helpers";
import { RestartableServer, writePictureWorkspace } from "./restartable-server";

function stateReads(page: Page): number[] {
  const reads: number[] = [];
  page.on("response", (response) => {
    if (new URL(response.url()).pathname === "/api/state") reads.push(response.status());
  });
  return reads;
}

test("a page open across a restart reloads its pictures", async ({ page }) => {
  const server = new RestartableServer("adult-restart", 7785);
  writePictureWorkspace(server.decks);
  const uncaught: string[] = [];
  page.on("pageerror", (error) => uncaught.push(error.message));
  await server.start();
  try {
    await page.goto(`${server.baseURL}/?token=${E2E_TOKEN}`, { waitUntil: "domcontentloaded" });
    const galleryIcon = adultDeckRow(page, "Gallery").locator("img.icon");
    await expect(galleryIcon, "launch 1: the icon loads").toHaveJSProperty("naturalWidth", 1);
    const iconBefore = await galleryIcon.getAttribute("src");

    await adultDeckRow(page, "Gallery").click();
    await adultDeckRow(page, "pictures").hover();
    await page.keyboard.press("b");
    const picture = page.locator("#stage img");
    await expect(picture, "launch 1: the first card's picture loads").toHaveJSProperty("naturalWidth", 1);
    const pictureBefore = await picture.getAttribute("src");

    await server.restart();
    const stale = await page.request.get(`${server.baseURL}${pictureBefore}`);
    expect(stale.status(), `launch 2 refuses launch 1's address ${pictureBefore}`).toBe(410);

    const reads = stateReads(page);
    await page.keyboard.press("ArrowRight");
    const back = page.getByRole("button", { name: /^Back/ });
    await expect(back, "launch 2: the page re-read the server and left the browse for the picker").toBeVisible();
    for (let step = 0; step < 3 && !(await galleryIcon.isVisible()); step++) await back.click();
    await expect(galleryIcon, "launch 2: the icon loads").toHaveJSProperty("naturalWidth", 1);
    const iconAfter = await galleryIcon.getAttribute("src");
    expect(iconAfter, "the icon has launch 2's address").not.toBe(iconBefore);
    expect(reads, "one re-read, and the stored token still works").toEqual([200]);

    await page.evaluate(
      (src) =>
        new Promise((resolve) => {
          const img = document.createElement("img");
          img.addEventListener("error", resolve);
          img.src = src;
          document.body.appendChild(img);
        }),
      `${pictureBefore}?v=1`,
    );
    await page.evaluate(() => fetch("/health"));
    expect(reads, "a second stale picture in the same page load re-reads nothing").toEqual([200]);
    await expect(page.locator("#tokengate"), "no pairing gate").toBeHidden();
    expect(uncaught, "no uncaught page error").toEqual([]);
  } finally {
    await server.stop();
  }
});
