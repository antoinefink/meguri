// SPDX-License-Identifier: MIT
// Integration export: call testOperator() from the integrator's *.test.mjs.
// Requires the integrated real Worker/Wasm, Node 26 and MG synthetic fixtures.
// No test-only HTTP routes, remote RPC, time overrides or production failpoints.
import assert from 'node:assert/strict';
import { createHash, randomBytes } from 'node:crypto';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Log, LogLevel } from 'miniflare';
import { Client, fixture, inspect, password, setup, uploadZip, server } from './client.mjs';

const nonce = () => randomBytes(32).toString('base64url');
const digest = n => createHash('sha256').update(n).digest('base64url');
function envelope(command, extra = {}) {
  const issued_at = Date.now();
  return { version: 1, nonce: nonce(), issued_at, expires_at: issued_at + 300000, command, ...extra };
}
// Worker console output is captured outside workerd. Only safe events are ever
// compared/reported; assertions never print an envelope or credential value.
class Events extends Log {
  constructor() { super(LogLevel.INFO); this.events = []; this.cursor = 0; this.listeners = new Set(); }
  log(message) {
    const text = String(message), at = text.indexOf('{"event":"meguri_operator"');
    if (at < 0) return;
    const end = text.lastIndexOf('}');
    try { this.events.push(JSON.parse(text.slice(at, end + 1))); } catch { return; }
    for (const listener of this.listeners) listener();
  }
  info(message) { this.log(message); }
  next(predicate = () => true) {
    // Await the actual console transport event once; no polling/retry of work.
    const find = () => this.events.slice(this.cursor).find(predicate);
    const existing = find();
    if (existing) return Promise.resolve(existing);
    return new Promise((resolve, reject) => {
      const cleanup = () => { clearTimeout(timer); this.listeners.delete(listener); };
      const listener = () => { const e = find(); if (e) { cleanup(); resolve(e); } };
      const timer = setTimeout(() => { cleanup(); reject(Error('operator event missing')); }, 10000);
      this.listeners.add(listener);
    });
  }
}

export async function testOperator() {
  const directory = await mkdtemp(join(tmpdir(), 'meguri-operator-'));
  const secret = setup(), site = 'https://worker.test', log = new Events();
  let mf, s;
  async function restart(value) {
    if (mf) await mf.dispose();
    log.cursor = log.events.length;
    s = await server(join(directory,'state'),secret,{origin:site,mcp:true,log,maintenance:value});
    mf = s.mf;
    // This ordinary request only wakes initialization; it carries no operation.
    return s.fetch('/health');
  }
  async function browser(path, body, cookie) {
    return s.fetch(path, { method: 'POST', headers: {
      origin: site, 'content-type': 'application/json', ...(cookie ? { cookie } : {}),
    }, body: JSON.stringify(body) });
  }
  async function login(p = password) {
    const r = await browser('/api/login', { username: 'synthetic', password: p });
    assert.equal(r.status, 200);
    const cookie = r.headers.get('set-cookie')?.split(';')[0];
    assert.ok(cookie);
    return cookie;
  }
  async function result(e, outcome, replayed = false) {
    const found = await log.next(v => v.digest === digest(e.nonce));
    assert.ok(found, 'expected a durable operator event from real workerd initialization');
    assert.equal(found.command, e.command.op);
    assert.equal(found.outcome, outcome);
    assert.equal(found.replayed, replayed);
    assert.match(found.review, /health is not proof/);
    return found;
  }
  async function closed(cookie, key) {
    for (const path of ['/api/status','/api/me']) {
      const r=await s.fetch(path,{headers:{cookie}});
      assert.equal(r.status,503);
      assert.equal(r.headers.get('x-frame-options'),'DENY');
      assert.equal((await r.json()).error.code,'admission_closed');
    }
    assert.equal((await browser('/api/setup',{token:secret,username:'blocked',password})).status,503);
    assert.equal((await new Client(s, key).call('/sync/meta', '{"v":11,"cv":"synthetic"}')).status, 503);
  }
  try {
    assert.equal((await restart()).status, 200);
    const premature=envelope({op:'close'});
    assert.notEqual((await restart(premature)).status,200);
    await result(premature,'failure');
    assert.notEqual((await restart(premature)).status,200);
    await result(premature,'failure',true);
    assert.equal((await restart()).status,200);
    assert.equal((await (await s.fetch('/api/status')).json()).data.setup_required,true);
    const claim = await browser('/api/setup', { token: secret, username: 'synthetic', password });
    assert.equal(claim.status, 201);
    const id = (await claim.json()).data.id; // Save BEFORE losing the browser login.
    const cookie = await login();
    const native = new Client(s);
    assert.equal((await native.login()).status, 200);
    const key = native.key;
    assert.equal((await native.call('/sync/upload', await fixture())).status, 200);
    const media = Buffer.from('synthetic recovery media bytes 00ff');
    assert.equal((await native.call('/msync/uploadChanges', uploadZip([['kept.bin', media]]))).status, 200);
    const before = (await native.call('/sync/download')).bytes;
    const beforeRows = await inspect(before, join(directory, 'before.sqlite'), 'SELECT * FROM foreign_opaque ORDER BY id');
    const invitation = await browser('/api/admin/invitations', {}, cookie);
    assert.equal(invitation.status, 201);
    const invitationToken = new URL((await invitation.json()).data.url).hash.slice('#token='.length);
    const memberInvite=await browser('/api/admin/invitations',{},cookie);
    const memberToken=new URL((await memberInvite.json()).data.url).hash.slice('#token='.length);
    assert.equal((await browser('/api/invitations/claim',{token:memberToken,username:'member',password})).status,201);
    const memberLogin=await browser('/api/login',{username:'member',password});
    assert.equal(memberLogin.status,200);
    const memberCookie=memberLogin.headers.get('set-cookie').split(';')[0];
    const memberNative=new Client(s);
    const memberKeyReply=await memberNative.call('/sync/hostKey',JSON.stringify({u:'member',p:password}));
    assert.equal(memberKeyReply.status,200);
    const memberKey=memberKeyReply.json().key;
    const replacement = 'New synthetic recovery password 2026!';

    // HTTP cannot carry/select the operator action, even with auth and secret.
    const attempted = envelope({ op: 'close' });
    const eventsBefore = log.events.length;
    for (const path of ['/operator', '/api/operator', '/maintenance', '/rpc/operator']) {
      const r = await s.fetch(path, { method: 'POST', headers: {
        origin: site, cookie, 'content-type': 'application/json',
        'meguri-maintenance': JSON.stringify(attempted),
      }, body: JSON.stringify(attempted) });
      assert.equal(r.status, 400); // Caller-supplied internal field is rejected at ingress.
      assert.equal((await browser(path,{},cookie)).status,404);
    }
    assert.equal(log.events.length, eventsBefore);
    assert.equal((await s.fetch('/api/me', { headers: { cookie } })).status, 200);

    const early = envelope({ op: 'recover', closure: nonce(), account_id: id, password: replacement, reenable: true });
    assert.notEqual((await restart(early)).status, 200);
    await result(early, 'failure');
    await restart();
    await login(); // Failed recovery did not change credentials or close admission.

    const close = envelope({ op: 'close' });
    assert.equal((await restart(close)).status, 200);
    await result(close, 'success');
    await closed(cookie, key);
    await restart();
    await closed(cookie, key); // Secret deletion/restart cannot open admission.

    const unsupported=envelope({op:'close'},{version:2});
    assert.notEqual((await restart(unsupported)).status,200);
    assert.equal((await result(unsupported,'failure')).reason,'invalid_envelope');

    // Expired, overlong and unknown-field commands produce explicit failures.
    const expired = envelope({ op: 'close' }, { issued_at: Date.now() - 3000, expires_at: Date.now() - 1000 });
    assert.notEqual((await restart(expired)).status, 200);
    await result(expired, 'failure');
    const unknown = envelope({ op: 'close', file: '../../metadata' });
    assert.notEqual((await restart(unknown)).status, 200);
    const invalid = await log.next();
    assert.equal(invalid.outcome, 'failure');
    assert.equal(invalid.command, 'invalid');
    const overlong = envelope({ op: 'close', padding: 'x'.repeat(4096) });
    assert.notEqual((await restart(overlong)).status, 200);
    assert.equal((await log.next()).outcome, 'failure');

    const recover = envelope({ op: 'recover', closure: digest(close.nonce), account_id: id, password: replacement, reenable: true });
    assert.equal((await restart(recover)).status, 200);
    await result(recover, 'success');
    await closed(cookie, key);
    assert.equal((await restart(recover)).status, 200);
    await result(recover, 'success', true); // Real eviction does not hash/reset again.

    const unreviewed = envelope({ op: 'reopen', closure: digest(close.nonce), recovery: digest(recover.nonce), reviewed: false });
    assert.notEqual((await restart(unreviewed)).status, 200);
    await result(unreviewed, 'failure');
    await restart();
    await closed(cookie,key);
    // Reusing a nonce with changed fields never turns failure into success.
    unreviewed.command.reviewed = true;
    assert.notEqual((await restart(unreviewed)).status, 200);
    await result(unreviewed, 'failure', true);
    const reopen = envelope({ ...unreviewed.command });
    assert.equal((await restart(reopen)).status, 200);
    await result(reopen, 'success');
    assert.equal((await s.fetch('/api/me', { headers: { cookie } })).status, 401);
    assert.equal((await new Client(s, key).call('/sync/meta', '{"v":11,"cv":"synthetic"}')).status, 403);
    assert.equal((await s.fetch('/api/me',{headers:{cookie:memberCookie}})).status,401);
    assert.equal((await new Client(s,memberKey).call('/sync/meta','{"v":11,"cv":"synthetic"}')).status,403);
    assert.equal((await browser('/api/login',{username:'member',password})).status,200);
    assert.equal((await browser('/api/login', { username: 'synthetic', password })).status, 401);
    assert.equal((await browser('/api/invitations/claim', { token: invitationToken, username: 'stale-invite', password })).status, 403);
    await login(replacement);
    const fresh = new Client(s);
    assert.equal((await fresh.login(replacement)).status, 200);
    const after = await fresh.call('/sync/download');
    assert.equal(after.status, 200);
    const afterRows = await inspect(after.bytes, join(directory, 'after.sqlite'), 'SELECT * FROM foreign_opaque ORDER BY id');
    assert.deepEqual(afterRows, beforeRows);
    const afterMedia = await fresh.call('/msync/downloadFiles', '{"files":["kept.bin"]}');
    assert.equal(afterMedia.status, 200);
    assert.ok(afterMedia.bytes.includes(media));

    // A Worker rollback carrying a previously successful reopen secret cannot
    // undo a newer durable closure, even while the old envelope is unexpired.
    const laterClose = envelope({ op: 'close' });
    await restart(laterClose);
    await result(laterClose, 'success');
    await restart(reopen);
    await result(reopen, 'success', true);
    await closed(cookie, fresh.key);
    await restart();
    await closed(cookie, fresh.key);

    const serialized = JSON.stringify(log.events);
    for (const value of [password, replacement, id, secret, key, memberKey, memberCookie, invitationToken, memberToken, recover.nonce]) {
      assert.equal(serialized.includes(value), false, 'operator events must exclude sensitive inputs');
    }
    for (const e of log.events) assert.deepEqual(Object.keys(e).sort(),
      ['command', 'digest', 'event', 'outcome', 'reason', 'replayed', 'review']);
  } finally {
    if (mf) await mf.dispose();
    await rm(directory, { recursive: true, force: true });
  }
}
