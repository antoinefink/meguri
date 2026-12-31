// SPDX-License-Identifier: MIT
export type Identity = { id: string; username: string; role: "admin" | "member" };
export type Me = Identity & { server_url: string; study?: boolean };
export type AccountStorage = { collection_bytes: number; media_bytes: number; total_bytes: number };
export type CollectionBackup = { id: string; created_at: number; kind: "daily" | "weekly" | "monthly" | "before_restore"; size_bytes: number };
export type BackupHistory = { account_id: string; backups: CollectionBackup[] };
export type BackupRestore = { account_id: string };
export type Account = Identity & { enabled: boolean; provisioning_state: "provisioning" | "ready"; storage?: AccountStorage | null };
export type GeneratedLink = { url: string; expires_at: string };
export type Passkey = { id: string; name: string; created_at: string; last_used_at: string | null; synced: boolean; usable: boolean };
export type Security = { account_id: string; password: boolean; passkeys: Passkey[]; verified_until: string | null };
export type Verification = { verified_until: string };
export type AppCode = { code: string; expires_at: string };
export type ApiKeyAccess = "read" | "read_write";
export type ApiKey = { id: string; name: string; access: ApiKeyAccess; created_at: string; last_used_at: string | null };
export type MCPAccess = "read" | "read_write" | "manage";
// client_host: nobody reviewed this client; its name is only its own claim (M19).
export type MCPGrant = { id: string; client_name: string; client_host?: string; access: MCPAccess; created_at: string; permission_version?: number; allow_media?: boolean };
export type MCPGrants = { account_id: string; grants: MCPGrant[] };
export type MCPRevocation = { account_id: string };
export type MCPAuthorization = { username: string; client_name: string; client_host?: string; redirect_host: string; access_options: MCPAccess[]; permission_version?: number };
export const accessLabel: Record<MCPAccess, string> = { read: "Read", read_write: "Read + Write", manage: "Read + Write" };
export const mcpDescriptions = {
  read: "View notes, cards, decks, note types, review history and stats. Download your full collection database. Receive synced images and audio for card previews, including files named directly in drafts.",
  read_write: "Everything in Read, plus add, edit and delete notes, upload images, audio and PDFs, and make bulk changes. Manage decks, note types, templates and scheduling, including deleting decks. Record reviews from other applications.",
};
export const legacyMCPDescriptions: Record<MCPAccess, string> = {
  read: "Read notes, cards and review history, see decks and note types, and download the full collection database.",
  read_write: "Read and download your collection database, add and edit notes, and attach images, audio and PDFs. Bulk changes, deletion and collection management are not included.",
  manage: "Read and download your collection database, add and edit notes, attach images, audio and PDFs, make bulk changes, delete notes, and change decks, templates and scheduling.",
};
export type ErrorField = "username" | "password" | "token" | "current_password" | "new_password" | "confirmation" | "name";
export class ApiError extends Error {
  constructor(public code: string, public status = 0, public field: ErrorField | undefined = undefined) { super("Account request failed"); }
}
export function parseBackupHistory(value: unknown, expectedAccount: string): CollectionBackup[] {
  if (!value || typeof value !== "object" || !("account_id" in value) || typeof value.account_id !== "string"
    || !value.account_id.length || !("backups" in value)) throw new ApiError("invalid_response");
  if (value.account_id !== expectedAccount) throw new ApiError("stale_authority");
  value = value.backups;
  const ids = new Set<string>();
  if (!Array.isArray(value) || !value.every(item => {
    if (!item || typeof item !== "object" || typeof item.id !== "string" || !item.id.length || ids.has(item.id)
      || !["daily", "weekly", "monthly", "before_restore"].includes(item.kind)
      || !Number.isInteger(item.created_at) || !Number.isFinite(new Date(item.created_at * 1000).getTime())
      || !Number.isSafeInteger(item.size_bytes) || item.size_bytes < 0) return false;
    ids.add(item.id); return true;
  })) throw new ApiError("invalid_response");
  return value;
}
const time = (value: unknown) => typeof value === "string" && Number.isFinite(Date.parse(value));
export function isPasskey(value: unknown): value is Passkey {
  return record(value) && typeof value.id === "string" && value.id.length > 0 && typeof value.name === "string" && time(value.created_at)
    && (value.last_used_at === null || time(value.last_used_at)) && typeof value.synced === "boolean" && typeof value.usable === "boolean";
}
export function parseSecurity(value: unknown): Security {
  if (!record(value) || typeof value.account_id !== "string" || !value.account_id || typeof value.password !== "boolean"
    || !Array.isArray(value.passkeys) || !value.passkeys.every(isPasskey)
    || new Set(value.passkeys.map(passkey => passkey.id)).size !== value.passkeys.length
    || (value.verified_until !== null && !time(value.verified_until))) throw new ApiError("invalid_response");
  return value as Security;
}
function isApiKey(value: unknown): value is ApiKey {
  return record(value) && typeof value.id === "string" && value.id.length > 0 && typeof value.name === "string"
    && (value.access === "read" || value.access === "read_write") && time(value.created_at) && (value.last_used_at === null || time(value.last_used_at));
}
export function parseApiKeys(value: unknown, account: string): ApiKey[] {
  if (!record(value) || typeof value.account_id !== "string" || !Array.isArray(value.keys) || !value.keys.every(isApiKey)) throw new ApiError("invalid_response");
  if (value.account_id !== account) throw new ApiError("stale_authority");
  return value.keys;
}
export function parseNewApiKey(value: unknown, account: string): { key: string; details: ApiKey } {
  if (!record(value) || typeof value.account_id !== "string" || typeof value.key !== "string" || !/^meguri_[A-Za-z0-9_-]{43}$/.test(value.key) || !isApiKey(value.details)) throw new ApiError("invalid_response");
  if (value.account_id !== account) throw new ApiError("stale_authority");
  return { key: value.key, details: value.details };
}
const fields: readonly string[] = ["username", "password", "token", "current_password", "new_password", "name"];
export async function api<T>(path: string, body?: object, signal?: AbortSignal, expectedAccount?: string): Promise<T> {
  let response: Response;
  try {
    response = await fetch(path, { method: body === undefined ? "GET" : "POST", credentials: "same-origin", cache: "no-store", redirect: "error",
      headers: { ...(body === undefined ? {} : { "Content-Type": "application/json" }),
        ...(expectedAccount === undefined ? {} : { "X-Meguri-Expected-Account": expectedAccount }) },
      ...(body === undefined ? {} : { body: JSON.stringify(body) }),
      ...(signal ? { signal } : {}) });
  } catch { throw new ApiError("connection_lost"); }
  return responseData<T>(response);
}
async function responseData<T>(response: Response): Promise<T> {
  let value: { data?: T; error?: {code?: unknown; field?: unknown} };
  try { value = await response.json(); } catch { throw new ApiError("invalid_response", response.status); }
  if (!response.ok) {
    const field = value?.error?.field;
    throw new ApiError(typeof value?.error?.code === "string" ? value.error.code : "invalid_response", response.status,
      typeof field === "string" && fields.includes(field) ? field as ErrorField : undefined);
  }
  if (!value || !Object.hasOwn(value, "data")) throw new ApiError("invalid_response", response.status);
  return value.data as T;
}
export function asError(error: unknown): ApiError { return error instanceof ApiError ? error : new ApiError("internal_error"); }
export function errorMessage(error: ApiError, claim = false): string {
  const messages: Record<string, string> = {
    backup_storage_permanent: "A permanent destination is already saved. Refresh status to view it.",
    backup_storage_unavailable: "Storage could not be verified. Check the endpoint, bucket, region and permissions, then refresh status before trying again.",
    authentication_failed: "Sign-in could not be verified. Check your credentials and sign in again.",
    permission_denied: "This action requires an administrator. Return to Connection or ask your administrator.",
    origin_rejected: "This server rejected the page origin. Open its configured HTTPS address and try again.",
    capability_invalid: "This link or setup token is unavailable. It may have expired or already been used. Try signing in, or ask the operator for a new link.",
    username_unavailable: "That username is unavailable. Choose another username and submit again.",
    claim_in_progress: "This claim is reserved with earlier credentials. Submit the original username with the same password or passkey, or ask the operator for help.",
    verification_required: "Confirm it’s you, then try again.",
    proof_rejected: "That could not be confirmed. Try again.",
    passkey_invalid: "The passkey could not be saved. Create it again.",
    passkey_exists: "This passkey is already in use on this server. Create a different one.",
    passkey_limit: "This account already has 20 passkeys. Remove one before adding another.",
    api_key_limit: "This account already has 20 API keys. Revoke one before creating another.",
    last_sign_in_method: "This is your only way to sign in. Add another one first.",
    password_exists: "This account already has a password. Reload the page to change it.",
    sole_administrator: "The sole enabled, ready administrator cannot be disabled or reset this way. Use password settings or local operator recovery.",
    stale_authority: "Your permission changed while this request was running. Sign in again before continuing.",
    validation_failed: "Check the marked field and submit again.",
    rate_limited: "Too many attempts. Wait at least five minutes before submitting again.",
    provision_unavailable: "Account storage is not ready. Keep the same credentials for an explicit retry, or contact the operator.",
    storage_unavailable: "Storage is unavailable. The result is not confirmed. Contact the operator before trying again.",
    admission_closed: "This server is not accepting account changes. Contact the operator.",
    busy: "The collection is busy syncing. Wait for sync to finish, then try this action again.",
    collection_busy: "The collection is busy syncing. Wait for sync to finish, then try this action again.",
    invalid_request: "The request could not be read. Reload the page before submitting again.",
    unsupported_content_type: "This page and server are incompatible. Reload or contact the operator.",
    request_too_large: "The request is too large. Check the field lengths.",
    route_not_found: "This operation is unavailable. Return to Connection or contact the operator.",
    internal_error: "The server could not complete the request. Contact the operator.",
    invalid_response: "The server response could not be confirmed. Contact the operator before trying again.",
    connection_lost: "The response was lost. No further request was sent automatically."
  };
  const message = messages[error.code] ?? messages.internal_error!;
  return message + (claim && ["connection_lost", "invalid_response", "storage_unavailable", "internal_error"].includes(error.code)
    ? " The claim may already have completed. An explicit retry can be unavailable after completion. Try signing in with the submitted credentials before asking for another link." : "");
}

// W12: string identities and account-bound browser collection operations.
export type BrowseState = "new" | "learning" | "review" | "suspended" | "buried";
export type BrowseFragment = { text: string; matched: boolean };
export type BrowseCard = { card_id: string; note_id: string; title: string; field: string | null; excerpt: BrowseFragment[]; deck: string; template: string; state: BrowseState; unavailable?: string };
export type BrowseNote = { note_id: string; note_type_id: string; fields: Record<string, string>; tags: string[]; revision: string };
export type BrowseDetail = { account_id: string; card: BrowseCard; note: BrowseNote; field_names: string[]; sibling_ids: string[]; confirmation: string; card_revision: string; lapses: number };
export type BrowsePage = { account_id: string; cards: BrowseCard[]; next_cursor: string | null; examined_through: string | null };
export type BrowseDeck = { deck_id: string; name: string; filtered: boolean; unavailable?: string };
export type BrowseNoteType = { note_type_id: string; name: string; field_names: string[]; unavailable?: string };
export type BrowseCatalog = { account_id: string; generation: string; decks: BrowseDeck[]; note_types: BrowseNoteType[]; next_cursor: string | null };
export type BrowseWrite = { account_id: string; note_id: string; revision: string };
export type BrowseScope = { query: string; field: string | null; deck_id: string | null; study_deck_id?: string; state?: BrowseState; flagged?: boolean };
export type BrowseSuspended = { account_id: string; card_id: string; revision: string; state: BrowseState };
type BrowseResponses = { catalog: BrowseCatalog; page: BrowsePage; detail: BrowseDetail | { account_id: string; card: BrowseCard & { unavailable: string } }; create: BrowseWrite; edit: BrowseWrite; delete: { account_id: string }; suspend: BrowseSuspended };
function record(value: unknown): value is Record<string, unknown> { return value !== null && typeof value === "object" && !Array.isArray(value); }
function strings(value: unknown): value is string[] { return Array.isArray(value) && value.every(item => typeof item === "string"); }
const exactId = (value: unknown): value is string => typeof value === "string" && /^[1-9][0-9]{0,18}$/.test(value);
const browseState = (value: unknown): value is BrowseState => typeof value === "string" && ["new", "learning", "review", "suspended", "buried"].includes(value);
function browseCard(value: unknown): value is BrowseCard {
  return record(value) && exactId(value.card_id) && exactId(value.note_id) && typeof value.title === "string"
    && (value.field === null || typeof value.field === "string") && typeof value.deck === "string" && typeof value.template === "string"
    && browseState(value.state) && (value.unavailable === undefined || typeof value.unavailable === "string")
    && Array.isArray(value.excerpt) && value.excerpt.every(part => record(part) && typeof part.text === "string" && typeof part.matched === "boolean");
}
export function parseBrowse<K extends keyof BrowseResponses>(kind: K, value: unknown, accountId: string): BrowseResponses[K] {
  if (!record(value) || typeof value.account_id !== "string") throw new ApiError("invalid_response");
  if (value.account_id !== accountId) throw new ApiError("stale_authority");
  const cursor = value.next_cursor === null || typeof value.next_cursor === "string";
  let valid = false;
  if (kind === "catalog") valid = typeof value.generation === "string" && cursor && Array.isArray(value.decks)
    && value.decks.every(deck => record(deck) && exactId(deck.deck_id) && typeof deck.name === "string" && typeof deck.filtered === "boolean" && (deck.unavailable === undefined || typeof deck.unavailable === "string"))
    && Array.isArray(value.note_types) && value.note_types.every(nt => record(nt) && exactId(nt.note_type_id) && typeof nt.name === "string" && strings(nt.field_names) && (nt.unavailable === undefined || typeof nt.unavailable === "string"));
  if (kind === "page") valid = cursor && (value.examined_through === null || exactId(value.examined_through)) && Array.isArray(value.cards) && value.cards.length <= 50 && value.cards.every(browseCard);
  if (kind === "detail") valid = (browseCard(value.card) && typeof value.card.unavailable === "string" && !("note" in value)) || browseCard(value.card) && !("unavailable" in value.card) && record(value.note) && value.card.note_id === value.note.note_id
    && exactId(value.note.note_id) && exactId(value.note.note_type_id) && typeof value.note.revision === "string"
    && strings(value.note.tags) && record(value.note.fields) && Object.values(value.note.fields).every(field => typeof field === "string")
    && strings(value.field_names) && value.field_names.every(name => Object.hasOwn((value.note as BrowseNote).fields, name))
    && strings(value.sibling_ids) && value.sibling_ids.every(exactId) && value.sibling_ids.includes(value.card.card_id)
    && typeof value.confirmation === "string" && typeof value.card_revision === "string" && !!value.card_revision
    && Number.isSafeInteger(value.lapses) && typeof value.lapses === "number" && value.lapses >= 0;
  if (kind === "edit" || kind === "create") valid = exactId(value.note_id) && typeof value.revision === "string";
  if (kind === "delete") valid = true;
  if (kind === "suspend") valid = exactId(value.card_id) && typeof value.revision === "string" && !!value.revision && browseState(value.state);
  if (!valid) throw new ApiError("invalid_response");
  return value as unknown as BrowseResponses[K];
}
export async function browseApi<K extends keyof BrowseResponses>(kind: K, body: object, accountId: string, signal?: AbortSignal): Promise<BrowseResponses[K]> {
  return parseBrowse(kind, await api<unknown>(`/api/me/browse/${kind}`, body, signal, accountId), accountId);
}
