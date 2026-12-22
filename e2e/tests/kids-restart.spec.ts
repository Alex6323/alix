// Playwright's fixed web servers cannot restart, so this test starts its own.
import { testWithoutPageErrors as test, expect, E2E_TOKEN } from "./helpers";
import { RestartableServer, writePictureWorkspace } from "./restartable-server";

test("a kids page open across a restart reloads its box pictures", async ({ page }) => {
  const server = new RestartableServer("kids-restart", 7786);
  writePictureWorkspace(server.decks);
  const uncaught: string[] = [];
  page.on("pageerror", (error) => uncaught.push(error.message));
  await server.start();
  try {
    await page.goto(`${server.baseURL}/?token=${E2E_TOKEN}`, { waitUntil: "domcontentloaded" });
    const boxIcon = page.locator(".box", { hasText: "Gallery" }).locator("img");
    await expect(boxIcon, "launch 1: the box icon loads").toHaveJSProperty("naturalWidth", 1);
    const iconBefore = await boxIcon.getAttribute("src");

    await server.restart();
    const stale = await page.request.get(`${server.baseURL}${iconBefore}`);
    expect(stale.status(), `launch 2 refuses launch 1's address ${iconBefore}`).toBe(410);

    const listings: number[] = [];
    page.on("response", (response) => {
      if (new URL(response.url()).pathname === "/api/decks") listings.push(response.status());
    });
    await page.evaluate((src) => {
      const img = document.createElement("img");
      img.src = src;
      document.getElementById("stage")!.appendChild(img);
    }, `${iconBefore}?v=1`);

    await expect
      .poll(() => boxIcon.getAttribute("src"), { message: "launch 2: the box icon has a new address" })
      .not.toBe(iconBefore);
    await expect(boxIcon, "launch 2: the box icon loads").toHaveJSProperty("naturalWidth", 1);
    expect(listings, "one re-read of the boxes, with the stored token").toEqual([200]);
    const iconAfter = await boxIcon.getAttribute("src");

    await server.restart();
    await page.evaluate((src) => {
      const img = document.createElement("img");
      img.src = src;
      document.getElementById("stage")!.appendChild(img);
    }, `${iconAfter}?v=2`);
    await expect
      .poll(() => boxIcon.getAttribute("src"), { message: "launch 3: the box icon has a new address" })
      .not.toBe(iconAfter);
    await expect(boxIcon, "launch 3: the box icon loads").toHaveJSProperty("naturalWidth", 1);
    expect(listings, "a second restart under the same page: one more re-read").toEqual([200, 200]);
    await expect(page.locator("#tokengate"), "no pairing gate").toBeHidden();
    expect(uncaught, "no uncaught page error").toEqual([]);
  } finally {
    await server.stop();
  }
});
