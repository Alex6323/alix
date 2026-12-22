// Playwright's fixed web servers cannot restart, so this test starts its own.
import fs from "node:fs";
import path from "node:path";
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

test("an open box uses the new icon after a second tab lists it", async ({ page, context }) => {
  const server = new RestartableServer("kids-restart", 7786);
  writePictureWorkspace(server.decks);
  let release!: () => void;
  const held = new Promise<void>(resolve => { release = resolve; });
  const second = await context.newPage();
  try {
    await server.start();
    await page.route("**/img/*", async r => { await held; await r.continue(); });
    await page.goto(`${server.baseURL}/?token=${E2E_TOKEN}`, { waitUntil: "domcontentloaded" });
    const box = page.locator(".box", { hasText: "Gallery" });
    const old = await box.locator("img").getAttribute("src");
    await box.click();
    const hero = page.locator(".hero-icon");
    await expect(hero).toHaveAttribute("src", old!);
    fs.writeFileSync(path.join(server.decks, "gallery/assets/icon.svg"),
      '<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8"/></svg>');
    await second.goto(server.baseURL);
    const fresh = second.locator(".box", { hasText: "Gallery" }).locator("img");
    await expect(fresh).toHaveJSProperty("naturalWidth", 8);
    const current = await fresh.getAttribute("src");
    expect(current).not.toBe(old);
    const relisted = page.waitForResponse("**/api/decks");
    release();
    const data = await (await relisted).json();
    expect(data.workspaces.find((w: { name: string }) => w.name === "gallery").icon).toBe(current);
    await expect(hero).toHaveAttribute("src", current!, { timeout: 2000 });
  } finally {
    release();
    await second.close();
    await server.stop();
    fs.rmSync(path.join(server.decks, "gallery"), { recursive: true, force: true });
  }
});
