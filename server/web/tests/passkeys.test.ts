// SPDX-License-Identifier: MIT
import test from "node:test";
import assert from "node:assert/strict";
import { decode, encode, passkeyError, PasskeyError, passkeyName, passkeyNameError, passkeySupport } from "../src/passkeys.js";
import { api, ApiError, errorMessage, parseSecurity } from "../src/api.js";

test("binary ceremony values are unpadded base64url", () => {
  assert.equal(encode(Uint8Array.of(251, 255, 191)), "-_-_");
  assert.equal(encode(Uint8Array.of(1)), "AQ");
  assert.equal(encode(new Uint8Array()), "");
  for (let length = 0; length < 70; length++) {
    const bytes = Uint8Array.from({ length }, (_, index) => (index * 89 + length) % 256);
    assert.equal(encode(bytes), Buffer.from(bytes).toString("base64url"));
    assert.deepEqual(decode(encode(bytes)), bytes);
  }
});

test("a new passkey is named after the password manager that made it", () => {
  const data = (model: string) => Uint8Array.from([...new Uint8Array(37), ...Buffer.from(model.replaceAll("-", ""), "hex"), 9, 9]);
  assert.equal(passkeyName(data("fbfc3007-154e-4ecc-8c0b-6e020557d7bd")), "Apple Passwords");
  assert.equal(passkeyName(data("ea9b8d66-4d01-1d21-3ce4-b6b48cb575d4")), "Google Password Manager");
  assert.equal(passkeyName(data("bada5566-a7aa-401f-bd96-45619a55120d")), "1Password");
  // Some browsers withhold the model.
  assert.equal(passkeyName(data("00000000-0000-0000-0000-000000000000")), "Passkey");
  assert.equal(passkeyName(new Uint8Array(37)), "Passkey");
});

test("passkey names follow the server's limits", () => {
  for (const name of ["Mac", " Work laptop ", "é".repeat(64), "\u{1f511}".repeat(64)]) assert.equal(passkeyNameError(name), undefined);
  for (const name of ["", "   ", "a".repeat(65), "one\ntwo", "a\u007fb"]) assert.ok(passkeyNameError(name));
});

test("a dismissed browser dialog is not an error", () => {
  const reason = (name: string, elapsed = 2000) => passkeyError(new DOMException("", name), elapsed).reason;
  assert.equal(reason("NotAllowedError"), "cancelled");
  assert.equal(reason("AbortError", 1), "cancelled");
  assert.equal(new PasskeyError("cancelled").message, "");
  // Without a recent click the browser refuses at once, before anyone could dismiss anything.
  assert.equal(reason("NotAllowedError", 20), "blocked");
  assert.equal(reason("InvalidStateError"), "exists");
  assert.equal(reason("NotSupportedError"), "unsupported");
  assert.equal(reason("SecurityError"), "failed");
  for (const kind of ["blocked", "exists", "unsupported", "failed"] as const) assert.doesNotMatch(new PasskeyError(kind).message, /webauthn|credential/i);
});

test("passkeys stay off without server support or a capable browser", async () => {
  const off = { use: false, create: false, device: false };
  assert.deepEqual(await passkeySupport(false), { server: false, ...off });
  assert.deepEqual(await passkeySupport(true), { server: true, ...off });
});

test("sign-in methods are read strictly", () => {
  const passkey = { id: "one", name: "Mac", created_at: "2026-12-01T00:00:00Z", last_used_at: null, synced: true };
  const value = { account_id: "a", password: true, passkeys: [passkey], verified_until: null };
  assert.deepEqual(parseSecurity(value), value);
  for (const wrong of [null, [], { ...value, account_id: "" }, { ...value, password: 1 }, { ...value, verified_until: "soon" }, { ...value, passkeys: [passkey, passkey] },
    { ...value, passkeys: [{ ...passkey, synced: undefined }] }, { ...value, passkeys: [{ ...passkey, created_at: "" }] }]) assert.throws(() => parseSecurity(wrong), ApiError);
});

test("passkey failures have their own words and name field", async () => {
  const general = errorMessage(new ApiError("internal_error"));
  for (const code of ["verification_required", "proof_rejected", "passkey_invalid", "passkey_exists", "passkey_limit", "last_sign_in_method", "password_exists"]) assert.notEqual(errorMessage(new ApiError(code)), general);
  const original = globalThis.fetch;
  globalThis.fetch = async () => new Response(JSON.stringify({ error: { code: "validation_failed", field: "name" } }), { status: 422 });
  try { await assert.rejects(api("/api/me/passkeys/one/rename", { name: "" }), (error: unknown) => error instanceof ApiError && error.field === "name"); }
  finally { globalThis.fetch = original; }
});
