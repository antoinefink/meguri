# Web study technical trial

Starting revision `cc7ded12de81a7e862b95344d4e0b0bc24d8f498`. The [plan](../../../../plans/2026-12-24-1429-feat-web-study-plan.md) uses the supplied design archive `meguri-web-study-design-package.zip` (SHA-256 `135090e6678863f80d8ab30f86cad575f7cc28290f5e4263773af2c97a28bd8d`). Its numbered files and screenshots are relative to the archive's top-level folder. Only synthetic examples were used.

## Review

Independent contract review covered consistency, feasibility, scope, product, design, security and competing writes. Antigravity also reviewed the plan, the proposed W14 contract and the storage boundary. The specification distinguishes the displayed content from its scheduling token, invalidates undo before any history delivery, and keeps each card's scripts in a fresh document. The package's saving rule requires a stable action ID for custom study even though the example type omits it. The waiting button follows native eligibility. An FSRS-off collection must match native refusal. No alternate scheduler is authorized.

The comparison uses a device-owned clone for the engine. A device writer opens its own connection, runs day maintenance and writes a local journal. Its pending stamps would not reach another device via the server's ordinary incremental query. Server study must retain the hardened connection, publication barrier and server stamps. Automatic D7 restorations retain the existing card stamps.

## Initial checks

- Offline Chromium exercised all 21 supplied situations in the reference prototype, MG study-prototype `20261224T132905Z-83052`. This is design inspection only.
- MG cleanroom boundary probe `20261224T132749Z-78949` passed. The experiment uses a separate task checkout at `761edb730`.
- MG sync-server-package `20261224T133528Z-95935` passed for the unchanged server. The ARM64 runtime image was 55,179,724 bytes.
- MG sync-server-test `20261224T134156Z-2339` passed the existing Browse incremental write and grave test. It does not exercise a grade.
- The inherited [integration register](../../../verification-status.md) still records a failed full gate. These checks do not replace it.

## Public-file review

Antigravity reviewed the complete public contents of the three task records and the following documents. Only exact hashes requiring admission are added or refreshed. No matcher rules or private inputs changed.

- `docs/process/provenance/sessions/s-20261224T132748Z-d6943d1f.json` — `e6856d1d2129f5a2e1e44fea4f67d43a95ed0ac1a4084894be0394feda1b513b`
- `docs/process/provenance/sessions/s-20261224T132750Z-f9d38c5a.json` — `e86da07a159a3dd4ecde1f937210c4299f604fc0f51c5eac71a0850de8678fdb`
- `docs/process/provenance/sessions/s-20261224T132751Z-59c8497d.json` — `5e592672a69664fffe729a0a7b4512727032be05e7b96cea4ebaa5de29a0c5a8`
- `docs/design/decisions.md` — `ad85961d3a22725a2138d8e0389a51e3e8a7d087a938534ed9213ed5d2de9499`
- `docs/plans/2026-11-25-1512-feat-online-browse-plan.md` — `8638a95c2abc4ff06acd5622d7ffdc25f9a5df501e0f801d4f2caa31ca669671`
- `docs/plans/2026-12-24-1429-feat-web-study-plan.md` — `fa85a9f7f216ffefea09aa18d35fcf818f9be7f9db7a94b010ef24443e39388d`
- `specs/servers/meguri-collection-mcp.md` — `9cf45659cfb221cdcc0b62bc5eda0b29ee45dfc6e5ac518ca040a09ddf5e5b4b`
- `specs/servers/interop-vocab.txt` — `fc0ca7557b2d053303e688fa8484ac213132061867deffa2bbdf122e838f0470`
- `specs/servers/meguri-sync-web.md` — `73cf4342c15dee78f5c733463946efbb5c52eb6d160003304d421c40f1631791`

Antigravity rechecked the final W14 and vocabulary after the fixes. FSRS preparation runs only on a study request. The web client uses server-relative deadlines. Removing generated cards on undo publishes fresh graves for devices that already received those cards.

The independent local document reviewer checked each complete file below and approved its public contents. The dependency table was corrected and reviewed again against the resolved normal edges.

- `server/AGENTS.md` — `1bbc5f44ca94955c5050a53f2c3d96320875712c69b411fc2e523335666330a8`
- `server/DEPENDENCIES.md` — `9bde84f053549d5c39b7690d71111fb85dd4ed1d34873ab3892f8a15723914e1`
- `specs/sched/day-clock.md` — `add9730b2e63058488ca4d5a809716232aee58012d32c1683d3ee73a0d19b867`

## Batch 0 decision

Recommend A. Keep one server writer. Reuse the scheduler, typed storage reads, query functions, text and templates. The prototype borrowed the existing connection for typed reads and called shared queue, state, answer and requeue rules. For production, extract the remaining common inputs and effects into shared code used by both clients. Stop if that requires rewriting the session rules. Never ship this restricted trial adapter.

B worked on a clone. Using it directly on the published file would change storage ownership, journal handling and write stamps. The package requires a decision before proceeding. No runtime dependencies, web routes, browser code or production flags changed in this batch.

## Measurements

MG `study-quick` run `20261224T140718Z-10782` passed the isolated integration test. The synthetic collection had 50,000 cards on separate notes, 1,000 due reviews, one normal deck, FSRS on, load balancing off, a fixed clock and daily limits of 9,999. A limit of 100,000 had fallen back to 200 in the first queue run. The corrected test still required exactly 1,000 admitted reviews.

- Both due order and ascending retrievability matched native for 50 consecutive answers each. Each step compared the card, four labels, counts, resulting card, history and deck counters. Only history identifiers and sync sequence numbers were normalized. Ratings cycled through Good, Easy, Hard and Again. The two orderings differed.
- A signed-in test route saved one Good answer with 1,234 ms elapsed. The transaction advanced the collection sequence once and advanced the previous modification timestamp by one despite a clock behind that timestamp. A synthetic protocol peer applied the card, history and deck counters on an independent copy before checking counts and finishing incremental sync. A second round delivered none of those rows again. This used real loopback HTTP and a test peer, without running a device app.
- A browser offset of −60 minutes west produced UTC+1. Checks covered offset bounds, the 04:00 boundary and a UTC comparison. The stored local offset remained unchanged. This supports D8.2. The fixture had no buried cards.

MG `study-probe-timing` run `20261224T140844Z-11543` compared both 50-step traces again in separate network-disabled ARM64 Linux musl release containers. Each row is a single process on a fresh synthetic clone.

| Queue | Wall ms | CPU ms | Peak RSS at entry and exit, KiB |
| --- | ---: | ---: | ---: |
| A due | 3.444 | 3.448 | 9,148 |
| B due | 8.420 | 8.424 | 9,600 |
| A retrievability | 3.969 | 3.975 | 9,872 |
| B retrievability | 5.426 | 5.437 | 9,784 |

A measured environment reading and queue gathering inside the server transaction. B also included the native day prelude and snapshot. Neither included opening the collection. Peak resident memory is the process high-water mark, unchanged across each measured call. These samples cannot isolate the queue allocation or establish end-to-end latency.

MG `study-trial-images` run `20261224T140052Z-8916` measured A at 56,259,280 bytes and B at 61,181,903 bytes. Both linked live probe commands without test hooks. B required a disposable Linux musl fix using the equivalent rename syscall with the same no-replace semantics. After Antigravity flagged build order, a clean, separate control with the same trial lock and no study features measured 55,208,122 bytes (`20261224T140732Z-11145`). The probes retained the baseline notices and source inventory for comparison only. MG `sync-server-deps` passed for the experimental graph (`20261224T140109Z-9369`). Release packaging needs fresh notices and verification.

Antigravity reviewed the trial twice. Fixes included fixture permissions, closure ownership, incoming peer application and image controls. The experiment leaves sibling and leech effects, filtered decks, load balancing, rollover writes, crash recovery, concurrent changes, undo delivery barriers, rendering and browser acceptance to later batches. The temporary jobs and source changes are excluded from integration. Hosted CI and similarity remain pending.
