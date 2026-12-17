# Cloudflare durability failures

Filtered fixer, 2026-12-17. Read the implementer role first; used reviewed
Meguri source only. No private/reference input, network, build, test, commit,
README, notices or U2 implementation edit. Supplied evidence: Rust green and
diagnostic workerd 13/17 before subsequent sibling hardening and 16 host tests.
This source-only repair establishes no new passing runtime result.

- Both literal downloaded-tag assertions explicitly select BINARY collation.
- Full/media pinning holds readers and their first chunks before replacement,
  then requires unread wire tails. Media remains 300,000 bytes, now deterministic
  high-entropy data; the old ZIP's directory, local names, stored sizes, CRCs,
  metadata mapping and exact payload are checked. Full size and 97 rows remain.
- Repeated interrupted uploads run through a Miniflare-only object subclass.
  Each awaited call reaches real workerd storage and completes server cleanup;
  separate aborts require actual source cancellation. All ten iterations check
  stage reclamation and zero admission reservations, before the next public
  metadata request. No client rejection catch can swallow an assertion.
- Production aborts cancel the reader and prevent execution/publication.
  Cancellation starts immediately; durable stage retirement and slot release
  precede awaiting a slow cancellation promise. A focused host regression holds
  that promise open and observes reclamation before releasing it. Account-stage
  admission is four, matching advertised concurrency; other budgets remain.
- Offline diagnostic instrumentation handles named catches and wraps the
  exclusive method for initialization failures. It does not depend on import
  lists, constructor text or the removed periodic alarm. Diagnostic changes
  remain confined to disposable runtime copies. Registered the existing manual
  sync-cloudflare-notices job among tier utilities.
- Native hostkeys authenticate until revoked. Authentication and sweeping
  ignore the legacy expiry column, preserving metadata version 1 and previously
  issued keys; new keys store the maximum signed integer in that column.
  Generation/enabled checks and revocation remain. Added a Rust regression for
  legacy expiry, sweep, disable, generation change and key deletion; retained
  existing tests. Updated only affected native runtime facts in API.md.

One source consistency pass; no execution permitted in this session. Integrator:
review the complete patch independently, run focused Rust, host and workerd
verification through MG (including sync-cloudflare-test --diagnose), and retain
actual evidence. In particular verify the test-only Miniflare RPC harness and
abort propagation under the pinned runtime. Provenance/privacy/similarity gates
and commits remain the integrator's work; this note grants no acceptance.
