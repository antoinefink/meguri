// SPDX-License-Identifier: MIT
import assert from "node:assert/strict";

/** Fresh, isolated installation required. fetchOrigin performs real requests to
 * https://worker.test; it supplies neither Origin nor cookies automatically.
 * Host integration must finish durable deletion cleanup before returning 200.
 */
export async function testWeb(fetchOrigin, secret) {
  const site = "https://worker.test";
  const password = "synthetic-owner-password-2026";
  const memberPassword = "synthetic-member-password-2026";
  const replacement = "synthetic-replacement-password-2026";
  let ownerCookie;
  let memberCookie;

  function cookie(response) {
    const value = response.headers.get("set-cookie");
    assert.ok(value, "session cookie required");
    assert.match(value, /^__Host-meguri-session=[A-Za-z0-9_-]{43}; /);
    for (const flag of ["Secure", "HttpOnly", "SameSite=Strict", "Path=/"]) assert.ok(value.includes(flag));
    assert.ok(!value.includes("Domain="));
    assert.match(value, /Max-Age=31536000$/);
    return value.split(";")[0];
  }
  async function send(path, { method = "GET", body, session, origin = site, headers = {}, raw } = {}) {
    const h = { ...headers };
    if (method === "POST") {
      h["content-type"] ??= "application/json";
      if (origin !== null) h.origin = origin;
    }
    if (session) h.cookie = session;
    const response = await fetchOrigin(path, {
      method,
      headers: h,
      ...(method === "POST" ? { body: raw ?? JSON.stringify(body ?? {}) } : {}),
    });
    assert.equal(response.headers.get("cache-control"), "no-store");
    assert.equal(response.headers.get("referrer-policy"), "no-referrer");
    assert.equal(response.headers.get("x-content-type-options"), "nosniff");
    assert.equal(response.headers.get("x-frame-options"), "DENY");
    assert.match(response.headers.get("content-security-policy") ?? "", /frame-ancestors 'none'/);
    const value = await response.json();
    return { response, status: response.status, value };
  }
  async function ok(path, options, status = 200) {
    const result = await send(path, options);
    assert.equal(result.status, status, `${path}: ${JSON.stringify(result.value)}`);
    assert.deepEqual(Object.keys(result.value), ["data"]);
    return { ...result, data: result.value.data };
  }
  async function fail(path, options, status, code) {
    const result = await send(path, options);
    assert.equal(result.status, status, `${path}: ${JSON.stringify(result.value)}`);
    assert.equal(result.value.error?.code, code);
    assert.equal("data" in result.value, false);
    if (status === 429) assert.match(result.response.headers.get("retry-after") ?? "", /^[1-9][0-9]*$/);
    return result;
  }
  function token(link, page) {
    const parsed = new URL(link.url);
    assert.equal(parsed.origin, site);
    assert.equal(parsed.pathname, `/${page}`);
    assert.equal(parsed.search, "");
    assert.match(parsed.hash, /^#token=[A-Za-z0-9_-]{43}$/);
    assert.match(link.expires_at, /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/);
    return parsed.hash.slice("#token=".length);
  }

  assert.match(secret, /^[A-Za-z0-9_-]{43}$/);
  assert.deepEqual((await ok("/api/status")).data, { setup_required: true, deployment: "cloudflare", passkeys: true });
  const claim = { token: secret, username: "  OWNER  ", password };
  for (const origin of [null, "null", "https://evil.test", `${site}, ${site}`]) {
    await fail("/api/setup", { method: "POST", body: claim, origin,
      headers: { "x-forwarded-host": "worker.test", "x-forwarded-proto": "https" } }, 403, "origin_rejected");
  }
  const owner = (await ok("/api/setup", { method: "POST", body: claim }, 201)).data;
  assert.deepEqual(Object.keys(owner).sort(), ["id", "role", "study", "username"]);
  assert.equal(owner.username, "owner");
  assert.equal(owner.role, "admin");
  assert.match(owner.id, /^[A-Za-z0-9_-]{43}$/);
  assert.deepEqual((await ok("/api/status")).data, { setup_required: false, deployment: "cloudflare", passkeys: true });
  await fail("/api/me", {}, 401, "authentication_failed");
  await fail("/api/setup", { method: "POST", body: claim }, 403, "capability_invalid");
  await fail("/api/v1/login", { method: "POST", body: { username: "owner", password } }, 404, "route_not_found");
  await fail("/api/login", { method: "POST", body: { username: "owner", password: "wrong synthetic password" } }, 401, "authentication_failed");
  const login = await ok("/api/login", { method: "POST", body: { username: "OWNER", password } });
  assert.deepEqual(login.data, owner);
  ownerCookie = cookie(login.response);
  assert.equal(owner.study, false);
  for (const name of ['overview','prepare','start','refresh','answer','action','undo','redo','deck-action','custom','card-info','settings','end','media']) {
    const path = `/api/me/study/${name}`;
    await fail(path, { method: 'POST', session: ownerCookie, body: {}, headers: { 'x-meguri-expected-account': owner.id } }, 503, 'study_unavailable');
  }
  await fail('/api/me/study/overview', { method: 'POST', session: ownerCookie, body: {} }, 400, 'invalid_request');
  await fail('/api/me/study/overview', { method: 'POST', session: ownerCookie, body: {}, headers: { 'x-meguri-expected-account': 'malformed' } }, 400, 'invalid_request');
  await fail('/api/me/study/overview', { method: 'POST', session: ownerCookie, body: {}, headers: { 'x-meguri-expected-account': Buffer.alloc(32, 1).toString('base64url') } }, 409, 'stale_authority');
  await fail('/api/me/study/overview', { method: 'POST', session: ownerCookie, body: {}, headers: { 'x-meguri-expected-account': owner.id }, origin: null }, 403, 'origin_rejected');
  await fail('/api/me/study/overview', { method: 'POST', session: ownerCookie, body: {}, headers: { 'x-meguri-expected-account': owner.id, 'sec-fetch-site': 'cross-site' } }, 403, 'origin_rejected');
  await fail('/api/me/study/overview', { method: 'POST', session: ownerCookie, body: {}, headers: { 'x-meguri-expected-account': owner.id }, origin: 'https://outside.invalid' }, 403, 'origin_rejected');
  await fail('/api/me/study/overview', { method: 'POST', body: {}, headers: { 'x-meguri-expected-account': owner.id } }, 401, 'authentication_failed');
  const secondLogin = await ok("/api/login", { method: "POST", body: { username: "owner", password } });
  const secondCookie = cookie(secondLogin.response);
  assert.notEqual(secondCookie, ownerCookie);
  const me = await ok("/api/me", { session: ownerCookie });
  assert.deepEqual(me.data, { ...owner, server_url: `${site}/` });
  assert.ok(me.response.headers.get("set-cookie").startsWith(`${ownerCookie};`));
  await fail("/api/me?target=ignored", { session: ownerCookie }, 400, "invalid_request");

  // All unsafe browser account operations require Origin before authorization,
  // parsing, password work or mutation, even when the cookie would authorize it.
  for (const path of ["/api/logout", "/api/password", "/api/admin/invitations",
    `/api/admin/accounts/${owner.id}/reset`, `/api/admin/accounts/${owner.id}/disable`,
    `/api/admin/accounts/${owner.id}/delete`, "/api/invitations/claim", "/api/resets/claim"]) {
    await fail(path, { method: "POST", session: ownerCookie, origin: null }, 403, "origin_rejected");
  }
  await fail("/api/logout", { method: "POST", session: ownerCookie, body: { extra: true } }, 400, "invalid_request");
  await fail("/api/logout", { method: "POST", session: ownerCookie, raw: "[]" }, 400, "invalid_request");
  await fail("/api/logout", { method: "POST", session: ownerCookie,
    headers: { "content-type": "text/plain" } }, 415, "unsupported_content_type");
  await fail("/api/logout", { method: "POST", session: ownerCookie,
    raw: `{"padding":"${"x".repeat(16 * 1024)}"}` }, 413, "request_too_large");
  await fail(`/api/admin/accounts/${owner.id}/disable`, { method: "POST", session: ownerCookie }, 409, "sole_administrator");
  await fail(`/api/admin/accounts/${owner.id}/reset`, { method: "POST", session: ownerCookie }, 409, "sole_administrator");
  await fail(`/api/admin/accounts/${owner.id}/delete`, { method: "POST", session: ownerCookie }, 403, "permission_denied");

  const invitation = (await ok("/api/admin/invitations", { method: "POST", session: ownerCookie }, 201)).data;
  const inviteToken = token(invitation, "invite");
  await fail("/api/invitations/claim", { method: "POST",
    body: { token: inviteToken, username: "OWNER", password: memberPassword } }, 409, "username_unavailable");
  const member = (await ok("/api/invitations/claim", { method: "POST",
    body: { token: inviteToken, username: "member", password: memberPassword } }, 201)).data;
  assert.equal(member.role, "member");
  assert.equal(member.study, false);
  assert.notEqual(member.id, owner.id);
  await fail("/api/invitations/claim", { method: "POST",
    body: { token: inviteToken, username: "another", password: memberPassword } }, 403, "capability_invalid");
  const memberLogin = await ok("/api/login", { method: "POST", body: { username: "member", password: memberPassword } });
  memberCookie = cookie(memberLogin.response);
  await fail("/api/admin/accounts", { session: memberCookie }, 403, "permission_denied");
  await fail("/api/admin/invitations", { method: "POST", session: memberCookie }, 403, "permission_denied");
  const list = (await ok("/api/admin/accounts", { session: ownerCookie })).data.accounts;
  assert.deepEqual(list.map(a => a.username), ["member", "owner"]);
  for (const account of list) {
    assert.equal(account.enabled, true);
    assert.equal(account.provisioning_state, "ready");
    assert.equal(account.study, false);
    for (const key of Object.keys(account)) assert.ok(["id", "username", "role", "enabled", "provisioning_state", "storage", "study"].includes(key));
  }

  await fail("/api/password", { method: "POST", session: memberCookie,
    body: { current_password: "wrong synthetic password", new_password: replacement } }, 401, "authentication_failed");
  const changed = await ok("/api/password", { method: "POST", session: memberCookie,
    body: { current_password: memberPassword, new_password: replacement } });
  assert.equal(changed.data, null);
  assert.match(changed.response.headers.get("set-cookie"), /Max-Age=0$/);
  await fail("/api/me", { session: memberCookie }, 401, "authentication_failed");
  await fail("/api/login", { method: "POST", body: { username: "member", password: memberPassword } }, 401, "authentication_failed");
  memberCookie = cookie((await ok("/api/login", { method: "POST", body: { username: "member", password: replacement } })).response);

  const reset = token((await ok(`/api/admin/accounts/${member.id}/reset`, { method: "POST", session: ownerCookie }, 201)).data, "reset");
  const newer = token((await ok(`/api/admin/accounts/${member.id}/reset`, { method: "POST", session: ownerCookie }, 201)).data, "reset");
  assert.notEqual(reset, newer);
  await fail("/api/resets/claim", { method: "POST", body: { token: reset, new_password: memberPassword } }, 403, "capability_invalid");
  await ok("/api/resets/claim", { method: "POST", body: { token: newer, new_password: memberPassword } });
  await fail("/api/me", { session: memberCookie }, 401, "authentication_failed");
  memberCookie = cookie((await ok("/api/login", { method: "POST", body: { username: "member", password: memberPassword } })).response);
  await fail(`/api/admin/accounts/${owner.id}/reset-data`, { method: "POST", session: memberCookie }, 403, "permission_denied");
  await fail(`/api/admin/accounts/${member.id}/reset-data`, { method: "POST", session: ownerCookie, origin: null }, 403, "origin_rejected");
  await ok(`/api/admin/accounts/${member.id}/disable`, { method: "POST", session: ownerCookie });
  await fail("/api/me", { session: memberCookie }, 401, "authentication_failed");
  await fail("/api/login", { method: "POST", body: { username: "member", password: memberPassword } }, 401, "authentication_failed");
  const disabledBefore = (await ok("/api/admin/accounts", { session: ownerCookie })).data.accounts.find(a => a.id === member.id);
  const disabledReset = (await ok(`/api/admin/accounts/${member.id}/reset-data`, { method: "POST", session: ownerCookie })).data;
  assert.equal(disabledReset.id, member.id);
  assert.equal(disabledReset.enabled, false);
  assert.equal(disabledReset.role, "member");
  assert.equal(disabledReset.study, false);
  assert.equal(disabledReset.username, disabledBefore.username);
  assert.equal(disabledReset.provisioning_state, "ready");
  assert.ok(disabledReset.storage.collection_bytes > 0);
  assert.equal(disabledReset.storage.media_bytes, 0);
  assert.equal(disabledReset.storage.total_bytes, disabledReset.storage.collection_bytes);
  assert.deepEqual(disabledReset, (await ok("/api/admin/accounts", { session: ownerCookie })).data.accounts.find(a => a.id === member.id));
  await fail("/api/login", { method: "POST", body: { username: "member", password: memberPassword } }, 401, "authentication_failed");
  assert.equal((await ok("/api/me", { session: ownerCookie })).data.id, owner.id);
  await ok(`/api/admin/accounts/${member.id}/delete`, { method: "POST", session: ownerCookie });
  await fail(`/api/admin/accounts/${member.id}/delete`, { method: "POST", session: ownerCookie }, 404, "route_not_found");
  assert.deepEqual((await ok("/api/admin/accounts", { session: ownerCookie })).data.accounts.map(a => a.id), [owner.id]);

  const out = await ok("/api/logout", { method: "POST", session: secondCookie });
  assert.equal(out.data, null);
  assert.match(out.response.headers.get("set-cookie"), /Max-Age=0$/);
  await ok("/api/logout", { method: "POST", session: secondCookie });
  await fail("/api/me", { session: secondCookie }, 401, "authentication_failed");
  assert.equal((await ok("/api/me", { session: ownerCookie })).data.id, owner.id);

  // The shared client budget is intentionally exercised last; no
  // fixture-only time travel, sleeps, private endpoints or limiter bypasses.
  let limited = false;
  for (let n = 0; n < 21; n++) {
    const result = await send("/api/login", { method: "POST", body: { username: "nonexistent", password: "synthetic bad password" } });
    if (result.status === 429) {
      assert.equal(result.value.error?.code, "rate_limited");
      assert.match(result.response.headers.get("retry-after") ?? "", /^[1-9][0-9]*$/);
      limited = true;
      break;
    }
    assert.equal(result.status, 401);
    assert.equal(result.value.error?.code, "authentication_failed");
  }
  assert.equal(limited, true);
}
