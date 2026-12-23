// Playwright's fixed web servers cannot restart, so this test starts its own.
import fs from "node:fs";
import path from "node:path";
import type { Page, Route } from "@playwright/test";
import { testWithoutPageErrors as test, expect, E2E_TOKEN, adultDeckRow } from "./helpers";
import { RestartableServer, writePictureWorkspace } from "./restartable-server";

function stateReads(page: Page): number[] {
  const reads: number[] = [];
  page.on("response", (response) => {
    if (new URL(response.url()).pathname === "/api/state") reads.push(response.status());
  });
  return reads;
}

function pictureQuestions(page: Page): { path: string; status: number }[] {
  const asked: { path: string; status: number }[] = [];
  page.on("response", (response) => {
    const path = new URL(response.url()).pathname;
    if (path.startsWith("/img/") && response.request().resourceType() === "fetch") {
      asked.push({ path, status: response.status() });
    }
  });
  return asked;
}

function failPicture(page: Page, src: string) {
  return page.evaluate(
    (address) =>
      new Promise((resolve) => {
        const img = document.createElement("img");
        img.addEventListener("error", resolve);
        img.src = address;
        document.body.appendChild(img);
      }),
    src,
  );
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
    const asked = pictureQuestions(page);
    await page.keyboard.press("ArrowRight");
    const back = page.getByRole("button", { name: /^Back/ });
    await expect(back, "launch 2: the page re-read the server and left the browse for the picker").toBeVisible();
    for (let step = 0; step < 3 && !(await galleryIcon.isVisible()); step++) await back.click();
    await expect(galleryIcon, "launch 2: the icon loads").toHaveJSProperty("naturalWidth", 1);
    const iconAfter = await galleryIcon.getAttribute("src");
    expect(iconAfter, "the icon has launch 2's address").not.toBe(iconBefore);
    expect(reads, "one re-read, and the stored token still works").toEqual([200]);
    expect(asked, "the page asked the failed picture's address once and heard 410").toHaveLength(1);
    expect(asked[0].status, "the question's answer").toBe(410);

    await failPicture(page, `${asked[0].path}?v=2`);
    await page.evaluate(() => fetch("/health"));
    expect(reads, "the same failed address again re-reads nothing").toEqual([200]);
    expect(asked, "and is not asked again").toHaveLength(1);

    await server.restart();
    await failPicture(page, `${iconAfter}?v=2`);
    await expect
      .poll(() => galleryIcon.getAttribute("src"), { message: "launch 3: the icon has a new address" })
      .not.toBe(iconAfter);
    await expect(galleryIcon, "launch 3: the icon loads").toHaveJSProperty("naturalWidth", 1);
    expect(reads, "a second restart under the same page: one more re-read").toEqual([200, 200]);
    await expect(page.locator("#tokengate"), "no pairing gate").toBeHidden();
    expect(uncaught, "no uncaught page error").toEqual([]);
  } finally {
    await server.stop();
  }
});

test("a late picker icon reply leaves the new review answer revealed", async ({ page }) => {
  const server = new RestartableServer("adult-restart", 7785);
  writePictureWorkspace(server.decks);
  try {
    await server.start();
    const held = await holdFirstImage(page);
    await page.goto(`${server.baseURL}/?token=${E2E_TOKEN}`, { waitUntil: "domcontentloaded" });
    const old = await held.request;
    await server.restart();
    const probe = await holdFirstImage(page);
    await old.continue();
    const question = await probe.request;
    expect(question.request().resourceType()).toBe("fetch");
    await adultDeckRow(page, "Gallery").click();
    await adultDeckRow(page, "pictures").click();
    await page.keyboard.press("v");
    await page.getByRole("button", { name: /cram/i }).click();
    await page.getByRole("button", { name: /^Recall/ }).click();
    const reveal = page.getByRole("button", { name: /^Reveal/ });
    await reveal.click({ timeout: 3500 });
    const answer = page.locator(".region.a .reveal");
    await expect(answer).toBeVisible();
    const failed = page.waitForResponse(question.request().url());
    await question.continue();
    expect((await failed).status()).toBe(410);
    await page.waitForLoadState("networkidle");
    await expect(answer).toBeVisible({ timeout: 2000 });
  } finally {
    await server.stop();
    fs.rmSync(path.join(server.decks, "gallery"), { recursive: true, force: true });
  }
});

async function holdFirstImage(page: Page) {
  let hold!: (route: Route) => void;
  const request = new Promise<Route>(resolve => { hold = resolve; });
  await page.route("**/img/*", hold, { times: 1 });
  return { request };
}

async function openGalleryBrowse(page: Page, address: string) {
  await page.goto(address, { waitUntil: "domcontentloaded" });
  await adultDeckRow(page, "Gallery").click();
  await adultDeckRow(page, "pictures").hover();
  await page.keyboard.press("b");
  await expect(page.locator("#stage img")).toHaveJSProperty("naturalWidth", 1);
}

test("a fresh browse in tab two lets the stale picture in tab one recover", async ({ page, context }) => {
  const server = new RestartableServer("adult-restart", 7785);
  writePictureWorkspace(server.decks);
  const second = await context.newPage();
  try {
    await server.start();
    await openGalleryBrowse(page, `${server.baseURL}/?token=${E2E_TOKEN}`);
    await server.restart();
    await openGalleryBrowse(second, server.baseURL);
    await second.keyboard.press("ArrowRight");
    await expect(second.locator("#stage img")).toHaveJSProperty("naturalWidth", 1);
    const current = await second.locator("#stage img").getAttribute("src");
    const asked = pictureQuestions(page);
    const state = page.waitForResponse("**/api/state");
    await page.keyboard.press("ArrowRight");
    const data = await (await state).json();
    expect(asked.map(r => r.status)).toEqual([410]);
    expect(data.phase).toBe("browse");
    expect(data.cards[1].images[0].src).toBe(current);
    await expect(page.locator("#stage img")).toHaveJSProperty("naturalWidth", 1, { timeout: 2000 });
    await expect(page.locator("#stage img")).toHaveAttribute("src", current!);
  } finally {
    await second.close();
    await server.stop();
    fs.rmSync(path.join(server.decks, "gallery"), { recursive: true, force: true });
  }
});

test("reloading a picture browse shows a card instead of repeating startup", async ({ page }) => {
  const server = new RestartableServer("adult-restart", 7785);
  writePictureWorkspace(server.decks);
  try {
    await server.start();
    await openGalleryBrowse(page, `${server.baseURL}/?token=${E2E_TOKEN}`);
    const reads = stateReads(page);
    await page.reload({ waitUntil: "domcontentloaded" });
    await expect.soft(page.locator("#stage img")).toHaveJSProperty("naturalWidth", 1, { timeout: 2000 });
    expect(reads).toEqual([200]);
  } finally {
    await server.stop();
    fs.rmSync(path.join(server.decks, "gallery"), { recursive: true, force: true });
  }
});

for (const change of ["reordered cards", "a replaced card", "different deck with equal label and count"]) {
  test("browse recovery respects card identity with " + change, async ({ page, context }) => {
    const server = new RestartableServer("adult-restart", 7785);
    writePictureWorkspace(server.decks);
    const gallery = path.join(server.decks, "gallery");
    const other = path.join(server.decks, "other");
    const second = await context.newPage();
    try {
      await server.start();
      await openGalleryBrowse(page, `${server.baseURL}/?token=${E2E_TOKEN}`);
      const originalLabel = await page.locator("#deck").textContent();
      const deck = path.join(gallery, "decks/pictures.md");
      const source = fs.readFileSync(deck, "utf8");
      if (change === "reordered cards") {
        const [header, first, last] = source.split("## ");
        fs.writeFileSync(deck, header + "## " + last + "\n## " + first);
      } else if (change === "a replaced card") {
        fs.writeFileSync(deck, source.replace("card-pix2", "card-new2").replace("Which pixel", "Replacement"));
      } else {
        fs.cpSync(gallery, other, { recursive: true });
        fs.writeFileSync(path.join(other, "alix.toml"), 'title = "Other"\n');
        fs.writeFileSync(path.join(other, "decks/pictures.md"), source
          .replace("000p", "000q").replaceAll("card-pix", "card-new")
          .replace("Which colour", "What shade").replace("Which pixel", "What square"));
      }
      await server.restart();
      await second.goto(server.baseURL, { waitUntil: "domcontentloaded" });
      await adultDeckRow(second, change.startsWith("different") ? "Other" : "Gallery").click();
      await adultDeckRow(second, "pictures").hover();
      await second.keyboard.press("b");
      await expect(second.locator("#stage img")).toHaveJSProperty("naturalWidth", 1);
      const state = page.waitForResponse("**/api/state");
      await page.keyboard.press("ArrowRight");
      const data = await (await state).json();
      expect(data.label).toBe(originalLabel);
      expect(data.cards).toHaveLength(2);
      await expect(page.locator("#stage img")).toHaveJSProperty("naturalWidth", 1);
      await expect(page.locator(".region.q")).toContainText(
        change === "reordered cards" ? "Which pixel" : change === "a replaced card" ? "Which colour" : "What shade", { timeout: 2000 });
    } finally {
      await second.close();
      await server.stop();
      for (const dir of [gallery, other]) fs.rmSync(dir, { recursive: true, force: true });
    }
  });
}

test("a topic-only deck does not leave a blank browse retrying on reload", async ({ page }) => {
  const server = new RestartableServer("adult-restart", 7785);
  writePictureWorkspace(server.decks);
  const gallery = path.join(server.decks, "gallery");
  fs.writeFileSync(path.join(gallery, "decks/pictures.md"),
    '---\nid: "deck-0000000000000000000000000p"\n---\n\n# Only a topic\n');
  try {
    await server.start();
    await page.goto(`${server.baseURL}/?token=${E2E_TOKEN}`, { waitUntil: "domcontentloaded" });
    await adultDeckRow(page, "Gallery").click();
    await adultDeckRow(page, "pictures").hover({ timeout: 3000 });
    const browse = page.waitForResponse("**/api/browse");
    await page.keyboard.press("b");
    expect((await (await browse).json()).cards).toEqual([]);
    const reads = stateReads(page);
    await page.reload({ waitUntil: "domcontentloaded" });
    await expect.soft(page.locator("#stage")).not.toBeEmpty({ timeout: 2000 });
    expect(reads).toEqual([200]);
    await expect(page.locator("#stage h2")).toHaveText("This deck has no cards.");
    await page.getByRole("button", { name: /^Leave/ }).click();
    await expect(adultDeckRow(page, "Gallery"), "Leave returns to the deck list").toBeVisible();
  } finally {
    await server.stop();
    fs.rmSync(gallery, { recursive: true, force: true });
  }
});

test("a missing picture restored over a restart recovers when shown again", async ({ page, context }) => {
  const server = new RestartableServer("adult-restart", 7785);
  writePictureWorkspace(server.decks);
  const gallery = path.join(server.decks, "gallery");
  const file = path.join(gallery, "second.png");
  const second = await context.newPage();
  try {
    fs.renameSync(file, file + ".pending");
    await server.start();
    await openGalleryBrowse(page, `${server.baseURL}/?token=${E2E_TOKEN}`);
    const missing = page.waitForResponse(r => r.url().includes("/img/") && r.request().resourceType() === "fetch");
    await page.keyboard.press("ArrowRight");
    expect((await missing).status()).toBe(404);
    await page.keyboard.press("ArrowLeft");
    await expect(page.locator(".region.q")).toContainText("Which colour");
    fs.renameSync(file + ".pending", file);
    await server.restart();
    await openGalleryBrowse(second, server.baseURL);
    await second.keyboard.press("ArrowRight");
    await expect(second.locator("#stage img")).toHaveJSProperty("naturalWidth", 1);

    const reads = stateReads(page);
    const stale = page.waitForResponse(r => r.url().includes("/img/") && r.request().resourceType() === "image");
    await page.keyboard.press("ArrowRight");
    expect((await stale).status()).toBe(410);
    await expect.soft(page.locator("#stage img")).toHaveJSProperty("naturalWidth", 1, { timeout: 2000 });
    expect(reads).toEqual([200]);
  } finally {
    await second.close();
    await server.stop();
    fs.rmSync(gallery, { recursive: true, force: true });
  }
});

test("recovering a picture does not jump back to an earlier card with the same id", async ({ page, context }) => {
  const server = new RestartableServer("adult-restart", 7785);
  writePictureWorkspace(server.decks);
  const gallery = path.join(server.decks, "gallery");
  const second = await context.newPage();
  try {
    fs.copyFileSync(path.join(gallery, "pixel.png"), path.join(gallery, "third.png"));
    fs.appendFileSync(path.join(gallery, "decks/pictures.md"),
      "\n## Which pixel is last?\n![third](third.png)\n\n---\nThe third one\n<!-- id: card-pix2 -->\n");
    await server.start();
    await openGalleryBrowse(page, `${server.baseURL}/?token=${E2E_TOKEN}`);
    await page.keyboard.press("ArrowRight");
    await expect(page.locator(".region.q")).toContainText("Which pixel is this?");
    await expect(page.locator("#stage img")).toHaveJSProperty("naturalWidth", 1);

    await server.restart();
    await openGalleryBrowse(second, server.baseURL);
    const state = page.waitForResponse("**/api/state");
    await page.keyboard.press("ArrowRight");
    const fresh = await (await state).json();
    expect(fresh.cards.map((c: { id: string }) => c.id)).toEqual(["card-pix1", "card-pix2", "card-pix2"]);
    await expect(page.locator("#stage img")).toHaveJSProperty("naturalWidth", 1);
    await expect(page.locator(".region.q")).toContainText("Which pixel is last?", { timeout: 2000 });
  } finally {
    await second.close();
    await server.stop();
    fs.rmSync(gallery, { recursive: true, force: true });
  }
});

test("a browse re-read follows a card moved from the second to the third slot", async ({ page, context }) => {
  const server = new RestartableServer("adult-restart", 7785);
  writePictureWorkspace(server.decks);
  const gallery = path.join(server.decks, "gallery");
  const deck = path.join(gallery, "decks/pictures.md");
  const second = await context.newPage();
  try {
    const initial = fs.readFileSync(deck, "utf8");
    const extra = "## Added card\nAnother answer\n<!-- id: card-pix3 -->\n";
    fs.appendFileSync(deck, "\n" + extra);
    await server.start();
    await openGalleryBrowse(page, `${server.baseURL}/?token=${E2E_TOKEN}`);
    fs.writeFileSync(deck, initial.replace("## Which pixel", extra + "\n## Which pixel"));
    await server.restart();
    await openGalleryBrowse(second, server.baseURL);
    const state = page.waitForResponse("**/api/state");
    await page.keyboard.press("ArrowRight");
    const fresh = await (await state).json();
    expect(fresh.cards[2].id).toBe("card-pix2");
    await expect(page.locator("#score")).toContainText("3 / 3");
    await expect(page.locator(".region.q")).toContainText("Which pixel is this?");
  } finally {
    await second.close();
    await server.stop();
    fs.rmSync(gallery, { recursive: true, force: true });
  }
});
