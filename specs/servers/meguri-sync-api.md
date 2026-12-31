# Meguri Sync API

Spec: servers/meguri-sync-api
Requirements: Antoine, 2026-12-28 and 2026-12-31 (`docs/process/standing-decisions.md`, "Meguri Sync API")
Anki: none
Scenarios: server/tests/api_keys.rs, server/tests/submit_reviews.rs, server/tests/mcp_oauth.rs, server/src/mcp_transport/api_tests.rs, server/web/tests/browser/api-keys.spec.ts

An application or script connects to the synced collection of one account with an API key, or with an OAuth connection that the account holder approved (Antoine, 2026-12-31). It gets the tools of the [collection MCP](meguri-collection-mcp.md) over plain HTTP. This interface adds no collection behavior of its own. Native server only: the Worker has neither keys nor these routes.

## P1. Keys

A key belongs to one account and has a name and one access, `read` or `read_write`. They mean the same as the two choices of M10, version 2: `read` includes the collection download and preview media, `read_write` includes management. There is no finer scope, and a key's access never changes.

A key is `meguri_` followed by 43 base64url characters that carry 256 random bits. The server returns it once, when it is created, and stores only a digest. An account has at most 20 keys. Names are trimmed, 1 to 64 characters without control characters, and need not be unique.

The server records when a valid key was last presented, also for a write it may not make, at most once an hour. Failing to record it never fails the request.

A key works until one of these ends it:

- the account holder revokes it;
- an administrator disables the account, which ends its keys for good, or deletes it;
- an operator restores a safety point offline (M12), which ends every credential of that account.

A grant of the MCP (M3) is the other credential of this interface. It keeps its own rules: consent, 15-minute access tokens, rotating refresh, expiry after 30 days without use, and an end at a password change, revocation or removal of its client. Any application can ask for one (M19).

A key has no expiry. **A key is separate from sign-in.** Changing, setting, removing or resetting the password, adding or removing a passkey, signing out, signing out everywhere, local administrator recovery and restarting the server all keep it. So do a collection reset, a backup restore from the browser and a full collection replacement; the key then acts on the new collection. Some of these events still end work in progress. A change, removal or reset of the password, signing out everywhere, administrator recovery, a collection reset, a backup restore and a full replacement make earlier cursors, revisions, previews, download tickets and prepared uploads stale, and a restart ends cursors, revisions, tickets and prepared uploads and can make a preview stale. They answer `conflict`, `invalid_input` or an unavailable credential, as in M3, and the application starts that step again. Setting a first password, adding or removing a passkey and signing out of one browser end nothing.

Revocation takes the account's publication barrier like a grant's (M3). When it returns, no write of that key can still commit.

## P2. Requests

`POST /api/v1/{tool}` calls the tool of that name. The body is the tool's arguments as a JSON object, with the schema, limits and rules of the MCP tool, including the optional `purpose` (M17). An empty body means no arguments. Refuse a query string with `invalid_input`, so arguments never enter a URL. Send `Content-Type: application/json` with a body, and the key as `Authorization: Bearer <key>`. Every published native tool is available under its own name, and a new tool appears here without further work.

`create_note`, `edit_note`, `store_media` and `submit_reviews` ([M18](meguri-collection-mcp.md#m18-submitted-reviews)) save at once. Management tools keep their two steps: a preview returns `plan_id`, and `apply_changes` commits it (M12). File bytes use the existing `/api/mcp/media-upload` and `/api/mcp/collection-download` with the temporary credentials the tools return.

The key also works as the bearer of `/mcp`, for MCP clients that accept a fixed token. An OAuth access token of `/mcp` is accepted here with the same meaning: its canonical resource stays `<origin>/mcp`, version 2 `read` and `read_write` equal the two accesses of a key, and an older limited writer keeps its limits (M10). A bearer of exactly the form of an access token is checked as one; every other bearer is checked as a key. Neither credential authorizes sync, the browser API or the management of keys.

The API is for servers, scripts and native applications. It sends no CORS headers, and refuses a request whose `Origin` is not the server's own, so a key is not usable from another website's pages.

`GET /api/v1/openapi.json` returns an OpenAPI 3.1 description generated from the published tools, with both credentials. It is public and holds nothing about accounts.

## P3. Responses

Success is 200 with the tool's structured result as the body: the object that MCP returns in `structuredContent`, without the MCP envelope or its guidance text. Supported preview media is in the top-level member `preview_media`, under the size rules of M11.

Every failure is `{"error":{"code","message",...}}` with the members of the MCP tool error:

| Status | Codes |
|---|---|
| 400 | `invalid_input` |
| 401 | `invalid_key`, with `WWW-Authenticate: Bearer`; `invalid_token`, with the challenge of M2 |
| 403 | `read_only_key`, `origin_rejected`; `insufficient_scope`, with the challenge of M2 |
| 404 | `unknown_tool`, `not_found` |
| 405 | `method_not_allowed`, with `Allow` |
| 408, 413, 415 | `request_timeout`, `request_too_large`, `unsupported_content_type` |
| 409 | `conflict`, `attachment_conflict` |
| 422 | `result_too_large`, `no_matching_cards`, `unsupported_collection`, `attachment_invalid`, `attachment_unavailable` |
| 500 | `internal_error` |
| 503 | `busy` with `Retry-After: 1`, `upload_capacity`, `review_capacity`, `safety_unavailable`, `unavailable` |

A missing, malformed, unknown or revoked key all answer the same `invalid_key`. An expired, revoked or unknown access token answers `invalid_token`, and one without the needed access `insufficient_scope`. A key sent without its prefix has the form of an access token and answers `invalid_token`. The credential is checked before the body is read. A `busy` write did not commit. `internal_error` after `apply_changes` is uncertain: repeat the same plan and `request_id`, or read the receipt. After `submit_reviews`, send the same request again.

`submit_reviews` answers 200 when it handled the request, also when it refused some or all of the reviews. Read each `status`.

API and MCP requests share the 12 admission slots, body limit, body deadline and queue of M1 and M5. Native sync keeps its priority.

## P4. Logs

The rules of M3, M15 and M17 apply. The client label of a key is `api-key`, and that of a grant its client ID, as for `/mcp`; the connection tag groups the calls of one key or grant. Never log a key, its name or its ID.

## P5. Managing keys in the browser

| Method and path | Authority; input | Result `data` |
|---|---|---|
| GET `/api/me/api-keys` | Current browser session | `{account_id,keys:[{id,name,access,created_at,last_used_at}]}`, oldest first; `last_used_at` is null before the first use |
| POST `/api/me/api-keys` | Recently verified session (W13.4); `{name,access}` | 201 `{account_id,key,details}`: the key itself, once, and its list entry |
| POST `/api/me/api-keys/{id}/revoke` | Current browser session; `{}` | `{account_id}`, also when the key is absent or belongs to another account |

The original session is rechecked in the committing transaction. A 21st key is 409 `api_key_limit`. `/api/status` reports `api_keys: true` on a server that has them.

Connection shows an "API keys" card below MCP connections when the server has them. It gives the API address with a copy action, a list with each key's name, access, creation date and last use, and a form with a name and a choice between Read, the default, and Read + Write. Creating a key asks for recent proof like a sign-in code. The new key is shown once with a copy action and the notice that it cannot be shown again; leaving the page discards it. Revoking asks for confirmation and names the key. Texts that list what a password change or signing out everywhere ends also say that API keys keep working. Accessibility, focus and account-change rules are those of W10.
