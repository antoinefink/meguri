// SPDX-License-Identifier: MIT
// The real server and website: a key made in the browser works for another application until it is revoked.
import { test, expect } from "@playwright/test";
import type { Page } from "@playwright/test";
import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import AxeBuilder from "@axe-core/playwright";
const rootPassword = " Synthetic initial password ", password = "Synthetic API password 2026", changed = "Synthetic changed password 2026";

// Its own client address: see the fixture's attempt budget.
const client = { ignoreHTTPSErrors: true, extraHTTPHeaders: { "X-Synthetic-Client": "192.0.2.10" } };
test.use(client);

async function accessible(page: Page) {
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0);
}
async function signIn(page: Page, username: string, secret: string) {
  await page.goto("/login");
  await page.getByLabel("Username", { exact: true }).fill(username); await page.getByLabel("Password", { exact: true }).fill(secret);
  await page.getByRole("button", { name: "Sign in", exact: true }).click(); await expect(page).toHaveURL(/\/study$/);
}

test("a key is created, shown once, used, kept through a password change and revoked", async ({ page, browser, baseURL }) => {
  const origin = baseURL!, headers = { Origin: origin }, username = `keys.${randomUUID().slice(0, 12)}`;
  const admin = await browser.newContext(client), application = await browser.newContext(client);
  try {
    const status = await (await admin.request.get(`${origin}/api/status`)).json() as { data: { setup_required: boolean; api_keys: boolean } };
    expect(status.data.api_keys).toBe(true);
    if (status.data.setup_required) {
      const fixture = JSON.parse(readFileSync("/fixture/fixture.json", "utf8")) as { setup_token: string };
      expect((await admin.request.post(`${origin}/api/setup`, { headers, data: { token: fixture.setup_token, username: "root.admin", password: rootPassword } })).status()).toBe(201);
    }
    expect((await admin.request.post(`${origin}/api/login`, { headers, data: { username: "root.admin", password: rootPassword } })).status()).toBe(200);
    const invitation = await (await admin.request.post(`${origin}/api/admin/invitations`, { headers, data: {} })).json() as { data: { url: string } };
    expect((await admin.request.post(`${origin}/api/invitations/claim`, { headers, data: { token: new URL(invitation.data.url).hash.slice(7), username, password } })).status()).toBe(201);
    const call = async (key: string, tool: string, data: object = {}) => application.request.post(`${origin}/api/v1/${tool}`, { headers: { Authorization: `Bearer ${key}` }, data });

    await signIn(page, username, password);
    await page.getByRole("link", { name: "Connection", exact: true }).click();
    const card = page.getByRole("region", { name: "API keys", exact: true }), open = card.getByRole("button", { name: "Create an API key", exact: true });
    await expect(card.getByLabel("API URL", { exact: true })).toHaveValue(`${origin}/api/v1`);
    await open.click();
    const name = card.getByLabel("Key name", { exact: true });
    await expect(name).toBeFocused();
    await expect(card.getByRole("radio", { name: "Read", exact: true })).toBeChecked();
    await page.keyboard.press("Escape"); await expect(open).toBeFocused();
    await open.click();
    await card.getByRole("button", { name: "Create key", exact: true }).click();
    await expect(name).toHaveAttribute("aria-invalid", "true");
    await accessible(page);
    await page.screenshot({ path: "/out/browser-artifacts/api-keys-create.png", fullPage: true });
    await name.fill("Reading dashboard");
    await card.getByRole("button", { name: "Create key", exact: true }).click();
    const shown = card.getByLabel("New key: Reading dashboard", { exact: true });
    await expect(shown).toBeFocused();
    const read = await shown.inputValue();
    expect(read).toMatch(/^meguri_[A-Za-z0-9_-]{43}$/);
    expect((await call(read, "list_decks_and_note_types")).status()).toBe(200);
    expect((await call(read, "create_deck", { name: "Refused" })).status()).toBe(403);

    // Old proof: the page asks who is there, then goes on by itself.
    let refuse = true;
    await page.route("**/api/me/api-keys", async route => {
      if (!refuse || route.request().method() !== "POST") return route.fallback();
      refuse = false; await route.fulfill({ status: 403, contentType: "application/json", body: JSON.stringify({ error: { code: "verification_required" } }) });
    });
    await open.click(); await expect(shown).toHaveCount(0);
    await name.fill("Import script"); await card.getByRole("radio", { name: "Read + Write", exact: true }).check();
    await card.getByRole("button", { name: "Create key", exact: true }).click();
    // Revoking would drop the key that waits for this proof.
    await expect(card.getByRole("button", { name: "Revoke Reading dashboard", exact: true })).toHaveAttribute("aria-disabled", "true");
    await card.getByLabel("Your password", { exact: true }).fill(password); await card.getByRole("button", { name: "Continue", exact: true }).click();
    const written = card.getByLabel("New key: Import script", { exact: true });
    const write = await written.inputValue();
    const plan = await (await call(write, "create_deck", { name: "From an application" })).json() as { plan_id: string };
    expect((await call(write, "apply_changes", { plan_id: plan.plan_id, request_id: "browser-test" })).status()).toBe(200);
    // Pictures never hold a key.
    await page.reload(); await expect(card.getByRole("listitem", { name: "API key Import script" })).toBeVisible();
    await expect(page.locator("body")).not.toContainText("meguri_"); await expect(card.getByLabel(/^New key/)).toHaveCount(0);
    for (const [width, height] of [[1280, 900], [390, 844], [320, 700]] as const) {
      await page.setViewportSize({ width, height }); await accessible(page);
      await page.screenshot({ path: `/out/browser-artifacts/api-keys-${width}.png`, fullPage: true });
    }
    await page.setViewportSize({ width: 1280, height: 900 });

    await page.getByRole("link", { name: "Security", exact: true }).click();
    await expect(page.getByText("Your API keys keep working.")).toBeVisible();
    await page.getByLabel("Current password", { exact: true }).fill(password);
    await page.getByLabel("New password", { exact: true }).fill(changed); await page.getByLabel("Confirm new password", { exact: true }).fill(changed);
    await page.getByRole("button", { name: "Replace password and sign out", exact: true }).click(); await expect(page).toHaveURL(/\/login$/);
    await expect(page.getByText("API keys keep working.")).toBeVisible();
    expect((await call(write, "list_decks_and_note_types")).status()).toBe(200);

    await signIn(page, username, changed);
    await page.getByRole("link", { name: "Connection", exact: true }).click();
    await card.getByRole("button", { name: "Revoke Reading dashboard", exact: true }).click();
    await expect(card.getByRole("button", { name: "Cancel", exact: true })).toBeFocused();
    await accessible(page);
    await card.getByRole("button", { name: "Confirm revoke Reading dashboard", exact: true }).click();
    await expect(card.getByRole("status").filter({ hasText: "Revoked Reading dashboard." })).toBeVisible();
    await expect(card.getByRole("button", { name: "Revoke Import script", exact: true })).toBeFocused();
    expect((await call(read, "list_decks_and_note_types")).status()).toBe(401);
    expect((await call(write, "list_decks_and_note_types")).status()).toBe(200);
  } finally { await admin.close(); await application.close(); }
});
