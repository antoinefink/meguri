// SPDX-License-Identifier: MIT
// The browser half of W13's ceremonies. Import-free, so unit tests can load it.
export type CredentialHint = { id: string; transports: string[] };
export type PasskeyCreation = { challenge: string; rp_id: string; rp_name: string; user_id: string; username: string; exclude: CredentialHint[] };
export type PasskeyRequest = { challenge: string; rp_id: string; allow?: CredentialHint[] };
export type Registration = { name: string; client_data: string; authenticator_data: string; transports: string[] };
export type Assertion = { id: string; client_data: string; authenticator_data: string; signature: string; user_handle: string };
// What the server offers, what this browser can do, and whether this device can hold a passkey itself.
export type PasskeySupport = { server: boolean; use: boolean; create: boolean; device: boolean };
export const noPasskeys: PasskeySupport = { server: false, use: false, create: false, device: false };

// A challenge lasts ten minutes. Replace it while the person still has time to answer.
export const challengeLifetime = 5 * 60_000;
export const challengeExpiry = 10 * 60_000;
const ceremonyTimeout = 4 * 60_000;

export type PasskeyFailure = "cancelled" | "blocked" | "exists" | "unsupported" | "failed";
const messages: Record<PasskeyFailure, string> = {
  cancelled: "", blocked: "Choose Continue to create your passkey.",
  exists: "This device already has a passkey for this account.",
  unsupported: "This browser or device cannot create a passkey for Meguri. Try another one, or use a password.",
  failed: "Your browser could not finish with the passkey. Try again.",
};
export class PasskeyError extends Error {
  constructor(public reason: PasskeyFailure, message = messages[reason]) { super(message); }
}
// For a browser that refuses at once although a fresh click opened its dialog: another click cannot help.
export function refused(password = true): PasskeyError {
  return new PasskeyError("failed", `Your browser did not open its passkey dialog. Try another browser${password ? ", or use a password" : ""}.`);
}

export function encode(bytes: ArrayBuffer | Uint8Array): string {
  return btoa(Array.from(new Uint8Array(bytes), byte => String.fromCharCode(byte)).join("")).replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, "");
}
export function decode(value: string): Uint8Array<ArrayBuffer> {
  return Uint8Array.from(atob(value.replaceAll("-", "+").replaceAll("_", "/")), character => character.charCodeAt(0));
}

// Names published in passkeydeveloper/passkey-authenticator-aaguids, read 2026-12-24.
const providers: Record<string, string> = {
  "fbfc3007-154e-4ecc-8c0b-6e020557d7bd": "Apple Passwords",
  "dd4ec289-e01d-41c9-bb89-70fa845d4bf2": "iCloud Keychain",
  "ea9b8d66-4d01-1d21-3ce4-b6b48cb575d4": "Google Password Manager",
  "adce0002-35bc-c60a-648b-0b25f1f05503": "Chrome on Mac",
  "771b48fd-d3d4-4f74-9232-fc157ab0507a": "Edge on Mac",
  "b5397666-4885-aa6b-cebf-e52262a439a2": "Chromium",
  "08987058-cadc-4b81-b6e1-30de50dcbe96": "Windows Hello",
  "9ddd1817-af5a-4672-a2b9-3e3dd95000a9": "Windows Hello",
  "6028b017-b1d4-4c02-b4b3-afcdafc96bb2": "Windows Hello",
  "d3452668-01fd-4c12-926c-83a4204853aa": "Microsoft Password Manager",
  "53414d53-554e-4700-0000-000000000000": "Samsung Pass",
  "bada5566-a7aa-401f-bd96-45619a55120d": "1Password",
  "d548826e-79b4-db40-a3d8-11116f7e8349": "Bitwarden",
  "531126d6-e717-415c-9320-3d9aa6981239": "Dashlane",
  "50726f74-6f6e-5061-7373-50726f746f6e": "Proton Pass",
  "b84e4048-15dc-4dd0-8640-f4f60813c8af": "NordPass",
  "0ea242b4-43c4-4a1b-8b17-dd6d0b6baec6": "Keeper",
  "f3809540-7f14-49c1-a8b3-8f813b225541": "Enpass",
  "b78a0a55-6ef8-d246-a042-ba0f6d55050c": "LastPass",
  "fdb141b2-5d84-443e-8a35-4698c205a502": "KeePassXC",
  "eaecdef2-1c31-5634-8639-f1cbd9c00a08": "KeePassDX",
};
// The authenticator model follows the relying party hash, flags and counter.
export function passkeyName(authenticatorData: Uint8Array): string {
  const model = Array.from(authenticatorData.slice(37, 53), byte => byte.toString(16).padStart(2, "0")).join("");
  return providers[model.replace(/^(.{8})(.{4})(.{4})(.{4})(.{12})$/, "$1-$2-$3-$4-$5")] ?? "Passkey";
}
export function passkeyNameError(value: string): string | undefined {
  const name = value.trim();
  return name && [...name].length <= 64 && !/\p{Cc}/u.test(name) ? undefined : "Enter a name of 1 to 64 characters.";
}

function within<T>(promise: Promise<T>, milliseconds: number, otherwise: T): Promise<T> {
  return Promise.race([promise, new Promise<T>(resolve => setTimeout(() => resolve(otherwise), milliseconds))]);
}
export async function passkeySupport(server: boolean): Promise<PasskeySupport> {
  if (!server || typeof PublicKeyCredential !== "function" || !navigator.credentials) return { ...noPasskeys, server };
  const create = typeof AuthenticatorAttestationResponse === "function" && "getAuthenticatorData" in AuthenticatorAttestationResponse.prototype;
  let device = false;
  // Only a hint for the default choice: never let it hold up the page.
  try { device = create && await within(PublicKeyCredential.isUserVerifyingPlatformAuthenticatorAvailable(), 1000, false); } catch {}
  return { server, use: true, create, device };
}
export async function autofillAvailable(): Promise<boolean> {
  try { return await PublicKeyCredential.isConditionalMediationAvailable?.() === true; } catch { return false; }
}

export function passkeyError(error: unknown, elapsed: number): PasskeyError {
  if (error instanceof PasskeyError) return error;
  const name = error instanceof Error ? error.name : "";
  // Browsers report a refused prompt and a closed one alike. No one closes a prompt this fast.
  if (name === "NotAllowedError") return new PasskeyError(elapsed < 150 ? "blocked" : "cancelled");
  return new PasskeyError(name === "AbortError" ? "cancelled" : name === "InvalidStateError" ? "exists"
    : name === "NotSupportedError" || name === "ConstraintError" ? "unsupported" : "failed");
}
// A browser runs one ceremony at a time: a new one ends the one before it, such as waiting autofill.
let running: { controller: AbortController; done: Promise<void> } | null = null;
async function ceremony(start: (signal: AbortSignal) => Promise<Credential | null>, outer: AbortSignal): Promise<PublicKeyCredential> {
  const controller = new AbortController(), stop = () => controller.abort(), earlier = running;
  let finish!: () => void, began = 0;
  const mine = running = { controller, done: new Promise<void>(resolve => { finish = resolve; }) };
  outer.addEventListener("abort", stop);
  try {
    if (outer.aborted) stop();
    if (earlier) { earlier.controller.abort(); await within(earlier.done, 300, undefined); }
    controller.signal.throwIfAborted();
    began = performance.now();
    const credential = await start(controller.signal);
    controller.signal.throwIfAborted();
    if (!credential) throw new PasskeyError("cancelled");
    return credential as PublicKeyCredential;
  } catch (error) {
    throw controller.signal.aborted ? new PasskeyError("cancelled") : passkeyError(error, performance.now() - began);
  } finally {
    outer.removeEventListener("abort", stop); finish();
    if (running === mine) running = null;
  }
}
const descriptors = (hints: CredentialHint[]): PublicKeyCredentialDescriptor[] =>
  hints.map(({ id, transports }) => ({ type: "public-key", id: decode(id), transports: transports as AuthenticatorTransport[] }));

// Throws "blocked" when the browser wants a fresh click first, as after a verification step.
export async function createPasskey(creation: PasskeyCreation, signal: AbortSignal): Promise<{ id: string; registration: Registration }> {
  if (navigator.userActivation?.isActive === false) throw new PasskeyError("blocked");
  const credential = await ceremony(current => navigator.credentials.create({ signal: current, publicKey: {
    challenge: decode(creation.challenge), rp: { id: creation.rp_id, name: creation.rp_name },
    user: { id: decode(creation.user_id), name: creation.username, displayName: creation.username },
    pubKeyCredParams: [{ type: "public-key", alg: -7 }], attestation: "none", timeout: ceremonyTimeout,
    authenticatorSelection: { residentKey: "required", requireResidentKey: true, userVerification: "required" },
    excludeCredentials: descriptors(creation.exclude),
  } }), signal);
  const response = credential.response as AuthenticatorAttestationResponse;
  if (typeof response.getAuthenticatorData !== "function") throw new PasskeyError("unsupported");
  const data = new Uint8Array(response.getAuthenticatorData());
  return { id: encode(credential.rawId), registration: { name: passkeyName(data), client_data: encode(response.clientDataJSON),
    authenticator_data: encode(data), transports: (response.getTransports?.() ?? []).slice(0, 8) } };
}
// `account` stands in for the user handle that a security key may omit when `allow` names it.
export async function readPasskey(request: PasskeyRequest, signal: AbortSignal, { autofill = false, account = "" } = {}): Promise<Assertion> {
  const credential = await ceremony(current => navigator.credentials.get({ signal: current, ...(autofill ? { mediation: "conditional" as const } : {}), publicKey: {
    challenge: decode(request.challenge), rpId: request.rp_id, userVerification: "required", allowCredentials: descriptors(request.allow ?? []),
    ...(autofill ? {} : { timeout: ceremonyTimeout }),
  } }), signal);
  const response = credential.response as AuthenticatorAssertionResponse;
  return { id: encode(credential.rawId), client_data: encode(response.clientDataJSON), authenticator_data: encode(response.authenticatorData),
    signature: encode(response.signature), user_handle: response.userHandle ? encode(response.userHandle) : account };
}

// Optional tidying of the person's password manager. The server never depends on it.
type Signals = { signalUnknownCredential?: (value: object) => Promise<void>; signalAllAcceptedCredentials?: (value: object) => Promise<void> };
export async function forgetPasskey(rpId: string, credentialId: string): Promise<void> {
  try { await (PublicKeyCredential as unknown as Signals).signalUnknownCredential?.({ rpId, credentialId }); } catch {}
}
export async function keepOnlyPasskeys(rpId: string, userId: string, allAcceptedCredentialIds: string[]): Promise<void> {
  try { await (PublicKeyCredential as unknown as Signals).signalAllAcceptedCredentials?.({ rpId, userId, allAcceptedCredentialIds }); } catch {}
}
