import { test, expect } from "@playwright/test";

test("retry language menu portals outside the dialog scroll area", async ({
  page,
}) => {
  await page.goto("/tests/select-portal.html");

  const dialog = page.locator('[role="dialog"]');
  await expect(dialog).toBeVisible();

  await page.locator(".app-select__control").click();

  const menu = page.locator(".app-select__menu");
  await expect(menu).toBeVisible();

  const result = await page.evaluate(() => {
    const menu = document.querySelector<HTMLElement>(".app-select__menu");
    const dialog = document.querySelector<HTMLElement>('[role="dialog"]');
    if (!menu || !dialog) return { insideDialog: true, zIndex: 0 };

    let zIndex = 0;
    let element: HTMLElement | null = menu;
    while (element) {
      const value = Number(getComputedStyle(element).zIndex);
      if (Number.isFinite(value)) zIndex = Math.max(zIndex, value);
      element = element.parentElement;
    }

    return { insideDialog: dialog.contains(menu), zIndex };
  });

  expect(result.insideDialog).toBe(false);
  expect(result.zIndex).toBeGreaterThan(50);
});
