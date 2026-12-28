<!-- SPDX-License-Identifier: MIT -->
# Cloudflare service interface

This optional provider runs Meguri Sync on a Worker and one SQLite Durable
Object. It is intended for smaller collections on Workers Free. Protocol
ceilings do not establish that an operation fits Free CPU, memory or daily
quotas. See [deployment guidance](distribution/template/DEPLOY.md) and
[verification guidance](VERIFICATION.md).

## HTTP and authority

The production service contract is implemented by `worker/service.mjs` and the
Rust web, protocol, data and OAuth modules. The HTTPS request URL supplies the
origin. Forwarded host, protocol and IP headers never select authority. Setup
permanently binds the installation to that origin. Keep its hostname stable.
No permissive CORS is enabled.

Only Cloudflare's `CF-Connecting-IP` selects the effective client for attempt
budgets. The edge strictly parses the address, maps IPv4-mapped IPv6 to IPv4,
and groups other IPv6 addresses by /64. Missing or invalid values share one
unknown-client bucket. Forwarded IP headers are ignored. Client-supplied
`meguri-*` and `x-meguri-internal-*` headers are rejected before internal fields
are added; only a digest of the normalized address is stored in limiter state.

Browser sign-in, setup, invitation/reset claims and native hostKey share
20 attempts per client in a rolling five minutes and an installation ceiling
of 200 attempts in five minutes. Canonical usernames and capability digests
have separate ten-attempt budgets. The client, username, signed-in account and
capability pools each hold at most 10,000 distinct entries; expired entries are pruned and
new entries are refused when their pool is full. Native hostKey spends its
client/installation budget before body reading, then its username budget before
hashing, without charging the client twice. Signed-in password changes, both
ways to verify a session, and setting or removing the password share ten
attempts per account in five minutes. Without a live session those routes spend
the client/installation budget. A passkey sign-in spends the client and
installation budgets, passkey claim options spend the budgets of a claim, and
sign-in options spend nothing.

OAuth authorize-begin and token exchange allow 60 and 120 attempts per client
per minute respectively, each with a 600-per-minute installation ceiling.
Anonymous consent preview has 120 per client per minute and a ceiling of 600;
signed-in consent, grant listing and revocation use an independent account
budget of 120 per minute. Anonymous exhaustion cannot spend an owner's budget.
Minute buckets prune expired windows and refuse new keys at 10,000 rows.
Attempt accounting survives rejected requests and mutation rollback.

Native and service bodies each allow 3,000 requests per minute for one signed-in
account, and 3,000 in total for anonymous and rejected requests. The two are
separate, so anonymous traffic never spends an account's allowance.

`GET /health` reports health without setup or account details. While admission
is open, `GET /api/status` returns the browser envelope shown below. After claim,
`setup_required` is false. Closed admission returns `503 admission_closed`.

```json
{"data":{"setup_required":true,"deployment":"cloudflare","passkeys":true}}
```

`passkeys` is false when the origin's host is an IP address, which browsers
refuse for passkeys. Passkey ceremonies and
stored passkeys are then `404 route_not_found`; the other `/api/me` account
actions still work.

`POST /api/setup` claims the first administrator using `SETUP_SECRET`, the
canonical unpadded base64url encoding of 32 random bytes. It returns 201 with
`data.id`, `data.username` and `data.role`, without signing in. Setup is consumed
permanently. Rotating the secret before claim invalidates pending claim proofs.
Rotating it afterward never reopens setup.

`POST /api/login`, `/api/logout` and `/api/password`, `GET /api/me`,
invitation/reset claims and administrator account operations use the native
browser API. Login returns the identity envelope and a Secure, HttpOnly,
SameSite=Strict, host-only session cookie. Browser mutations require exact Origin
and JSON content type. Cross-site Fetch Metadata, repeated singleton values,
invalid framing, forbidden queries and oversized bodies are rejected. Workers
header normalization prevents retaining original field-line provenance.

Setup, invitation and reset claims accept exactly one new method: a password or
a `passkey` registered with `POST /api/passkeys/claim/options`. An account that
has no password keeps the hash of a secret that no password check accepts. A
reset or operator recovery removes every earlier passkey.

`POST /api/passkeys/login/options` and `/api/passkeys/login` sign in without a
username. `GET /api/me/security` lists the account's sign-in methods and how
long the session counts as recently verified: ten minutes after signing in,
`POST /api/me/verify` or `/api/me/verify/passkey`. A refused proof on those two
routes is `403 proof_rejected`; `401 authentication_failed` there means that the
session has ended. Recent verification is required for `/api/me/passkeys` and
`/api/me/passkeys/options`, `/api/me/passkeys/<id>/remove`,
`/api/me/password/set`, `/api/me/password/remove`, `/api/me/sign-out-everywhere`
and `/api/me/app-code`, but not for `/api/me/passkeys/<id>/rename`. Sessions
from before schema version 4 count as not recently verified. An app sign-in code
works once within ten minutes as the native hostKey
password, and nowhere else.

Native v11 collection and media routes use `/sync/*` and `/msync/*`, including
zstd bodies and exact `anki-original-size` framing. Native hostkeys, browser
cookies, OAuth tokens and transfer tickets have separate transports over the
same account authority. Native errors are plain codes. Browser errors use
`{"error":{"code":"..."}}`, with `field` for a refused form member, and HTTP
status mapping. No public path dispatches
host ABI commands or operator recovery.

Study remains unavailable on this deployment. Browser identity envelopes include
`study: false`. All POST `/api/me/study/<name>` calls require the browser cookie,
exact Origin and `X-Meguri-Expected-Account` before returning HTTP 503
`study_unavailable`; a missing expected-account header is HTTP 400
`invalid_request`. Study SPA routes are `/study`, `/study/deck?id=…`,
`/study/session` and `/study/settings`.

The account-free GET/HEAD `/study/card-frame` serves the fixed document from
`server/web/card-frame.html` with W14.6's sandbox CSP and no DENY header.
The build fills its library markers from pinned project runtime/vendor inputs,
verifies the resulting exact bytes and packages them as `card-frame.html`; that asset filename is
not a public route. Every other response retains DENY, and the shell policy
permits only same-origin frames with `frame-src 'self'` and local card audio with `media-src 'self' blob:`.

Only exact browser navigation routes receive the built SPA entry asset. Hashed
asset paths use the local ASSETS binding. Unknown paths, direct `/index.html`,
extra segments and queries receive no navigation fallback. Security headers
apply to successful, failed and static responses.

## Data and optional MCP

Browse operations use POST under `/api/me/browse/` and require
`x-meguri-expected-account`. `GET /api/me/storage` reports logical live usage.
`GET /api/me/backups` lists account recovery points.
`POST /api/me/backups/<id>/restore` verifies the selected point and captures a
safety point when the live state is readable before replacing it. Failure rolls
back the operation. Full replacement, reset and restore advance data epoch.
Incremental writes advance revision. Publication rechecks credentials, current
file and revision. Restore revokes OAuth grants while preserving browser sign-in.

W12 state filtering is shared with the Docker server: `page` accepts optional
`state` (`new`, `learning`, `review`, `suspended`, `buried`) and `flagged: true`.
Omit `state` for Any state; Flagged uses `flagged` rather than a sixth state.
Filters combine with deck, field and literal text before paging. Every card row
includes `state`; available `detail` replies also include `lapses` and the opaque
`card_revision`. POST `suspend` with `{card_id, revision: card_revision,
suspended: boolean}` changes only the selected card after checking its revision
and original browser authority. It returns `{account_id, card_id, revision,
state}` and uses ordinary sync stamps. Unsuspension restores the native queue;
it does not unbury a card. Like other Browse writes, suspension and unsuspension
return HTTP 409 `busy` while that account has an active native sync round.
The Browse request body limit is 256 KiB, including for `suspend`.
Study remains disabled on Workers.

Recovery points preserve whole collection files and referenced media within the
same Durable Object. They are not independent disaster recovery. Logical usage
excludes some metadata, staging, retained copies and physical storage overhead.
See [data invariants](src/data/HANDOFF.md).

MCP and discovery are disabled unless the operator explicitly sets
`MEGURI_MCP_ENABLED=true`. Use the claimed HTTPS origin explicitly and configure
clients for that origin's `/mcp` resource. Browser consent grants scoped OAuth
access with PKCE and resource binding. Account holders must opt in to grants.
Revocation applies to grants and attachment tickets. Restart discards ephemeral
transfers. There is no public HTTP enable operation.

The Worker currently offers read and read/write consent only. Its discovery
metadata and missing/invalid authentication challenges advertise exactly
`collection:read collection:write`. Requests for management scope receive
`invalid_scope`; retained management pending records can offer only their
read/write subset, and a forged Manage decision is rejected. Management record,
refresh, revocation and scope-check machinery remains compatible for existing
approvals. No review, new media management or backup management domain is enabled.
The Worker uses unversioned approvals and text-only previews. Management
challenges also name only read and write. The Worker does not dispatch
management actions.

The shared pending/code encoding omits false `manage` for pre-management readers.
Do not downgrade with `manage: true` pending requests/codes or management grant
rows present. Use the current release to revoke affected grants, retire their
transfers and allow pending/code expiry and credential cleanup before verifying
that management records are gone. Revoked grants may retain approval rows until
cleanup. Never erase just an approval field/table to bypass compatibility: an
older runtime could interpret that authority as legacy write. Other schema and
ABI downgrade restrictions still apply.

External backup storage and attachment URL imports are disabled. The
`/api/admin/backup-storage` GET reports `deployment` as `cloudflare` and storage
as `disk` for API compatibility, meaning local Durable Object blocks. POST fails
with `backup_storage_unavailable` without saving remote credentials or fetching
remote data. No external storage service is provisioned.

## Persistence and internal interface

Metadata schema version 4 installs authority, browser, data, OAuth and operator
state atomically on empty storage. Version 2 first gains management approval
storage through `oauth::upgrade_management`, without expanding existing grants.
Versions 2 and 3 then gain passkeys, session proofs, app sign-in codes and the
challenge secret through `web::upgrade_passkeys`, in the same transaction.
Existing rows are unchanged. Older Workers refuse version 4. Version 1, partial and unknown schemas are refused.
Refusal must never trigger automatic setup repair or data reset.

Passkey challenges are authenticated by a stored random secret, because the
runtime can be evicted between a ceremony's two requests. Accepted challenges
are remembered until they expire, at most 10,000 at a time.

The host byte ABI carries length-prefixed UTF-8 control fields bounded at
16 KiB and raw file bodies. Protocol bodies never pass through JavaScript JSON.
Signed i64 values remain exact. Bounded offsets and lengths use JS Number.
Wasm i64/u64 values use BigInt. Binding version is 2. Service opcodes
10–22 and private operator opcodes 40–42 are internal only. Native admission
opcode 1 accepts the original two fields or an optional third effective-client
field; omitted clients share the unknown bucket. Service descriptors carry the
optional internal `meguri-client` value in the existing header map. Older stored
stages and limiter tables remain readable; these limits require no schema change.

The synchronous host transaction spans metadata, VFS blocks, publications and
retirements. No await separates Rust's final publication decision from host
publication. Rollback disposition is independent of HTTP status, including OAuth
replay revocation. A storage publication failure discards the runtime. Credential
revocation and cutover retire retained writers before acknowledgement.
Body reads finish before password preparation enters the serialized runtime.
An incomplete password proof is cleared with opcode 20 without retiring the
active round. Operator journals are confirmed durable before initialization
reports or rejects a command. Completion follows real
storage I/O and a fresh clock, then rechecks authority and expiry.

## Protocol ceilings

| Resource | Ceiling |
| --- | --- |
| Collection file | 64 MiB |
| Native compressed body or media archive (general routes) | 32 MiB |
| Small native request, compressed and decoded | 16 KiB each |
| Individual native or MCP attachment | 8 MiB |
| Native decoded JSON (general routes) | 2 MiB |
| General browser JSON | 16 KiB |
| Browse body | 256 KiB |
| MCP JSON | 1 MiB |
| Recovery media manifest | 8,192 names, 1,024 UTF-8 bytes per name, 128 MiB name-referenced bytes |
| Installation accounts | 32 |
| Tracked blocks | 768 MiB |
| Dirty overlay | 16 MiB |
| Retained native round | One, with a 120-second lease |
| Staged request | 120-second lease, 60-second no-progress timeout |
| Small native and service request bodies, including MCP JSON | Ten seconds total; expiry is 400 invalid_request |
| Native requests | Four in flight, at most two unauthenticated hostKey bodies |
| Durable request stages | Eight native, twelve service, twenty total; at most two anonymous native and six anonymous service stages |
| Service requests, media uploads, collection exports | 12 (at most six anonymous bodies), 4, 2 concurrent respectively |
| Collection export | Five minutes total, 60 seconds without progress |

The small native routes are `/sync/hostKey`, `/sync/meta`, `/sync/download`,
`/sync/start`, `/sync/chunk`, `/sync/sanityCheck2`, `/sync/finish` and
`/sync/abort`. Both host and Rust enforce their 16 KiB limits. Their zstd window
bound remains log 23, within the Worker's existing memory bound. `/sync/applyGraves`,
`/sync/applyChanges`, `/sync/applyChunk`, `/sync/upload`, `/msync/*` transfers and
`/api/mcp/media-upload` retain progress-only body timing without a total deadline.
Other service bodies, including 1 MiB `/mcp` and browse requests, have a ten-second
total deadline. All bodies stop at the first byte above their applicable limit.

Media, safety points and temporary copies reduce effective collection capacity.
Operations below these ceilings can still be refused for insufficient headroom
or platform quotas. Backwards clocks below the durable floor refuse work.
Cloudflare quotas and initial recovery steps are in
[DEPLOY.md](distribution/template/DEPLOY.md#limits-and-first-recovery-steps).
