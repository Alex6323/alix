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

test("a refreshed kids listing never switches to a different box with the same name", async ({ page }) => {
  test.skip(process.platform !== "linux", "the fixture uses Linux directory names");
  const server = new RestartableServer("kids-restart", 7786);
  const gallery = path.join(server.decks, "gallery");
  const dirs = [0xe4, 0xf6].map(byte => Buffer.concat([Buffer.from(gallery), Buffer.from([byte])]));
  let release!: () => void;
  const blocked = new Promise<void>(resolve => { release = resolve; });
  try {
    for (const [i, dir] of dirs.entries()) {
      writePictureWorkspace(server.decks);
      fs.writeFileSync(path.join(gallery, "alix.toml"), 'title = "Gallery ' + i + '"\n');
      const deck = path.join(gallery, "decks/pictures.md");
      fs.writeFileSync(deck, fs.readFileSync(deck, "utf8")
        .replace("000p", "000" + i).replaceAll("card-pix", "card-album" + i));
      fs.renameSync(deck, path.join(gallery, "decks/album" + i + ".md"));
      fs.renameSync(gallery, dir);
    }
    await server.start();
    await page.route("**/img/*", async r => { await blocked; await r.continue(); });
    const first = page.waitForResponse("**/api/decks");
    await page.goto(`${server.baseURL}/?token=${E2E_TOKEN}`, { waitUntil: "domcontentloaded" });
    const boxes = (await (await first).json()).workspaces.filter((b: { label: string }) => b.label.startsWith("Gallery "));
    expect(boxes).toHaveLength(2);
    expect(boxes[0].name).toBe(boxes[1].name);
    await page.locator(".box", { hasText: boxes[1].label }).click();
    await expect(page.locator(".hero-title")).toHaveText(boxes[1].label);
    await server.restart();
    const refreshed = page.waitForResponse("**/api/decks");
    release();
    const fresh = (await (await refreshed).json()).workspaces.filter((b: { name: string }) => b.name === boxes[1].name);
    expect(fresh.map((b: { label: string }) => b.label)).toEqual(boxes.map((b: { label: string }) => b.label));
    await expect(page.locator(".box-grid"), "two boxes share the name: the page returns home").toBeVisible({ timeout: 2000 });
    await expect(page.locator(".hero-title"), "no box stays open").toHaveCount(0);
  } finally {
    release();
    await server.stop();
    for (const dir of [gallery, ...dirs]) fs.rmSync(dir, { recursive: true, force: true });
  }
});
