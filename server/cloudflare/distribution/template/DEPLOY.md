<!-- SPDX-License-Identifier: MIT -->
# Meguri Sync on Workers Free

Cloudflare is an optional self-hosting choice for smaller collections. Use the
prepared standalone `deploy/cloudflare` subdirectory. It contains the Worker,
Wasm, browser assets and pinned deployment tooling. Rust and a repository build
are unnecessary. The deploy URL is supplied separately.

Use your own Cloudflare account with Workers Free and a SQLite Durable Object.
Setup requires no new paid service. Do not enable a paid plan, paid storage or
other billing changes to complete these instructions.

## Setup

1. Verify `SHA256SUMS` against the trusted release digest supplied separately.
   On macOS run `shasum -a 256 -c SHA256SUMS`. On Linux run
   `sha256sum -c SHA256SUMS`. Checksums in the directory alone do not establish
   authenticity. Retain the verified package and provenance.
2. Always `cd` into the fresh verified standalone package directory before
   running Wrangler deploy or dev. Never invoke Wrangler with `--config` from
   another working directory: Wrangler resolves its build command relative to
   the caller's working directory. Use Node.js supported by the pinned Wrangler
   and run `npm ci --ignore-scripts --no-audit --no-fund` here. Use the locked
   local Wrangler, rather than an unpinned global installation or npx.
3. Run `./node_modules/.bin/wrangler login` and select your intended Cloudflare
   account. Choose a unique Worker name in `wrangler.toml` before first deploy.
   Keep the SQLite Durable Object binding and migration configuration intact.
4. Run `./node_modules/.bin/wrangler deploy --dry-run`, then
   `./node_modules/.bin/wrangler deploy`.
   The pinned build command runs `node prepare-assets.mjs` locally, with no npm
   scripts, dependencies or network. It restores the shared JavaScript license
   banner from `notices/web-third-party.txt` and `notices/web-runtime.txt`, then
   checks every served file against the original `assets.json` SHA256 and length.
   Keep both notices and the short license pointers in `public/assets/*.js`.
   Wrangler serves `.wrangler-assets/public`, preserving the original asset
   URLs and full served bytes. First preparation publishes a fresh sibling with
   one atomic rename. Repeated dry runs, deploys and local dev verify the exact
   safe inventory and every byte, then reuse identical output without creating
   run directories. Different or unsafe existing output is refused and preserved;
   deploy upgrades from a fresh verified package directory. Keep generated output
   local. The reviewed standalone verifier independently pins SHA256 for
   `prepare-assets.mjs` and `wrangler.toml` before isolated execution; package
   checksums alone cannot authorize modified scripts or configuration.
5. Generate `SETUP_SECRET` locally with the CSPRNG command below. It encodes
   32 random bytes as 43 base64url characters without padding.

   ```sh
   openssl rand -base64 32 | tr '+/' '-_' | tr -d '=\n'
   ```

   Run `./node_modules/.bin/wrangler secret put SETUP_SECRET` and paste the value
   at Wrangler's private prompt. Save it in your password manager. Never place
   it in Git, `wrangler.toml`, command arguments, a URL, logs or support reports.
   If the deployment flow asks for the secret, supply the same format there.
6. Open the permanent HTTPS address and claim the first administrator with that
   secret and your chosen username and password. Claim binds this origin and
   consumes setup permanently. Sign in afterward. Save the administrator's
   opaque account ID from the authenticated account view in a protected recovery
   record outside collection exports. A username cannot replace this ID.

Before claim, `GET /api/status` returns the following response. After claim,
`setup_required` is false. Rotating `SETUP_SECRET` before claim invalidates pending
claim proofs. Changing it afterward never reopens setup.

```json
{"data":{"setup_required":true,"deployment":"cloudflare","passkeys":true}}
```

`GET /health` alone does not establish successful setup or recovery. HTTPS is
required. Keep the claimed origin stable and use the same address on every
client. The example local vars file is not a deployed secret store.

## Connect Meguri

In Meguri Settings, open Account & Sync, select Meguri Sync and enter the HTTPS
Server Address, Username and Password. Choose Sign In. Authentication alone
does not choose which collection to keep. Follow the app's collection setup
flow and inspect the direction before confirming Use This Device's Collection
or Use Server Collection. Keep safety copies and stop other clients' sync
during replacement. Complete media setup, then connect the next device to the
same server and account and choose the intended server collection. Check review
exchange and media before relying on automatic sync.

MCP is optional and disabled by default. To enable it deliberately, configure
`MEGURI_MCP_ENABLED=true` as a Worker variable, retain the claimed HTTPS origin
and point the client explicitly at that origin's `/mcp`. Each account holder
must approve scoped OAuth access in the browser. Review and revoke grants when
no longer needed. No external backup storage or attachment URL imports are
enabled. Do not provision another service for them.

## Limits and first recovery steps

Cloudflare documents these Free limits in its
[Worker limits](https://developers.cloudflare.com/workers/platform/limits/) and
[Durable Object limits](https://developers.cloudflare.com/durable-objects/platform/limits/)
and [pricing](https://developers.cloudflare.com/durable-objects/platform/pricing/).

| Free resource | Documented limit |
| --- | --- |
| Worker requests | 100,000 per day |
| Worker CPU | 10 ms per request |
| Worker isolate memory | 128 MiB |
| SQLite Durable Object storage | 1 GB per object, 5 GB per account |
| SQLite rows written | 100,000 per day |
| SQLite rows read | 5 million per day |

Daily allowances reset at midnight UTC. Other Workers and Durable Objects on
the account can consume shared allowances. Worker CPU and Durable Object
execution limits are separate. Check current Cloudflare documentation and
account usage before deployment.

Meguri's protocol ceilings include a 64 MiB collection file, 32 MiB compressed
native body or media archive and 8 MiB individual attachment. Browser JSON is
16 KiB, Browse bodies 256 KiB and MCP JSON 1 MiB. Recovery manifests allow
8,192 names and 128 MiB of name-referenced media. One installation admits at
most 32 accounts and 768 MiB of tracked blocks, including reserved space for
metadata and transfers.
These are refusal bounds. They provide no guarantee of fit on Free. Media,
metadata, staging, recovery points and safety copies reduce effective storage.
Even smaller collections can exceed CPU, memory or daily row quotas.

On failure, stop repeated sync and export attempts, retain local collection and
media copies and check Cloudflare's usage, error code and service status. For a
daily quota exhaustion, wait for the UTC reset before a controlled retry. For
storage pressure, inspect authenticated storage and recovery history when
available. Export independent copies before deliberate cleanup. Do not delete
the Durable Object or namespace, reset setup or change billing to clear an
error. A CPU or memory failure needs a smaller workload or investigation.
Waiting for midnight does not fix those limits.

Before restoring a recovery point, stop other clients, retain independent
collection/media exports where possible and decide the authoritative copy.
Restore validates the selected point and captures a safety point when live
state is readable. Recovery points reside in the same object and are not
independent disaster recovery. They cannot recover a deleted namespace.

For lockout and service recovery, follow the repository's
[OPERATOR.md on master](https://github.com/antoinefink/meguri/blob/master/server/cloudflare/OPERATOR.md).
Keep the saved administrator ID and provider access available. Recovery has no
public bypass and never requires a billing change.

## Upgrade and rollback

Retain the previous verified package and independent collection/media exports
before upgrade. Confirm storage-schema compatibility and recovery instructions
for both versions. Preserve the Cloudflare account, Worker name, `MEGURI`
binding, `MeguriInstallation` class, Durable Object namespace and object identity,
existing `SETUP_SECRET` and claimed HTTPS origin. Keep applied migration tags
unchanged, including the existing `u1-storage-v1` tag. The historical tag is a
persistent identifier, not a deployment step to repeat or rename.

Always `cd` into a fresh verified replacement package directory for upgrade or
rollback, then run its local Wrangler there. Never overlay an earlier package or
invoke deploy/dev through `--config` from another working directory. Check status,
authentication, collection access and client sync afterward. Roll back only to a
version compatible with current storage and durable admission closure. Code
rollback does not roll back data. Never delete storage, rewrite an applied
migration or deploy an older incompatible schema to force rollback. Remove
temporary maintenance secrets before rollback or full-service restore and use
the operator recovery procedure. A successful upload is not evidence of upgrade
or recovery safety.
