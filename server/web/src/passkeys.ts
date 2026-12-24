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

// The first free name. The person can change it later.
export function nextPasskeyName(taken: string[]): string {
  let name = "Passkey";
  for (let number = 2; taken.includes(name); number += 1) name = `Passkey ${number}`;
  return name;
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
export async function createPasskey(creation: PasskeyCreation, signal: AbortSignal, name = nextPasskeyName([])): Promise<{ id: string; registration: Registration }> {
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
  return { id: encode(credential.rawId), registration: { name, client_data: encode(response.clientDataJSON),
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
