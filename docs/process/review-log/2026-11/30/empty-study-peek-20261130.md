# Study warmup for an empty queue

Starting commit `981cea5ef74035816f02ab29b3ec8e300912f40f`.
Scope is `sched/review-session` C2.1 and C3.

Study warmup built the collection-wide load balancer after the selected
queue returned no card. Independent review confirmed that the chooser
can wait for an actual card. Admission, timing and queue construction
remain ahead of that decision. An unused malformed Easy Days preset
still refuses admission when load balancing is on.

Six baseline cases passed (`core-test/20261130T122257Z-61334`).
Seven behavior cases and a temporary A/B probe passed with the patch
(`core-test/20261130T122631Z-70029`). The focused checks cover empty
and nonempty peeks, the first-card identity at Start, Easy Days refusal,
no collection write and no session start hook.

On an empty deck with 5,000 synthetic due cards in another deck, median
peek time went from 883 to 45 microseconds (ten samples per version in
one optimized Docker test process). The timing excludes fixture setup.
The committed tests contain no timing threshold or duplicate code path.

Clean-room export `cleanroom/20261130T122248Z-54111`, session
`s-20261130T122215Z-51dcc7eb`. An independent agent classified the
complete session record as PUBLIC. Reviewed SHA-256
`89b226e82a9ff28d022c03a8b33c6b7458d75295235a1332a4b3e7dd9caed6fc`.

The unrelated [integration register](../../../verification-status.md) retains
the inherited full-gate failures, including the editor-to-review test
stall.
