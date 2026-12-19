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

`GET /health` reports health without setup or account details. While admission
is open, `GET /api/status` returns the browser envelope shown below. After claim,
`setup_required` is false. Closed admission returns `503 admission_closed`.

```json
{"data":{"setup_required":true,"deployment":"cloudflare"}}
```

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

Native v11 collection and media routes use `/sync/*` and `/msync/*`, including
zstd bodies and exact `anki-original-size` framing. Native hostkeys, browser
cookies, OAuth tokens and transfer tickets have separate transports over the
same account authority. Native errors are plain codes. Browser errors use
`{"error":{"code":"..."}}` and HTTP status mapping. No public path dispatches
host ABI commands or operator recovery.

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

Metadata schema version 3 installs authority, browser, data, OAuth and operator
state atomically on empty storage. Version 2 upgrades atomically to version 3
through `oauth::upgrade_management`, adding management approval storage without
expanding existing grants. Version 1, partial and unknown schemas are refused.
Refusal must never trigger automatic setup repair or data reset.

The host byte ABI carries length-prefixed UTF-8 control fields bounded at
16 KiB and raw file bodies. Protocol bodies never pass through JavaScript JSON.
Signed i64 values remain exact. Bounded offsets and lengths use JS Number.
Wasm i64/u64 values use BigInt. Binding version is 2. Service opcodes
10–21 and private operator opcodes 40–42 are internal only.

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
| Native compressed body or media archive | 32 MiB |
| Individual native or MCP attachment | 8 MiB |
| Native decoded JSON | 2 MiB |
| General browser JSON | 16 KiB |
| Browse body | 256 KiB |
| MCP JSON | 1 MiB |
| Recovery media manifest | 8,192 names, 1,024 UTF-8 bytes per name, 128 MiB name-referenced bytes |
| Installation accounts | 32 |
| Tracked blocks | 768 MiB |
| Dirty overlay | 16 MiB |
| Retained native round | One, with a 120-second lease |
| Staged request | 120-second lease, 60-second no-progress timeout |
| Service requests, media uploads, collection exports | 12, 4, 2 concurrent respectively |
| Collection export | Five minutes total, 60 seconds without progress |

Media, safety points and temporary copies reduce effective collection capacity.
Operations below these ceilings can still be refused for insufficient headroom
or platform quotas. Backwards clocks below the durable floor refuse work.
Cloudflare quotas and initial recovery steps are in
[DEPLOY.md](distribution/template/DEPLOY.md#limits-and-first-recovery-steps).
