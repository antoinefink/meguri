# Meguri Sync browser accounts

Spec: servers/meguri-sync-web
Requirements: Meguri Sync U2; R15, R19–R30, R33; F1, F2, F4–F6; AE1–AE3, AE7, AE8; KTD3, KTD4, KTD10–KTD13, KTD16
Anki: 26.09.3
Scenarios: conformance/scenarios/sync/server/ (planned; contract conformance/meguri-sync-server#C9)

## W1. Independent policy and interface scope

All rules in this file are **M**, original Meguri Sync product/security policy, using the classification in `sync/server-transport#T1`. They reproduce no reference web service. Current-client behavior is required only for the client instructions in W9 and is probed separately. The Anki header above identifies the neutral protocol baseline, not the author or license of this browser contract.

Serve a responsive browser-only React/shadcn interface and its locally compiled assets from the Rust service. Runtime requires no Node server, remote scripts, external fonts or assets. Adapt the login and minimal sidebar/account primitives with their required third-party notices. Ship setup, invitation, sign-in, Connection, Collection, Browse, account settings, reset, administrator accounts/invitations/reset-link screens and collection MCP consent. When W14 is available also ship Study, Deck, Review and Study settings. Exclude public registration, email delivery, social sign-in, telemetry dashboards and automatic transfers. The first administrator is also a member with an ordinary collection and connection page.

R33 applies to backend and frontend dependencies: use vetted external packages for a documented, justified need, lock their resolved graphs, and review licenses, security status and transitive dependencies before shipment. Retain required notices. Any existing core reuse must retain its audited ownership/license boundary; reused MPL modules keep their applicable terms and are not relabeled MIT. No Anki code reuse is permitted.

Forms have persistent visible labels, semantic controls, keyboard operation, visible focus, errors associated with their fields and an announced submission outcome. Busy state prevents duplicate local submission without trapping focus. Copy controls have text labels and announce completion; manual selection remains possible. Small screens preserve complete forms and usable account actions. A successful build alone supplies no browser/accessibility evidence.

## W2. Identity and credential values

An account has an immutable opaque random ID and unique canonical username. Usernames are 3–64 ASCII characters, lowercased after trimming ASCII surrounding whitespace, begin with a letter/digit and contain only letters, digits, `_`, `-`, `.`. No display-name/email field or username-renaming workflow is required. Account paths derive only from the ID. Browser and native login canonicalize username by this same rule. Validation errors name a field without echoing secrets.

New passwords contain 12–1,024 UTF-8 bytes after encoding. Preserve exact input: no trimming, normalization or silent truncation. Reject embedded NUL. Confirmation is a browser form check; the server validates the actual password. Existing login passwords are verified as supplied; do not reject a restored old password merely because current creation policy differs. Store salted Argon2id hashes, never reversible passwords. Initial parameters are 19,456 KiB memory, two iterations and one lane, 16 random-byte salt and 32-byte digest, with version/parameters stored for later upgrades. Hashing has at most two concurrent workers and a bounded queue of eight; exhaustion returns 429 before hashing. Hash rehash/credential issuance must compare the exact original hash revision and credential generation after slow work.

Use 32 cryptographically random bytes per setup/invitation/reset/session/hostkey secret, encoded as unpadded base64url. Only hashes of bearer secrets and their lifecycle metadata are stored; a copyable setup token lives in its protected local file until setup closes. Compare secret digests safely. Hostkeys are independent of browser sessions. Issuing a hostkey after native password verification does not authorize any browser endpoint. Native hostkeys remain usable until revoked; repeated logins may issue new keys without retaining plaintext keys. A password change/reset/recovery or disable increments credential generation and revokes all account sessions/hostkeys; signing out revokes only that browser session.

New browser logins create a session that expires 365 days after issuance. The dashboard calls `GET /api/me` on load and navigation. Once at least 24 hours have passed since issuance or the last renewal, this endpoint extends the session's expiry to 365 days after renewal. The first authenticated `GET /api/me` also extends a legacy 24-hour session while it is still valid. The daily interval then applies from that renewal.

At renewal, revalidate the original browser session and its credential generation. A session at or past its expiry, or a revoked session, cannot renew. Every successful `GET /api/me` sets the same session cookie with the security attributes in W3 and a `Max-Age` equal to the remaining server session lifetime in seconds. Use the same session secret when renewing the session and setting the cookie.

## W3. Browser transport and endpoint table

Production has one exact configured HTTPS public origin, without userinfo/query/fragment or a path prefix; it supplies the displayed native base URL. Serve HTTP behind the operator's external HTTPS proxy. Session cookie name is `__Host-meguri-session`, path `/`, Secure, HttpOnly, SameSite=Strict, no Domain. Use no URL/session local-storage bearer credentials. Return `Cache-Control: no-store` on account/API/capability pages and sensitive results, and `Referrer-Policy: no-referrer`. The Docker server may let browsers keep the public math library of W14.6, whose name is its digest. The capability page loads only local assets. Set a same-origin content security policy without arbitrary inline/eval scripts, disallow framing, and disable content-type sniffing. Permit the account page to load the W14.6 card frame with `frame-src 'self'` and to play card audio with `media-src 'self' blob:`. Only the separate frame document uses W14.6's sandbox policy on both servers.

All unsafe browser requests, including unauthenticated setup/login/invite/reset, require exactly one `Origin` header equal to the configured origin; missing, `null`, mismatched, malformed or repeated Origin is 403 before slow work or state change. Do not trust Host/Forwarded/X-Forwarded-Host to choose this origin. No permissive CORS or cross-origin credentials are enabled. Only configured proxy peers can influence the effective remote IP/proto; spoofed headers from any other peer are ignored. Native `/sync/` and `/msync/` use their own authentication and are excluded from browser-cookie authority. They must remain usable by native clients without browser Origin.

Browser APIs use UTF-8 JSON with `Content-Type: application/json`; reject unsupported types with 415. Maximum JSON body is 16 KiB and nesting depth 16; duplicate known members and unknown members are 400. Every declared field is required unless marked optional. Successful body is `{ "data": <result> }`. Error is `{ "error": { "code": <stable string>, "field": <optional field name> } }`, without raw exception or submitted value. Empty-result mutations use data null and HTTP 200; creations use 201. API paths never return the SPA document.

| Method/path | Authority and request | Result |
|---|---|---|
| GET `/api/status` | Public; no body | `{setup_required:bool,passkeys:bool,api_keys?:bool}`; no account existence or capability detail. `passkeys` follows W13.1 |
| POST `/api/setup` | Setup token; `{token,username}` with exactly one of `password` or `passkey` (W13.3) | Ready account identity `{id,username,role:"admin"}`; no automatic session |
| POST `/api/invitations/claim` | Invitation; `{token,username}` with exactly one of `password` or `passkey` (W13.3) | Ready member identity; no automatic session |
| POST `/api/login` | Public; `{username,password}` | `{id,username,role}` and session cookie |
| POST `/api/logout` | Current browser session; `{}` | null; clear cookie and revoke this session |
| GET `/api/me` | Current browser session | `{id,username,role,server_url,study:bool}` |
| POST `/api/me/study/<name>` | Current browser session, exact Origin and required expected account | W14.2 |
| GET `/api/me/storage` | Current browser session; no target argument | Own `{collection_bytes,media_bytes,total_bytes}` or null (unavailable); account derived exclusively from that session, with no other account data |
| GET `/api/me/mcp-grants` | Current browser session; no target argument | `{account_id,grants:[{id,client_name,access,created_at,permission_version?,allow_review?,allow_media?,allow_backups?}]}` for that account |
| POST `/api/me/mcp-grants/{id}/revoke` | Current browser session; `{}` | `{account_id}` of the revalidated requester after commit, including when the grant is absent or belongs to another account |
| GET, POST `/api/me/api-keys`; POST `/api/me/api-keys/{id}/revoke` | [P5](meguri-sync-api.md#p5-managing-keys-in-the-browser) | API keys, on the native server |
| POST `/api/mcp/authorization/preview` | Exact Origin; no browser session required; `{request}` | `{client_name}` from the registered client for a live pending request |
| POST `/api/mcp/authorization/read` | Current browser session; `{request}` | `{username,client_name,redirect_host,access_options,permission_version?}` bound to the current session |
| POST `/api/mcp/authorization/decide` | Same bound browser session; `{request,decision,permission_version?,allow_review?,allow_media?,allow_backups?}` with `decision` either `deny` or an offered access choice | `{redirect_to}` constructed from the validated OAuth callback |
| POST `/api/password` | Current browser session; `{current_password,new_password}` | null; revoke all own credentials and clear cookie |
| GET `/api/admin/accounts` | Current administrator browser session | `{accounts:[{id,username,role,enabled,provisioning_state,storage?}]}` ordered by canonical username/id; `storage` is `{collection_bytes,media_bytes,total_bytes}` or null (unavailable); never hash/token/session fields |
| POST `/api/admin/invitations` | Current administrator browser session; `{}` | `{url,expires_at}`; one-time secret-bearing result |
| POST `/api/admin/accounts/{id}/reset` | Current administrator browser session; `{}` | `{url,expires_at}`; replaces earlier resets for this target |
| POST `/api/admin/accounts/{id}/reset-data` | Current administrator browser session and exact Origin; `{}` | Fresh target account summary in the list shape, with measured empty SQLite storage and zero live media, or null storage if measurement is unavailable; ready members and administrators, including self/sole administrator |
| POST `/api/admin/accounts/{id}/disable` | Current administrator browser session; `{}` | null; retain all data; sole administrator protected |
| POST `/api/admin/accounts/{opaque_id}/delete` | Current administrator browser session and exact Origin; `{}` | null after purging the member; administrator targets are 403 permission_denied; absent targets are 404 route_not_found |
| POST `/api/resets/claim` | Reset capability; `{token}` with exactly one of `new_password` or `passkey` (W13.3) | null; replace every sign-in method and revoke old credentials; no automatic session |

Deletion accepts enabled or disabled ready members and provisioning members. Under the target's per-account publication barrier, revalidate the original administrator's current session, generation, role and enabled/ready state before commit. Persist a narrowly scoped cleanup intent for that opaque account before removing files; remove its identity, credential and relevant capability metadata, collection and media. Interrupted cleanup resumes on restart without restoring access or touching other accounts. Return 200 data null after the local purge completes. Disable remains a separate action retaining data. The Accounts deletion confirmation names the member and states that this permanently deletes server copies. W3 deletion is the explicit remote cleanup exception to W5's preservation of blocked provisioning reservations. A pending exact opaque ID may be retried by a current administrator; a completed absent ID returns 404. Recovery validates the entire pending journal before cleanup and leaves it untouched while restore admission is closed. Deletion covers current server data; already opened transfer snapshots may finish, and client copies or operator backups are outside its scope.

Approved Accounts data-reset policy (2026-11-21): Reset data is separate from password reset links, disable and deletion. It accepts every ready account, enabled or disabled, including an administrator resetting itself as the sole administrator. Permanently remove the selected account's entire server store, including all collection generations, staging and historical/unreferenced media blobs; provision the standard empty schema-18 collection and zero live media. Preserve opaque ID, username, role, enabled state, password/hash revision, credential generation, browser sessions, native hostkeys, MCP grants and other accounts. Device copies and operator backups are outside this operation. Subsequent new authenticated transfers may upload device data again.

When S3 storage is enabled, both operations remove the online backup history
as part of the local state change. Remote backup object reclamation continues
in the background and can retry after restart or an outage. The browser
confirmation explains the deferred remote cleanup. See
`servers/meguri-sync-backup-storage#S2`.

Before touching disk, under the target publication barrier and one short metadata transaction, revalidate the same original administrator session/generation/role and enabled/ready state, retire the normal round, bind a checked durable reset intent to the target directory's canonical device/inode, remove only its media metadata, reset its media cursor and advance a separate durable data epoch. The v5 reset journal has a target FK and is separate from account deletion. Release the metadata writer before recursive descriptor-relative quarantine cleanup. Retain the barrier in the blocking worker through purge, provisioning and result measurement, including caller cancellation. Commit a durable recreate phase after purge and parent sync but before provisioning: retry/startup in that phase can only resume provisioning and never purge recreated data. Do not clear the intent until the new stores are validated/durable. Validate the entire journal before recovery; only a validated pending reset permits a ready store to be missing. Recover admitted intents before ordinary ready-store validation; closed restore admission pauses all destructive recovery. Pending resets block target data access and competing deletion. Queued stale requests cannot become new purges after an intervening reset; a retry observed against a pending intent resumes only that reset.

Native and MCP authority capture the data epoch at admission and check it again at publication under the target barrier. Earlier uploads cannot republish wiped data. Bind streaming media to its original directory before receiving bytes so it cannot resolve a newly recreated store partway through an upload. These data fences preserve established credentials and browser sign-in. A reset returns the fresh target summary directly, including exact nonzero empty SQLite page count times page size, zero live media and their checked sum, or null storage when measurement is unavailable. No manual list fetch is required after this result.

The Accounts section integrates its accessible count beside Server accounts, with accessible initial loading and failure states and no Refresh accounts button. Each row has exactly one inline trailing Actions disclosure using the existing shadcn-derived Button and a dependency-free popover of ordinary buttons. Support keyboard opening, tab/arrow navigation, Escape closure, outside/focus dismissal and focus return to the trigger after Escape, cancellation or a surviving action. Group destructive Reset data, Disable and member-only Delete separately from Create reset link and confirm destructive choices. The reset confirmation names the account. It states that the reset permanently removes the collection and all media from the server and keeps the account and device copies. Keep current reset-link and disable/delete eligibility, outcomes and live announcements. After delete, focus the Server accounts heading and update its count. Prevent repeated submissions synchronously, preserve mobile wrapping and the existing Meguri React/shadcn visual system; add no dependencies. This approved policy supersedes W3's earlier “Existing account refresh is sufficient”, “No ... dropdown, extra account action” and “No ... migrations” restrictions only as necessary for this reset workflow and its durable safety metadata.

Identity `role` is `admin` or `member`; `enabled` is boolean; provisioning_state is `provisioning` or `ready`; times are RFC3339 UTC strings. IDs and URLs are strings. Only ready enabled accounts can authenticate or authorize operations. An administrator uses the same `/api/me` and member functions as anyone else. An administrator may create its own password reset link or disable itself if another enabled, ready administrator remains; Reset data has no such restriction. Creating/promoting administrators remotely is outside v1; local recovery can restore an existing administrator. Disable does not delete data or automatically re-enable after reset. A reset can change a disabled account's password but never grants access while disabled. No enabled toggle endpoint is added implicitly.

Storage describes current synced content. Collection bytes equal the active committed collection's SQLite page count times its page size. Read both values in one read-only snapshot through the existing safe schema opener. Media bytes count each unique blob that a live name references in that account once. Skip tombstones and unreferenced historical blobs. Total bytes are the checked sum. These measurements report synced content and exclude staging, SQLite sidecars and other service overhead.

The administrator list authenticates the caller and selects account identities and readiness in a metadata read. Release that read before measuring storage. The own-storage endpoint admits any current browser account and derives the target exclusively from its captured session in an authenticated metadata read. Release that read before using the same measurement as the administrator list. The administrator list measures ready accounts, including disabled ready accounts, one at a time.

The bounded blocking files worker holds the target's publication barrier from the pending-reset check and media read through active collection resolution and snapshot closure. Read media bytes through a metadata connection without taking a writer. The barrier makes both measurements reflect the same account state. If a reset completes first, both measurements use the replacement store. Hold one barrier at a time and release it before revalidating the original browser authority. Revalidate that authority before returning, even when storage is unavailable.

A pending reset or a failed measurement yields null storage. A provisioning row also has null storage. The administrator list still returns its account identities and actions. Missing storage means unavailable. The own-storage endpoint accepts no target parameter and exposes only the current account's storage. Storage measurements add no counters, filenames or guest exposure.

The existing Accounts rows show quiet, wrapping Collection / Media / Total values in human-readable SI units (for example 18 MB / 642 MB / 660 MB), including actual zero and accessible labels; unavailable values say Unavailable. Use the Actions disclosure and direct mutation results described above; omit manual account refresh. Keep account viewing/management primary, existing routes/actions, widths and locally hosted IBM Plex Sans type throughout the browser application. Use neutral light grays for surfaces, text, links, navigation states and focus, with restrained pomegranate-red primary actions and a narrow error/destructive distinction. The visible browser product name is Meguri in signed-in and auth lockups, the HTML title/noscript, setup and sign-in copy, loading and errors; preserve server/package/registry names and operational identifiers. Reuse the existing transparent local 64px pomegranate PNG beside visible Meguri text in the sidebar heading and centered auth brand, with empty alt and fixed modest dimensions; retain favicon links, asset bytes and policy. On signed-in pages the brand is a normal link labeled Meguri to the signed-in home, using the existing intercept helper while preserving modifier clicks and keyboard focus. It inherits the brand color, has no resting underline and retains visible focus. Keep the static auth lockup while signing in, setup, invitation or reset. The quiet account footer is one row with an original neutral identity glyph, fully wrapping username with complete DOM/accessibility text and native title, and one trailing sign-out icon button of at least 44×44 CSS pixels with keyboard focus, native title, accurate Sign out / Signing out… accessible name and normal pending disabled behavior. Remove only the Member/Administrator subtitle from signed-in account chrome on both layouts; preserve roles on administrator account records and wherever authorization needs them. Preserve the signed-in account group and logout callback. Each existing sidebar link retains its original decorative line icon and accessible name. Outside W14’s study activity, no charts, icon library or dependency is added; the approved Actions disclosure and Reset data action above are required.

Signed-in navigation on wide screens and for both roles is ordered Study when available, Collection, Browse, Connection, Security (named Password before W13), then Accounts and Backup storage for administrators only. Keep the desktop sidebar with its decorative icons and account footer; desktop usernames wrap. Study when available, otherwise Collection, is the signed-in home for successful credential sign-in (preserving the Signed in. notice), authenticated root visits and generic return-to-account actions. Connection keeps its own link and route; setup, unauthenticated routes and capability handling stay unchanged. After Skip to content, the brand leads keyboard order on both layouts.

At 48rem and narrower, use one bar (Antoine, 2026-12-28; `docs/design/decisions.md`) in this order: the brand mark linking home and still named Meguri, text-only links to the signed-in home and Browse, and a round Account menu button with the username's first character. The current link has a restrained dark underline; the button is filled while its menu is open or the current page is in it. The menu names the signed-in account, then lists the member pages that are not in the bar in the wide order, then Accounts and Backup storage under Administration for administrators only, then Sign out. It is a disclosure of ordinary links with their decorative icons, not an ARIA menu, and closed it adds no keyboard stop. Escape closes it from anywhere on the page and returns focus to the button; navigation, a press outside and moving focus elsewhere also close it. A press inside that moves no focus keeps it open, and Sign out shows its pending state there. Print pages without the navigation. Targets are at least 44 by 44 CSS pixels and the bar is one row at 320px. At 200% text the bar may wrap and the menu may scroll, without clipping or horizontal page scroll. The full username wraps in the menu and stays in the copyable Username field on Connection. Review keeps its own window without this bar.

Every signed-in account has a protected /collection page headed Collection and one Storage on server card. Show aligned accessible Collection database, Media and Total labels with actual readable byte values using the Accounts formatter. Null storage says Storage unavailable; loading, errors, session loss and navigation cancellation follow existing request behavior. Add no estimates, charts, filler or unnecessary buttons. Filled shared status/success outcomes have a quiet bordered banner with symmetric horizontal padding; errors have an accessible light error tint. Preserve wording, live announcements, focus and field links, capability handling and selected-text copy fallback, with no automatic disappearance or retries. Review rendered screens for layout changes and verify the resulting browser behavior before committing.

## W4. Initialization and first-admin delivery

The local initialization command takes exclusive data-root ownership and creates accounts state plus a durable singleton setup capability. It creates the setup-token file with owner-only permissions 0600 in an owner-only directory, using exclusive creation and no following links.

On successful first initialization, print the one-time setup code, protected file path and configured public setup URL to the operator's console. This output must be available through Docker logs when initialization runs in the container. Keep that output private until the first administrator claims setup. Routine `serve` starts, repeated initialization attempts and HTTP GET requests must not reveal the code. This narrow console exception follows Antoine's explicit 2026-11-15 request; other capabilities and credentials remain excluded from logs. The operator can also read the protected file locally and enter the code into the setup page.

A crash between state and file publication is an incomplete initialization requiring explicit local repair, never silent `serve` reinitialization. The local repair can rotate the unclaimed setup token under the lock while invalidating the older one. The setup token has no time expiry before successful claim, but can be locally rotated.

Setup page accepts the token manually or from fragment `#token=<value>`; promptly remove a received fragment via browser history replacement and retain it only in page memory. GET/navigation loads cannot consume it. `GET /api/status` reports setup_required until the first account reaches ready; valid in-progress reservation still prevents a second setup claim. Successful ready publication closes first-admin setup durably and removes the local token file when possible. If unlink fails, the stored capability is already consumed so the stale file cannot redeem. Later setup visits route to login; posting setup still cannot create another administrator.

## W5. Capability lifecycle and provisioning

Capabilities carry kind, secret hash, expiry where applicable, issuer account ID/credential generation where applicable, optional target ID and lifecycle state. Invitations live seven days; reset links thirty minutes; expiry is checked at committing time against UTC and is exclusive (`now >= expires_at` is expired). A newer reset transaction invalidates every earlier reset for that target, including unclaimed links. Capability creation revalidates the original administrator session/generation/role and enabled state in the committing transaction. Reset claims also require the recorded issuer authority still current; disable/password revocation invalidates outstanding capabilities it issued. A reset's target generation must match its issue-time generation. These checks cannot be bypassed by a slow password hash.

| State/event | Result |
|---|---|
| Available, valid authority, invalid username/password or username conflict | 422 field error or 409 username_unavailable; remains available, no account or partial reservation |
| Available, expired/replaced/revoked/invalid secret | 403 capability_invalid; no state change |
| Available, valid setup/invitation claim | Atomic durable reservation: capability, canonical username, hashed password and newly generated account ID become one provisioning identity |
| Provisioning, retry with same capability and same username/password proof | Resume only its reserved identity; never allocate a second ID or change credentials |
| Provisioning, different credentials or username | 409 claim_in_progress; original reservation stays |
| Provisioning, filesystem creation fails | 503 provision_unavailable; reservation persists for retry/startup resume; access remains closed |
| Provisioning, completed stores validated and durable | Atomic ready publication consumes capability and admits the reserved identity; setup also closes the singleton |
| Consumed, retry/new redemption | 403 capability_invalid; no new account |

Claiming does password hashing before the short reservation transaction and then rechecks capability, authority, expiry and username uniqueness. Reserved password hashes are not replaced on retries. A retry verifies its supplied password against that reserved hash before any resumption. Startup may finish the reserved identity without plaintext password, but it rechecks expiry/revocation/issuer authority before ready publication. A reservation whose authority expires/revokes becomes permanently unavailable for access; preserve its reserved identity without silently releasing the username for another redemption. Local diagnostics identify the opaque blocked reservation for operator repair; W3 member deletion is the sole remote cleanup exception; it never applies to administrators.

Invitations produce member identities only. Concurrent same-capability claims select one reservation; concurrent different-capability claims for the same username select one identity and leave the losing available capability unclaimed. Reset has no filesystem provisioning phase: verify the new password, revalidate capability/issuer/target generation under the target publication barrier, replace hash and increment generation, consume the reset and invalidate all other target resets atomically, then acknowledge. Reset never changes data, username, role or enabled state. Every operation uses the publication barriers in `sync/server-lifecycle#L4`.

## W6. Session and authority races

Login proves the exact hash revision and credential generation read before hashing; before session/hostkey creation, recheck both plus ready/enabled. If any changed, return a generic authentication failure and issue nothing. Password change additionally verifies current password and that the submitting session remains current. Its original session, password proof and revision must still be valid at commit. Administrator actions revalidate their original actor authority in the same transaction as capability creation or account revocation. A concurrent reset/disable cannot turn stale authority into a newly issued capability.

Browser sign-out is idempotent for a formerly valid cookie: clear it even if already revoked, without revoking another session. Other unauthenticated account APIs return 401 authentication_failed; member attempts to administer return 403 permission_denied. Native 403 is independent of these browser outcomes. A disabled account, unknown username or bad password returns the same 401 authentication_failed browser result and the same native 403 result. No response distinguishes whether a guessed username exists.

## W7. Attempt budgets and failure outcomes

Bound password/capability attempts with expiring entries (in memory on the native server, durable in the Worker): per effective client IP, twenty attempts in a rolling five minutes; per canonical username or capability digest, ten attempts in five minutes. Count failed and successful attempts in these sensitive routes, never ordinary authenticated sync chunks. An effective client is one IPv4 address (including its IPv4-mapped IPv6 form) or one IPv6 /64 network. Hold at most 10,000 distinct limiter entries in each of five separate pools: clients, usernames, signed-in accounts, capabilities, and pending-upload clients (`meguri-collection-mcp`); when one is full, refuse its new entries with 429 rather than growing unbounded. A full capability pool alone never blocks a password sign-in. A client's twenty-attempt budget covers sign-ins and capabilities together. A process restart may clear these budgets, but never revives revoked/consumed credentials. Responses use Retry-After seconds for exhausted budgets. Limiter keys and logs never hold plaintext capability/password values. The Worker identifies the client only from the address Cloudflare sets at its edge, never from a forwarding header a client can supply. An installation-wide ceiling there of 200 attempts in five minutes bounds password-hashing cost, so one client cannot lock out others. Changing a password while signed in spends only a separate budget of ten attempts in five minutes for that account; it and revoking a client's access never depend on an attempt budget or limiter pool that anonymous requests can spend. In the Worker, requests from a signed-in account spend that account's own request-rate allowance, never one shared with anonymous requests. Apply a client's budget before adding any username or capability entry, and leave no partial charge after a refusal. Setup/invite/reset and native login use the same bounded sensitive-work admission, with no password hash for a clearly invalid/expired capability.

Errors are authentication_failed (401), permission_denied/origin_rejected/capability_invalid (403), username_unavailable/claim_in_progress/sole_administrator/stale_authority/busy (409), validation_failed (422 with field), rate_limited (429), provision_unavailable/storage_unavailable/admission_closed (503), invalid_request (400), unsupported_content_type (415), request_too_large (413), route_not_found (404), or internal_error (500). Secret failure text remains generic. A malformed capability and an expired/consumed one share capability_invalid. Name validation/conflict never consumes an available capability. A storage failure cannot be reported as a completed claim/reset/disable/delete. Internal diagnostics contain opaque IDs and phase/outcome only.

Changed 2026-11-21: account-metadata storage work runs in a bounded set of slots shared by browser, native sync and MCP requests. Each storage job that finds every slot busy waits up to five seconds for one; a job still without a slot fails with storage_unavailable (503), or, for a per-account storage measurement, leaves that value unavailable as above. A request may run several such jobs. A burst of ordinary requests is not overload. Decided by Claude (coordinator) under Antoine's permission of 2026-11-20, after independent review.

For W14 use 503 for `study_unavailable`, `fsrs_prepare_failed` and `clock_inconsistent`, 404 for `not_found` and 409 for `session_gone`, `generation_changed`, `collection_busy`, `fsrs_policy_pending`, `preset_unsupported`, `note_conflict` and `undo_unavailable`. These study errors distinguish which recovery to offer. Use HTTP 200 with a data result for `changed`, `not_current` and `no_cards`.

## W8. Link handling and operator recovery

Generated invitation/reset URLs use exactly the configured public origin and `/invite#token=<value>` or `/reset#token=<value>`. Tokens are returned only on successful explicit administrator creation and shown in a copyable control; listing accounts never recovers them. Do not consume them on GET, prefetch, validation or fragment parsing. Clear a token fragment promptly before any navigation; never put the token in a query, referer, external navigation, localStorage or normal log. The claim sends it only in the protected POST body. Users share links themselves outside this service; no message is sent by the application.

Local operator recovery runs while service is stopped under the stable data-root lock. It selects an existing administrator by opaque ID, receives a new password through protected local input, validates and hashes it, increments generation/revokes all credentials and capabilities relevant to the account, and keeps every collection/media byte. It may restore that administrator to enabled, but cannot create an anonymous remote bypass. Restore-admission recovery additionally requires the explicit review/open step in `sync/server-lifecycle#L5`; ordinary password repair cannot silently reopen a restored service. No remote forgotten-password email flow exists.

## W9. Connection instructions and evidence

The Connection page for members and administrators shows the configured native server URL, username, and how to sign in a native client: the account password when the account has one, or an app sign-in code (W13.6). Omit the password-replacement notice from Connection. Antoine's 2026-11-19 product decision supersedes the on-page client-guidance requirement: remove the entire Client guidance card, including version-specific pending-verification blocks and its general migration paragraph. Follow W3’s Meguri brand link, capability-dependent navigation and account chrome without a role subtitle on both layouts. Use the signed-in home under W3, keeping Connection as an explicit tab and route and preserving username/full-text access and sign-out order. The desktop footer remains anchored with about .5rem bottom inset and a full 44×44 CSS pixel sign-out target. On narrow screens, follow W3: a compact two-row white header with brand and right-aligned account/sign-out above equal-width text-only links, hidden decorative navigation icons and a dark active rule. Preserve visible focus and at least 44×44 CSS pixel targets, complete normal-size tab labels at 320px and wrapping at 200% text zoom. Apply W3’s mobile username ellipsis and full-text access rule; keep desktop navigation and username wrapping unchanged.

Exact client menu labels, endpoint fields, first transfer/migration and restore actions for Desktop 26.09.4 and AnkiMobile 26.10 still require C4/C8/C10 evidence. Until verified, withhold release acceptance; do not fabricate client steps from memory. Removing on-page guidance does not waive migration safety: initial/full transfer uses the client's explicit confirmation, media may complete after collection transfer, and backups are retained before replacing data. Do not instruct copying a live SQLite file between clients. An account with no cards can still contain valuable metadata/media; migration never infers safety to overwrite from card count. The compiled interface verification covers F1/F2/F4/F6, all W3 endpoints, keyboard and accessible error flows, no demo links, the private HTTPS proxy's cookies/Origin behavior, setup races, invitation conflicts and each revocation publication phase. `sync/server-lifecycle#L5,L6` owns F5's additional stopped-service/client recovery evidence.

## W10. MCP consent and connections

After validating the OAuth request, [M2](meguri-collection-mcp.md#m2-discovery-client-identity-and-authorization) redirects to the local `/oauth/consent` page with an opaque pending request handle in its fragment. Clear the fragment promptly and hold the handle only in page memory. Before sign-in, a same-origin preview can read only the registered client name for a live pending request. The preview never binds or consumes the request, issues a code or grant, or returns a username, scopes, callback or OAuth state. Apply W3's no-store policy and W7's attempt limits to preview. Absent, invalid, expired and consumed handles share the same generic failure. Bound pending records and attempts using expiring state.

Use one shared shadcn sign-in card for the signed-out credential form. Show the verified client name in its introductory sentence at normal body-text size when preview returns it. Use generic sign-in copy while it is unavailable. A bare, invalid, expired, consumed or stale request shows the existing return-to-client message. Resume the request after sign-in succeeds. An authenticated same-origin read binds the pending request to that exact browser session and credential generation. Each later read or decision requires the same live binding. W3 applies to every consent API and page.

Use one compact shadcn consent card with the signed-in Meguri username, verified client name and exact callback hostname. Show the permitted access choices as compact stacked rows in a labeled radio group. Keep each description with its choice and let text wrap on narrow screens. Offer only choices covered by the validated request under [M10](meguri-collection-mcp.md#m10-collection-management-and-access). Default to `read` even when every choice is available.

- `read` (“Read”) includes reading and downloading the collection database, including notes, cards and review history. On native version 2 explain that the client can receive synced images and audio referenced by saved cards or named directly by drafts.
- `read_write` (“Read + Write”) also allows adding and editing notes and attaching files. On native version 2 explain bulk changes, deletion and changes to decks, note types, templates and scheduling.

For native consent return integer `permission_version` 2. The browser echoes it in the decision, including denial, only when returned. Never offer a separate management option or media checkbox. The native server accepts omission for limited unversioned decisions or denial. The Worker stays unversioned and offers only its supported features. Reject unsupported versions, `manage` decisions and requests to enable optional domains without consuming the request. Legacy domain booleans are optional and must be false if present in an unversioned decision. Version 2 decisions must omit `allow_media` and cannot enable other domains.

Version 2 native grants include integer `permission_version` 2 and omit all domain flags. Show included preview media for both choices. Legacy and Worker grants omit it. Optional grant booleans default to false. On connections and revocation show the actual approved access. Label historical `manage` as Read + Write and indicate whether it includes preview media (`allow_media`). Describe unversioned `read` and `read_write` as text-only for previews and spell out limited editing rights. Require a new approval for broader access.

Provide visible Allow and Deny actions and explain how to sign in to a different account by restarting from the client. The decision commits once and then navigates the browser to the server-built callback. Page reads, reloads and concurrent decisions cannot approve, deny or issue more than once.

Add an “MCP connections” section to Connection with the canonical MCP URL and a labeled copy action. Use compact rows with each grant's client, granted access, date created and Revoke action. Let rows wrap on narrow screens. Keep actions keyboard operable with visible focus and targets of at least 44×44 CSS pixels. When there are no current grants, keep the heading and copyable URL without an empty-state message or grant list. A grant's Revoke action opens a confirmation showing the specific client and permission. Confirmed revocation takes the target account's publication barrier before the metadata writer under `sync/server-lifecycle#L4`. Recheck the original browser session, credential generation and grant ownership in the committing transaction. Revocation takes effect before the success response and is serialized with MCP collection writes under [M3](meguri-collection-mcp.md#m3-consent-tokens-and-revocation). Another account's grant IDs and absent identifiers return the same response. Browser data never includes credential material. Handle pending, failure and success states with the shared accessible forms, focus and live messaging. After successful revocation, return keyboard focus to the next available grant action or to the section when there are no grant actions left.

Verify the exact built browser flow in Chrome with generated accounts. Cover the verified name in the signed-out sign-in card, generic invalid or expired handling, signed-in entry, each available permission choice, denial, both empty and populated connection states, revoke confirmation and cancellation, success, and failure. Check keyboard operation, live status, focus recovery and narrow-width reflow. Verify the default and exact access label in the decision, grant list and revocation confirmation. Refuse a forged broader choice at the consent endpoint.

Show the approval account returned by the consent read that bound the pending request to its browser session and credential generation. If the session changes before a decision, clear the consent and show the restart message. Issue no code and navigate to no callback.

Show a grant list only when the response account matches the current screen account. Clear its controls, pending status and confirmation on account change, disregard stale results, and refresh identity on a response mismatch. Announce revocation only when the response and current screen both match the account that started the action. Test these rules by changing the session between identity lookup and consent, between consent read and Allow, and while grant-list and revoke requests are pending. Verify both mismatch and ordinary successful revocation.

## W11. Signed-in collection backup API

The signed-in collection history uses `sync/server-lifecycle#L9`. Both routes
inherit W1's session authentication, response envelope, no-store/security headers,
browser admission, query rejection and closing-body handling. The account comes
only from the captured browser session. The web client must send
`X-Meguri-Expected-Account` with the opaque account ID displayed by the tab on
both routes. Account IDs are the canonical unpadded URL-safe base64 encoding
of 32 bytes (43 characters, with canonical trailing bits). This is an equality
precondition, never an account selector: reject a well-formed different ID as
`stale_authority` (409) before staging, safety capture or any mutation.
Callers without this header retain session-scoped admission; malformed, comma-joined
or duplicate headers are `invalid_request` (400). Never echo the supplied ID. The client validates response `account_id` against
its displayed identity before rendering history or announcing success.

| Method and route | Input | Success `data` |
|---|---|---|
| `GET /api/me/backups` | No query | `{account_id: string, backups: [...]}`, with backups newest first of `{id: string, created_at: number, kind: "daily"\|"weekly"\|"monthly"\|"before_restore", size_bytes: number}` |
| `POST /api/me/backups/{id}/restore` | Strict JSON `{}` and exact configured Origin | `{account_id: string}` |

Times are Unix seconds and sizes are bytes. Empty history returns `{account_id, backups: []}`.
The restore ID is a single opaque path component. Unknown and foreign IDs both
return `route_not_found` (404) after authentication. Restore accepts the existing
JSON content type and body bounds and rejects extra fields, malformed bodies,
wrong content types and origins using existing errors. History is also available
to administrators for their own account only. Members cannot select an
administrator's history. History enumerates metadata; it does not open, hash or
read every saved database or media file. Restore verifies the selected database
and media payloads and reports corruption as `storage_unavailable` (503).
A same-account admitted restore excludes history for its entire operation,
including preparation, safety capture and cleanup, even if its HTTP caller
disconnects before durable intent. For authenticated, matching-account requests,
this in-process lease returns `busy` (409) before testing durable intent, for both
history and another restore. Authority and expected-account failures still take
precedence. Before acquiring the restore lease, cancellation of the HTTP caller
must prevent subsequent admission, even when its detached ingress worker remains
blocked. A fresh successful history response after that cancellation rules out
that request later creating a safety point or changing live state. Cancellation
and account lease acquisition share a strict linearization boundary; after
admission the worker finishes while retaining its ingress/root and restore leases.
Without an active restore lease, a pending durable reset/restore intent still
returns `storage_unavailable` (503).
A history snapshot excludes restore admission until its rows have been read.
Normal daily capture and work on independent accounts do not exclude history.
A second restore or a live state changed since safety capture produces `busy`
(409). Failures never disclose private
paths or media names. Existing browser credentials survive successful restore.
No web request is required for daily scheduling, and opening history does not
trigger a native collection download or alter stamps.


## W12. Browse the signed-in collection

Browse opens the member’s published collection using the browser session and the W3 request rules. Every Browse operation uses W11’s expected-account check. The client verifies the response account and clears account-specific state when identity changes. The desktop page keeps the result list beside the note editor. Compact detail navigation restores the list and query on return. Show one row per generated card, including siblings. Show the selected card’s template, deck and exact card and note IDs in Card info.

An empty query lists all cards within the chosen deck scope. A literal, case-insensitive query matches the text inside any note field. A named field limits matching to that field, and a deck filter limits the cards. A missing field has no match. A result shows the matched field name and an excerpt with the query text marked. Keep collection text inert in the account page. Paging must eventually deliver all matches in an unchanged collection even for sparse filters.

Adding a note selects a normal deck and note type, supplies fields and optional tags, and generates cards through the ordinary collection rules. Editing changes the shared fields or tags and preserves the active search. On a stale edit, explain the conflict and retain the proposed values. Deletion confirms the note and exact affected card count before removing the note and all siblings. A changed note or sibling set invalidates the confirmation. Successful writes propagate through normal incremental sync. A browser session can only read and change its own collection and must still be valid when a mutation commits.

When review card actions ship, add State beside Deck. Combine Any state, New, Learning, Review, Suspended, Buried or Flagged with existing filters before paging. Show deck and state in results, state and lapses in detail, and Suspend or Unsuspend card as appropriate. Recheck the selected card revision before changing it, publish through normal incremental sync and refresh the filtered results. Support links from a deck to all, suspended or buried cards. Never offer suspension during review without Browse unsuspension. For an edit initiated in review, accept the study session ID with the note revision. Check the original session, generation, current note and revision under the Browse writer and capture the W14.5 undo step in that same edit transaction. Reject stale bindings without writing. Ordinary Browse edits stay independent.

## W13. Passkeys

Antoine asked on 2026-12-24 that a passkey can be used instead of a password; the rules below are Claude's design for it. An account has a password, one or more passkeys, or both. This section extends W2, W3, W5 to W8, W10 and W11; where it is silent they apply unchanged. Both the native server and the Worker implement it. It follows the W3C Web Authentication Level 3 verification procedures.

### W13.1 Ceremony and verification

The relying party ID is the host of the configured public origin, and its name is Meguri. Passkeys are available when that host is a DNS name. When it is an IP address, `/api/status` reports `passkeys:false`, the interface shows no passkey control, and every endpoint for a passkey ceremony or a stored passkey returns `route_not_found`. The other account actions of W13.3 work and stay on offer there: reading the methods, verifying by password, app codes and signing out everywhere.

Registration requests a discoverable credential, required user verification, ES256 (-7) only, and `none` attestation. Attestation is not evaluated. The user handle is the 32-byte value whose unpadded base64url form is the account ID. The user name is the canonical username. Sign-in requests required user verification with an empty allow list, so no response reveals whether a username exists.

A challenge authenticates itself: a random nonce, the issue time and an HMAC-SHA256 over both and a context, under a server secret. The context binds the purpose and, where one exists, the capability digest, username, account ID, credential generation and browser session. It is valid for ten minutes and for one accepted ceremony. Issuing a challenge stores nothing. A server that loses its secret at restart only invalidates open ceremonies.

Accept a response only when all of the following hold:

- The client data is JSON of the expected type, with an authentic, unexpired and unused challenge for this exact context, the exact configured origin, and no `crossOrigin:true`.
- The authenticator data carries the SHA-256 of the relying party ID, user present and user verified. Backup state never appears without backup eligibility.
- A registration contains attested credential data with a credential ID of 16 to 1,023 bytes and a canonical ES256 COSE key whose point is on the curve. Trailing bytes are accepted only as flagged extension data.
- An assertion names a stored credential, its user handle is that credential's account, its ES256 signature verifies, and its backup eligibility matches registration.
- When either the stored or the received signature counter is nonzero, the received one is greater.

Any failure of an assertion is the same `authentication_failed` (401), whatever the cause, or `proof_rejected` (403) when it verifies a live session. A refused registration is `passkey_invalid` (422).

### W13.2 Stored values

A passkey stores an opaque ID, its account, the host name it was made for, credential ID, public key, signature counter, backup eligibility, transports, a name of 1 to 64 characters without control characters, the creation time and the last use. Credential IDs are unique on the server. An account has at most 20 passkeys. A passkey made for a former host name no longer works, stays listed so that it can be removed, and never counts as a way to sign in.

An account without a password is explicitly marked so. Its stored hash is of a secret that no one can sign in with: every password check refuses a marked account after spending the ordinary hashing work. Each browser session records when its holder last proved a sign-in method, and the passkeys that signed it in and last proved it, if any. Deleting an account removes all of these. Reset data keeps them.

### W13.3 Endpoints

`registration` is `{name,client_data,authenticator_data,transports}`; `assertion` is `{id,client_data,authenticator_data,signature,user_handle}`. Binary members and `challenge` are unpadded base64url. `transports` is a list of at most 8 strings; unknown ones are dropped. `creation` is `{challenge,rp_id,rp_name,user_id,username,exclude}`, where `exclude` lists `{id,transports}`. Unknown members are rejected as in W3.

| Method/path | Authority and request | Result |
|---|---|---|
| POST `/api/passkeys/claim/options` | Setup, invitation or reset capability; `{kind:"setup"\|"invite"\|"reset",token,username?}`, with `username` required except for `reset`, which forbids it | `creation` |
| POST `/api/passkeys/login/options` | Public; `{}` | `{challenge,rp_id}` |
| POST `/api/passkeys/login` | Public; `assertion` | `{id,username,role}` and session cookie |
| GET `/api/me/security` | Current browser session | `{account_id,password:bool,passkeys:[{id,name,created_at,last_used_at,synced,usable}],verified_until}`; `usable` is false for a passkey made for a former host name; passkeys oldest first; `last_used_at` and `verified_until` are null when absent or past |
| POST `/api/me/verify` | Current browser session; `{password}` | `{verified_until}` |
| POST `/api/me/verify/passkey/options` | Current browser session; `{}` | `{challenge,rp_id,allow:[{id,transports}]}` |
| POST `/api/me/verify/passkey` | Current browser session; `assertion` of the same account | `{verified_until}` |
| POST `/api/me/passkeys/options` | Recently verified session; `{}` | `creation` |
| POST `/api/me/passkeys` | Recently verified session; `registration` | 201 with the new passkey in the list shape |
| POST `/api/me/passkeys/{id}/rename` | Current browser session; `{name}` | The passkey in the list shape |
| POST `/api/me/passkeys/{id}/remove` | Recently verified session; `{}` | null |
| POST `/api/me/password/set` | Recently verified session of an account without a password; `{new_password}` | null |
| POST `/api/me/password/remove` | Recently verified session of an account with a password and a passkey; `{}` | null; revoke all own credentials and clear cookie |
| POST `/api/me/sign-out-everywhere` | Recently verified session; `{}` | null; revoke all own credentials and clear cookie |
| POST `/api/me/app-code` | Recently verified session; `{}` | 201 `{code,expires_at}` |

The `passkey` member of a claim is a `registration`. For setup and invitation it also carries `account_id`, the `user_id` that the options returned; the challenge authenticates it, and it becomes the account ID.

The page sends W11's `X-Meguri-Expected-Account` on every `/api/me` route above and on `/api/password`, so that a tab whose session was replaced by another account's cannot act on that account. It stays optional for other callers.

New errors are `verification_required` and `proof_rejected` (403), `passkey_invalid` (422), `passkey_exists`, `passkey_limit`, `last_sign_in_method` and `password_exists` (409). Unknown and foreign passkey IDs are both `route_not_found`. `proof_rejected` is a wrong password or passkey while verifying a session; unlike `authentication_failed`, the session is still good.

### W13.4 Recent verification

A session is recently verified for ten minutes after its holder signs in, or proves the password or a passkey of the same account again. Loading pages and renewing the session never extend it. A session from before this section is not recently verified. Adding or removing a sign-in method, signing out everywhere, creating an app sign-in code and creating an API key need it, so an unattended or stolen browser session cannot use them to give itself another way in. Administrator links and MCP consent keep their own rules and do not ask for it. The original session, credential generation and recency are rechecked in the committing transaction.

### W13.5 Lifecycle

Claiming with a passkey follows W5's reservation table. The Worker claims in one transaction, so it has no reservation to resume. The registration is verified, and its passkey stored, in the reserving transaction. A retry that repeats the same registration for the same capability and username resumes the reservation, even after the challenge has expired. A different registration, or a password, is `claim_in_progress`. Claims issue no session.

Adding a passkey or a first password revokes nothing. Changing or removing a password revokes every session, hostkey, MCP grant and capability as in W2, and keeps the passkeys. Removing a passkey revokes the sessions that were signed in or last verified with it, except the one asking; native clients and MCP connections stay. Signing out everywhere revokes the same credentials as a password change and keeps every sign-in method; it is how an account without a password cuts off an app. The only passkey of an account without a password cannot be removed. None of this ends an API key ([P1](meguri-sync-api.md#p1-keys)).

A claimed reset link and local operator recovery replace every sign-in method: they remove all existing passkeys, and leave only the new password or the new passkey. A disabled account cannot sign in with a passkey, and a reset still does not enable it.

### W13.6 App sign-in codes

Native and Anki-compatible clients ask for a username and a password. An app sign-in code lets them connect without one. It has 100 random bits, shown as four groups of five characters from the Crockford base32 alphabet. The client accepts it in the password field, ignoring case, spaces and hyphens. It works once, for its own account, for ten minutes. A new code, a password change or removal, removing a passkey, a reset or disabling the account ends the previous one. Only its hash is stored.

`hostKey` checks the password first. Otherwise a live code is consumed in the transaction that issues the hostkey. Every outcome does the same hashing work, spends the same budgets and has the same failure answer. A code never signs in a browser.

### W13.7 Attempt budgets

A passkey sign-in spends the client budget of W7 once, before any verification. Claim options spend the capability budget. Verifying a session, by password or passkey, spends the signed-in account's own budget. An account can add at most 50 passkeys within the ten minutes a challenge lives, removed ones included; more is `rate_limited`. Sign-in options spend nothing, because the browser asks for them on every visit to the sign-in form.

### W13.8 Interface

The sign-in card, also on MCP consent, offers `Sign in with a passkey` beside the username and password form. Where the browser supports it, passkeys also appear in the username field's autofill. Setup, invitation and reset let the person choose a passkey or a password, with the passkey first when the browser can create one. Closing the browser's passkey dialog is not an error.

The Security page shows whether the account has a password and lists its passkeys with their name, whether they are synced, when they were added and last used. It offers adding, renaming and removing passkeys, and setting, changing or removing the password. It explains a choice that is unavailable instead of failing on it. It also offers signing out everywhere, after a confirmation that names what ends. When an action needs recent verification, ask for the password or a passkey in place and then continue the action.

Connection offers an app sign-in code with its expiry, as the way in for accounts without a password and as an alternative for the others. A new passkey takes the first free name of `Passkey`, `Passkey 2` and so on, and the person can change it. Meguri keeps no list of authenticator models: the public one has no licence and is being withdrawn (read 2026-12-24). All of this keeps W1's accessibility rules and the existing visual system, and adds no dependency.

## W14. Online study

### W14.1 Availability and authority

The signed-in account's `study` flag controls all four pages. Missing means false during an upgrade. Offer study on the Docker server only when the scheduler, safe card renderer and saving path are available. Keep it off on Cloudflare until measured and approved there. When off, omit Study from navigation, send visits to its pages to Collection and return `study_unavailable` for authorized study calls. Only show working controls. Keep the existing setup, invitation, reset and MCP consent destinations.

Use exact SPA paths `/study`, `/study/deck?id=…`, `/study/session` and `/study/settings`. The deck ID is a query value. A review without a recoverable session returns to Study. Browser Back in review acts as Decks. Reload resumes on the question side. The frame in W14.6 is a separate document.

Links from Study to all, suspended or buried cards in Browse explicitly select the Study deck scope. Include cards whose current deck is the selected deck or any descendant. Keep the ordinary W12 Browse deck filter unchanged.

Apply W3 and W11 to every study request, including reads and retries. Require the exact Origin, browser cookie and `X-Meguri-Expected-Account`. Unlike W11, missing the expected account header is `invalid_request` (400). Malformed and mismatched values follow W11. Derive the target solely from that session. Recheck authority before release and publication. Never trust a client-supplied card, note or deck ID as evidence of ownership. On account change discard all old work including queued replies, media, frames, drafts and pending answers. Scope local preferences to the account and browser. Keep cards and pending answers only in memory.

### W14.2 Requests

All names below are POST under `/api/me/study/`. IDs are opaque strings. Study timestamps are Unix milliseconds. Use W3 JSON limits and envelopes, except that successful media is bytes.

| Name | Request | Result and effects |
|---|---|---|
| `overview` | `minutes_west` | Read generation, deck tree with limited counts, total, suspended and buried cards, waiting counts, estimated seconds, next learning and day instants, studied cards and time today and the last 26 weeks of activity. |
| `prepare` | `{generation}` from overview | Prepare FSRS for this generation if needed. Return null on success. |
| `start` | `generation`, `scope` with either `all:true` or `deck_id`, and `minutes_west` | Start or resume. Return session ID, generation, head, resume flag, distinct cards, answers, elapsed time and time limit. Only day unburying can change collection data. |
| `resume` | Nullable `session_id`, nullable `generation`, nullable `recovery` (either `scope` as for start or `practice_deck_id`), and `minutes_west` | Return `resumed` with the start result in `started`, or `displaced` or `expired`. |
| `refresh` | `session_id`, `minutes_west`, nullable `shown_card_id` | Read head, shown status (unchanged, relabelled, redrawn or gone), day change and last answer ID. |
| `answer` | `session_id`, `minutes_west`, `answer_id`, `card_id`, `state_token`, `render_key`, `rating`, `answered_at`, `taken_milliseconds` | Record one rating. Return outcome and head. An accepted answer includes day change, time limit and any leech effect. |
| `action` | `session_id`, `action_id`, typed `action` | Perform one W14.5 action and return the new head. |
| `undo`, `redo` | `session_id`, `step_id` | Apply that eligible step and return the new head. |
| `deck-action` | `generation`, `action_id`, `action` naming a deck and operation, `minutes_west` | Unbury both kinds in the deck tree (`sched/manual-ops#M5`, all), rebuild a filtered deck or return its cards home. |
| `custom` | `generation`, `action_id`, `deck_id`, `custom`, `minutes_west` | More new cards by count, review ahead or forgotten cards by days, or practice all. Return a started session or `no_cards`. |
| `card-info` | `card_id` | Read deck, note and card types, state, added time, due, interval, reviews, lapses and history. |
| `settings` | `changes`, `generation` and `minutes_west` for writes | To read, send an empty `changes` object and optionally `minutes_west`. Writes update only supplied synced settings and use the browser offset for rollover. |
| `end` | `session_id` | Forget the named session without a collection write. |
| `media` | `session_id`, `name` | Read a file under W14.6. |

Use the `generation` from overview for `start`, `custom` and `deck-action`. For these requests and settings writes, compare the expected generation under the publication lock with the current collection generation before receipt replay, session admission or mutation. On mismatch return `generation_changed` without applying the request.

### W14.3 Session and study day

Hold one in-memory session per account, bound to the exact sign-in, data epoch and collection generation. Starting the same scope on that binding resumes. A different start replaces it. Return `session_gone` to the displaced tab. Forget the live session after 30 minutes idle or on restart. Never retain a transaction or publication lock between requests. A native sync can proceed at any time. A busy collection returns `collection_busy`. A full upload, restore or data reset invalidates the session and pending work with `generation_changed`. Never apply it to the replacement.

Use `resume` on reload. Restore only a session bound to the same sign-in, data epoch and collection generation. Check any supplied session ID, generation and recovery scope against that binding. Never mutate the collection or displace a competing session. Keep pending-answer recovery after reauthentication separate under W14.4.

Study All visits top-level normal decks in `decks/decks#D12` tree order, including their descendants. Advance past waiting decks while another has work. Revisit held learning before finishing and wait at the earliest readiness only when none can present. Keep one summary and undo stack across decks.

Use Meguri's `sched/review-session`, `sched/answering` and `sched/answer-labels` rules, including limits, siblings, load balancing, fuzz and leeches. Before admitting a new session check `sched/fsrs-policy` S3 (`fsrs_policy_pending` when off or missing, no writes), then check for `preset_unsupported`. Never schedule without FSRS, change preset parameters or persist the browser's deck selection.

Only when the member chooses to start web study (including Custom study), call `prepare` before `start` or `custom`. A landing page, read, sync, restore or session start never enables FSRS. Already enabled is a no-op. Follow `sched/fsrs-policy` A1 and E1–E4 in a separate `sync/server-collection#C7` publication. Serialize with session admission. If enabling would overlap an active session, return `collection_busy` without writing. Revalidate sign-in, data epoch, generation and that exclusion under the writer before commit. Leave an existing session under S3 unchanged. Keep the request open with normal loading feedback until completion. On preparation failure roll back, return `fsrs_prepare_failed` and keep Browse available. Try again repeats `prepare`. Proceed only after success.

Follow `decks/filtered-study` F2–F5.1 for synced filtered decks (including preview delays, returns and type-3 history), Review ahead, Forgotten cards and additional new cards. For more new cards apply the positive daily adjustment including parent rules, suggestion and deck receipts, then study that tree. Only Practice all is ephemeral. Use F5's all-card selection and preview rules in memory, omit intervals and leave collection rows, history and stamps untouched.

Use the browser's integer `minutes_west` in the range −1439 through 1439 (Berlin in winter gives −60). Use the latest supplied offset with `sched/day-clock` D3 or D4 without persisting it. Refresh on offset changes and recheck at rating. Overview projects eligible D7 restorations without writes. Apply D8 maintenance at start and before commit. Preserve automatically unburied cards' stamps. Publish the day marker under `sync/server-collection#C7` only when D8 requires it. On a new day follow `sched/review-session#C14`, including refreshing the current eligible card's labels, rebuilding and clearing undo and redo.

Return `server_now` in overview and every head using the server instant of that projection. Schedule expiry, waiting and next-day checks by the difference from `server_now`, measuring elapsed time on a monotonic browser clock. For a boundary equal to now wait until the next whole second as in `sched/day-clock` D8.

Return at most three rendered cards, current first. Include counts of new, learning and review, `valid_until`, eligible undo and redo steps or null and the head's active, waiting or finished state (C17.1). Include each card's two sides, CSS, body class, typed answer requirement, media references, audio for each side, answer time cap, note revision, sibling count, flag, mark, state token, render key, interval labels and predicted next card per rating. Refresh after a sync or edit using the C4 keep rule and C13 dependency checks. Recompute the head at expiry, after sleep and on return to a visible tab before rating. Redraw only on a changed render key. At learning readiness refresh and present the next card automatically. “Study it now” requests an immediate refresh. Present the card if the server returns an active head. If still waiting, keep the controls available, show the updated ready time and announce that the next card is still waiting. Never manufacture a due time in the browser.

### W14.4 Saving and recovery

Generate a random `answer_id` once per rating. Bind that request to the `render_key` of the card actually shown and the `state_token` for the displayed intervals. Never substitute keys from a later head during submission or recovery. Use `action_id` for `action`, `custom` and `deck-action`, and the unique consumed `step_id` plus direction for undo and redo. Give each inverse step a fresh ID. Retain compact outcomes without rendered heads for at least 24 hours. Enforce per-account and global count and byte limits before writing. At capacity refuse new writes with `storage_unavailable` without evicting valid receipts.

Authorize the account, data epoch and generation before checking its receipt, then check the receipt before requiring a live study session. Concurrent or repeated identical requests return the original committed outcome, including after a lost reply or restart. Supply the live refreshed head separately, or null if the session has ended. In that case restart from the current queue after acknowledging the outcome. Reuse with different contents is `invalid_request`. Recover the external receipt atomically with publication as in `servers/meguri-collection-mcp#M12`. Store no session or receipt in the transferred database. Reconcile ambiguous outcomes before allowing competing writes or replay. Purge study receipts and journals on account deletion and reset under the same recovery fence. On restore or replacement fence all earlier records, even if a path is reused.

The opaque web `state_token` binds the native scheduling token to the intervals the member saw. Keep `sched/review-session#C5` unchanged. It excludes the load-balancer cache, so two offers with the same native token can have different labels.

Compute SHA-256 over the bytes of `meguri-web-study-state-v1`, one zero byte and five length-prefixed UTF-8 strings. The first string is the native token encoded as lowercase hexadecimal. The remaining strings are the displayed interval labels in Again, Hard, Good, Easy order. Practice uses four empty strings. Prefix each string with its byte length as an unsigned 64-bit big-endian integer. Encode the final digest as lowercase hexadecimal.

Use the same calculation for head projection, rating evaluation and pending-answer recovery. Compare the submitted token with the current offer even if Refresh or Go back has replaced the session head since the member chose a rating.

For a new grade, revalidate authority, data epoch, collection generation, session and current card under the account writer. Recompute and compare both the web state token and the render key (C6) against the submitted pair, including after reauthentication. A note or template edit can invalidate the rendering even when the schedule is unchanged. Evaluate rollover, eligibility, tokens and displayed intervals at server receipt with the session’s load-balancer cache. If receipt predates head issuance or the last answer, return `clock_inconsistent` without writing. Offer Try again after a head refresh. If receipt crosses the issued day boundary, return `changed` for a still-current card even when the browser timestamp is earlier. Only after these checks clamp `answered_at` between head issuance and receipt with C9’s last-answer floor. Never let clamping revive an expired offer. Validate the rating (again, hard, good or easy) and cap elapsed time at the preset maximum. In one transaction publish the card, history row, affected siblings, leech tag or suspension, studied counters, required bury marker and sync stamps. Use the publication barrier and server stamps of `sync/server-collection#C7` for all affected rows including history, so incremental sync delivers the change. Preserve unrelated data. Never abort a device's native round to admit a study write.

If the token, rendering or offer differs with the card still current, return `changed` with refreshed labels, redraw that side on a changed render key and request another answer. When the card is no longer current return `not_current` with the new head and explain that the attempted answer was not saved. Neither outcome writes. Reconcile predictions against the returned head before allowing another grade.

Permit one unconfirmed answer at a time. Reveal locally without a request. Allow a speculative reveal only when the predicted card is in the head. Disable rating and undo while saving. Keep the final rating pending until confirmed. Never count an unconfirmed answer, show a completed summary or end that session while saving. Guard in-app exits including Back, Decks and sign-out, and request a browser unload warning while an answer is pending. Allow explicit abandonment only after warning that an unconfirmed answer may already have committed. On failure or after eight seconds without confirmation offer Try again with the same request and Go back to that card. Never retry automatically. On going back refresh first and compare `last_answer_id`.

Keep the last issued offer and its original scope, generation, epoch and account verifiable across browser sign-in expiry without retaining a credential. After expiry, authenticate the same account and check the original receipt first. If absent, reconstruct a fresh study session under the new sign-in using the original server-bound scope, generation and shown offer. Admit only that pending answer after the full writer checks, including C4 current-card eligibility and C9 transitions with the rebuilt cache. Return the new session ID and head. Never revive expired authority or replace a competing session. If the original context cannot be verified, do not write. Refresh and ask again. On a takeover explain the loss and return to Study. On idle expiry restart from the current queue.

### W14.5 Actions and undo

Support setting or clearing a flag (0–7), marking a note, burying or suspending a card or note, setting a due date, forgetting a card with position and count choices, and deleting a note at its exact revision. Send the displayed `note_card_count` even for one card and bind the revision to the exact sibling set. Confirm only for multiple cards. Reject any changed set before deletion. Keep Browse's own deletion confirmation. Use W12 editing beside review, full width on phones, retaining the draft on `note_conflict`. Send `session_id` with the edit. The follow-up refresh preserves the side when possible and must never reconstruct undo from a later snapshot. A leech appears as a noninterrupting indicator for the next card.

Keep up to 30 session steps for answers, edits and review actions. Capture before and after values for every affected row. Undo only the matching current step if its entire post-state is intact. Restore siblings, generated cards, counts, tags, history and all operation-owned config, including position, bury marker and remembered choices. Exclude prior day maintenance. Follow `engine/undo` M4–M5 for graves including reused IDs, `sched/review-session` P9 and C15 for the queue and `sched/load-balancer#W9` for the cache. Reverse session totals too, counting a card while any answer remains. Redo applies the inverse checks and effects.

When undo removes cards generated by a W12 edit, publish a type-0 grave for each removed ID with the current server USN in that same transaction, even for an ID with an older grave. Redo removes those graves and republishes the cards with fresh stamps. Check incremental sync after the edit, undo and redo with a device that received the generated cards.

Publish compensating writes with fresh `sync/server-collection#C7` server USNs and collection stamps. Keep row modification times monotonic. Update adjacent step preconditions for the compensation’s own stamps only. Clear both stacks at day or generation change. For an external change or delivered history, cut the affected step and all below it on that stack, retaining newer eligible steps (`engine/undo#M7`). Before releasing a history row to any device by incremental sync or full download, invalidate every undo or redo step that could remove it. Include manual operations and resets that record history, even when no answer is involved. Serialize release and the eligibility check with undo, redo and step creation, so no later step can remove an already delivered row. Never rely on a later successful sync finish as proof of delivery. Return null in the head for an unavailable step and `undo_unavailable` on a race. Undo returns to the question with a reset timer, including from the summary.

### W14.6 Card isolation and media

Serve the fixed account-free document at `/study/card-frame` on both servers with `Cache-Control: no-store`, `Referrer-Policy: no-referrer`, `X-Content-Type-Options: nosniff` and the following Content-Security-Policy. Omit `X-Frame-Options: DENY` here alone.

```text
sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval'; style-src 'unsafe-inline'; img-src blob: data:; media-src blob: data:; font-src blob: data:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'
```

Keep `frame-src 'self'` on the W3 parent page to block cross-origin navigation even when the frame navigates itself. Retain the frame document’s sandbox and no-store headers.

Use one iframe element per session with `sandbox="allow-scripts"`, `referrerpolicy="no-referrer"` and empty `allow`. Load a fresh sandboxed document before showing each new card or changed rendering. Destroy the previous script environment and discard its message channel before sending the new content. Require readiness from the fresh document. A reveal stays in the same document. Never insert card markup in the account page. Keep controls and dialogs outside it. Follow `render/card-runtime` inside the frame. Disable WebRTC before running template scripts and remove nested documents that a card or its scripts add, because each has its own WebRTC. This hinders, but cannot rule out, a hostile script sending out what its own card shows. It never reaches the account. Block remote resources, storage, network access, navigation and new windows. Transfer only the shown side and its media bytes by message. The frame creates and revokes its own blob URLs, rewriting allowlisted local references including CSS URLs and fonts. Replace an unexpectedly navigated or broken frame and fall back to text after repeated failure.

Accept messages only from that window with the correct shape and a random key for this showing. Treat every payload as untrusted. Limit typed text to 4,096 characters. Replace the frame above 30 messages per second. Require active user input for taps, keys, audio and links. Admit at most one grade per reveal. Never let a message delete, edit, change settings or leave the account. A link message can only request a confirmation in the trusted account page outside the frame. Show the complete validated HTTP or HTTPS destination as inert text. Require an explicit action there to open that exact destination in a new tab with `noopener noreferrer`. A message or a frame gesture alone can never open a link. The parent controls playback and validates audio indexes.

Before releasing bytes recheck authority, data epoch, collection generation, session and membership in the current head’s media or audio lists. Serve bytes with `nosniff`, `Cache-Control: private, no-store` and a fixed allowlist of image, audio, video and font types. Use SVG only as an image. Hold media in memory for the head only. Apply the server's media file limit. Initial budgets are 1 MiB for both sides and styles combined, 250 ms of server rendering per card and 256 active sessions, evicting the oldest idle session first. Fall back to text with an explanation for oversized cards.

### W14.7 Review and preferences

Review fills the window without site navigation. Keep the answer area the same height on both sides, with four equal rating buttons and accessible interval labels. Measure active time only from the frame's shown signal, excluding hidden tabs, sleep, dialogs, leech details and editing. A summary shows distinct cards and elapsed time, Done, Undo last answer when eligible and Keep going while cards remain. When a different step is on top, name that action on Undo. Never skip it.

Save browser preferences per account for autoplay, single-key shortcuts, tap to answer, progress (all on by default) and text size (80, 100, 125, 150 or 200 percent, default 100). Save the synced settings `show_play_buttons`, `interrupt_audio`, `learn_ahead_minutes` (0–999) and `rollover_hour` (0–23) through `sync/server-collection#C7`. Follow `review/review-preferences` P1 and P6 for inverted play-button visibility, audio interruption, minutes to seconds and the rollover hour. Refresh affected queues, counts, deadlines, day, tokens and rendering under `sched/review-session` C5–C7 and C13–C14. Keep keyboard, touch and screen reader access at 320 CSS pixels and 200 percent zoom. Respect reduced motion, forced colors and system appearance throughout the site, preserving user-authored card styles.
