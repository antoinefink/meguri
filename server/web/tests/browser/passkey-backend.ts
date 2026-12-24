// SPDX-License-Identifier: MIT
// A small stateful stand-in for W13 behind the ordinary compiled fixture. It checks every ceremony
// and signature, but it proves UI states only: server authority needs the real-server suites.
import { createHash, createPublicKey, randomBytes, verify } from "node:crypto";
import type { KeyObject } from "node:crypto";
import { expect } from "@playwright/test";
import type { BrowserContext, Page, Route } from "@playwright/test";

export const claimToken = "c".repeat(43), consentRequest = "r".repeat(43);
export const accountPassword = " Synthetic passkey password ";
const cookie = "__Host-meguri-session", bytes = (value: string) => Buffer.from(value, "base64url");
type Stored = { id: string; credential: string; key: KeyObject; name: string; created_at: string; last_used_at: string | null; synced: boolean; usable: boolean; transports: string[] };
type Failure = { status: number; code: string; field?: string } | "lost" | "lost-after";
type Body = Record<string, unknown>;

export class Backend {
  available = true; setupRequired = false; session = false;
  account = { id: randomBytes(32).toString("base64url"), username: "synthetic.owner", role: "member" };
  password: string | null = accountPassword;
  passkeys: Stored[] = []; verifiedUntil = 0; codes = 0; codeLifetime = 600_000;
  refused: string[] = [];
  calls: { path: string; body: Body | undefined }[] = [];
  // Answers for the next calls of a path. "lost" drops the request, "lost-after" drops only the answer.
  failures = new Map<string, Failure[]>();
  private challenges = new Map<string, string>();
  private claimed: string | null = null;
  constructor(public origin: string) {}

  nextClaim() { this.claimed = null; }
  count(path: string) { return this.calls.filter(call => call.path === path).length; }
  fail(path: string, ...failures: Failure[]) { this.failures.set(path, failures); }
  async signIn(context: BrowserContext, verified = true) {
    this.session = true; this.verifiedUntil = verified ? Date.now() + 600_000 : 0;
    await context.addCookies([{ name: cookie, value: "synthetic-session", url: this.origin, secure: true, httpOnly: true, sameSite: "Strict" }]);
  }
  private challenge(purpose: string) {
    const value = randomBytes(56).toString("base64url"); this.challenges.set(value, purpose); return value;
  }
  private accept(clientData: string, type: string, purpose: string) {
    const client = JSON.parse(bytes(clientData).toString()) as { type: string; challenge: string; origin: string; crossOrigin?: boolean };
    const found = this.challenges.get(client.challenge);
    return client.type === type && client.origin === this.origin && !client.crossOrigin && found === purpose ? client.challenge : null;
  }
  private flags(data: Buffer) {
    const hash = createHash("sha256").update(new URL(this.origin).hostname).digest();
    return data.subarray(0, 32).equals(hash) && (data[32]! & 5) === 5 ? data[32]! : null;
  }
  private register(body: Body, purpose: string): Stored | null {
    expect(Object.keys(body).filter(key => key !== "account_id").sort()).toEqual(["authenticator_data", "client_data", "name", "transports"]);
    const challenge = this.accept(body.client_data as string, "webauthn.create", purpose), data = bytes(body.authenticator_data as string), flags = this.flags(data);
    if (!challenge || !flags || !(flags & 64)) return null;
    const length = data.readUInt16BE(53), key = data.subarray(55 + length);
    // An ES256 key is a fixed CBOR map: type 2, algorithm -7, curve 1, x, y.
    expect(key.subarray(0, 10).toString("hex")).toBe("a5010203262001215820");
    this.challenges.delete(challenge);
    const id = randomBytes(8).toString("hex");
    return { id, credential: data.subarray(55, 55 + length).toString("base64url"), name: body.name as string, created_at: new Date().toISOString(), last_used_at: null,
      synced: Boolean(flags & 8), usable: true, transports: body.transports as string[],
      key: createPublicKey({ format: "jwk", key: { kty: "EC", crv: "P-256", x: key.subarray(10, 42).toString("base64url"), y: key.subarray(45, 77).toString("base64url") } }) };
  }
  private assertion(body: Body, purpose: string): boolean {
    expect(Object.keys(body).sort()).toEqual(["authenticator_data", "client_data", "id", "signature", "user_handle"]);
    const challenge = this.accept(body.client_data as string, "webauthn.get", purpose), stored = this.passkeys.find(item => item.credential === body.id);
    const data = bytes(body.authenticator_data as string), client = createHash("sha256").update(bytes(body.client_data as string)).digest();
    if (!challenge || !stored || body.user_handle !== this.account.id || this.flags(data) === null
      || !verify("sha256", Buffer.concat([data, client]), stored.key, bytes(body.signature as string))) return false;
    this.challenges.delete(challenge); stored.last_used_at = new Date().toISOString();
    return true;
  }
  private listed({ id, name, created_at, last_used_at, synced, usable }: Stored) { return { id, name, created_at, last_used_at, synced, usable }; }
  private hints() { return this.passkeys.map(({ credential, transports }) => ({ id: credential, transports })); }

  async attach(page: Page) {
    await page.route("**/oauth/consent*", async route => route.fulfill({ response: await route.fetch({ url: `${this.origin}/login` }) }));
    await page.route("**/api/**", async route => {
      const request = route.request(), path = new URL(request.url()).pathname;
      const body = request.method() === "POST" ? request.postDataJSON() as Body : undefined;
      this.calls.push({ path, body });
      if (path === "/api/password" || /^\/api\/me\/(security|verify|passkeys|password|app-code|sign-out-everywhere)(\/|$)/.test(path)) {
        // The page always names its account, and the server refuses to act on another one.
        const expected = request.headers()["x-meguri-expected-account"]; expect(expected, path).toBeTruthy();
        if (this.session && expected !== this.account.id) { this.refused.push(path); return this.send(route, 409, { error: { code: "stale_authority" } }); }
      }
      const failure = this.failures.get(path)?.shift();
      if (failure === "lost") return route.abort("connectionreset");
      if (failure === "lost-after") { this.answer(path, body ?? {}); return route.abort("connectionreset"); }
      if (failure) return this.send(route, failure.status, { error: { code: failure.code, ...(failure.field ? { field: failure.field } : {}) } });
      const [status, value] = this.answer(path, body ?? {});
      return this.send(route, status, status < 400 ? { data: value } : { error: { code: value } });
    });
  }
  private send(route: Route, status: number, value: object) {
    return route.fulfill({ status, contentType: "application/json", body: JSON.stringify(value),
      headers: this.session ? { "Set-Cookie": `${cookie}=synthetic-session; Path=/; Secure; HttpOnly; SameSite=Strict` } : {} });
  }
  private creation(purpose: string, user_id: string, username: string, exclude: object[]) {
    return { challenge: this.challenge(purpose), rp_id: new URL(this.origin).hostname, rp_name: "Meguri", user_id, username, exclude };
  }
  private answer(path: string, body: Body): [number, unknown] {
    if (path === "/api/status") return [200, { setup_required: this.setupRequired, passkeys: this.available }];
    if (!this.available && /passkey/.test(path)) return [404, "route_not_found"];
    const rp_id = new URL(this.origin).hostname, start = () => { this.session = true; this.verifiedUntil = Date.now() + 600_000; };
    switch (path) {
      case "/api/login":
        if (this.password === null || body.password !== this.password || body.username !== this.account.username) return [401, "authentication_failed"];
        start(); return [200, this.account];
      case "/api/passkeys/login/options": return [200, { challenge: this.challenge("login"), rp_id }];
      case "/api/passkeys/login": if (!this.assertion(body, "login")) return [401, "authentication_failed"]; start(); return [200, this.account];
      case "/api/passkeys/claim/options": {
        expect(body.token).toBe(claimToken); expect("username" in body).toBe(body.kind !== "reset");
        if (body.username === "taken.name") return [409, "username_unavailable"];
        if (this.claimed) return [409, "claim_in_progress"];
        const id = body.kind === "reset" ? this.account.id : randomBytes(32).toString("base64url"), name = body.kind === "reset" ? this.account.username : body.username as string;
        return [200, this.creation(`${body.kind as string}:${name}:${id}`, id, name, [])];
      }
      case "/api/setup": case "/api/invitations/claim": case "/api/resets/claim": {
        const kind = path === "/api/setup" ? "setup" : path === "/api/resets/claim" ? "reset" : "invite", registration = body.passkey as Body | undefined;
        expect(body.token).toBe(claimToken);
        if (!registration) {
          this.password = (kind === "reset" ? body.new_password : body.password) as string; this.passkeys = [];
          if (kind !== "reset") this.account = { ...this.account, username: body.username as string };
        } else {
          expect("password" in body || "new_password" in body).toBe(false); expect("account_id" in registration).toBe(kind !== "reset");
          // The same registration resumes a claim whose answer was lost.
          if (this.claimed !== JSON.stringify(registration)) {
            const id = kind === "reset" ? this.account.id : registration.account_id as string, username = kind === "reset" ? this.account.username : body.username as string;
            const stored = this.register(registration, `${kind}:${username}:${id}`);
            if (!stored) return [422, "passkey_invalid"];
            this.claimed = JSON.stringify(registration); this.account = { ...this.account, id, username }; this.password = null; this.passkeys = [stored];
          }
        }
        this.setupRequired = false; this.session = false; return [200, null];
      }
    }
    if (path === "/api/mcp/authorization/preview") return [200, { client_name: "Synthetic client" }];
    if (!this.session) return [401, "authentication_failed"];
    const verified = this.verifiedUntil > Date.now();
    const action = /^\/api\/me\/passkeys\/([^/]+)\/(rename|remove)$/.exec(path);
    if (action) {
      const stored = this.passkeys.find(item => item.id === action[1]);
      if (action[2] === "remove" && !verified) return [403, "verification_required"];
      if (!stored) return [404, "route_not_found"];
      if (action[2] === "rename") { stored.name = body.name as string; return [200, this.listed(stored)]; }
      if (this.password === null && !this.passkeys.some(item => item.usable && item !== stored)) return [409, "last_sign_in_method"];
      this.passkeys = this.passkeys.filter(item => item !== stored); return [200, null];
    }
    switch (path) {
      case "/api/me": return [200, { ...this.account, server_url: this.origin }];
      case "/api/me/mcp-grants": return [200, { account_id: this.account.id, grants: [] }];
      case "/api/me/security": return [200, { account_id: this.account.id, password: this.password !== null, passkeys: this.passkeys.map(item => this.listed(item)),
        verified_until: verified ? new Date(this.verifiedUntil).toISOString() : null }];
      case "/api/mcp/authorization/read": return [200, { username: this.account.username, client_name: "Synthetic client", redirect_host: "callback.test", access_options: ["read", "read_write"], permission_version: 2 }];
      case "/api/me/verify/passkey/options": return [200, { challenge: this.challenge("verify"), rp_id, allow: this.hints() }];
      case "/api/me/verify": case "/api/me/verify/passkey":
        if (path === "/api/me/verify" ? this.password === null || body.password !== this.password : !this.assertion(body, "verify")) return [403, "proof_rejected"];
        this.verifiedUntil = Date.now() + 600_000; return [200, { verified_until: new Date(this.verifiedUntil).toISOString() }];
      case "/api/password":
        if (body.current_password !== this.password) return [401, "authentication_failed"];
        this.password = body.new_password as string; this.session = false; return [200, null];
      case "/api/logout": this.session = false; return [200, null];
    }
    if (!/^\/api\/me\/(passkeys|password|app-code|sign-out-everywhere)/.test(path)) return [404, "route_not_found"];
    if (!verified) return [403, "verification_required"];
    switch (path) {
      case "/api/me/passkeys/options": return [200, this.creation("register", this.account.id, this.account.username, this.hints())];
      case "/api/me/passkeys": {
        const stored = this.register(body, "register");
        if (!stored) return [422, "passkey_invalid"];
        this.passkeys.push(stored); return [201, this.listed(stored)];
      }
      case "/api/me/password/set": if (this.password !== null) return [409, "password_exists"]; this.password = body.new_password as string; return [200, null];
      case "/api/me/password/remove": if (this.password === null || !this.passkeys.some(item => item.usable)) return [409, "last_sign_in_method"]; this.password = null; this.session = false; return [200, null];
      case "/api/me/sign-out-everywhere": expect(body).toEqual({}); this.session = false; return [200, null];
      case "/api/me/app-code": return [201, { code: `7K3QM-9TZXA-4H2PC-0000${++this.codes}`, expires_at: new Date(Date.now() + this.codeLifetime).toISOString() }];
    }
    return [404, "route_not_found"];
  }
}

// Chromium's software authenticator: a built-in one that keeps passkeys and verifies its holder.
export async function authenticator(page: Page, options: { synced?: boolean } = {}) {
  const session = await page.context().newCDPSession(page);
  await session.send("WebAuthn.enable");
  const { authenticatorId } = await session.send("WebAuthn.addVirtualAuthenticator", { options: { protocol: "ctap2", transport: "internal",
    hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true,
    ...(options.synced ? { defaultBackupEligibility: true, defaultBackupState: true } : {}) } });
  return {
    count: async () => (await session.send("WebAuthn.getCredentials", { authenticatorId })).credentials.length,
    remove: () => session.send("WebAuthn.removeVirtualAuthenticator", { authenticatorId }),
  };
}
