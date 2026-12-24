// SPDX-License-Identifier: MIT
// Focused counterpart to server/web/tests/browser/accounts.spec.ts. That single
// existing test uses page.route()/route.fetch()/route.fulfill() to hold /api/me;
// running it unmodified would violate this job's no-interception contract.
// Keep its exact accessible selectors; exercise only the real production API.
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';

export async function flows({ origin, setupSecret, report, browserRoot, signal }) {
  const require = createRequire(browserRoot + '/package.json');
  const { chromium, expect: baseExpect } = require('@playwright/test');
  const expect = baseExpect.configure({ timeout: 8000 });
  const password = 'Synthetic disposable browser password 2026';
  const adminName = 'browser.admin', memberName = 'browser.member';
  const fixedPaths = new Set(['/api/status', '/api/setup', '/api/me', '/api/login', '/api/logout',
    '/api/me/storage', '/api/me/backups', '/api/admin/accounts', '/api/admin/invitations', '/api/admin/backup-storage',
    '/api/invitations/claim', '/api/me/browse/catalog', '/api/me/browse/page']);
  const contexts = [];
  let browser, external = 0, fragmentAtAPI = 0, pageErrors = 0, invitation, memberIdentity;
  report.accounts_spec = 'Focused replacement: existing single accounts test intercepts /api/me; source left unmodified.';
  report.scope = 'Fresh empty collection backup history and browse reads; no backup creation, restore, populated-card or native sync claim.';
  report.cloudflare_ui_limits = 'Worker setup uses SETUP_SECRET. Recovery points remain local to the Durable Object; external backup destinations are unavailable. No credentials or outbound storage integration are exercised.';

  const role = (page, type, name) => page.getByRole(type, { name, exact: true });
  const label = (page, name) => page.getByLabel(name, { exact: true });
  async function step(name, action) {
    report.phase = name;
    try { await action(); report.checks.push({ name, passed: true }); report.counts.passed++; }
    catch (error) { report.checks.push({ name, passed: false }); report.counts.failed++; throw error; }
    finally { report.counts.completed++; }
  }
  function waiting(page, method, path) {
    return page.waitForResponse(response => new URL(response.url()).pathname === path
      && response.request().method() === method, { timeout: 15_000 });
  }
  async function data(response, expectedStatus) {
    assert.match(response.headers()['content-type'] ?? '', /^application\/json(?:;|$)/);
    assert.equal(response.headers()['cache-control'], 'no-store');
    const body = await response.json();
    if (expectedStatus === undefined ? !response.ok() : response.status() !== expectedStatus) {
      // Only fixed public error codes may reach the report, never a body/message.
      const code = body?.error?.code;
      if (['authentication_failed', 'permission_denied', 'stale_authority', 'rate_limited',
        'storage_unavailable', 'provision_unavailable', 'capability_invalid', 'origin_rejected',
        'validation_failed', 'internal_error', 'route_not_found', 'admission_closed'].includes(code)) {
        report.last_error_code = code;
      }
    }
    if (expectedStatus !== undefined) assert.equal(response.status(), expectedStatus);
    else assert(response.ok());
    if (!response.ok()) return body;
    assert(body && Object.hasOwn(body, 'data'));
    return body.data;
  }
  async function answer(page, method, path, action, status) {
    const [response] = await Promise.all([waiting(page, method, path), action()]);
    return data(response, status);
  }
  async function context() {
    const ctx = await browser.newContext({ baseURL: origin, ignoreHTTPSErrors: true,
      viewport: { width: 1280, height: 900 } });
    contexts.push(ctx);
    ctx.on('page', page => {
      page.setDefaultTimeout(15_000);
      page.setDefaultNavigationTimeout(15_000);
      page.on('pageerror', () => { pageErrors++; });
      page.on('request', request => {
        const url = new URL(request.url());
        if (url.protocol === 'https:' || url.protocol === 'http:') {
          if (url.origin !== origin) external++;
          if (url.pathname.startsWith('/api/') && new URL(page.url()).hash) fragmentAtAPI++;
        }
      });
      page.on('response', response => {
        const url = new URL(response.url());
        if (url.origin !== origin) return;
        const path = fixedPaths.has(url.pathname) ? url.pathname
          : /^\/api\/admin\/accounts\/[^/]+\/disable$/.test(url.pathname) ? '/api/admin/accounts/:account/disable' : null;
        if (path && report.api.length < 256) report.api.push({ method: response.request().method(), path, status: response.status() });
      });
    });
    return ctx;
  }
  async function passwords(page) {
    await label(page, 'New password').fill(password);
    await label(page, 'Confirm new password').fill(password);
  }
  async function cookie(page, present) {
    const cookies = (await page.context().cookies(origin)).filter(item => item.name === '__Host-meguri-session');
    assert.equal(cookies.length, present ? 1 : 0);
    if (present) {
      assert(cookies[0].secure && cookies[0].httpOnly);
      assert.equal(cookies[0].path, '/'); assert.equal(cookies[0].sameSite, 'Strict');
    }
  }
  async function signIn(page, username) {
    await page.goto('/login');
    await expect(role(page, 'heading', 'Sign in')).toBeVisible();
    await label(page, 'Username').fill(username); await label(page, 'Password').fill(password);
    const [identity, storage, history] = await Promise.all([
      waiting(page, 'GET', '/api/me'), waiting(page, 'GET', '/api/me/storage'), waiting(page, 'GET', '/api/me/backups'),
      answer(page, 'POST', '/api/login', () => role(page, 'button', 'Sign in').click()),
    ]);
    const me = await data(identity), usage = await data(storage), backups = await data(history);
    assert.equal(me.username, username); assert.equal(typeof me.id, 'string'); assert(me.id.length > 0);
    assert.equal(backups.account_id, me.id); assert.deepEqual(backups.backups, []);
    assert(usage && Number.isSafeInteger(usage.collection_bytes) && usage.collection_bytes > 0);
    assert.equal(usage.media_bytes, 0); assert.equal(usage.total_bytes, usage.collection_bytes);
    await expect(page).toHaveURL(origin + '/collection');
    await expect(role(page, 'heading', 'Collection')).toBeVisible();
    await expect(role(page, 'heading', 'Storage on server')).toBeVisible();
    await expect(page.locator('.collection-storage')).toBeVisible();
    await expect(page.getByRole('alert')).toHaveCount(0);
    await cookie(page, true);
    return me;
  }
  async function signOut(page) {
    await answer(page, 'POST', '/api/logout', () => role(page, 'button', 'Sign out').click());
    await expect(role(page, 'heading', 'Sign in')).toBeVisible();
    await cookie(page, false);
    await answer(page, 'GET', '/api/me', () => page.goto('/collection'), 401);
    await expect(page).toHaveURL(origin + '/login');
  }
  function cancelBrowser() {
    if (browser) void browser.close().catch(() => {});
  }

  try {
    signal.throwIfAborted();
    signal.addEventListener('abort', cancelBrowser, { once: true });
    assert(chromium.executablePath().startsWith('/browsers/'));
    browser = await chromium.launch({ headless: true, timeout: 30_000 });
    if (signal.aborted) { await browser.close(); signal.throwIfAborted(); }
    report.chromium = browser.version();
    const admin = await (await context()).newPage();
    let member;
    await step('setup', async () => {
      const status = await answer(admin, 'GET', '/api/status', () => admin.goto('/setup#token=' + setupSecret));
      // The runner's origin is an IP address, where passkeys do not exist.
      assert.deepEqual(status, { setup_required: true, deployment: 'cloudflare', passkeys: false });
      await expect(role(admin, 'heading', 'Set up Meguri')).toBeVisible();
      await expect(label(admin, 'One-time setup code')).toHaveAttribute('autocomplete', 'off');
      await expect(admin.getByText('Enter the SETUP_SECRET you saved when deploying this Worker to Cloudflare.', { exact: true })).toBeVisible();
      assert.equal(new URL(admin.url()).hash, '');
      await label(admin, 'Username').fill(adminName); await passwords(admin);
      await answer(admin, 'POST', '/api/setup', () => role(admin, 'button', 'Set up Meguri').click());
      await expect(role(admin, 'heading', 'Sign in')).toBeVisible();
    });
    await step('admin-login', async () => { assert.equal((await signIn(admin, adminName)).role, 'admin'); });
    await step('backup-storage-cloudflare', async () => {
      const result = await answer(admin, 'GET', '/api/admin/backup-storage', () => admin.goto('/backup-storage'), 200);
      assert(Number.isSafeInteger(result.remaining_local_points) && result.remaining_local_points >= 0);
      assert.deepEqual(result, { deployment: 'cloudflare', previous_storage: 'disk', current_storage: 'disk',
        destination: null, remaining_local_points: result.remaining_local_points, remote_points: 0 });
      await expect(role(admin, 'heading', 'Backup storage')).toBeVisible();
      await expect(admin.getByText('Recovery points are stored locally in this Cloudflare Worker’s Durable Object.', { exact: true })).toBeVisible();
      await expect(admin.getByText(result.remaining_local_points + ' local recovery points.', { exact: true })).toBeVisible();
      await expect(admin.getByText('An external backup destination is unavailable for this Cloudflare deployment.', { exact: true })).toBeVisible();
      await expect(admin.getByRole('alert')).toHaveCount(0);
      await expect(role(admin, 'button', 'Save permanent destination')).toHaveCount(0);
      for (const name of ['HTTPS endpoint', 'Bucket', 'Signing region', 'Access key ID', 'Secret access key']) {
        await expect(label(admin, name)).toHaveCount(0);
      }
    });
    await step('admin-invitation', async () => {
      const accounts = await answer(admin, 'GET', '/api/admin/accounts', () => role(admin, 'link', 'Accounts').click());
      assert.equal(accounts.accounts.length, 1); assert.equal(accounts.accounts[0].username, adminName);
      await expect(role(admin, 'listitem', 'Account ' + adminName)).toBeVisible();
      await answer(admin, 'POST', '/api/admin/invitations', () => role(admin, 'button', 'Create invitation').click());
      invitation = await label(admin, 'One-time link').inputValue();
      const url = new URL(invitation);
      assert.equal(url.origin, origin); assert.equal(url.pathname, '/invite');
      assert.equal(url.search, ''); assert.match(url.hash, /^#token=[A-Za-z0-9_-]{43}$/);
    });
    await step('member-claim-and-login', async () => {
      member = await (await context()).newPage();
      await member.goto(invitation); invitation = undefined;
      await expect(role(member, 'heading', 'Create your account')).toBeVisible();
      assert.equal(new URL(member.url()).hash, '');
      await label(member, 'Username').fill(memberName); await passwords(member);
      await answer(member, 'POST', '/api/invitations/claim', () => role(member, 'button', 'Create your account').click());
      await expect(role(member, 'heading', 'Sign in')).toBeVisible();
      memberIdentity = await signIn(member, memberName); assert.equal(memberIdentity.role, 'member');
      await expect(role(member, 'link', 'Accounts')).toHaveCount(0);
      await expect(role(member, 'link', 'Backup storage')).toHaveCount(0);
    });
    await step('backup-history-read', async () => {
      await expect(role(member, 'heading', 'Backup history')).toBeVisible();
      await expect(member.getByText('No backups yet. Backups are created automatically each day while the server is running.', { exact: true })).toBeVisible();
      const history = await answer(member, 'GET', '/api/me/backups', () => role(member, 'button', 'Refresh history').click());
      assert.equal(history.account_id, memberIdentity.id); assert.deepEqual(history.backups, []);
      await expect(member.getByRole('status').filter({ hasText: /^0 backups available\.$/ })).toBeVisible();
      await expect(member.getByRole('button', { name: /^Restore/ })).toHaveCount(0);
      await expect(member.getByRole('alert')).toHaveCount(0);
    });
    await step('browser-collection-read', async () => {
      const [catalogResponse, pageResponse] = await Promise.all([
        waiting(member, 'POST', '/api/me/browse/catalog'), waiting(member, 'POST', '/api/me/browse/page'),
        role(member, 'link', 'Browse').click(),
      ]);
      const catalog = await data(catalogResponse), cards = await data(pageResponse);
      assert.equal(catalog.account_id, memberIdentity.id); assert(Array.isArray(catalog.decks) && Array.isArray(catalog.note_types));
      assert.equal(cards.account_id, memberIdentity.id); assert.deepEqual(cards.cards, []); assert.equal(cards.next_cursor, null);
      await expect(role(member, 'heading', 'Browse')).toBeVisible();
      await expect(role(member, 'list', 'Cards').getByRole('listitem')).toHaveCount(0);
      await expect(member.getByText('No cards match these filters.', { exact: true })).toBeVisible();
      await label(member, 'Search note fields').fill('synthetic-disposable-query');
      const [searchResponse] = await Promise.all([
        waiting(member, 'POST', '/api/me/browse/page'), role(member, 'button', 'Search').click(),
      ]);
      assert.equal(searchResponse.request().postDataJSON().query, 'synthetic-disposable-query');
      const searched = await data(searchResponse);
      assert.equal(searched.account_id, memberIdentity.id); assert.deepEqual(searched.cards, []);
      await expect(member.getByRole('status').filter({ hasText: /^0 cards shown\.$/ })).toBeVisible();
      await expect(member.getByRole('alert')).toHaveCount(0);
    });
    await step('logout-and-admin-member-action', async () => {
      await signOut(member);
      const accounts = await answer(admin, 'GET', '/api/admin/accounts', () => admin.reload());
      assert.equal(accounts.accounts.length, 2);
      assert(accounts.accounts.some(item => item.id === memberIdentity.id && item.username === memberName && item.enabled && item.role === 'member'));
      const row = role(admin, 'listitem', 'Account ' + memberName);
      await expect(row).toBeVisible();
      await role(row, 'button', 'Actions for ' + memberName).click();
      await role(row, 'button', 'Disable ' + memberName).click();
      await answer(admin, 'POST', '/api/admin/accounts/' + encodeURIComponent(memberIdentity.id) + '/disable',
        () => role(row, 'button', 'Confirm disable ' + memberName).click());
      await expect(row.getByText('Member · Disabled · Ready', { exact: true })).toBeVisible();
      const persisted = await answer(admin, 'GET', '/api/admin/accounts', () => admin.reload());
      assert.equal(persisted.accounts.find(item => item.id === memberIdentity.id)?.enabled, false);
      // Real Worker response through the production Accounts confirmation.
      // A null reset result leaves this confirmation open and reports an error.
      const disabledRow = role(admin, 'listitem', 'Account ' + memberName);
      await role(disabledRow, 'button', 'Actions for ' + memberName).click();
      await role(disabledRow, 'button', 'Reset data for ' + memberName).click();
      const confirmation = role(disabledRow, 'region', 'Confirm resetting data for ' + memberName);
      await expect(confirmation).toBeVisible();
      const reset = await answer(admin, 'POST', '/api/admin/accounts/' + encodeURIComponent(memberIdentity.id) + '/reset-data',
        () => role(confirmation, 'button', 'Confirm reset data for ' + memberName).click(), 200);
      assert.equal(reset.id, memberIdentity.id); assert.equal(reset.enabled, false);
      assert(reset.storage.collection_bytes > 0); assert.equal(reset.storage.media_bytes, 0);
      await expect(confirmation).toHaveCount(0);
      await expect(role(disabledRow, 'button', 'Actions for ' + memberName)).toBeFocused();
      await expect(disabledRow.getByRole('status')).toContainText('Reset server data for ' + memberName + '.');
      await expect(disabledRow.locator('.account-storage li').nth(1)).toContainText('0 B');
      await expect(admin.getByRole('alert')).toHaveCount(0);
      await expect(admin).toHaveURL(origin + '/accounts');
      await label(member, 'Username').fill(memberName); await label(member, 'Password').fill(password);
      await answer(member, 'POST', '/api/login', () => role(member, 'button', 'Sign in').click(), 401);
      await expect(member.getByRole('alert')).toBeVisible(); await cookie(member, false);
      await signOut(admin);
      assert.equal(external, 0); assert.equal(fragmentAtAPI, 0); assert.equal(pageErrors, 0);
      report.external_requests = external; report.fragment_at_api = fragmentAtAPI; report.page_errors = pageErrors;
    });
  } finally {
    // Close every context and the browser even when an earlier close fails.
    const closed = await Promise.allSettled(contexts.map(ctx => ctx.close()));
    try { if (browser) await browser.close(); }
    finally {
      signal.removeEventListener('abort', cancelBrowser);
      assert(closed.every(result => result.status === 'fulfilled'));
    }
  }
}
