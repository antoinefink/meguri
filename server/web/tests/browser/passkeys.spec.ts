// SPDX-License-Identifier: MIT
// UI states over synthetic W13 responses, with Chromium's own software authenticator.
import { writeFileSync } from "node:fs";
import { test, expect } from "@playwright/test";
import type { Page } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";
import { accountPassword, authenticator, Backend, claimToken, consentRequest } from "./passkey-backend";
import { openAccountMenu } from "./navigation";

const claims = { setup: "/api/setup", invite: "/api/invitations/claim", reset: "/api/resets/claim" };
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const passkeyButton = (page: Page) => button(page, "Sign in with a passkey");
const row = (page: Page, name: string) => page.getByRole("listitem", { name: `Passkey ${name}`, exact: true });
const proof = (page: Page) => page.getByRole("region", { name: "Confirm it’s you" });
async function audit(page: Page, name: string) {
  const results = await new AxeBuilder({ page }).analyze();
  writeFileSync(`/out/axe-passkeys-${name}.json`, JSON.stringify(results, null, 2));
  expect(results.violations).toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
}
// The software authenticator answers waiting autofill at once, as if someone had picked a passkey.
// Only the autofill tests want that; the others use the buttons.
async function start(page: Page, baseURL: string, change: (backend: Backend) => void = () => {}, autofill = false) {
  const backend = new Backend(baseURL); change(backend);
  if (!autofill) await page.addInitScript(() => { if ("PublicKeyCredential" in window) PublicKeyCredential.isConditionalMediationAvailable = async () => false; });
  await backend.attach(page);
  return { backend, device: await authenticator(page) };
}
// An account that holds one passkey made in this browser.
async function owner(page: Page, baseURL: string, { password = true, verified = true, path = "/settings", autofill = false } = {}) {
  const { backend, device } = await start(page, baseURL, () => {}, autofill);
  await backend.signIn(page.context());
  await page.goto("/settings");
  await button(page, "Add a passkey").click();
  await expect(page.getByText("Passkey added.", { exact: false })).toBeVisible();
  if (!password) backend.password = null;
  if (!verified) backend.verifiedUntil = 0;
  await page.goto(path);
  return { backend, device };
}

test("setup, invitation and reset finish with a passkey alone, which then signs in", async ({ page, baseURL }) => {
  let { backend, device } = await start(page, baseURL!, state => { state.setupRequired = true; });
  for (const [index, kind] of (["setup", "invite", "reset"] as const).entries()) {
    backend.nextClaim();
    // One authenticator per account: with several passkeys a browser asks which one to use.
    if (index) { await device.remove(); device = await authenticator(page); }
    await page.goto(`/${kind}#token=${claimToken}`);
    await expect(page.getByRole("radio", { name: "Passkey", exact: true })).toBeChecked();
    await expect(page.locator('input[type="password"]')).toHaveCount(kind === "setup" ? 1 : 0);
    if (kind === "reset") {
      await expect(page.getByText("This replaces your password and every passkey, and signs out every browser, app and MCP connection.", { exact: false })).toBeVisible();
      await expect(page.getByLabel("Username", { exact: true })).toHaveCount(0);
    } else await page.getByLabel("Username", { exact: true }).fill(` ${kind}.Person `);
    await audit(page, `claim-${kind}`);
    await button(page, "Create passkey").click();
    await expect(page).toHaveURL(/\/login$/);
    await expect(page.getByRole("status").filter({ hasText: kind === "reset" ? "Passkey created. Sign in with it." : "Account ready. Sign in with the passkey you just created." })).toBeVisible();
    expect(await device.count()).toBe(1);
    expect(backend.count(claims[kind])).toBe(1); expect(backend.password).toBeNull();
    if (kind !== "reset") continue;
    await passkeyButton(page).click();
    await expect(page).toHaveURL(/\/collection$/);
  }
});

test("choosing a password shows the ordinary claim form", async ({ page, baseURL }) => {
  const { backend, device } = await start(page, baseURL!);
  await page.goto(`/invite#token=${claimToken}`);
  await page.getByLabel("Username", { exact: true }).fill("new.person");
  await page.getByRole("radio", { name: "Passkey", exact: true }).focus();
  await page.keyboard.press("ArrowDown");
  await expect(page.getByRole("radio", { name: "Password", exact: true })).toBeChecked();
  await page.getByLabel("New password", { exact: true }).fill(accountPassword);
  await page.getByLabel("Confirm new password", { exact: true }).fill(accountPassword);
  await button(page, "Create your account").click();
  await expect(page.getByText("Account ready. Sign in with the username and password you chose.", { exact: true })).toBeVisible();
  expect(backend.calls.find(call => call.path === claims.invite)!.body).toEqual({ token: claimToken, username: "new.person", password: accountPassword });
  expect(await device.count()).toBe(0);
});

test("a taken username is reported before any passkey exists", async ({ page, baseURL }) => {
  const { device } = await start(page, baseURL!);
  await page.goto(`/invite#token=${claimToken}`);
  await page.getByLabel("Username", { exact: true }).fill("taken.name");
  await button(page, "Create passkey").click();
  await expect(page.getByLabel("Username", { exact: true })).toHaveAttribute("aria-invalid", "true");
  await expect(page.getByRole("alert")).toBeFocused();
  expect(await device.count()).toBe(0);
});

for (const failure of ["lost", "lost-after", { status: 503, code: "provision_unavailable" }, { status: 429, code: "rate_limited" }] as const) {
  test(`a claim that ends in ${typeof failure === "string" ? failure : failure.status} is retried with the same passkey`, async ({ page, baseURL }) => {
    const { backend, device } = await start(page, baseURL!);
    backend.fail(claims.invite, failure);
    await page.goto(`/invite#token=${claimToken}`);
    await page.getByLabel("Username", { exact: true }).fill("new.person");
    await button(page, "Create passkey").click();
    await expect(page.getByRole("alert")).toContainText("Try again with the same passkey");
    expect(backend.count(claims.invite)).toBe(1); // Nothing is retried without a click.
    await button(page, "Create passkey").click();
    await expect(page).toHaveURL(/\/login$/);
    const [first, second] = backend.calls.filter(call => call.path === claims.invite);
    expect(second!.body).toEqual(first!.body);
    expect(await device.count()).toBe(1);
  });
}

test("an unconfirmed claim survives a try with another name", async ({ page, baseURL }) => {
  const { backend, device } = await start(page, baseURL!);
  await page.goto(`/invite#token=${claimToken}`);
  const name = page.getByLabel("Username", { exact: true }), alert = page.getByRole("alert");
  backend.fail(claims.invite, { status: 503, code: "provision_unavailable" });
  await name.fill("new.person"); await button(page, "Create passkey").click();
  await expect(alert).toContainText("Your passkey was created, but the server has not confirmed it.");
  for (const [code, text] of [["claim_in_progress", "This claim is reserved"], ["username_unavailable", "That username is unavailable."]] as const) {
    backend.fail("/api/passkeys/claim/options", { status: 409, code });
    await name.fill("other.person"); await button(page, "Create passkey").click();
    await expect(alert).toContainText(text); await expect(alert).not.toContainText("Your passkey was created");
  }
  await name.fill("new.person"); await button(page, "Create passkey").click();
  await expect(page).toHaveURL(/\/login$/);
  const [first, second] = backend.calls.filter(call => call.path === claims.invite);
  expect(second!.body).toEqual(first!.body); expect(backend.count(claims.invite)).toBe(2);
  expect(await device.count()).toBe(1);
});

test("a dismissed dialog leaves every form quiet and ready", async ({ page, baseURL }) => {
  const { backend, device } = await start(page, baseURL!);
  await page.goto(`/invite#token=${claimToken}`);
  await page.getByLabel("Username", { exact: true }).fill("new.person");
  // Hold the dialog open long enough that a person could have closed it.
  await page.evaluate(() => {
    for (const method of ["create", "get"] as const) navigator.credentials[method] = (() => new Promise((_, reject) => setTimeout(() => reject(new DOMException("", "NotAllowedError")), 250))) as never;
  });
  await button(page, "Create passkey").click();
  await expect(button(page, "Creating your passkey…")).toBeVisible();
  await expect(button(page, "Create passkey")).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await page.getByRole("link", { name: "Go to sign in" }).click();
  const asked = backend.count("/api/passkeys/login/options");
  await passkeyButton(page).click();
  await expect(button(page, "Waiting for your passkey…")).toBeVisible();
  await expect(passkeyButton(page)).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
  // Autofill asks for a new challenge once the button's own dialog has closed.
  await expect.poll(() => backend.count("/api/passkeys/login/options")).toBeGreaterThan(asked);
  expect(await device.count()).toBe(0); expect(backend.count(claims.invite)).toBe(0);
});

test("a browser that wants a fresh click gets a Continue button, not an error", async ({ page, baseURL }) => {
  const { backend, device } = await start(page, baseURL!);
  await page.addInitScript(() => {
    const create = navigator.credentials.create.bind(navigator.credentials);
    let refused = false;
    navigator.credentials.create = async options => {
      if (!refused) { refused = true; throw new DOMException("", "NotAllowedError"); }
      return create(options);
    };
  });
  await page.goto(`/invite#token=${claimToken}`);
  await page.getByLabel("Username", { exact: true }).fill("new.person");
  await button(page, "Create passkey").click();
  await expect(page.getByText("Choose Continue to create your passkey.", { exact: true })).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await button(page, "Continue").click();
  await expect(page).toHaveURL(/\/login$/);
  expect(backend.count("/api/passkeys/claim/options")).toBe(1); expect(await device.count()).toBe(1);

  await backend.signIn(page.context()); backend.passkeys = []; backend.password = accountPassword;
  await page.goto("/settings");
  await button(page, "Add a passkey").click();
  await expect(button(page, "Continue")).toBeFocused();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await page.keyboard.press("Enter");
  await expect(page.getByText("Passkey added.", { exact: false })).toBeVisible();
});

test("a browser that never opens its dialog is named as the reason", async ({ page, baseURL }) => {
  const text = "Your browser did not open its passkey dialog. Try another browser, or use a password.";
  const { backend } = await owner(page, baseURL!);
  await page.addInitScript(() => { for (const method of ["create", "get"] as const) navigator.credentials[method] = async () => { throw new DOMException("", "NotAllowedError"); }; });
  const alert = page.getByRole("alert");
  await page.reload();
  await button(page, "Add a passkey").click(); await button(page, "Continue").click();
  await expect(alert).toHaveText(text); await expect(button(page, "Add a passkey")).toBeVisible();
  // Without a password there is none to suggest.
  backend.password = null; backend.verifiedUntil = 0; await page.reload();
  const prepared = page.waitForResponse("**/api/me/verify/passkey/options");
  await button(page, "Add a passkey").click(); await (await prepared).finished();
  await button(page, "Use a passkey").click();
  await expect(alert).toHaveText("Your browser did not open its passkey dialog. Try another browser.");
  backend.session = false;
  await page.goto(`/invite#token=${claimToken}`);
  await page.getByLabel("Username", { exact: true }).fill("new.person");
  await button(page, "Create passkey").click(); await expect(alert).toHaveCount(0);
  await button(page, "Continue").click(); await expect(alert).toHaveText(text);
  const options = page.waitForResponse("**/api/passkeys/login/options");
  await page.getByRole("link", { name: "Go to sign in" }).click(); await (await options).finished();
  await passkeyButton(page).click(); await expect(alert).toHaveText(text);
});

test("an old challenge is replaced after sleep, and an answer to it is called late", async ({ page, baseURL }) => {
  const { backend } = await owner(page, baseURL!);
  // Sleep moves the clock without running timers.
  await page.addInitScript(() => {
    const now = Date.now, state = window as unknown as { slept: number; sleepInDialog: boolean }, get = navigator.credentials.get.bind(navigator.credentials);
    state.slept = 0; Date.now = () => now() + state.slept;
    navigator.credentials.get = async options => { const result = await get(options); if (state.sleepInDialog) state.slept += 11 * 60_000; return result; };
  });
  await page.reload(); await button(page, "Sign out").click();
  const path = "/api/passkeys/login/options";
  await expect.poll(() => backend.count(path)).toBe(1);
  await page.evaluate(() => dispatchEvent(new Event("focus")));
  await page.evaluate(() => { (window as unknown as { slept: number }).slept = 6 * 60_000; dispatchEvent(new Event("focus")); });
  await expect.poll(() => backend.count(path)).toBe(2);
  await page.evaluate(() => { (window as unknown as { sleepInDialog: boolean }).sleepInDialog = true; });
  backend.fail("/api/passkeys/login", { status: 401, code: "authentication_failed" });
  await passkeyButton(page).click();
  await expect(page.getByRole("alert")).toHaveText("That took too long. Try your passkey again.");
});

test("a passkey picked from autofill signs in without the button", async ({ page, baseURL }) => {
  const { backend, device } = await start(page, baseURL!, () => {}, true);
  await page.goto(`/invite#token=${claimToken}`);
  await page.getByLabel("Username", { exact: true }).fill("new.person");
  await button(page, "Create passkey").click();
  await expect(page).toHaveURL(/\/collection$/);
  expect(await device.count()).toBe(1); expect(backend.count("/api/passkeys/login")).toBe(1); expect(backend.count("/api/login")).toBe(0);
});

test("autofill offers passkeys without getting in the way of a password", async ({ page, baseURL }) => {
  await page.addInitScript(() => {
    const get = navigator.credentials.get.bind(navigator.credentials);
    PublicKeyCredential.isConditionalMediationAvailable = async () => true;
    const log: string[] = []; (window as unknown as { ceremonies: string[] }).ceremonies = log;
    navigator.credentials.get = options => {
      const kind = options?.mediation ?? "button";
      log.push(kind);
      // Waiting autofill settles only when someone picks a passkey, or when it is aborted.
      return kind === "conditional" ? new Promise((_, reject) => options!.signal!.addEventListener("abort", () => { log.push("abort"); reject(new DOMException("", "AbortError")); })) : get(options);
    };
  });
  const { backend } = await owner(page, baseURL!, { autofill: true });
  const log = () => page.evaluate(() => (window as unknown as { ceremonies: string[] }).ceremonies);
  await button(page, "Sign out").click();
  await expect(page.getByLabel("Username", { exact: true })).toHaveAttribute("autocomplete", "username webauthn");
  await expect.poll(log).toEqual(["conditional"]);
  await page.getByLabel("Username", { exact: true }).fill("synthetic.owner");
  await page.getByLabel("Password", { exact: true }).fill(accountPassword);
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/collection$/);
  await expect.poll(log).toEqual(["conditional", "abort"]);
  expect(backend.count("/api/passkeys/login")).toBe(0);
  await button(page, "Sign out").click();
  await expect.poll(log).toEqual(["conditional", "abort", "conditional"]);
  await passkeyButton(page).click();
  await expect(page).toHaveURL(/\/collection$/);
  // The button ends waiting autofill before it opens its own dialog.
  expect((await log()).slice(0, 5)).toEqual(["conditional", "abort", "conditional", "abort", "button"]);
});

test("a passkey the server refuses is explained and can be tried again", async ({ page, baseURL }) => {
  const { backend } = await owner(page, baseURL!);
  await button(page, "Sign out").click();
  backend.fail("/api/passkeys/login", { status: 401, code: "authentication_failed" });
  await passkeyButton(page).click();
  await expect(page.getByRole("alert")).toContainText("That passkey was not accepted.");
  await passkeyButton(page).click();
  await expect(page).toHaveURL(/\/collection$/);
});

test("passkeys are added, renamed and removed in place", async ({ page, baseURL }) => {
  const { backend } = await start(page, baseURL!);
  await backend.signIn(page.context()); await page.goto("/settings");
  await expect(page.getByRole("heading", { name: "Security", level: 1 })).toBeVisible();
  await expect(page.getByText("There is no password to remember", { exact: false })).toBeVisible();
  await audit(page, "security-empty");
  await button(page, "Add a passkey").click();
  await expect(row(page, "Passkey")).toContainText("On one device only");
  await expect(row(page, "Passkey")).toContainText("Not used yet");
  await expect(button(page, "Add a passkey")).toBeFocused();
  // The same device already holds one.
  await button(page, "Add a passkey").click();
  await expect(page.getByRole("alert")).toHaveText("This device already has a passkey for this account.");
  expect(backend.passkeys).toHaveLength(1);

  await button(page, "Rename Passkey").click();
  const name = page.getByLabel("Passkey name", { exact: true });
  await expect(name).toBeFocused(); await expect(name).toHaveValue("Passkey");
  await page.keyboard.press("Escape");
  await expect(button(page, "Rename Passkey")).toBeFocused();
  await page.keyboard.press("Enter"); await name.fill("  "); await page.keyboard.press("Enter");
  await expect(name).toHaveAttribute("aria-invalid", "true");
  await name.fill(" Work laptop "); await page.keyboard.press("Enter");
  await expect(row(page, "Work laptop")).toBeVisible();
  await expect(button(page, "Rename Work laptop")).toBeFocused();
  expect(backend.passkeys[0]!.name).toBe("Work laptop");

  await button(page, "Remove Work laptop").click();
  await expect(button(page, "Cancel")).toBeFocused();
  await expect(page.getByRole("region", { name: "Confirm removing Work laptop" })).toContainText("This browser, your apps and your MCP connections stay signed in.");
  await audit(page, "security-remove");
  await page.keyboard.press("Escape");
  await expect(button(page, "Remove Work laptop")).toBeFocused();
  await page.keyboard.press("Enter");
  await button(page, "Confirm remove Work laptop").click();
  await expect(page.getByText("Removed Work laptop.", { exact: true })).toBeVisible();
  await expect(button(page, "Add a passkey")).toBeFocused();
  expect(backend.passkeys).toHaveLength(0);
});

test("an added passkey whose answer was lost is found again, not created twice", async ({ page, baseURL }) => {
  const { backend, device } = await start(page, baseURL!);
  await backend.signIn(page.context()); await page.goto("/settings");
  await expect(button(page, "Add a passkey")).toBeVisible();
  backend.fail("/api/me/passkeys", "lost-after");
  await button(page, "Add a passkey").click();
  await expect(page.getByText("Passkey added.", { exact: false })).toBeVisible();
  expect(backend.passkeys).toHaveLength(1); expect(await device.count()).toBe(1);
  expect(backend.count("/api/me/passkeys")).toBe(1);
});

test("a refused passkey is reported to the password manager, and a removed one too", async ({ page, baseURL }) => {
  await page.addInitScript(() => {
    const log: object[] = []; (window as unknown as { signals: object[] }).signals = log;
    for (const name of ["signalUnknownCredential", "signalAllAcceptedCredentials"]) Object.defineProperty(PublicKeyCredential, name, { value: async (value: object) => { log.push({ name, ...value }); } });
  });
  const { backend } = await start(page, baseURL!), signals = () => page.evaluate(() => (window as unknown as { signals: object[] }).signals);
  const rpId = new URL(baseURL!).hostname;
  await backend.signIn(page.context()); await page.goto("/settings");
  // An answer that settles nothing keeps the passkey for the next try.
  backend.fail("/api/me/passkeys", { status: 429, code: "rate_limited" }, { status: 409, code: "passkey_limit" });
  await button(page, "Add a passkey").click(); await expect(page.getByRole("alert")).toBeVisible();
  expect(await signals()).toEqual([]);
  await button(page, "Add a passkey").click(); await expect(page.getByRole("alert")).toContainText("already has 20 passkeys");
  await expect.poll(signals).toEqual([{ name: "signalUnknownCredential", rpId, credentialId: expect.any(String) }]);
  await button(page, "Add a passkey").click(); await expect(row(page, "Passkey")).toBeVisible();
  await button(page, "Remove Passkey").click(); await button(page, "Confirm remove Passkey").click();
  await expect.poll(async () => (await signals())[1]).toEqual({ name: "signalAllAcceptedCredentials", rpId, userId: backend.account.id, allAcceptedCredentialIds: [] });
});

for (const [answer, first, check] of [["lost", "lost-after", "lost"], ["late", "lost", null], ["unconfirmed", { status: 503, code: "storage_unavailable" }, null]] as const) test(`a passkey whose answer was ${answer} is never reported as unknown`, async ({ page, baseURL }) => {
  await page.addInitScript(() => {
    const log: object[] = []; (window as unknown as { signals: object[] }).signals = log;
    Object.defineProperty(PublicKeyCredential, "signalUnknownCredential", { value: async (value: object) => { log.push(value); } });
  });
  const { backend } = await start(page, baseURL!);
  await backend.signIn(page.context()); await page.goto("/settings");
  // The server may hold the passkey, now or when the first request ends, whatever a check says meanwhile.
  backend.fail("/api/me/passkeys", first, { status: 409, code: "passkey_limit" });
  if (check) backend.fail("/api/me/verify/passkey/options", check);
  await button(page, "Add a passkey").click(); await expect(page.getByRole("alert")).toContainText(answer === "unconfirmed" ? "Storage is unavailable." : "The response was lost.");
  await button(page, "Add a passkey").click(); await expect(page.getByRole("alert")).toContainText("already has 20 passkeys");
  expect(await page.evaluate(() => (window as unknown as { signals: object[] }).signals)).toEqual([]);
});

test("a passkey of an earlier address is explained and is no way in", async ({ page, baseURL }) => {
  const { backend } = await owner(page, baseURL!), first = backend.passkeys[0]!;
  first.usable = false; await page.reload();
  await expect(row(page, "Passkey")).toContainText("It was made for an earlier address of this server and no longer signs you in.");
  await expect(button(page, "Remove password")).toBeDisabled();
  await expect(page.getByText("Add a passkey first, so that you keep a way to sign in.", { exact: true })).toBeVisible();
  backend.password = null; backend.passkeys.push({ ...first, id: "second", name: "Second", usable: true }); await page.reload();
  await expect(button(page, "Remove Second")).toBeDisabled();
  await button(page, "Remove Passkey").click(); await button(page, "Confirm remove Passkey").click();
  await expect(page.getByText("Removed Passkey.", { exact: true })).toBeVisible(); expect(backend.passkeys).toHaveLength(1);
});

test("a late list never brings back what was removed since", async ({ page, baseURL }) => {
  const { backend } = await owner(page, baseURL!), first = backend.passkeys[0]!;
  backend.passkeys.push({ ...first, id: "second", name: "Second" }); await page.reload(); await expect(row(page, "Second")).toBeVisible();
  // Hold the answer that a lost rename asks for, taken before the removal.
  let release!: () => void, held!: () => void; const gate = new Promise<void>(resolve => { release = resolve; }), taken = new Promise<void>(resolve => { held = resolve; });
  const stale = { account_id: backend.account.id, password: true, verified_until: null,
    passkeys: backend.passkeys.map(({ id, name, created_at, last_used_at, synced, usable }) => ({ id, name, created_at, last_used_at, synced, usable })) };
  await page.route("**/api/me/security", async route => { held(); await gate; await route.fulfill({ json: { data: stale } }); }, { times: 1 });
  backend.fail(`/api/me/passkeys/${first.id}/rename`, "lost-after");
  await button(page, "Rename Passkey").click(); await page.getByLabel("Passkey name", { exact: true }).fill("Laptop"); await page.keyboard.press("Enter");
  await taken;
  await button(page, "Remove Second").click(); await button(page, "Confirm remove Second").click();
  await expect(page.getByText("Removed Second.", { exact: true })).toBeVisible();
  release();
  await expect(page.getByText("Renamed to Laptop.", { exact: true })).toBeVisible(); await expect(row(page, "Second")).toHaveCount(0);
});

test("a removal or new name whose answer was lost is settled by the list", async ({ page, baseURL }) => {
  const { backend } = await owner(page, baseURL!), first = backend.passkeys[0]!;
  const remove = async (name: string) => { await button(page, `Remove ${name}`).click(); await button(page, `Confirm remove ${name}`).click(); };
  backend.passkeys.push({ ...first, id: "second", name: "Second" }, { ...first, id: "third", name: "Third" }); await page.reload();
  backend.fail("/api/me/passkeys/second/remove", "lost", "lost-after");
  await remove("Second");
  await expect(page.getByRole("alert")).toContainText("The response was lost."); await expect(row(page, "Second")).toBeVisible();
  await button(page, "Confirm remove Second").click();
  await expect(page.getByText("Removed Second.", { exact: true })).toBeVisible(); await expect(row(page, "Second")).toHaveCount(0);
  // Another tab already removed this one, so the server answers 404.
  backend.passkeys = backend.passkeys.filter(passkey => passkey.id !== "third");
  await remove("Third");
  await expect(page.getByText("Removed Third.", { exact: true })).toBeVisible(); await expect(row(page, "Third")).toHaveCount(0);
  await expect(page.getByRole("alert")).toHaveCount(0);
  backend.fail(`/api/me/passkeys/${first.id}/rename`, "lost-after");
  await button(page, "Rename Passkey").click(); await page.getByLabel("Passkey name", { exact: true }).fill("Laptop"); await page.keyboard.press("Enter");
  await expect(page.getByText("Renamed to Laptop.", { exact: true })).toBeVisible();
});

test("two open prompts finish on their own, and nothing removed comes back", async ({ page, baseURL }) => {
  const { backend } = await owner(page, baseURL!, { verified: false }), first = backend.passkeys[0]!;
  backend.passkeys.push({ ...first, id: "second", name: "Second" }); await page.reload();
  for (const name of ["Passkey", "Second"]) { await button(page, `Remove ${name}`).click(); await button(page, `Confirm remove ${name}`).click(); }
  await expect(proof(page)).toHaveCount(2);
  for (const name of ["Passkey", "Second"]) {
    const password = row(page, name).getByLabel("Your password", { exact: true });
    // Password managers need the account's name beside a lone password field.
    await expect(row(page, name).locator('form input[autocomplete="username"]')).toHaveValue("synthetic.owner");
    await password.fill(accountPassword); await password.press("Enter");
    await expect(page.getByText(`Removed ${name}.`, { exact: true })).toBeVisible();
  }
  await expect(page.getByRole("listitem", { name: /^Passkey / })).toHaveCount(0); expect(backend.passkeys).toHaveLength(0);
});

test("focus stays with an action that goes on after its prompt", async ({ page, baseURL }) => {
  await owner(page, baseURL!, { verified: false });
  let release = () => {}; const held = new Promise<void>(resolve => { release = resolve; });
  await page.route("**/api/me/passkeys/*/remove", async route => { await held; await route.fallback(); });
  await button(page, "Remove Passkey").click(); await button(page, "Confirm remove Passkey").click();
  await page.getByLabel("Your password", { exact: true }).fill(accountPassword); await page.keyboard.press("Enter");
  await expect(button(page, "Removing…")).toBeFocused();
  release(); await expect(button(page, "Add a passkey")).toBeFocused();
});

test("a wrong current password marks its field, and an ended session leads to sign-in", async ({ page, baseURL }) => {
  const { backend } = await owner(page, baseURL!), current = page.getByLabel("Current password", { exact: true });
  await expect(page.getByText("Replacing your password signs out every browser, app and MCP connection.", { exact: false })).toBeVisible();
  const replace = async () => {
    await current.fill("not the password");
    for (const label of ["New password", "Confirm new password"]) await page.getByLabel(label, { exact: true }).fill("another synthetic password");
    await button(page, "Replace password and sign out").click();
  };
  // An open removal panel makes way, so the error lands beside this form.
  await button(page, "Remove password").click(); await replace();
  await expect(page.getByRole("region", { name: "Confirm removing your password" })).toHaveCount(0);
  await expect(page.getByRole("alert")).toContainText("That password is not correct."); await expect(page.getByRole("alert")).toBeFocused();
  await expect(current).toHaveAttribute("aria-invalid", "true"); await expect(current).toHaveValue("");
  expect(backend.password).toBe(accountPassword);
  backend.session = false; await replace();
  await expect(page).toHaveURL(/\/login$/);
  await expect(page.getByText("Your session is no longer available. Sign in again.", { exact: true })).toBeVisible();
});

test("Connection can load the sign-in methods again", async ({ page, baseURL }) => {
  const { backend } = await start(page, baseURL!);
  await backend.signIn(page.context()); backend.fail("/api/me/security", "lost");
  await page.goto("/connection");
  await expect(page.getByRole("alert")).toContainText("The response was lost."); await expect(button(page, "Create sign-in code")).toHaveCount(0);
  await button(page, "Try again").click();
  await expect(button(page, "Create sign-in code")).toBeVisible(); await expect(page.getByRole("alert")).toHaveCount(0);
});

test("the last way to sign in cannot be removed, and the page says why", async ({ page, baseURL }) => {
  const { backend } = await owner(page, baseURL!, { password: false });
  await expect(button(page, "Remove Passkey")).toBeDisabled();
  await expect(button(page, "Remove Passkey")).toHaveAccessibleDescription("This is your only way to sign in. Set a password or add another passkey before you remove it.");
  await expect(page.getByLabel("Current password", { exact: true })).toHaveCount(0);
  await audit(page, "security-only-passkey");
  await page.getByLabel("New password", { exact: true }).fill(accountPassword);
  await page.getByLabel("Confirm new password", { exact: true }).fill(accountPassword);
  await button(page, "Set password").click();
  await expect(page.getByText("Password set. You can now sign in with it or with a passkey.", { exact: true })).toBeVisible();
  await expect(button(page, "Remove Passkey")).toBeEnabled();
  expect(backend.password).toBe(accountPassword);
  await button(page, "Remove Passkey").click(); await button(page, "Confirm remove Passkey").click();
  await expect(button(page, "Remove password")).toBeDisabled();
  await expect(button(page, "Remove password")).toHaveAccessibleDescription("Add a passkey first, so that you keep a way to sign in.");
});

test("removing the password says what ends and leads to the sign-in page", async ({ page, baseURL }) => {
  const { backend } = await owner(page, baseURL!);
  await button(page, "Remove password").click();
  await expect(button(page, "Cancel")).toBeFocused();
  await expect(page.getByRole("region", { name: "Confirm removing your password" })).toContainText("This signs out every browser, app and MCP connection, including this browser.");
  await page.keyboard.press("Escape");
  await expect(button(page, "Remove password")).toBeFocused();
  await page.keyboard.press("Enter"); await button(page, "Confirm remove password").click();
  await expect(page).toHaveURL(/\/login$/);
  await expect(page.getByText("Password removed. Sign in with your passkey.", { exact: true })).toBeVisible();
  expect(backend.password).toBeNull();
  await passkeyButton(page).click();
  await expect(page).toHaveURL(/\/collection$/);
});

test("an old sign-in is confirmed in place, then the action goes on by itself", async ({ page, baseURL }) => {
  const { backend } = await owner(page, baseURL!, { verified: false });
  await button(page, "Remove Passkey").click(); await button(page, "Confirm remove Passkey").click();
  const password = page.getByLabel("Your password", { exact: true });
  await expect(password).toBeFocused();
  await audit(page, "security-proof");
  await password.fill("not the password"); await page.keyboard.press("Enter");
  await expect(password).toHaveAttribute("aria-invalid", "true");
  await expect(proof(page)).toContainText("That password is not correct.");
  await expect(page).toHaveURL(/\/settings$/); // A wrong proof does not end the session.
  await page.keyboard.press("Escape");
  await expect(button(page, "Remove Passkey")).toBeFocused();
  expect(backend.passkeys).toHaveLength(1); expect(backend.count(`/api/me/passkeys/${backend.passkeys[0]!.id}/remove`)).toBe(0);
  await page.keyboard.press("Enter"); await button(page, "Confirm remove Passkey").click();
  backend.fail("/api/me/verify/passkey", { status: 403, code: "proof_rejected" });
  await button(page, "Use a passkey").click();
  await expect(proof(page).getByRole("alert")).toContainText("That passkey was not accepted.");
  await password.fill(accountPassword); await page.keyboard.press("Enter");
  await expect(page.getByText("Removed Passkey.", { exact: true })).toBeVisible();
  expect(backend.passkeys).toHaveLength(0);
});

test("the server can ask for proof although this page thought it was recent", async ({ page, baseURL }) => {
  const { backend } = await owner(page, baseURL!, { password: false });
  await expect(button(page, "Rename Passkey")).toBeVisible();
  backend.verifiedUntil = 0;
  await page.getByLabel("New password", { exact: true }).fill(accountPassword);
  await page.getByLabel("Confirm new password", { exact: true }).fill(accountPassword);
  await button(page, "Set password").click();
  await expect(proof(page)).toBeVisible();
  await expect(page.getByLabel("Your password", { exact: true })).toHaveCount(0);
  await expect(button(page, "Use a passkey")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByText("Password set.", { exact: false })).toBeVisible();
});

test("a session that ended during verification leads to sign-in", async ({ page, baseURL }) => {
  const { backend } = await owner(page, baseURL!, { verified: false });
  await button(page, "Add a passkey").click();
  await page.getByLabel("Your password", { exact: true }).fill(accountPassword);
  backend.session = false;
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/login$/);
  await expect(page.getByText("Your session is no longer available. Sign in again.", { exact: true })).toBeVisible();
});

test("another tab's account is never changed from this page", async ({ page, baseURL }) => {
  const { backend } = await owner(page, baseURL!), mine = backend.account;
  const cases: { path: string; refused: string; prepare?: () => void; act: () => Promise<void> }[] = [
    { path: "/settings", refused: "/api/me/password/remove", act: async () => { await button(page, "Remove password").click(); await button(page, "Confirm remove password").click(); } },
    { path: "/settings", refused: "/api/me/sign-out-everywhere", act: async () => { await button(page, "Sign out everywhere").click(); await button(page, "Confirm sign out everywhere").click(); } },
    { path: "/settings", refused: "/api/password", act: async () => {
      await page.getByLabel("Current password", { exact: true }).fill(accountPassword);
      for (const label of ["New password", "Confirm new password"]) await page.getByLabel(label, { exact: true }).fill("Synthetic replacement 2026");
      await button(page, "Replace password and sign out").click();
    } },
    { path: "/settings", refused: "/api/me/passkeys/options", act: () => button(page, "Add a passkey").click() },
    { path: "/connection", refused: "/api/me/app-code", act: () => button(page, "Create sign-in code").click() },
    { path: "/settings", refused: "/api/me/verify", prepare: () => { backend.verifiedUntil = 0; }, act: async () => {
      await button(page, "Add a passkey").click(); await page.getByLabel("Your password", { exact: true }).fill(accountPassword); await page.keyboard.press("Enter");
    } },
  ];
  for (const { path, refused, prepare, act } of cases) {
    backend.account = mine; backend.refused = []; prepare?.();
    await page.goto(path); await expect(button(page, path === "/settings" ? "Sign out everywhere" : "Create sign-in code")).toBeVisible();
    backend.account = { ...mine, id: "other-account", username: "someone.else" };
    await act();
    // As on every account page, a replaced session leads to sign-in.
    await expect(page).toHaveURL(/\/login$/);
    await expect(page.getByText("Your session is no longer available. Sign in again.", { exact: true })).toBeVisible();
    expect(backend.refused).toContain(refused);
    expect(backend.session).toBe(true); expect(backend.password).toBe(accountPassword); expect(backend.passkeys).toHaveLength(1); expect(backend.codes).toBe(0);
  }
});

test("signing out everywhere names what ends and keeps every way to sign in", async ({ page, baseURL }) => {
  const { backend } = await owner(page, baseURL!);
  const path = "/api/me/sign-out-everywhere", confirmation = page.getByRole("region", { name: "Confirm signing out everywhere" });
  for (const [index, width] of [1280, 390].entries()) {
    await page.setViewportSize({ width, height: 900 });
    await page.goto("/settings");
    await expect(page.locator('main [data-slot="card"]')).toHaveCount(3);
    const trigger = button(page, "Sign out everywhere");
    await trigger.focus(); await page.keyboard.press("Enter");
    await expect(button(page, "Cancel")).toBeFocused();
    await expect(confirmation).toContainText("This signs out every browser, including this one, and every app and MCP connection.");
    await expect(confirmation).toContainText("Your ways to sign in stay the same.");
    await audit(page, `security-signout-${width}`);
    await page.keyboard.press("Escape");
    await expect(trigger).toBeFocused();
    // The server asks for proof although the page thought it was recent.
    backend.verifiedUntil = 0;
    await page.keyboard.press("Enter"); await button(page, "Confirm sign out everywhere").click();
    const password = page.getByLabel("Your password", { exact: true });
    await expect(password).toBeFocused(); expect(backend.session).toBe(true);
    await password.fill(accountPassword); await page.keyboard.press("Enter");
    await expect(page).toHaveURL(/\/login$/);
    await expect(page.getByText("Signed out everywhere. Your ways to sign in have not changed.", { exact: true })).toBeVisible();
    expect(backend.session).toBe(false); expect(backend.password).toBe(accountPassword); expect(backend.passkeys).toHaveLength(1);
    expect(backend.count(path)).toBe(2 * (index + 1)); // Refused once for proof, then done.
    await passkeyButton(page).click();
    await expect(page).toHaveURL(/\/collection$/);
  }
});

test("a sign-in code is shown once, expires and never outlives the page", async ({ page, baseURL }) => {
  const { backend } = await owner(page, baseURL!, { password: false, verified: false, path: "/connection" });
  await expect(page.getByText("Your account has no password. Create a code and type it into the password field of the app.", { exact: true })).toBeVisible();
  await button(page, "Create sign-in code").click();
  await expect(button(page, "Use a passkey")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(button(page, "Create sign-in code")).toBeFocused();
  await page.keyboard.press("Enter"); await button(page, "Use a passkey").click();
  const code = page.getByLabel("Sign-in code", { exact: true });
  await expect(code).toBeFocused(); await expect(code).toHaveValue("7K3QM-9TZXA-4H2PC-00001");
  await expect(page.getByText("Works once, until", { exact: false })).toContainText("Type it into the password field of the app.");
  await audit(page, "sign-in-code");
  await page.getByRole("link", { name: "Security", exact: true }).click();
  await page.getByRole("link", { name: "Connection", exact: true }).click();
  await expect(button(page, "Create sign-in code")).toBeVisible(); await expect(code).toHaveCount(0);
  // On a device whose clock runs an hour ahead, a code still lasts its ten minutes.
  backend.codeLifetime = -3_000_000; await page.clock.install();
  await button(page, "Create sign-in code").click();
  await expect(code).toHaveValue("7K3QM-9TZXA-4H2PC-00002");
  await page.clock.fastForward("09:30"); await expect(code).toBeVisible();
  await page.clock.fastForward("00:30");
  await expect(page.getByText("The code has expired.", { exact: false })).toBeVisible();
  await expect(code).toHaveCount(0);
  // A computer that slept through the ten minutes hides the code as soon as the person is back.
  backend.verifiedUntil = Date.now() + 3_600_000; await page.reload();
  await button(page, "Create sign-in code").click(); await expect(code).toHaveValue("7K3QM-9TZXA-4H2PC-00003");
  await page.evaluate(() => { const now = Date.now; Date.now = () => now() + 11 * 60_000; dispatchEvent(new Event("focus")); });
  await expect(code).toHaveCount(0);
  // A code whose answer took ten minutes to arrive never appears, so the focus stays on the button.
  await page.reload(); await expect(button(page, "Create sign-in code")).toBeVisible();
  await page.evaluate(() => { const now = Date.now, send = window.fetch; window.fetch = async (...request) => { const answer = await send(...request); if (String(request[0]).endsWith("/app-code")) Date.now = () => now() + 11 * 60_000; return answer; }; });
  await button(page, "Create sign-in code").click();
  await expect(page.getByText("The code has expired.", { exact: false })).toBeVisible(); await expect(code).toHaveCount(0);
  await expect(button(page, "Create sign-in code")).toBeFocused();
  backend.password = accountPassword; await page.reload();
  await expect(page.getByText("To avoid typing your password in an app, use a one-time code instead.", { exact: true })).toBeVisible();
});

test("a client can be connected by signing in with a passkey", async ({ page, baseURL }) => {
  await owner(page, baseURL!, { password: false });
  await button(page, "Sign out").click();
  await expect(page).toHaveURL(/\/login$/);
  await page.goto(`/oauth/consent#request=${consentRequest}`);
  await expect(page.getByText("Continue connecting", { exact: false })).toContainText("Synthetic client");
  await page.screenshot({ path: "/out/browser-artifacts/consent-sign-in-passkey.png" });
  await passkeyButton(page).click();
  await expect(page.getByRole("heading", { name: "Connect a client", level: 1 })).toBeFocused();
  await expect(button(page, "Allow")).toBeVisible();
});

test("a server without passkeys shows no trace of them", async ({ page, baseURL }) => {
  const { backend } = await start(page, baseURL!, state => { state.available = false; state.setupRequired = true; });
  for (const path of ["/setup", "/invite", "/reset", "/login"]) {
    await page.goto(path === "/login" ? path : `${path}#token=${claimToken}`);
    await expect(page.getByLabel(path === "/login" ? "Password" : "New password", { exact: true })).toBeVisible();
    await expect(page.locator("main")).not.toContainText(/passkey/i); await expect(page.getByRole("radio")).toHaveCount(0);
  }
  await expect(page.getByLabel("Username", { exact: true })).toHaveAttribute("autocomplete", "username");
  await backend.signIn(page.context());
  for (const path of ["/connection", "/settings"]) {
    await page.goto(path); await expect(page.locator("main h1")).toBeVisible();
    await expect(button(page, path === "/connection" ? "Create sign-in code" : "Sign out everywhere")).toBeVisible();
    await expect(page.locator("main")).not.toContainText(/passkey/i);
  }
  await expect(page.getByLabel("Current password", { exact: true })).toBeVisible();
  expect(backend.calls.filter(call => /passkey/.test(call.path))).toEqual([]);
  // What needs no passkey still works, after checking the password when that was long ago.
  backend.verifiedUntil = 0; await page.goto("/connection"); await button(page, "Create sign-in code").click();
  await page.getByLabel("Your password", { exact: true }).fill(accountPassword); await page.keyboard.press("Enter");
  await expect(page.getByLabel("Sign-in code", { exact: true })).toBeVisible();
  await page.goto("/settings"); await button(page, "Sign out everywhere").click(); await button(page, "Confirm sign out everywhere").click();
  await expect(page).toHaveURL(/\/login$/); expect(backend.session).toBe(false);
});

test("a browser without passkeys keeps the password forms and explains the rest", async ({ page, baseURL }) => {
  const { backend } = await owner(page, baseURL!, { password: false, verified: false });
  await page.addInitScript(() => { Reflect.deleteProperty(window, "PublicKeyCredential"); });
  await page.reload();
  await expect(page.getByText("This browser cannot create passkeys.", { exact: false })).toBeVisible();
  await expect(button(page, "Add a passkey")).toHaveCount(0);
  await page.getByLabel("New password", { exact: true }).fill(accountPassword);
  await page.getByLabel("Confirm new password", { exact: true }).fill(accountPassword);
  await button(page, "Set password").click();
  await expect(proof(page)).toContainText("This browser cannot use passkeys.");
  await expect(button(page, "Cancel")).toBeFocused();
  backend.session = false; await page.goto(`/invite#token=${claimToken}`);
  await expect(page.getByLabel("New password", { exact: true })).toBeVisible();
  await expect(page.locator("main")).not.toContainText(/passkey/i);
});

test("narrow screens and large text keep every control reachable", async ({ page, baseURL }) => {
  const { backend } = await owner(page, baseURL!);
  for (const width of [390, 320]) {
    await page.setViewportSize({ width, height: 844 });
    backend.verifiedUntil = 0;
    await page.goto("/settings"); await expect(row(page, "Passkey")).toBeVisible();
    await page.evaluate(() => { document.documentElement.style.fontSize = "200%"; });
    await button(page, "Rename Passkey").focus(); await page.keyboard.press("Enter");
    await expect(page.getByLabel("Passkey name", { exact: true })).toBeFocused();
    await audit(page, `narrow-rename-${width}`);
    await page.keyboard.press("Escape"); await expect(button(page, "Rename Passkey")).toBeFocused();
    await page.keyboard.press("Tab"); await expect(button(page, "Remove Passkey")).toBeFocused();
    await page.keyboard.press("Enter"); await button(page, "Confirm remove Passkey").click();
    await expect(page.getByLabel("Your password", { exact: true })).toBeFocused();
    await audit(page, `narrow-proof-${width}`);
    for (const box of await page.locator("main button").evaluateAll(items => items.map(item => item.getBoundingClientRect()).map(rect => ({ width: rect.width, height: rect.height })))) {
      expect(box.width).toBeGreaterThanOrEqual(44); expect(box.height).toBeGreaterThanOrEqual(44);
    }
    await page.goto("/connection"); await expect(button(page, "Create sign-in code")).toBeVisible();
    await page.evaluate(() => { document.documentElement.style.fontSize = "200%"; });
    await audit(page, `narrow-connection-${width}`);
    await page.evaluate(() => { document.documentElement.style.removeProperty("font-size"); });
    await button(page, "Create sign-in code").click();
    await page.getByLabel("Your password", { exact: true }).fill(accountPassword); await page.keyboard.press("Enter");
    // The widest of 20,000 random codes: the whole code stays readable.
    const code = page.getByLabel("Sign-in code", { exact: true });
    await code.evaluate((input: HTMLInputElement) => { input.value = "WAB4X-E77HW-XMWBW-8MNCN"; });
    expect(await code.evaluate(input => input.scrollWidth <= input.clientWidth)).toBe(true);
    // At phone width Copy sits beside its field like the rows above; narrower screens give the code the whole line.
    const field = (await code.boundingBox())!, copy = (await button(page, "Copy Sign-in code").boundingBox())!;
    if (width === 390) expect(copy.y).toBeCloseTo(field.y, 0);
    await openAccountMenu(page); await button(page, "Sign out").click();
    await page.goto(`/invite#token=${claimToken}`); await expect(button(page, "Create passkey")).toBeVisible();
    await page.evaluate(() => { document.documentElement.style.fontSize = "200%"; });
    await audit(page, `narrow-invite-${width}`);
    await page.goto("/login"); await page.evaluate(() => { document.documentElement.style.fontSize = "200%"; });
    await passkeyButton(page).click(); await expect(page).toHaveURL(/\/collection$/);
  }
});
