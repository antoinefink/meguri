---
title: "Manage a synced Meguri collection through MCP"
type: feat
date: 2026-12-18
product_contract_source: ce-plan-bootstrap
---

# Manage a synced Meguri collection through MCP

## Goal Capsule

**Objective** — An authorized agent can build, reorganize, maintain and study a collection remotely, then verify the results on the next sync.

**Means** — Extend the existing tools-only endpoint in independently testable groups (KTD1). The owner requested complete collection management with approximately 50–70 discoverable tools and progressive delivery. The owner explicitly authorized PRs and merges in the subsequent goal instruction. The coordinator owns integration and review against the contracts in this document and the repository rules. Stop publication on ambiguous authorization, unverified data loss or sync divergence. Keep changes on task branches until the applicable gates pass. Production deployment and real collection access are outside this run.

## Product Contract

### Problem Frame

Agents currently operate on one note at a time. They cannot see which cards an edit generated, reorganize decks or adjust shared options. The full database download excludes media and offers no mutation path. Existing grants describe a smaller set of changes.

### Requirements

- R1. Keep the six existing calls usable. Advertise the actual working set, accepted filters, result limits and required permission for each runtime. Let operators register additional clients with exact trusted callbacks.
- R2. Provide paged card, deck, note type, tag and configuration inspection. Include stable IDs, revisions, deck membership, scheduling, templates and effective options. Allow precise advanced searches, compact projections and reusable bounded selections.
- R3. Validate, create, patch, deduplicate, convert and delete notes in batches. Generate cards from note data, preview both sides, preview and delete obsolete cards after rechecking emptiness and disclosing last-card effects and preserve unaffected siblings and review history.
- R4. Create, move, rename and delete deck hierarchies. Manage filtered decks, tags, flags, suspension, burying, due dates, reset and positioning.
- R5. Author types, fields, templates and styling. Distinguish shared presets, deck overrides, daily exceptions and collection scheduling settings. Report downstream impact and any full-sync requirement before applying.
- R6. Expose activity, review history, forecasts, retention, workload and FSRS analysis. Support practice and persistent review, media and occlusion, bounded imports and exports, checks, backups and sync inspection.
- R7. Require explicit permission before granting broader access. Support previews, retry-safe writes, recovery, history and conflict-aware undo without widening old grants. Preserve native sync behavior.

### Key Decisions

- KD1 (session-settled: user-approved). Deliver broad coverage in stages. Governs R1–R7. The owner chose the expanded proposal over the existing note-only workflow so agents can complete end-to-end tasks.

### Scope Boundaries

Keep account administration, device-local UI preferences, arbitrary SQL and host file access outside MCP. Continue to require a human choice on conflicting collection replacement. Never use an owner's collection for testing.

## Planning Contract

### Assumptions

Group related modes under typed operations where they share permission and result semantics. Start with explicit management consent in addition to existing read and write grants. Add finer controls by domain before exposing review, media or recovery authority to unattended clients. A capability is shipped only when its advertised modes have handlers and verification.

### Key Technical Decisions

- KTD1. Use a shared typed catalog for schema, scope, annotations and validation in server/src/mcp_transport. Preserve raw duplicate-member validation. Connect server/src/mcp_service/transport.rs and server/cloudflare/src/oauth/transport.rs to the same domain operations. Enforce the runtime's actual abilities in both listing and calling.
- KTD2. Keep the server dependency boundary in server/AGENTS.md. Reuse server/src/collection/mcp transaction, stamp, generation, search and browser primitives. Share pure model behavior within the allowed layer. Require differential fixtures against Meguri's native behavior before exposing scheduler or renderer changes. For engine-dependent jobs use a separately authorized Meguri client with generation-bound input and committed sync readback. Require a live executor before advertising those modes.
- KTD3. Bind a short-lived plan to the grant, collection generation, target IDs and dependent revisions. Check losses again under the writer. Back up destructive operations before applying them. Persist operation receipts alongside publication, or use a recoverable journal with definitive commit evidence. For native writes prepare an external journal with request hash, allocated IDs, expected pre/post stamps and result before commit. Finalize before releasing admission and resolve interrupted writes before admitting further mutations or sync on restart. Block uncertain replay. Fence history, undo and replay by account, grant, data epoch and publication. Expire inverse data and purge it on account reset or deletion. Preserve the Worker copy-and-publish path and native queue/authority ordering.
- KTD4. Follow specs/notetypes/schema-changes.md and specs/sync/meguri-provider.md MP7 for structural edits. A remote plan needs an immutable baseline, a retained prior generation, exact loss checks and a device reconciliation path. Refuse an incompatible or overtaken baseline without discarding local work. Isolate small incremental edits from full replacement.

### Implementation Units

1. **U1 — Catalog and inspection (R1, R2, R6).** Extend descriptors, inputs, typed dispatch, fixed diagnostics and bounded collection readers. Expose capabilities, card selection and details, deck hierarchy, note type details, tag inventory and basic statistics. Verify exact tool sets and calls through both protocol revisions and runtimes. Reject malformed, oversized and cross-account requests. Prove sparse pages resume and date-only listing works.
2. **U2 — Management authorization (R1, R7).** Extend server/src/accounts/oauth, Worker OAuth, consent and connections. Migrate old grants, pending codes and refresh families to their original access. Enforce optional operator-registered client identity and exact redirects. On retirement or callback rotation invalidate pending and active authority, preserving historical records for restore. Test retirement, restart, denial, expiry, revocation during queue wait and refresh replay. Verify the web flows with generated accounts.
3. **U3 — Safe batch authoring (R2, R3, R7).** Build typed selections, preview/apply, receipts, list/get/undo and note operations over write.rs and browse.rs. Bound batches before effects. Assert duplicate retries after a lost reply produce one set of IDs, stale siblings invalidate plans and failed middle items roll back. Verify new cards and deletion graves on a second client.
4. **U4 — Organization (R4, R7).** Implement deck and tag changes, card movement, flags and manual scheduling. Recheck tree collisions and cycles. Distinguish filtered and home decks. Test a moved sibling, a filtered card, default deck deletion, stale losses and unmodified schedules on native sync.
5. **U5 — Authoring and options (R3, R5, R7).** Implement type drafts, rendering, field mappings, card generation, configuration and presets. Test field rename versus reordering, template removal, cloze changes, sibling preservation, shared presets, daily expiry and refused full sync. Exercise recovery after an intervening device upload before enabling structural writes.
6. **U6 — Learning (R6, R7).** Project bounded review history, statistics and forecasts. Implement filtered study, FSRS evaluation and review actions with expiring card state. Compare results with generated native fixtures across rollover and timezone boundaries. Return the original receipt on identical replay and reject a new grade for consumed state. Assert exactly one history entry. Practice must leave durable state unchanged.
7. **U7 — Files and recovery (R6, R7).** Extend staged transfers with bounded media retrieval, references, occlusion, package and text exchange, inspection and backup operations. Validate byte limits, names, grant ownership, referenced assets and publication races. Test interrupted transfers and backup recovery on disposable accounts.

### Verification and rollout

Use tools/mg cleanroom for each implementation or fix. Run tools/mg sync-server-test and sync-server-lint, sync-cloudflare-check and sync-cloudflare-test for shared code and the web suites for consent. Exercise real loopback transport against synthetic data. Compare committed records via incremental sync. Check generated clients can refresh tools/list and invoke new shapes. Keep hosted refresh evidence separate from local results. Use Antigravity for independent reviews and record exact hashes and findings in the dated review log. Require applicable privacy, provenance and similarity checks and CI. Disable unsupported modes at dispatch as well as discovery. Preserve old grants, committed data and receipts on rollback.

### Acceptance examples

- AE1. Create a nested deck and a two-template type, add a batch with attachments, move and suspend one sibling, inspect the other and verify the collection after sync.
- AE2. Preview removal, sync a changed target from another device and reject the stale apply. Disclose that offline edits are invisible. Rehearse offline peer reconciliation and recovery separately. Retry a successful write after losing its response and verify a single effect.
- AE3. Change only today's limit, compare due counts, practice without persisting an answer, grade once and verify the history. Export and inspect a generated package before a restore rehearsal.
