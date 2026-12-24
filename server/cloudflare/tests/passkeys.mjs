// SPDX-License-Identifier: MIT
import assert from 'node:assert/strict';
import { createHash, generateKeyPairSync, randomBytes, sign } from 'node:crypto';
import { Client } from './client.mjs';

const sha256 = value => createHash('sha256').update(value).digest();
const b64 = value => Buffer.from(value).toString('base64url');

/** A software ES256 authenticator that answers the server's own options. */
class Authenticator {
  constructor(origin) {
    this.origin = origin;
    this.id = randomBytes(32);
    const { privateKey, publicKey } = generateKeyPairSync('ec', { namedCurve: 'P-256' });
    this.key = privateKey;
    const { x, y } = publicKey.export({ format: 'jwk' });
    this.cose = Buffer.concat([Buffer.from('a5010203262001215820', 'hex'), Buffer.from(x, 'base64url'),
      Buffer.from('225820', 'hex'), Buffer.from(y, 'base64url')]);
  }
  client(type, options) {
    return Buffer.from(JSON.stringify({ type, challenge: options.challenge, origin: this.origin, crossOrigin: false }));
  }
  data(options, flags) {
    return Buffer.concat([sha256(options.rp_id), Buffer.from([flags]), Buffer.alloc(4)]);
  }
  create(options, name, account_id) {
    const data = Buffer.concat([this.data(options, 0x5d), Buffer.alloc(16), Buffer.from([0, 32]), this.id, this.cose]);
    return { ...(account_id ? { account_id } : {}), name, client_data: b64(this.client('webauthn.create', options)),
      authenticator_data: b64(data), transports: ['internal'] };
  }
  get(options, account) {
    const client = this.client('webauthn.get', options), data = this.data(options, 0x1d);
    return { id: b64(this.id), client_data: b64(client), authenticator_data: b64(data),
      signature: b64(sign('sha256', Buffer.concat([data, sha256(client)]), this.key)), user_handle: account };
  }
}

/** Fresh, isolated installation required: the claims publish real collections. */
export async function testPasskeys(s) {
  let cookie;
  async function send(path, body, method = 'POST') {
    const response = await s.fetch(path, { method, headers: { ...(cookie ? { cookie } : {}),
      ...(method === 'POST' ? { origin: s.origin, 'content-type': 'application/json' } : {}) },
      ...(method === 'POST' ? { body: JSON.stringify(body ?? {}) } : {}) });
    const value = method === 'HEAD' ? undefined : await response.json();
    return { response, status: response.status, value };
  }
  async function ok(path, body, status = 200, method) {
    const result = await send(path, body, method);
    assert.equal(result.status, status, `${path}: ${JSON.stringify(result.value)}`);
    const set = result.response.headers.get('set-cookie');
    if (set) cookie = set.endsWith('Max-Age=0') ? undefined : set.split(';')[0];
    return result.value.data;
  }
  async function fail(path, body, status, code, method) {
    const result = await send(path, body, method);
    assert.equal(result.status, status, `${path}: ${JSON.stringify(result.value)}`);
    assert.equal(result.value.error.code, code);
    return result;
  }
  async function claim(kind, path, token, username) {
    const key = new Authenticator(s.origin);
    const options = await ok('/api/passkeys/claim/options', { kind, token, username });
    assert.equal(options.rp_id, new URL(s.origin).hostname);
    const passkey = key.create(options, 'First', options.user_id);
    await fail(path, { token, username: 'somebody', passkey }, 422, 'passkey_invalid');
    const identity = await ok(path, { token, username, passkey }, 201);
    assert.equal(identity.id, options.user_id);
    assert.equal(identity.username, username);
    await fail(path, { token, username, passkey }, 403, 'capability_invalid');
    return { key, identity };
  }
  async function signIn(key, account) {
    cookie = undefined;
    const assertion = key.get(await ok('/api/passkeys/login/options'), account);
    const identity = await ok('/api/passkeys/login', assertion);
    assert.equal(identity.id, account);
    assert.ok(cookie);
    return assertion;
  }
  const hostKey = async (username, p) => {
    const client = new Client(s);
    const response = await client.call('/sync/hostKey', JSON.stringify({ u: username, p }));
    if (response.status === 200) client.key = response.json().key;
    return { client, status: response.status };
  };

  assert.deepEqual(await ok('/api/status', undefined, 200, 'GET'), { setup_required: true, deployment: 'cloudflare', passkeys: true });
  const owner = await claim('setup', '/api/setup', s.secret, 'owner');
  assert.equal(owner.identity.role, 'admin');
  const used = await signIn(owner.key, owner.identity.id);
  const session = cookie;
  await fail('/api/passkeys/login', used, 401, 'authentication_failed');
  const invitation = await ok('/api/admin/invitations', {}, 201);
  const member = await claim('invite', '/api/invitations/claim', new URL(invitation.url).hash.slice('#token='.length), 'member');
  assert.equal(member.identity.role, 'member');

  // The host's method table covers every new route.
  await fail('/api/me/security', {}, 405, 'method_not_allowed');
  for (const path of ['/api/me/verify', '/api/me/passkeys', '/api/me/app-code', '/api/passkeys/login']) {
    await fail(path, undefined, 405, 'method_not_allowed', 'GET');
  }
  assert.equal((await send('/api/me/unknown', undefined, 'HEAD')).status, 405);
  await fail('/api/me/unknown', {}, 404, 'route_not_found');

  const security = await ok('/api/me/security', undefined, 200, 'GET');
  assert.equal(security.account_id, owner.identity.id);
  assert.equal(security.password, false);
  assert.equal(security.passkeys.length, 1);
  assert.ok(Date.parse(security.verified_until) > Date.now());

  const { code } = await ok('/api/me/app-code', {}, 201);
  assert.match(code, /^[0-9A-HJKMNP-TV-Z]{5}(-[0-9A-HJKMNP-TV-Z]{5}){3}$/);
  const first = await hostKey('owner', code);
  assert.equal(first.status, 200);
  assert.equal((await first.client.call('/sync/meta', '{"v":11,"cv":"synthetic"}')).status, 200);
  assert.equal((await hostKey('owner', code)).status, 403);

  const spare = new Authenticator(s.origin);
  const added = await ok('/api/me/passkeys', spare.create(await ok('/api/me/passkeys/options'), 'Spare'), 201);
  assert.equal((await ok(`/api/me/passkeys/${added.id}/rename`, { name: 'Renamed' })).name, 'Renamed');
  const verify = await ok('/api/me/verify/passkey/options');
  assert.equal(verify.allow.length, 2);
  await ok('/api/me/verify/passkey', spare.get(verify, owner.identity.id));
  await fail('/api/me/verify', { password: 'not the password at all' }, 403, 'proof_rejected');

  const password = 'synthetic-owner-password-2026';
  await ok('/api/me/password/set', { new_password: password });
  await ok('/api/me/verify', { password });
  await ok(`/api/me/passkeys/${added.id}/remove`);
  await fail(`/api/me/passkeys/${added.id}/remove`, {}, 404, 'route_not_found');
  assert.equal(cookie, session);
  // The connected client survived; removing the password revokes it.
  assert.equal((await first.client.call('/sync/meta', '{"v":11,"cv":"synthetic"}')).status, 200);
  await ok('/api/me/password/remove');
  assert.equal(cookie, undefined);
  assert.equal((await first.client.call('/sync/meta', '{"v":11,"cv":"synthetic"}')).status, 403);
  await fail('/api/login', { username: 'owner', password }, 401, 'authentication_failed');
  await signIn(owner.key, owner.identity.id);
  await ok('/api/me/sign-out-everywhere');
  assert.equal(cookie, undefined);
  await signIn(owner.key, owner.identity.id);
}
