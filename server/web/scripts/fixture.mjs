// SPDX-License-Identifier: MIT
// Synthetic local fixture only; the executable retains its production origin policy.
import { spawn, execFileSync } from "node:child_process";
import { createServer, request as httpsRequest } from "node:https";
import { request as httpRequest } from "node:http";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { createHash, generateKeyPairSync, randomBytes, randomUUID, sign } from "node:crypto";
import { once } from "node:events";
const binary = "/binary/meguri-sync-server", output = "/out";
const packaged = process.argv[2] === "package";
const children = [], servers = [];
let stopping = false;
async function stop(code) {
  if (stopping) return;
  stopping = true;
  for (const server of servers) server.close();
  const exited = children.map(child => child.exitCode !== null ? Promise.resolve() : once(child, "exit"));
  for (const child of children) child.kill("SIGTERM");
  const timer = setTimeout(() => { for (const child of children) child.kill("SIGKILL"); process.exit(code); }, 5000);
  await Promise.allSettled(exited);
  clearTimeout(timer);
  process.exit(code);
}
process.on("SIGTERM", () => void stop(0));
process.on("SIGINT", () => void stop(0));
function api(origin, path, body, cookie = "") {
  return new Promise((resolve, reject) => {
    const request = httpsRequest(origin + path, { rejectUnauthorized: false, method: body === undefined ? "GET" : "POST",
      headers: { Origin: origin, ...(cookie ? { Cookie: cookie } : {}), ...(body === undefined ? {} : { "Content-Type": "application/json" }) } }, response => {
      const chunks = [];
      response.on("data", chunk => chunks.push(chunk));
      response.on("error", reject);
      response.on("end", () => {
        if (response.statusCode < 200 || response.statusCode >= 300) return reject(new Error(`Synthetic API ${path} returned ${response.statusCode}`));
        try { resolve({ data: JSON.parse(Buffer.concat(chunks)).data, cookie: response.headers["set-cookie"]?.[0]?.split(";")[0] }); }
        catch { reject(new Error("Invalid synthetic API response")); }
      });
    });
    request.setTimeout(15000, () => request.destroy(new Error("Synthetic request timed out")));
    request.on("error", reject);
    request.end(body === undefined ? undefined : JSON.stringify(body));
  });
}
// A software passkey holder for previews. Its keys are synthetic, live only as long as the fixture,
// and load into a browser's virtual authenticator from preview.json.
function passkeyHolder(origin) {
  const { privateKey, publicKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
  const { x, y } = publicKey.export({ format: "jwk" }), id = randomBytes(32), part = value => Buffer.from(value, "base64url");
  const key = Buffer.concat([Buffer.from("a5010203262001215820", "hex"), part(x), Buffer.from("225820", "hex"), part(y)]);
  // User present and verified, able to sync and synced.
  const data = (flags, rest = []) => Buffer.concat([createHash("sha256").update(new URL(origin).hostname).digest(), Buffer.from([0x1d | flags, 0, 0, 0, 0]), ...rest]);
  const client = (type, challenge) => Buffer.from(JSON.stringify({ type, challenge, origin, crossOrigin: false }));
  let userHandle = "";
  return {
    create({ challenge, user_id }, name) {
      userHandle = user_id;
      return { name, client_data: client("webauthn.create", challenge).toString("base64url"), transports: ["internal", "hybrid"],
        authenticator_data: data(0x40, [Buffer.alloc(16), Buffer.from([0, id.length]), id, key]).toString("base64url") };
    },
    get({ challenge }) {
      const authenticator = data(0), client_data = client("webauthn.get", challenge);
      const signature = sign("sha256", Buffer.concat([authenticator, createHash("sha256").update(client_data).digest()]), privateKey);
      return { id: id.toString("base64url"), client_data: client_data.toString("base64url"), authenticator_data: authenticator.toString("base64url"), signature: signature.toString("base64url"), user_handle: userHandle };
    },
    // The shape WebAuthn.addCredential takes in the DevTools protocol.
    credential: () => ({ credentialId: id.toString("base64"), isResidentCredential: true, rpId: new URL(origin).hostname, signCount: 0, backupEligibility: true, backupState: true,
      userHandle: Buffer.from(userHandle, "base64url").toString("base64"), privateKey: privateKey.export({ format: "der", type: "pkcs8" }).toString("base64") }),
  };
}
async function start(name, port) {
  const origin = `https://localhost:${port}`, root = packaged ? "/data/owner" : `/fixtures/${randomUUID()}`;
  if (!packaged) execFileSync(binary, ["init", root, origin], { stdio: "ignore" });
  const token = (await readFile(`${root}/state/setup-token`, "utf8")).trim();
  if (!packaged) {
  const child = spawn(binary, ["serve", root, origin, `127.0.0.1:${port + 1}`, "--trusted-peer", "127.0.0.1"], { stdio: ["ignore", "pipe", "pipe"] });
  children.push(child);
  // Wait for the actual executable's listening event, without request retries.
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("Synthetic server did not listen")), 30000);
    let text = "";
    child.stdout.on("data", chunk => { text += chunk; if (text.includes("listening ")) { clearTimeout(timer); resolve(); } });
    child.once("error", error => { clearTimeout(timer); reject(error); });
    child.once("exit", () => { clearTimeout(timer); reject(new Error("Synthetic server exited before readiness")); });
  });
  child.on("exit", () => { if (!stopping) void stop(1); });
  }
  // Never forward user-supplied proxy authority. The backend stays in the owned namespace.
  const proxy = createServer({ key: await readFile("/tmp/tls/key.pem"), cert: await readFile("/tmp/tls/cert.pem") }, (incoming, outgoing) => {
    // A spec can name its own synthetic client, so that its sign-ins do not
    // spend the attempt budget that the other specs share.
    const client = /^192\.0\.2\.\d{1,3}$/.test(incoming.headers["x-synthetic-client"] ?? "") ? incoming.headers["x-synthetic-client"] : "127.0.0.1";
    const headers = { ...incoming.headers, "x-forwarded-for": client, "x-forwarded-proto": "https" };
    delete headers["x-forwarded-host"]; delete headers["x-synthetic-client"];
    const upstream = httpRequest({ hostname: "127.0.0.1", port: packaged ? 8080 : port + 1, method: incoming.method, path: incoming.url, headers }, response => {
      outgoing.writeHead(response.statusCode, response.headers); response.pipe(outgoing);
    });
    upstream.on("error", () => { if (!outgoing.headersSent) outgoing.writeHead(502); outgoing.end(); });
    incoming.on("aborted", () => upstream.destroy());
    outgoing.on("close", () => upstream.destroy());
    incoming.pipe(upstream);
  });
  servers.push(proxy);
  proxy.listen(port, "0.0.0.0"); await once(proxy, "listening");
  const directory = `${output}/${name}`;
  await mkdir(directory, { recursive: true });
  const descriptor = { origin, setup_token: token };
  await writeFile(`${directory}/fixture.json`, JSON.stringify(descriptor, null, 2), { mode: 0o600 });
  return descriptor;
}
try {
  await mkdir("/tmp/tls");
  execFileSync("openssl", ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "7", "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1", "-keyout", "/tmp/tls/key.pem", "-out", "/tmp/tls/cert.pem"], { stdio: "ignore" });
  if (packaged) {
    // Exact-image mode supplies only the existing full browser journey. The
    // service owns its volume and process in its separate scratch container.
    await start("test", 18447);
  } else {
  const preview = await start("preview", 18443);
  const setup = await start("setup", 18445);
  const test = await start("test", 18447);
  const admin = { username: "preview.admin", password: "Synthetic admin password 2026" };
  const member = { username: "preview.member", password: "Synthetic member password 2026" };
  await api(preview.origin, "/api/setup", { token: preview.setup_token, ...admin });
  const login = await api(preview.origin, "/api/login", admin);
  const invitation = await api(preview.origin, "/api/admin/invitations", {}, login.cookie);
  await api(preview.origin, "/api/invitations/claim", { token: new URL(invitation.data.url).hash.slice(7), ...member });
  // Exercise member authentication as well as claim, without changing preview UI state.
  const memberLogin = await api(preview.origin, "/api/login", member);
  await api(preview.origin, "/api/me", undefined, memberLogin.cookie);
  // Beside the two password accounts: one with only a passkey, one with both.
  const passkeyAccounts = {};
  for (const [name, password] of [["preview.passkey", null], ["preview.both", "Synthetic both password 2026"]]) {
    const invite = await api(preview.origin, "/api/admin/invitations", {}, login.cookie), token = new URL(invite.data.url).hash.slice(7);
    const holder = passkeyHolder(preview.origin);
    if (password) {
      await api(preview.origin, "/api/invitations/claim", { token, username: name, password });
      const session = await api(preview.origin, "/api/login", { username: name, password });
      await api(preview.origin, "/api/me/passkeys", holder.create((await api(preview.origin, "/api/me/passkeys/options", {}, session.cookie)).data, "Synthetic keychain"), session.cookie);
    } else {
      const { data } = await api(preview.origin, "/api/passkeys/claim/options", { kind: "invite", token, username: name });
      await api(preview.origin, "/api/invitations/claim", { token, username: name, passkey: { ...holder.create(data, "Synthetic keychain"), account_id: data.user_id } });
    }
    // Exercise the passkey, not only its registration.
    const signedIn = await api(preview.origin, "/api/passkeys/login", holder.get((await api(preview.origin, "/api/passkeys/login/options", {})).data));
    const security = await api(preview.origin, "/api/me/security", undefined, signedIn.cookie);
    if (security.data.passkeys.length !== 1 || security.data.password !== Boolean(password)) throw new Error("Unexpected synthetic sign-in methods");
    passkeyAccounts[password ? "both" : "passkey_only"] = { username: name, ...(password ? { password } : {}), credential: holder.credential() };
  }
  const unusedInvite = await api(preview.origin, "/api/admin/invitations", {}, login.cookie);
  const accounts = await api(preview.origin, "/api/admin/accounts", undefined, login.cookie);
  const memberId = accounts.data.accounts.find(account => account.username === member.username).id;
  const reset = await api(preview.origin, `/api/admin/accounts/${memberId}/reset`, {}, login.cookie);
  await api(preview.origin, "/api/logout", {}, login.cookie);
  const identity = { binary_sha256: createHash("sha256").update(await readFile(binary)).digest("hex"),
    assets: JSON.parse(await readFile("/binary/assets.json", "utf8")),
    preview: { origin: preview.origin, admin, member, member_authenticated: true, ...passkeyAccounts, invite: unusedInvite.data, reset: reset.data },
    setup: { origin: setup.origin }, test: { origin: test.origin } };
  await writeFile(`${output}/preview.json`, JSON.stringify(identity, null, 2), { mode: 0o600 });
  }
  await writeFile(`${output}/ready`, "ready\n");
} catch (error) {
  // Do not put synthetic capability URLs or API bodies in ordinary service logs.
  await writeFile(`${output}/fixture-failure.txt`, "Synthetic fixture initialization failed; no readiness published.\n");
  console.error(error instanceof Error ? error.message : "Synthetic fixture initialization failed");
  await stop(1);
}
