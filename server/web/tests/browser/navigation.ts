// SPDX-License-Identifier: MIT
// W3: narrow screens keep the everyday pages in the bar and the rest in the account menu.
import { expect } from "@playwright/test";
import type { Page } from "@playwright/test";

export const narrow = (page: Page) => page.viewportSize()!.width <= 768;
export const accountMenu = (page: Page) => page.getByRole("button", { name: "Account menu", exact: true });
/** Open the account menu where the page has one, so its links and Sign out can be used. */
export async function openAccountMenu(page: Page) {
  if (!narrow(page)) return;
  await expect(accountMenu(page)).toBeVisible();
  if (await accountMenu(page).getAttribute("aria-expanded") === "false") await accountMenu(page).click();
  await expect(accountMenu(page)).toHaveAttribute("aria-expanded", "true");
}
export async function openPage(page: Page, name: string) {
  await openAccountMenu(page);
  await page.getByRole("link", { name, exact: true }).click();
}
/** Check which page the navigation marks as current, leaving the menu closed and focus where it was. */
export async function expectCurrentPage(page: Page, name: string, others: string[] = []) {
  const focused = await page.evaluateHandle(() => document.activeElement as HTMLElement | null);
  await openAccountMenu(page);
  await expect(page.getByRole("link", { name, exact: true })).toHaveAttribute("aria-current", "page");
  for (const other of others) await expect(page.getByRole("link", { name: other, exact: true })).not.toHaveAttribute("aria-current", "page");
  if (!narrow(page)) return;
  await page.keyboard.press("Escape");
  await expect(accountMenu(page)).toHaveAttribute("aria-expanded", "false");
  await expect(accountMenu(page)).toBeFocused();
  await focused.evaluate(element => element?.focus());
}
