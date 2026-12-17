# Cloudflare Sync review

The initial base is 5b5c4d846819fd616c3ee3fb77831636372e964a. The task is an opt-in Rust Worker for Workers Free. The integrated gate remains failed as recorded in verification-status.md.

The initial plan review covered protocol and authorization constraints, template isolation and Free limits. Antigravity and independent reviewers highlighted revocation, capacity, recovery and stale object versions. The plan includes those cases. All test inputs must be synthetic.

Independent reviewer repo checked the complete plan and implementer record, including paths, and admitted only public information. SHA-256 for the plan is c5c89b8d04b2aca98a1583f00d011b65a06dc20015d2f1c2f8a151302d5dd561. The record digest is bbbf547e4a5242fe678215e9f3ec48f8963ce4d4f657fa1245202964aba0ffa6.

## CF1 and CF2 service integration

The filtered implementation started at 4d166fd9c. The integrated source starts
at 58ae88de2 after the independent provider harness and session records.
The protocol engine and service authority ship together because the service
replaces bootstrap-only routes. The separate package is generated from a
committed source revision. No change to native server configuration or storage
is required. The initial focused delivery does not certify whole-app health.

Independent filtered and Antigravity reviews covered block publication, media
and round leases, browser identity, recovery and restore, OAuth, the provider
proxy, licensing, Docker and packaging. Corrections include separating active
overlays from committed reads, fencing revoked writers, avoiding partial
publication on savepoint rollback, and waiting for the operator journal before
reporting rejection. Restart tests now check changed commands with a reused
nonce. Maintenance retains old recovery points on capture failure. Reset
supports disabled accounts and returns the fresh row. External storage and URL
attachment imports remain disabled on this target.

The first two disposable provider trials failed during review-send. The trace
showed applyChanges rejecting an analyzed tiny collection, then abort reporting
a stale session. The fix validates real USN indexes and bounds any fallback
scan. A new negative test used a Node SQLite reader without the unicase
collation. It now reads the identical rollback invariant with the existing
Meguri helper.

Focused MG receipts on synthetic inputs

- Native sync-server-test 20261217T151511Z-20042 passed 530 cases. The native
  web check passed 17 tests. Web build 20261217T152722Z-50509 supplied assets.
- sync-cloudflare-test 20261217T155514Z-95695 passed 196 Rust tests, with one
  optional benchmark ignored. 78 of 79 workerd cases passed, with only the
  negative test reader above failing. The private operator rehearsal passed.
- The provider self-tests passed 29 admission and 25 proxy tests.
  cloudflare-provider 20261217T155731Z-5633 passed all six client phases
  against a temporary Workers Free installation. The existing Rust provider
  completed 28 collection and 16 media requests, including Good review, FSRS,
  exchange and cold reopen. The Worker had a temporary host, expiry and route
  guard with status-only diagnostics plus memory and storage sizes. No web
  assets were deployed remotely. Maximum observed Wasm linear memory was
  25,165,824 bytes and the largest sampled SQLite size was 2,555,904 bytes.
  These are small fixture observations, not total isolate consumption or a
  capacity guarantee. All three temporary installations and namespaces were
  removed, with zero test resources left in inventory.
- sync-cloudflare-build 20261217T155534Z-96964 and sync-cloudflare-notices
  20261217T155552Z-97610 produced the release inputs. cloudflare-distribution
  20261217T155605Z-96956 passed Wrangler dry-run and local HTTPS smoke tests
  for health, setup, eight assets and missing paths. sync-cloudflare-browser
  20261217T155637Z-2688 passed eight checks including disabled-account reset.

Independent non-author reviews covered complete public snapshots and session
metadata, including literals, paths, comments and embedded bytes. Admissions
use only exact path and SHA-256 pairs in the privacy ledger. No pattern or
scanner behavior changed. The 50 reviewed session record digests and original
commit histories are retained. The isolated development paths do not belong in
public evidence. Independent binary review covered all ten Wasm sections and
confirmed the synthetic missing-login verifier. Release, test and distribution
copies matched SHA-256
22507f0eb82eba1db8ddb62e64586bb94cc43e17f86b009304216194c9774fe6.
