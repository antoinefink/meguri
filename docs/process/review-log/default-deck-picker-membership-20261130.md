# Default deck picker membership

Starting commit `0b0852016e0bf6202d4e85788550bdd186a74ef8`.
Scope is `decks/deck-list` H6.1 and H11 and `browser/bulk-actions` B7.1.

Home Deck Search and Browse Change Deck now use an indexed read for a
card with `did = 1`. Each picker uses the generation of its deck names.
Home refreshes retained results when a committed card or deck change can
alter membership. The Create row continues to check the exact stored name.

The native control restored the old study aggregate and failed because a
card in a child deck made Default appear (`core-test/20261130T171826Z-82497`).
The corrected synthetic fixture verified child-only and filtered placements,
a direct card, a suspended card move with equal counted trees, and a typed
stale-generation refusal (`core-test/20261130T171714Z-81208`).

The Swift control ignored the membership revision, reused the old key and
kept Default hidden after the move (`swift-test/20261130T172132Z-87059`).
The model fixture supplies the revision directly. The real generated bridge
and instrumentation passed nine checks, including a stale read after reopening
(`swift-test/20261130T171932Z-83641`). The package and VM checks run against
the final commit during review.

The filtered implementation used session `s-20261130T170737Z-44b1733e`.
The final export (`cleanroom/20261130T171930Z-83341`) includes fixture-only
closure corrections from the first Rust and Swift compile checks.
A separate read-only review classified the patch and session record as public.
The verified export SHA-256 is
`fd23edc20f6e0164fe2f03709d721453d240474317920a074157f7fa7d94abab`.
The verified session record SHA-256 is
`237bb17768afc31e88edf7f204254d35ee124597bcd39f11b8b1a146395c468d`.
