---
title: Meguri Sync on Workers Free - Plan
type: feat
date: 2026-12-17
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# Meguri Sync on Workers Free - Plan

## Goal

Give a self-hoster a second deployment of the Rust service. The operator provisions one Worker and one SQLite Durable Object namespace, claims the installation, then connects the existing app by HTTPS. Existing installations, URLs and data stay where they are.

## Product Contract

- R1. Support the full collection, normal round and media protocols from specs/sync/server-transport.md and specs/sync/server-lifecycle.md. Preserve unknown SQLite data and exact integer and JSON semantics. A second device must reopen the collection with its attachments.
- R2. Provide the server web app, setup and recovery, account management, browsing and editing, automatic recovery points, export, restore, maintenance and optional authorized MCP. Follow specs/servers/meguri-sync-web.md, meguri-sync-backup-storage.md and meguri-collection-mcp.md. Use the same authority and data for every interface.
- R3. Operate on Workers Free without Containers or billable dependencies. State resource limits, refuse work beyond them safely and keep the last committed version recoverable. Optional external integrations must never be provisioned or activated by default.
- R4. Supply a tested, standalone deployment directory and upgrade instructions. Return the plain deployment URL separately. Leave the README and existing Docker deployment alone.

## Planning Contract

### Key technical decisions

- KTD1 (session-settled, user-directed). Keep Rust as the service implementation. Use a small JavaScript host for platform bindings, streams, Web Crypto and Wasm loading. A separate rewrite in another language would duplicate synchronization behavior.
- KTD2 (session-settled, user-directed). The installation runs on the Free plan. Exclude Cloudflare Containers, paid features and mandatory R2 subscriptions to avoid requiring billing. D1 would add a second transactional boundary.
- KTD3 (session-settled, user-directed). Add a parallel target. Do not migrate users or replace existing hosting. Leave button publication to the owner.
- KTD4. Serialize a small installation in one SQLite-backed object. Authority revocation and publication must share a transaction. SQLite inside Wasm opens the complete collection using a bounded block file adapter. Earlier synthetic experiments verified rusqlite, zstd, Argon2id and changed-block publication separately. Direct relational conversion would discard unknown schema. Account and authorization data stay outside transferable files. Use random generation identifiers, private staging and atomic publication with revision checks. Recheck authority after asynchronous boundaries. A stale round cannot finish after eviction.
- KTD5. Ship a self-contained template in deploy/cloudflare. Cloudflare copies only the selected directory. Build from the repository with pinned Docker tools, generate a reproducible package with provenance, licenses and digest verification. No operator Rust build or credentials in Git. Use a Wrangler SQLite migration and setup secret prompt. Limit the entry Worker's CPU and perform expensive work in the object.

### Assumptions and limits

A small installation shares the Free object limit of 1 GB, including staged blocks, recovery points, metadata and media. Use conservative bounds and account for external use of daily allowances. The edge can reject requests before the object sees them. Document a supported range within Free even where native limits are higher. Fail closed when optional external services cannot be accessed with the required transport guarantees. Never weaken attachment protections, owner recovery or credentials to obtain parity.

## Implementation Units

### U1. Rust runtime, authority and synchronization (R1, R3)

Add server/cloudflare with an independent manifest, runtime adapter and Worker bindings. Reuse server/src/collection and portable protocol functions through shared Rust modules. Adapt clocks, entropy and the file interface explicitly. Preserve server/src/protocol/mod.rs routing, v11 headers, uncompressed error responses and raw zstd. Authorize before staging, use hard input, memory and storage budgets, and bound abandoned work. Support a clean first owner, Argon2id, credential rotation and host keys. Use private transactions across round requests with 120-second expiry, ordered chunking and commit only after sanity. Never run uploaded schema code. Stage ZIP, validate each member and digest before making media visible. Reclaim stale blocks without racing downloads.

Add Docker jobs in tools/mg.d for locked builds and isolated workerd tests. In server/cloudflare/tests cover setup, wrong credentials, multi-device round trips, exact i64 values, unknown fields, concurrent requests, restart before and after commit, interrupted replacement, corrupt ZIP, deletion, quotas, abandoned staging and retries. Compare to the existing native provider and server tests.

### U2. Complete shared service surface (R2, R3, depends on U1)

Connect the existing server/web assets and typed API to the same authority and storage. Implement setup, sessions, CSRF, invitations, recovery, administrator operations, browse mutations, backups, export and restore. Reuse MCP and OAuth contracts with exact scopes, resource binding, single-use tickets, consent and revocation. Include lifecycle sweeps and operator recovery. Keep service secrets private. Preserve the native backup storage policy where explicitly configured. Disable unsafe outbound transfers until equivalent origin and address checks can be guaranteed. Document every platform difference.

Exercise server/cloudflare/tests for admin and session revocation during pending work, stale restore, recovery integrity, cross-account isolation, mutating browser actions, OAuth grant/revoke, tools and transfer authorization. Run the existing browser flow against the Worker. Require consistency with native state after web and MCP edits.

### U3. Packaging, distribution and verification (R1–R4, depends on U1 and U2)

Generate deploy/cloudflare, its pinned Wrangler configuration, secret template, notices and assets. Add operator instructions outside the README, deployment checks under tools and CI coverage. Preserve namespace and secret on upgrades. Verify a standalone copy with no parent paths and Wrangler dry-run. Exercise a synthetic Free deployment without production data, retire only temporary resources and record omissions. Verify the link against the public master tree. Do not publish a button.

## Verification Contract

The Workers setup secret replaces the local setup file and console delivery only. Require a private 32-byte random value, support rotation before bootstrap and permanently consume the claim in durable storage. Never log the secret. Obtain fresh time through a real host I/O boundary after hashing, then check expiry, credential generation, account epoch and lease inside the final transaction. Exercise both orders of revocation, expired reset, pinned downloads during replacement, wrong-owner 409, simultaneous media reads and backwards clocks. Prove a synthetic two-client transfer with media and check peak resource use early in U1.

Use the bounded MCP search fallback. Keep operator recovery independent of browser login through a private, provider-controlled maintenance invocation. Persist closed admission across restarts, reject stale writes, verify restore before cutover, retire restored credentials and grants and reopen explicitly after owner review. Test recovery from lockout and interrupted restore. Version the Worker-to-object contract and reject incompatible versions before mutation. Rehearse upgrades with an open round and exclude test hooks and private controls from the public artifact.

Use tools/mg with Docker and owned synthetic collections. Run target-specific lint and protocol tests, actual two-client provider and web checks, native server tests, pinned artifact checks, static, privacy and similarity gates. Review implementation and hardening independently. Check temporary deployments for CPU, storage and request failures. Never extrapolate local resource readings to Free. Roll back by retaining the previous deployable artifact, compatible metadata and tested export. New deployments must fail safely on unsupported storage versions.

## Definition of Done

A clean deployment can be claimed, used from two clients and managed, backed up and recovered without a paid dependency. Tests prove failed transfers do not corrupt committed data and the native server remains independently usable. Document verified bounds, deferred external capabilities and any gaps. Ship only reviewed changes with the required checks and provide the plain link separately.

## Sources

[Workers limits](https://developers.cloudflare.com/workers/platform/limits/), [Durable Objects limits](https://developers.cloudflare.com/durable-objects/platform/limits/), [storage transactions](https://developers.cloudflare.com/durable-objects/api/sqlite-storage-api/), [template provisioning](https://developers.cloudflare.com/workers/platform/deploy-buttons/).
