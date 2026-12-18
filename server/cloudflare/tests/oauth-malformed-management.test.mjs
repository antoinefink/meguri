// SPDX-License-Identifier: MIT
import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash, randomBytes } from 'node:crypto';
import { mkdtemp, readFile, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { server, claim, Client } from './client.mjs';

test('malformed management approval stays read-only in grant display and refresh', async t => {
  const dir = await mkdtemp(join(tmpdir(), 'meguri-malformed-management-'));
  const s = await server(join(dir, 'state'), undefined, { harness: true, mcp: true });
  t.after(async () => {
    try { await s.stop(); } finally { await rm(dir, { recursive: true, force: true }); }
  });
  const control = await s.control();
  async function metadata(operation) {
    const path = join(dir, 'metadata.sqlite');
    await writeFile(path, new Uint8Array(await control.metadata()));
    const db = new DatabaseSync(path);
    try { operation(db); } finally { db.close(); }
    await control.replaceMetadata(new Uint8Array(await readFile(path)));
  }
  const claimed = await claim(s);
  assert.equal(claimed.status, 201);
  const account = (await claimed.json()).data.id;
  const browser = new Client(s);
  assert.equal((await browser.browserLogin()).status, 200);
  const client = 'https://claude.ai/oauth/mcp-oauth-client-metadata';
  const resource = `${s.origin}/mcp`;
  const grant = randomBytes(32).toString('base64url');
  const access = randomBytes(32).toString('base64url');
  const refresh = randomBytes(32).toString('base64url');
  const digest = value => createHash('sha256').update(value).digest();
  await metadata(db => {
    const state = db.prepare('SELECT generation,epoch FROM accounts WHERE id=?').get(account);
    const now = Date.now();
    db.prepare('INSERT INTO cf_oauth_grants VALUES(?,?,?,?,?,?,0,?,?,0)').run(
      grant, account, state.generation, state.epoch, client, resource, now, now + 3600000);
    db.prepare('INSERT INTO cf_oauth_management VALUES(?)').run(grant);
    for (const [value, kind] of [[access, 'access'], [refresh, 'refresh']]) {
      db.prepare('INSERT INTO cf_oauth_tokens VALUES(?,?,?,?,0)').run(
        digest(value), grant, kind, now + 900000);
    }
  });
  const grants = await s.fetch('/api/me/mcp-grants', { headers: { cookie: browser.cookie } });
  assert.equal(grants.status, 200);
  const listed = (await grants.json()).data;
  assert.equal(listed.account_id, account);
  assert.equal(listed.grants.length, 1);
  assert.equal(listed.grants[0].id, grant);
  assert.equal(listed.grants[0].access, 'read');

  async function rejectWrite(token) {
    const response = await s.fetch('/mcp', {
      method: 'POST',
      headers: { 'content-type': 'application/json', authorization: `Bearer ${token}` },
      body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call',
        params: { name: 'prepare_media_upload', arguments: {} } }),
    });
    assert.equal(response.status, 403);
    assert.equal(response.headers.get('www-authenticate'),
      `Bearer resource_metadata="${s.origin}/.well-known/oauth-protected-resource/mcp", scope="collection:read collection:write", error="insufficient_scope", error_description="Additional collection permission required"`);
    await response.arrayBuffer();
  }
  await rejectWrite(access);
  async function exchange(token, scope) {
    const parameters = { grant_type: 'refresh_token', refresh_token: token, client_id: client, resource };
    if (scope !== undefined) parameters.scope = scope;
    return s.fetch('/oauth/token', {
      method: 'POST', headers: { 'content-type': 'application/x-www-form-urlencoded' },
      body: new URLSearchParams(parameters).toString(),
    });
  }
  for (const scope of ['collection:read collection:manage', 'collection:read collection:write collection:manage']) {
    const denied = await exchange(refresh, scope);
    assert.equal(denied.status, 400);
    assert.deepEqual(await denied.json(), { error: 'invalid_scope' });
  }
  await metadata(db => {
    assert.equal(db.prepare('SELECT consumed FROM cf_oauth_tokens WHERE hash=?').get(digest(refresh)).consumed, 0);
    assert.equal(db.prepare('SELECT count(*) AS n FROM cf_oauth_tokens').get().n, 2);
  });
  const rotated = await exchange(refresh);
  assert.equal(rotated.status, 200);
  assert.equal(rotated.headers.get('cache-control'), 'no-store');
  const credentials = await rotated.json();
  assert.equal(credentials.scope, 'collection:read');
  assert.notEqual(credentials.refresh_token, refresh);
  await rejectWrite(credentials.access_token);
  const again = await exchange(credentials.refresh_token);
  assert.equal(again.status, 200);
  assert.equal((await again.json()).scope, 'collection:read');
  await metadata(db => {
    assert.equal(db.prepare('SELECT write_scope FROM cf_oauth_grants WHERE id=?').get(grant).write_scope, 0);
    assert.equal(db.prepare('SELECT count(*) AS n FROM cf_oauth_management WHERE grant_id=?').get(grant).n, 1);
    assert.equal(db.prepare('SELECT consumed FROM cf_oauth_tokens WHERE hash=?').get(digest(refresh)).consumed, 1);
  });
});
