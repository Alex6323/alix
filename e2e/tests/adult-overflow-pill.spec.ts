import { test, expect } from "./helpers";
import { adultDeckRow, openApp } from "./helpers";

test("no text shows behind a region's \"more above\" pill", async ({ page, request }) => {
  await request.post("/api/deselect", { data: {} });
  await page.setViewportSize({ width: 700, height: 430 });
  await openApp(page);
  await adultDeckRow(page, "Animals").click();
  await adultDeckRow(page, "Source Fact").click();
  await page.getByTitle("choose a depth").click();
  await Promise.all([
    page.waitForResponse((response) => response.url().includes("/api/select")),
    page.getByRole("button", { name: /^Recall/ }).click(),
  ]);
  await page.getByRole("button", { name: "Reveal" }).click();
  await page.keyboard.press("s");

  const region = page.locator("#ansRegion");
  const overflows = await region.evaluate((element) => element.scrollHeight > element.clientHeight + 40);
  expect(overflows, "the answer region overflows at this viewport").toBe(true);
  await region.evaluate((element) => { element.scrollTop = 30; });
  const pill = page.locator(".more-hint.answer-hint.top.show");
  await expect(pill).toBeVisible();
  await page.waitForTimeout(300);

  const pillBox = (await pill.boundingBox())!;
  const regionBox = (await region.boundingBox())!;
  const png = (await page.screenshot()).toString("base64");
  const strip = { top: Math.ceil(pillBox.y), bottom: Math.floor(pillBox.y + pillBox.height) };
  const lit = await page.evaluate(async ({ png, strip, left, right, pillLeft, pillRight }) => {
    const image = new Image();
    image.src = `data:image/png;base64,${png}`;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = image.width;
    canvas.height = image.height;
    const context = canvas.getContext("2d")!;
    context.drawImage(image, 0, 0);
    const scale = image.width / window.innerWidth;
    let darkest = 255;
    let brightest = 0;
    for (let y = strip.top; y < strip.bottom; y++) {
      for (let x = left; x < right; x++) {
        if (x >= pillLeft - 4 && x <= pillRight + 4) continue;
        const [r, g, b] = context.getImageData(Math.round(x * scale), Math.round(y * scale), 1, 1).data;
        const luma = Math.round(0.299 * r + 0.587 * g + 0.114 * b);
        darkest = Math.min(darkest, luma);
        brightest = Math.max(brightest, luma);
      }
    }
    return brightest - darkest;
  }, {
    png,
    strip,
    left: Math.ceil(regionBox.x) + 24,
    right: Math.floor(regionBox.x + regionBox.width) - 24,
    pillLeft: pillBox.x,
    pillRight: pillBox.x + pillBox.width,
  });
  expect(lit, `luminance spread beside the pill, rows ${strip.top}-${strip.bottom}`).toBeLessThanOrEqual(12);
});
