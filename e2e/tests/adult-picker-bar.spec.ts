import { test, expect } from "./helpers";
import { openApp } from "./helpers";

test("the bar's controls do not overlap on a narrow screen", async ({ page, request }) => {
  await request.post("/api/deselect", { data: {} });
  await page.setViewportSize({ width: 390, height: 700 });
  await openApp(page);
  const filter = page.locator("#barFilter");
  await expect(filter).toBeVisible();

  const boxes = [];
  for (const selector of [".bar .brand", "#navRefresh", "#barFilter", "#kebab"]) {
    const box = await page.locator(selector).boundingBox();
    expect(box, `${selector} is laid out`).not.toBeNull();
    boxes.push({ selector, left: box!.x, right: box!.x + box!.width });
  }
  for (let i = 1; i < boxes.length; i++) {
    expect(
      boxes[i].left,
      `${boxes[i].selector} (left ${boxes[i].left}) starts after ${boxes[i - 1].selector} (right ${boxes[i - 1].right})`,
    ).toBeGreaterThanOrEqual(boxes[i - 1].right);
  }
});
