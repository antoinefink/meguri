// SPDX-License-Identifier: MIT
// The disposable harness enables oauth::set_enabled through its PRIVATE trusted
// invocation before calling this suite. No public endpoint can opt in. Each call
// needs a fresh installation and the setup secret. fetchOrigin adds no headers
// or cookies and must preserve manual redirect responses.
import assert from 'node:assert/strict';
import { createHash, randomBytes } from 'node:crypto';
import { crc32, zstdCompressSync, zstdDecompressSync } from 'node:zlib';
import { DatabaseSync } from 'node:sqlite';
import { mkdtemp, readFile, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const READ = [
  'get_capabilities', 'search_cards', 'get_cards', 'get_deck_tree', 'get_deck', 'get_note_type',
  'list_tags', 'list_presets', 'get_deck_options', 'get_scheduling_preferences', 'validate_notes',
  'find_duplicates', 'export_notes', 'get_review_history', 'get_card_history', 'get_collection_stats',
  'get_study_activity', 'get_due_forecast', 'get_sync_status', 'check_collection', 'validate_note_type',
];
const EXISTING = ['search_notes', 'list_decks_and_note_types', 'create_note', 'edit_note',
  'prepare_media_upload', 'download_collection'];
const origin = 'https://worker.test';
const resource = `${origin}/mcp`;
const clients = {
  chatgpt: ['https://chatgpt.com/oauth/client.json', 'https://chatgpt.com/connector_platform_oauth_redirect'],
  claude: ['https://claude.ai/oauth/mcp-oauth-client-metadata', 'https://claude.ai/api/mcp/auth_callback'],
};
const token = () => randomBytes(32).toString('base64url');
const digest = value => createHash('sha256').update(value).digest('base64url');
const textField = (field, text) => {
  const bytes = Buffer.from(text);
  assert.ok(bytes.length < 128);
  return Buffer.concat([Buffer.from([field * 8 + 2, bytes.length]), bytes]);
};

// Stored ZIP for a synthetic native media upload, including its name mapping.
function mediaUpload(name, bytes) {
  const entries = [['0', bytes], ['_meta', Buffer.from(JSON.stringify([[name, '0']]))]];
  const local = [], directory = [];
  let offset = 0;
  for (const [label, content] of entries) {
    const filename = Buffer.from(label), checksum = crc32(content);
    const header = Buffer.alloc(30);
    header.writeUInt32LE(0x04034b50); header.writeUInt16LE(20, 4);
    header.writeUInt32LE(checksum, 14); header.writeUInt32LE(content.length, 18);
    header.writeUInt32LE(content.length, 22); header.writeUInt16LE(filename.length, 26);
    local.push(header, filename, content);
    const index = Buffer.alloc(46);
    index.writeUInt32LE(0x02014b50); index.writeUInt16LE(20, 4); index.writeUInt16LE(20, 6);
    index.writeUInt32LE(checksum, 16); index.writeUInt32LE(content.length, 20);
    index.writeUInt32LE(content.length, 24); index.writeUInt16LE(filename.length, 28);
    index.writeUInt32LE(offset, 42);
    directory.push(index, filename);
    offset += header.length + filename.length + content.length;
  }
  const body = Buffer.concat(local), index = Buffer.concat(directory), end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50); end.writeUInt16LE(entries.length, 8);
  end.writeUInt16LE(entries.length, 10); end.writeUInt32LE(index.length, 12);
  end.writeUInt32LE(body.length, 16);
  return Buffer.concat([body, index, end]);
}

// Native SQL is shared at test runtime, with ASCII-only fixture collation. No
// generated fixture identity enters the production client registration table.
async function collectionFixture() {
  const dir = await mkdtemp(join(tmpdir(), 'meguri-cf-oauth-'));
  try {
    const path = join(dir, 'fixture.anki2');
    const db = new DatabaseSync(path);
    try {
      const schema = await readFile(join(process.env.MEGURI_CLOUDFLARE_FIXTURES,'schema.sql'), 'utf8');
      db.exec(schema.replaceAll(/COLLATE unicase/gi, 'COLLATE NOCASE'));
      db.exec("INSERT INTO col VALUES(1,1700000000,1700000000000,1700000000000,18,0,0,0,'','','','','')");
      db.prepare('INSERT INTO decks VALUES(1,?,0,0,?,?)').run('Fixture deck', Buffer.alloc(0), Buffer.from([10, 2, 8, 1]));
      db.prepare('INSERT INTO deck_config VALUES(1,?,0,0,?)').run('Fixture preset', Buffer.alloc(0));
      db.prepare('INSERT INTO notetypes VALUES(10,?,0,0,?)').run('Fixture type', Buffer.alloc(0));
      for (const [ord, name] of [[0, 'Front'], [1, 'Back']]) {
        db.prepare('INSERT INTO fields VALUES(10,?,?,?)').run(ord, name, Buffer.alloc(0));
      }
      db.prepare('INSERT INTO templates VALUES(10,0,?,0,0,?)').run('Fixture card', Buffer.concat([textField(1, '{{Front}}'), textField(2, '{{Back}}')]));
      db.prepare('INSERT INTO config VALUES(?,0,0,?)').run('nextPos', Buffer.from('1'));
      db.exec("CREATE TABLE fixture_opaque(id INTEGER PRIMARY KEY,payload BLOB); INSERT INTO fixture_opaque VALUES(9007199254740993,x'00ff0100');");
    } finally { db.close(); }
    return await readFile(path);
  } finally { await rm(dir, { recursive: true, force: true }); }
}
async function inspectCollection(bytes, check) {
  assert.equal(bytes.subarray(0, 16).toString(), 'SQLite format 3\0');
  const dir = await mkdtemp(join(tmpdir(), 'meguri-cf-export-'));
  try {
    const path = join(dir, 'collection.anki2');
    await writeFile(path, bytes);
    const db = new DatabaseSync(path, { readOnly: true });
    try { await check(db); } finally { db.close(); }
  } finally { await rm(dir, { recursive: true, force: true }); }
}

export async function testSurface(fetchOrigin, secret) {
  const username = 'oauth-owner';
  const password = 'Disposable OAuth fixture passphrase 42!';
  let cookie;
  async function browser(path, value, session = cookie) {
    const headers = { origin, 'content-type': 'application/json' };
    if (session) headers.cookie = session;
    return fetchOrigin(path, { method: 'POST', headers, body: JSON.stringify(value), redirect: 'manual' });
  }
  async function okData(response, status = 200) {
    assert.equal(response.status, status);
    assert.equal(response.headers.get('cache-control'), 'no-store');
    return (await response.json()).data;
  }
  async function login() {
    const r = await browser('/api/login', { username, password }, null);
    assert.equal(r.status, 200);
    const header = r.headers.get('set-cookie');
    assert.match(header, /__Host-meguri-session=/);
    return header.split(';')[0];
  }
  async function native(path, value, key = '') {
    const body = Buffer.isBuffer(value) ? value : Buffer.from(JSON.stringify(value));
    const r = await fetchOrigin(path.startsWith('/') ? path : `/sync/${path}`, { method: 'POST', headers: {
      'content-type': 'application/octet-stream',
      'anki-sync': JSON.stringify({ v: 11, k: key, c: 'meguri,0.1.0 (dev),linux', s: 'OAuth123' }),
    }, body: zstdCompressSync(body) });
    assert.equal(r.status, 200);
    const output = zstdDecompressSync(Buffer.from(await r.arrayBuffer()));
    assert.equal(Number(r.headers.get('anki-original-size')), output.length);
    return output;
  }
  async function rpc(access, method, params = {}, headers = {}) {
    const h = { 'content-type': 'application/json', ...headers };
    if (access) h.authorization = `Bearer ${access}`;
    return fetchOrigin('/mcp', { method: 'POST', headers: h,
      body: JSON.stringify({ jsonrpc: '2.0', id: 1, method, params }) });
  }
  async function tool(access, name, args = {}) {
    const r = await rpc(access, 'tools/call', { name, arguments: args });
    assert.equal(r.status, 200);
    const v = await r.json();
    assert.ok(v.result, 'Tool result expected');
    return v.result;
  }
  async function successTool(access, name, args = {}) {
    const r = await tool(access, name, args);
    assert.equal(r.isError, false);
    assert.ok(r.structuredContent);
    return r.structuredContent;
  }
  async function exchange(parameters) {
    return fetchOrigin('/oauth/token', { method: 'POST', headers: {
      'content-type': 'application/x-www-form-urlencoded',
    }, body: new URLSearchParams(parameters).toString() });
  }
  async function pending(client = 'chatgpt', scope = 'collection:read collection:write') {
    const verifier = token();
    const state = 'opaque state + &= fixture';
    const [client_id, redirect_uri] = clients[client];
    const p = { response_type: 'code', client_id, redirect_uri, resource,
      scope, code_challenge_method: 'S256', code_challenge: digest(verifier), state };
    const r = await fetchOrigin(`/oauth/authorize?${new URLSearchParams(p)}`, {
      headers: { 'sec-fetch-site': 'cross-site', 'sec-fetch-mode': 'navigate', 'sec-fetch-dest': 'document' },
      redirect: 'manual',
    });
    assert.equal(r.status, 302);
    assert.equal(r.headers.get('referrer-policy'), 'no-referrer');
    const location = new URL(r.headers.get('location'));
    assert.equal(location.origin, origin);
    assert.equal(location.pathname, '/oauth/consent');
    return { request: new URLSearchParams(location.hash.slice(1)).get('request'), verifier, state, p };
  }
  async function consent(p, decision = 'read', session = cookie) {
    const read = await okData(await browser('/api/mcp/authorization/read', { request: p.request }, `__cf_bm=before; ${session}`));
    assert.equal(read.username, username);
    assert.equal(read.client_name, p.p.client_id === clients.chatgpt[0] ? 'ChatGPT' : 'Claude');
    const decided = await okData(await browser('/api/mcp/authorization/decide', { request: p.request, decision }, `${session}; __cf_bm=after; auxiliary=rotated`));
    const callback = new URL(decided.redirect_to);
    assert.equal(callback.origin + callback.pathname, p.p.redirect_uri);
    assert.equal(callback.searchParams.get('iss'), origin);
    assert.equal(callback.searchParams.get('state'), p.state);
    return callback;
  }
  async function authorize(client = 'chatgpt', decision = 'read') {
    const p = await pending(client, 'collection:read collection:write');
    const callback = await consent(p, decision);
    const parameters = { grant_type: 'authorization_code', client_id: p.p.client_id,
      code: callback.searchParams.get('code'), code_verifier: p.verifier, resource };
    // Invalid PKCE and callback bindings must not consume the fresh code.
    for (const change of [{ code_verifier: 'short' }, { code_verifier: token() },
      { redirect_uri: `${p.p.redirect_uri}/wrong` }, { client_id: clients[client === 'chatgpt' ? 'claude' : 'chatgpt'][0] }]) {
      const rejected = await exchange({ ...parameters, ...change });
      assert.equal(rejected.status, 400);
      assert.equal((await rejected.json()).error, 'invalid_grant');
    }
    const r = await exchange(parameters);
    assert.equal(r.status, 200);
    assert.equal(r.headers.get('cache-control'), 'no-store');
    const credentials = await r.json();
    assert.equal(credentials.scope, decision === 'read_write' ? 'collection:read collection:write' : 'collection:read');
    assert.ok(credentials.expires_in > 0 && credentials.expires_in <= 900);
    return { ...credentials, parameters };
  }

  const account = await okData(await browser('/api/setup', { token: secret, username, password }, null), 201);
  cookie = await login();
  const key = JSON.parse((await native('hostKey', { u: username, p: password })).toString()).key;
  assert.equal((await native('upload', await collectionFixture(), key)).toString(), 'OK');

  {
    const managementScope = 'collection:read collection:write collection:manage';
    for (const scope of ['collection:read', 'collection:read collection:write']) {
      const p = await pending('chatgpt', scope);
      const view = await okData(await browser('/api/mcp/authorization/read', { request: p.request }));
      assert.deepEqual(view.access_options, scope === 'collection:read' ? ['read'] : ['read', 'read_write']);
      const forged = await browser('/api/mcp/authorization/decide', { request: p.request, decision: 'manage' });
      assert.equal(forged.status, 400);
      // Forgery cannot consume a request or broaden a permitted decision.
      await consent(p, 'deny');
    }
    for (const scope of [managementScope, 'collection:manage', 'collection:read collection:manage',
      `${managementScope} collection:manage`]) {
      const p = await pending('chatgpt');
      const invalid = await fetchOrigin(`/oauth/authorize?${new URLSearchParams({ ...p.p, scope })}`, { redirect: 'manual' });
      assert.equal(invalid.status, 302);
      assert.equal(new URL(invalid.headers.get('location')).searchParams.get('error'), 'invalid_scope');
      await consent(p, 'deny');
    }
    for (const decision of ['read', 'read_write']) {
      const p = await pending('chatgpt');
      const view = await okData(await browser('/api/mcp/authorization/read', { request: p.request }));
      assert.deepEqual(view.access_options, ['read', 'read_write']);
      for (const flag of ['allow_review', 'allow_media', 'allow_backups']) assert.equal(view[flag], undefined);
      const callback = await consent(p, decision);
      const parameters = { grant_type: 'authorization_code', client_id: p.p.client_id,
        code: callback.searchParams.get('code'), code_verifier: p.verifier, resource };
      const response = await exchange(parameters);
      assert.equal(response.status, 200);
      const original = await response.json();
      const expected = decision === 'read_write' ? 'collection:read collection:write' : 'collection:read';
      assert.equal(original.scope, expected);
      const refresh = { grant_type: 'refresh_token', refresh_token: original.refresh_token, resource };
      {
        const denied = await exchange({ ...refresh, scope: managementScope });
        assert.equal(denied.status, 400);
        assert.equal((await denied.json()).error, 'invalid_scope');
      }
      const rotatedResponse = await exchange({ ...refresh, scope: expected });
      assert.equal(rotatedResponse.status, 200);
      const rotated = await rotatedResponse.json();
      assert.equal(rotated.scope, expected);
      await successTool(rotated.access_token, 'search_notes', { limit: 1 });
      const grants = await okData(await fetchOrigin('/api/me/mcp-grants', { headers: { cookie } }));
      assert.equal(grants.grants.length, 1);
      assert.equal(grants.grants[0].access, decision);
      const revoked = await browser(`/api/me/mcp-grants/${grants.grants[0].id}/revoke`, {});
      assert.equal(revoked.status, 200);
      const ended = await exchange({ grant_type: 'refresh_token', refresh_token: rotated.refresh_token, resource });
      assert.equal(ended.status, 400);
      const refused = await fetchOrigin('/mcp', { method: 'POST', headers: { authorization: `Bearer ${rotated.access_token}`,
        'content-type': 'application/json', accept: 'application/json', 'mcp-protocol-version': '2025-11-25' },
        body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'ping' }) });
      assert.equal(refused.status, 401);
    }
    for (const path of ['/.well-known/oauth-protected-resource/mcp', '/.well-known/oauth-authorization-server']) {
      const response = await fetchOrigin(path);
      assert.equal(response.status, 200);
      assert.deepEqual((await response.json()).scopes_supported, ['collection:read', 'collection:write']);
    }
  }

  const discovery = await fetchOrigin('/.well-known/oauth-protected-resource/mcp');
  assert.equal(discovery.status, 200);
  assert.equal((await discovery.json()).resource, resource);
  const issuer = await (await fetchOrigin('/.well-known/oauth-authorization-server')).json();
  assert.equal(issuer.issuer, origin);
  assert.deepEqual(issuer.code_challenge_methods_supported, ['S256']);
  assert.deepEqual(issuer.token_endpoint_auth_methods_supported, ['none']);
  assert.equal((await fetchOrigin('/mcp')).status, 405);
  const missing = await rpc(null, 'tools/list');
  assert.equal(missing.status, 401);
  assert.equal(missing.headers.get('www-authenticate'), `Bearer resource_metadata="${origin}/.well-known/oauth-protected-resource/mcp", scope="collection:read collection:write"`);
  for (const body of ['{', JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'unknown' }),
    JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' })]) {
    for (const authorization of [null, `Bearer ${token()}`]) {
      const headers = { 'content-type': 'application/json' };
      if (authorization) headers.authorization = authorization;
      const r = await fetchOrigin('/mcp', { method: 'POST', headers, body });
      assert.equal(r.status, 401);
      const suffix = authorization ? ', error="invalid_token", error_description="Credential unavailable"' : '';
      assert.equal(r.headers.get('www-authenticate'), `Bearer resource_metadata="${origin}/.well-known/oauth-protected-resource/mcp", scope="collection:read collection:write"${suffix}`);
    }
  }
  const cookieOnly = await rpc(null, 'tools/list', {}, { cookie });
  assert.equal(cookieOnly.status, 401);
  assert.equal((await rpc(key, 'tools/list')).status, 401);
  assert.equal((await rpc(null, 'tools/list', {}, { origin: 'https://evil.test' })).status, 403);

  // Unknown clients never receive a redirect, and invalid requests can redirect
  // only to a reviewed exact callback, with issuer and opaque state intact.
  const p = await pending();
  const authorizePath = `/oauth/authorize?${new URLSearchParams(p.p)}`;
  for (const metadata of [
    {},
    { 'sec-fetch-mode': 'navigate' },
    { 'sec-fetch-dest': 'document' },
    { 'sec-fetch-mode': 'no-cors', 'sec-fetch-dest': 'image' },
    { 'sec-fetch-mode': 'navigate', 'sec-fetch-dest': 'iframe' },
  ]) {
    const rejected = await fetchOrigin(authorizePath, {
      headers: { 'sec-fetch-site': 'cross-site', ...metadata }, redirect: 'manual',
    });
    assert.equal(rejected.status, 403);
    assert.equal(rejected.headers.get('location'), null);
  }
  for (const field of ['sec-fetch-mode', 'sec-fetch-dest']) {
    const rejected = await fetchOrigin(authorizePath, {
      headers: { 'sec-fetch-site': 'cross-site', 'sec-fetch-mode': 'navigate',
        'sec-fetch-dest': 'document', [field]: 'navigate, document' }, redirect: 'manual',
    });
    assert.equal(rejected.status, 400);
    assert.equal(rejected.headers.get('location'), null);
  }
  assert.equal((await fetchOrigin(authorizePath, { redirect: 'manual' })).status, 302);
  const crossSitePost = await fetchOrigin('/oauth/authorize', { method: 'POST', headers: {
    origin, 'sec-fetch-site': 'cross-site', 'content-type': 'application/json',
  }, body: '{}' });
  assert.equal(crossSitePost.status, 405);
  const foreignOrigin = await fetchOrigin(`/oauth/authorize?${new URLSearchParams(p.p)}`, {
    headers: { origin: 'https://evil.test', 'sec-fetch-site': 'cross-site',
      'sec-fetch-mode': 'navigate', 'sec-fetch-dest': 'document' }, redirect: 'manual',
  });
  assert.equal(foreignOrigin.status, 403);
  assert.equal(foreignOrigin.headers.get('location'), null);
  assert.equal((await fetchOrigin('/api/me', { headers: { cookie, 'sec-fetch-site': 'cross-site' } })).status, 403);
  for (const [path, value] of [
    ['/api/mcp/authorization/read', { request: p.request }],
    ['/api/mcp/authorization/decide', { request: p.request, decision: 'read_write' }],
  ]) {
    const deniedPost = await fetchOrigin(path, { method: 'POST', headers: {
      origin, cookie, 'sec-fetch-site': 'cross-site', 'content-type': 'application/json',
    }, body: JSON.stringify(value) });
    assert.equal(deniedPost.status, 403);
  }
  const lookalike = { ...p.p, redirect_uri: `${clients.chatgpt[1]}/evil` };
  const bad = await fetchOrigin(`/oauth/authorize?${new URLSearchParams(lookalike)}`, { redirect: 'manual' });
  assert.equal(bad.status, 400);
  assert.equal(bad.headers.get('location'), null);
  const wrongResource = { ...p.p, resource: `${resource}?wrong` };
  const targetError = await fetchOrigin(`/oauth/authorize?${new URLSearchParams(wrongResource)}`, { redirect: 'manual' });
  assert.equal(new URL(targetError.headers.get('location')).searchParams.get('error'), 'invalid_target');
  const preview = await okData(await browser('/api/mcp/authorization/preview', { request: p.request }, null));
  assert.deepEqual(preview, { client_name: 'ChatGPT' });
  assert.notEqual((await browser('/api/mcp/authorization/decide', { request: p.request, decision: 'read' })).status, 200);
  const noOrigin = await fetchOrigin('/api/mcp/authorization/read', { method: 'POST', headers: {
    cookie, 'content-type': 'application/json',
  }, body: JSON.stringify({ request: p.request }) });
  assert.equal(noOrigin.status, 403);
  const duplicateCookie = `${cookie}; ${cookie}`;
  assert.notEqual((await browser('/api/mcp/authorization/read', { request: p.request }, duplicateCookie)).status, 200);
  for (const change of [{ code_challenge_method: 'plain' }, { code_challenge: 'malformed' }]) {
    const r = await fetchOrigin(`/oauth/authorize?${new URLSearchParams({ ...p.p, ...change })}`, { redirect: 'manual' });
    assert.equal(new URL(r.headers.get('location')).searchParams.get('error'), 'invalid_request');
  }
  const denied = await consent(p, 'deny');
  assert.equal(denied.searchParams.get('error'), 'access_denied');
  assert.equal(denied.searchParams.has('code'), false);
  assert.notEqual((await browser('/api/mcp/authorization/preview', { request: p.request }, null)).status, 200);

  // A second session for the same account cannot approve the first session's
  // binding. Logging out the bound session invalidates preview and decision.
  const stale = await pending();
  await okData(await browser('/api/mcp/authorization/read', { request: stale.request }, `__cf_bm=before-logout; ${cookie}`));
  const otherSession = await login();
  assert.notEqual((await browser('/api/mcp/authorization/decide', { request: stale.request, decision: 'read' }, otherSession)).status, 200);
  await okData(await browser('/api/logout', {}, `${cookie}; __cf_bm=after-logout`));
  assert.notEqual((await browser('/api/mcp/authorization/preview', { request: stale.request }, null)).status, 200);
  cookie = otherSession;

  const read = await authorize();
  const list = await rpc(read.access_token, 'tools/list');
  const tools = (await list.json()).result.tools;
  assert.deepEqual(tools.map(t => t.name).sort(), [...READ, ...EXISTING].sort());
  for (const descriptor of tools) {
    const writeTool = ['create_note', 'edit_note', 'prepare_media_upload'].includes(descriptor.name);
    const security = [{ type: 'oauth2', scopes: writeTool
      ? ['collection:read', 'collection:write'] : ['collection:read'] }];
    assert.deepEqual(descriptor.securitySchemes, security);
    assert.deepEqual(descriptor._meta.securitySchemes, security);
    assert.equal(Object.hasOwn(descriptor._meta, 'openai/fileParams'), false);
    assert.doesNotMatch(descriptor.description, /file_fields|direct transfer/);
    if (['create_note', 'edit_note'].includes(descriptor.name)) {
      assert.equal(Object.hasOwn(descriptor.inputSchema.properties, 'files'), false);
      assert.equal(Object.hasOwn(descriptor.inputSchema.properties, 'file_fields'), false);
      assert.equal(Object.hasOwn(descriptor.inputSchema, 'dependentRequired'), false);
      assert.ok(descriptor.inputSchema.properties.uploads);
      assert.match(descriptor.description, /prepare_media_upload/);
      assert.match(descriptor.description, /then use uploads/);
    }
  }
  const editSchema = tools.find(t => t.name === 'edit_note').inputSchema;
  assert.deepEqual(editSchema.anyOf.map(branch => branch.required),
    [['fields'], ['add_tags'], ['remove_tags'], ['uploads']]);
  assert.equal(Object.hasOwn(tools.find(t => t.name === 'create_note').inputSchema, 'anyOf'), false);
  const prepareDescription = tools.find(t => t.name === 'prepare_media_upload').description;
  assert.match(prepareDescription, /Authorization: Bearer upload_id/);
  assert.match(prepareDescription, /Content-Type: application\/octet-stream/);
  assert.match(prepareDescription, /Keep upload_id out of URLs and chat/);
  const step = await tool(read.access_token, 'prepare_media_upload');
  assert.equal(step.isError, true);
  assert.match(step._meta['mcp/www_authenticate'][0], /insufficient_scope/);
  const claude = await authorize('claude');
  const scopeError = await rpc(claude.access_token, 'tools/call', { name: 'prepare_media_upload', arguments: {} });
  assert.equal(scopeError.status, 403);
  assert.match(scopeError.headers.get('www-authenticate'), /insufficient_scope/);

  const modernMeta = { 'io.modelcontextprotocol/protocolVersion': '2026-07-28',
    'io.modelcontextprotocol/clientInfo': { name: 'fixture', version: '1' },
    'io.modelcontextprotocol/clientCapabilities': {} };
  const modern = await rpc(read.access_token, 'tools/list', { _meta: modernMeta }, {
    'mcp-protocol-version': '2026-07-28', 'mcp-method': 'tools/list',
  });
  const modernResult = (await modern.json()).result;
  assert.equal(modernResult.ttlMs, 0);
  assert.equal(modernResult.cacheScope, 'private');
  assert.equal(modernResult.resultType, 'complete');
  assert.deepEqual(modernResult.tools, tools);
  const duplicates = await fetchOrigin('/mcp', { method: 'POST', headers: {
    authorization: `Bearer ${read.access_token}`, 'content-type': 'application/json',
  }, body: '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"search_notes","arguments":{"note_id":"1","note_id":"2"}}}' });
  assert.equal(duplicates.status, 400);

  const write = await authorize('chatgpt', 'read_write');
  const catalog = await successTool(write.access_token, 'list_decks_and_note_types');
  assert.equal(catalog.decks[0].deck_id, '1');
  assert.equal(catalog.note_types[0].note_type_id, '10');
  const made = await successTool(write.access_token, 'create_note', {
    deck_id: '1', note_type_id: '10', fields: { Front: 'MCP fixture question', Back: 'Fixture answer' }, tags: ['fixture'],
  });
  const found = await successTool(read.access_token, 'search_notes', { note_id: made.note_id });
  assert.equal(found.notes[0].fields.Front, 'MCP fixture question');
  assert.equal(found.notes[0].revision, made.revision);
  // Every read traverses the actual Rust/Worker transport against the native
  // uploaded database. Match returned identities and contents to the real write.
  const cards = await successTool(read.access_token, 'search_cards', { note_id: made.note_id });
  assert.equal(cards.cards.length, 1);
  assert.equal(cards.cards[0].note_id, made.note_id);
  const cardId = cards.cards[0].card_id;
  const calls = new Map([
    ['get_capabilities', {}], ['search_cards', { note_id: made.note_id }],
    ['get_cards', { card_ids: [cardId, '77'] }], ['get_deck_tree', {}], ['get_deck', { deck_id: '1' }],
    ['get_note_type', { note_type_id: '10' }], ['list_tags', {}], ['list_presets', {}],
    ['get_deck_options', { deck_id: '1' }], ['get_scheduling_preferences', {}],
    ['validate_notes', { notes: [{ deck_id: '1', note_type_id: '10', fields: { Front: 'MCP fixture question' } }] }],
    ['find_duplicates', { field: 'Front' }], ['export_notes', {}], ['check_collection', {}],
    ['validate_note_type', { draft: { name: 'Generated validation draft', kind: 'normal',
      fields: ['Front', 'Back'], sort_field: 0, templates: [{ name: 'Generated card', front: '{{Front}}', back: '{{Back}}' }] } }],
  ]);
  const requiredArgs = schema => {
    if (schema.type === 'object') return Object.fromEntries((schema.required ?? []).map(k =>
      [k, k === 'card_id' ? cardId : requiredArgs(schema.properties[k])]));
    if (schema.enum) return schema.enum[0];
    if (schema.type === 'array') return [requiredArgs(schema.items)];
    if (schema.type === 'integer' || schema.type === 'number') return schema.minimum ?? 1;
    if (schema.type === 'boolean') return false;
    return schema.format === 'date-time' ? '2026-01-01T00:00:00Z' : cardId;
  };
  for (const revision of ['2025-11-25', '2026-07-28']) {
    for (const name of READ) {
      const args = calls.get(name) ?? requiredArgs(tools.find(t => t.name === name).inputSchema);
      const modern = revision === '2026-07-28';
      const reply = await rpc(read.access_token, 'tools/call', { name, arguments: args,
        ...(modern ? { _meta: modernMeta } : {}) }, { 'mcp-protocol-version': revision,
        ...(modern ? { 'mcp-method': 'tools/call', 'mcp-name': name } : {}) });
      assert.equal(reply.status, 200, name);
      const result = (await reply.json()).result;
      assert.equal(result.isError, false, `${name}: ${JSON.stringify(result)}`);
      const value = result.structuredContent;
      assert.deepEqual(value, JSON.parse(result.content[0].text));
      if (name === 'get_cards') { assert.equal(value.cards[0].note_id, made.note_id); assert.deepEqual(value.missing_card_ids, ['77']); }
      if (name === 'get_deck') assert.equal(value.stored_home_card_count, 1);
      if (name === 'get_note_type') assert.equal(value.templates[0].front, '{{Front}}');
      if (name === 'list_tags') assert.equal(value.tags.find(t => t.name === 'fixture').note_count, 1);
      if (name === 'export_notes') assert.equal(value.notes[0].fields.Front, 'MCP fixture question');
      if (name === 'validate_notes') { assert.equal(value.writes, false); assert.deepEqual(value.notes[0].duplicate_note_ids, [made.note_id]); }
      if (name === 'check_collection') { assert.deepEqual(value.findings, []); assert.equal(value.next_cursor, null); }
      if (name === 'validate_note_type') assert.equal(value.valid, true);
      if (name === 'get_capabilities') {
        assert.deepEqual(value.granted_scopes, ['collection:read']);
        assert.deepEqual(value.tools.map(t => t.name).sort(), [...READ, ...EXISTING].sort());
        assert.ok(value.tools.every(t => t.input_schema?.type === 'object'));
        assert.equal(value.tools.find(t => t.name === 'create_note').input_schema.properties.files, undefined);
      }
    }
  }
  for (const args of [{ card_ids: ['1', '01'] }, { card_ids: [1] }, { card_ids: ['9223372036854775808'] }]) {
    const reply = await rpc(read.access_token, 'tools/call', { name: 'get_cards', arguments: args });
    assert.ok((await reply.json()).error);
  }
  const edited = await successTool(write.access_token, 'edit_note', {
    note_id: made.note_id, revision: made.revision, fields: { Back: 'Edited answer' },
  });
  const conflict = await tool(write.access_token, 'edit_note', {
    note_id: made.note_id, revision: made.revision, fields: { Back: 'Stale change' },
  });
  assert.equal(conflict.isError, true);
  assert.equal(conflict.structuredContent.error.code, 'conflict');
  const outbound = await tool(write.access_token, 'edit_note', { note_id: made.note_id, revision: edited.revision,
    files: [{ download_url: 'https://files.oaiusercontent.com/fixture', file_id: 'fixture' }], file_fields: ['Back'] });
  assert.equal(outbound.isError, true);
  assert.equal(outbound.structuredContent.error.code, 'attachment_unavailable');

  // A complete two-frame MP3 is synthesized locally, with no external fetch.
  const audio = Buffer.alloc(834);
  Buffer.from([0xff, 0xfb, 0x90, 0]).copy(audio, 0);
  Buffer.from([0xff, 0xfb, 0x90, 0]).copy(audio, 417);
  const preparedAt = Date.now();
  const upload = await successTool(write.access_token, 'prepare_media_upload');
  assert.ok(Date.parse(upload.expires_at) >= preparedAt + 599000);
  assert.ok(Date.parse(upload.expires_at) <= Date.now() + 600000);
  assert.equal(upload.upload_url, `${origin}/api/mcp/media-upload`);
  assert.equal(upload.upload_id.length, 43);
  const uploadPath = new URL(upload.upload_url).pathname;
  assert.equal((await fetchOrigin(uploadPath, { method: 'POST', headers: {
    'content-type': 'application/octet-stream', authorization: `Bearer ${write.access_token}`,
  }, body: audio })).status, 401);
  const uploaded = await fetchOrigin(uploadPath, { method: 'POST', headers: {
    'content-type': 'application/octet-stream', authorization: `Bearer ${upload.upload_id}`,
  }, body: audio });
  assert.equal(uploaded.status, 200);
  assert.equal((await fetchOrigin(uploadPath, { method: 'POST', headers: {
    'content-type': 'application/octet-stream', authorization: `Bearer ${upload.upload_id}`,
  }, body: audio })).status, 401);

  // The second generated name is occupied by different bytes. Neither the
  // first attachment nor either kind of note write may commit on that conflict.
  const firstAudio = Buffer.from(audio), secondAudio = Buffer.from(audio);
  firstAudio[100] = 1; secondAudio[100] = 2;
  const generatedName = bytes => `meguri-${createHash('sha256').update(bytes).digest('hex')}.mp3`;
  const occupiedName = generatedName(secondAudio);
  await native('/msync/uploadChanges', mediaUpload(occupiedName, Buffer.from('Occupied synthetic media')), key);
  const conflictUploads = [];
  for (const bytes of [firstAudio, secondAudio]) {
    const staged = await successTool(write.access_token, 'prepare_media_upload');
    assert.equal((await fetchOrigin(uploadPath, { method: 'POST', headers: {
      'content-type': 'application/octet-stream', authorization: `Bearer ${staged.upload_id}`,
    }, body: bytes })).status, 200);
    conflictUploads.push({ upload_id: staged.upload_id, field: 'Back' });
  }
  const mediaBefore = JSON.parse((await native('/msync/mediaChanges', { lastUsn: 0 }, key)).toString());
  assert.deepEqual(mediaBefore.data.map(row => row[0]), [occupiedName]);
  // MCP exports preserve committed bytes; native downloads advance sync state.
  // Consume each ticket and body before the next export to release its quota.
  async function collectionBytes() {
    const snapshot = await successTool(claude.access_token, 'download_collection');
    assert.equal(snapshot.download_url, `${origin}/api/mcp/collection-download`);
    const response = await fetchOrigin(new URL(snapshot.download_url).pathname, {
      headers: { authorization: `Bearer ${snapshot.download_token}` },
    });
    assert.equal(response.status, 200);
    return Buffer.from(await response.arrayBuffer());
  }
  const collectionBefore = await collectionBytes();
  const noteBefore = await successTool(read.access_token, 'search_notes', { note_id: made.note_id });
  for (const [name, args] of [
    ['edit_note', { note_id: made.note_id, revision: edited.revision, fields: { Back: 'Must not commit' } }],
    ['create_note', { deck_id: '1', note_type_id: '10', fields: { Front: 'Must not exist' } }],
  ]) {
    const rejected = await tool(write.access_token, name, { ...args, uploads: conflictUploads });
    assert.equal(rejected.isError, true);
    assert.equal(rejected.structuredContent.error.code, 'attachment_conflict');
    assert.ok((await collectionBytes()).equals(collectionBefore), `${name} conflict preserves collection bytes`);
    assert.deepEqual(await successTool(read.access_token, 'search_notes', { note_id: made.note_id }), noteBefore);
    const mediaAfter = JSON.parse((await native('/msync/mediaChanges', { lastUsn: 0 }, key)).toString());
    assert.deepEqual(mediaAfter, mediaBefore);
    assert.equal(mediaAfter.data.some(row => row[0] === generatedName(firstAudio)), false);
  }
  const attached = await successTool(write.access_token, 'edit_note', {
    note_id: made.note_id, revision: edited.revision, uploads: [{ upload_id: upload.upload_id, field: 'Back' }],
  });
  const pendingAcrossRefresh = await successTool(write.access_token, 'prepare_media_upload');
  const refreshedResponse = await exchange({ grant_type: 'refresh_token', refresh_token: write.refresh_token, resource });
  assert.equal(refreshedResponse.status, 200);
  const refreshed = await refreshedResponse.json();
  assert.equal((await fetchOrigin(uploadPath, { method: 'POST', headers: {
    'content-type': 'application/octet-stream', authorization: `Bearer ${pendingAcrossRefresh.upload_id}`,
  }, body: audio })).status, 200);
  // Reusing an upload after refresh is allowed and exact references do not duplicate.
  await successTool(refreshed.access_token, 'edit_note', {
    note_id: made.note_id, revision: attached.revision, uploads: [{ upload_id: upload.upload_id, field: 'Back' }],
  });
  const current = (await successTool(read.access_token, 'search_notes', { note_id: made.note_id })).notes[0];
  assert.equal((current.fields.Back.match(/\[sound:/g) || []).length, 1);

  const ticket = await successTool(read.access_token, 'download_collection');
  assert.equal(ticket.download_url, `${origin}/api/mcp/collection-download`);
  const downloadPath = new URL(ticket.download_url).pathname;
  assert.equal((await fetchOrigin(downloadPath, { headers: { cookie } })).status, 401);
  assert.equal((await fetchOrigin(downloadPath, { headers: { authorization: `Bearer ${read.access_token}` } })).status, 401);
  const wrongMethod=await fetchOrigin(downloadPath,{method:'POST',headers:{authorization:`Bearer ${ticket.download_token}`}});
  assert.equal(wrongMethod.status,405);assert.equal(wrongMethod.headers.get('allow'),'GET');
  const download = await fetchOrigin(downloadPath, { headers: { authorization: `Bearer ${ticket.download_token}` } });
  assert.equal(download.status, 200);
  assert.equal(download.headers.get('content-type'), 'application/vnd.sqlite3');
  assert.equal(download.headers.get('content-disposition'), 'attachment; filename="collection.anki2"');
  await inspectCollection(Buffer.from(await download.arrayBuffer()), db => {
    const opaqueQuery = db.prepare('SELECT id,payload FROM fixture_opaque');
    opaqueQuery.setReadBigInts(true);
    const opaque = opaqueQuery.get();
    assert.equal(opaque.id, 9007199254740993n);
    assert.deepEqual(Buffer.from(opaque.payload), Buffer.from([0, 255, 1, 0]));
    const note = db.prepare('SELECT flds FROM notes WHERE id=?').get(BigInt(made.note_id));
    assert.equal(note.flds.split('\x1f')[1], current.fields.Back);
    assert.equal(db.prepare("SELECT count(*) AS n FROM sqlite_schema WHERE name LIKE 'cf_oauth_%'").get().n, 0);
  });
  assert.equal((await fetchOrigin(downloadPath, { headers: { authorization: `Bearer ${ticket.download_token}` } })).status, 401);
  const nativeCopy = await native('download', {}, key);
  await inspectCollection(nativeCopy, db => {
    assert.equal(db.prepare('SELECT flds FROM notes WHERE id=?').get(BigInt(made.note_id)).flds.split('\x1f')[1], current.fields.Back);
  });

  // A full native replacement fences pending and staged capabilities with
  // the same generic public errors, while preserving the original grant.
  const fencedPending = await successTool(refreshed.access_token, 'prepare_media_upload');
  // Keep an admitted MCP body open while native sync replaces the collection.
  // Backpressure drains a substantial prefix before issuing the replacement.
  const stalledBody = new TransformStream();
  const stalledWriter = stalledBody.writable.getWriter();
  const stalledAbort = new AbortController();
  const stalledCreate = fetchOrigin('/mcp', { method: 'POST', headers: {
    'content-type': 'application/json', authorization: `Bearer ${refreshed.access_token}`,
  }, body: stalledBody.readable, duplex: 'half', signal: stalledAbort.signal });
  const earlyResponse = stalledCreate.then(response => {
    assert.fail(`Stalled create returned ${response.status} before its body completed`);
  });
  let stalledTimer;
  const stalledDeadline = new Promise((_, reject) => {
    stalledTimer = setTimeout(() => reject(new Error('Stalled create did not make progress')), 15000);
  });
  const createArguments = {
    deck_id: '1', note_type_id: '10', fields: { Front: 'Stalled create across replacement' },
  };
  try {
    await Promise.race([stalledWriter.write(new Uint8Array(512 * 1024).fill(32)), earlyResponse, stalledDeadline]);
    assert.equal((await native('upload', await collectionFixture(), key)).toString(), 'OK');
    await Promise.race([stalledWriter.write(Buffer.from(JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call',
      params: { name: 'create_note', arguments: createArguments } }))), earlyResponse, stalledDeadline]);
    await Promise.race([stalledWriter.close(), stalledDeadline]);
    const stalledResponse = await Promise.race([stalledCreate, stalledDeadline]);
    assert.equal(stalledResponse.status, 409);
    assert.equal((await stalledResponse.json()).error.code, 'stale_authority');
  } finally {
    clearTimeout(stalledTimer);
    stalledAbort.abort();
    void stalledWriter.abort().catch(() => {});
  }
  await inspectCollection(await native('download', {}, key), db => {
    assert.equal(db.prepare('SELECT count(*) AS n FROM notes').get().n, 0);
  });
  const freshCreate = await successTool(refreshed.access_token, 'create_note', createArguments);
  assert.ok(freshCreate.note_id);
  await inspectCollection(await native('download', {}, key), db => {
    assert.equal(db.prepare('SELECT count(*) AS n FROM notes').get().n, 1);
  });
  const fencedPost = await fetchOrigin(uploadPath, { method: 'POST', headers: {
    'content-type': 'application/octet-stream', authorization: `Bearer ${fencedPending.upload_id}`,
  }, body: audio });
  assert.equal(fencedPost.status, 401);
  assert.equal(fencedPost.headers.get('www-authenticate'), 'Bearer');
  const fencedAttachment = await tool(refreshed.access_token, 'create_note', {
    deck_id: '1', note_type_id: '10', fields: { Front: 'Fenced attachment' },
    uploads: [{ upload_id: upload.upload_id, field: 'Back' }],
  });
  assert.equal(fencedAttachment.structuredContent.error.code, 'attachment_unavailable');
  // Valid refresh replay ends the whole family, including pending tickets.
  const replayPending = await successTool(refreshed.access_token, 'prepare_media_upload');
  const refreshReplay = await exchange({ grant_type: 'refresh_token', refresh_token: write.refresh_token, resource });
  assert.equal(refreshReplay.status, 400);
  assert.equal((await rpc(refreshed.access_token, 'tools/list')).status, 401);
  const revokedPost = await fetchOrigin(uploadPath, { method: 'POST', headers: {
    'content-type': 'application/octet-stream', authorization: `Bearer ${replayPending.upload_id}`,
  }, body: audio });
  assert.equal(revokedPost.status, 401);
  assert.equal(revokedPost.headers.get('www-authenticate'), 'Bearer');
  // A replay with a wrong verifier leaves the issued grant live.
  const wrongCode = await exchange({ ...read.parameters, code_verifier: token() });
  assert.equal(wrongCode.status, 400);
  assert.equal((await rpc(read.access_token, 'tools/list')).status, 200);
  const codeReplay = await exchange(read.parameters);
  assert.equal(codeReplay.status, 400);
  assert.equal((await rpc(read.access_token, 'tools/list')).status, 401);

  // Revoking one connection releases its eight staged records immediately;
  // another write connection can use the full per-account upload quota.
  for (let round = 0; round < 2; round++) {
    const writer = await authorize('chatgpt', 'read_write');
    for (let i = 0; i < 8; i++) {
      const staged = await successTool(writer.access_token, 'prepare_media_upload');
      assert.equal((await fetchOrigin(uploadPath, { method: 'POST', headers: {
        'content-type': 'application/octet-stream', authorization: `Bearer ${staged.upload_id}`,
      }, body: audio })).status, 200);
    }
    const connections = await okData(await fetchOrigin('/api/me/mcp-grants', { headers: { cookie } }));
    const connection = connections.grants.find(g => g.client_name === 'ChatGPT');
    assert.ok(connection);
    await okData(await browser(`/api/me/mcp-grants/${connection.id}/revoke`, {}));
    assert.equal((await rpc(writer.access_token, 'tools/list')).status, 401);
    assert.equal((await rpc(claude.access_token, 'tools/list')).status, 200);
  }

  const grants = await okData(await fetchOrigin('/api/me/mcp-grants', { headers: { cookie } }));
  assert.equal(grants.account_id, account.id);
  assert.equal(grants.grants.length, 1);
  assert.equal(grants.grants[0].client_name, 'Claude');
  const finalTicket = await successTool(claude.access_token, 'download_collection');
  // A foreign account sees no grants and cannot revoke the owner's connection.
  const invitation = await okData(await browser('/api/admin/invitations', {}), 201);
  const invitationURL = new URL(invitation.url);
  const invitationToken = new URLSearchParams(invitationURL.hash.slice(1)).get('token');
  assert.ok(invitationToken);
  const memberPassword = 'Disposable other-account passphrase 77!';
  await okData(await browser('/api/invitations/claim', { token: invitationToken, username: 'oauth-member', password: memberPassword }, null), 201);
  const memberLogin = await browser('/api/login', { username: 'oauth-member', password: memberPassword }, null);
  assert.equal(memberLogin.status, 200);
  const memberCookie = memberLogin.headers.get('set-cookie').split(';')[0];
  await okData(await browser(`/api/me/mcp-grants/${grants.grants[0].id}/revoke`, {}, memberCookie));
  assert.equal((await rpc(claude.access_token, 'tools/list')).status, 200);
  assert.deepEqual((await okData(await fetchOrigin('/api/me/mcp-grants', { headers: { cookie: memberCookie } }))).grants, []);
  const revoked = await okData(await browser(`/api/me/mcp-grants/${grants.grants[0].id}/revoke`, {}));
  assert.equal(revoked.account_id, account.id);
  assert.equal((await rpc(claude.access_token, 'tools/list')).status, 401);
  assert.equal((await fetchOrigin('/api/mcp/collection-download', { headers: { authorization: `Bearer ${finalTicket.download_token}` } })).status, 401);
  assert.deepEqual((await okData(await fetchOrigin('/api/me/mcp-grants', { headers: { cookie } }))).grants, []);
}
