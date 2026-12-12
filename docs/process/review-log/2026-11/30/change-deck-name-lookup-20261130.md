# Change Deck name lookup

Starting commit `ae88d2d838bdd5d206b18472401c2e454bccbf8f`.
Scope is `browser/bulk-actions` B7 and `decks/decks` D18.

Change Deck kept the last completed absence check when the query changed.
Typing A, B, then A could restore Create before the second lookup for A
finished. With no matching deck row, confirming could start Move. The
sheet now clears the old absence result as soon as the query changes.
The existing lookup guards still check cancellation, query and generation.

The regression makes both edits and attempts Move in one main-actor turn.
On the original code, the stale option appeared and confirmation started
the scripted command (`swift-test/20261130T151352Z-13507`). With the fix,
the sheet remained in editing and sent no action. Create became available
again when the fresh lookup found no deck. All 16 Browse sheet tests
passed, including the existing-deck and inline-create paths
(`swift-test/20261130T151503Z-15686`).

Clean-room export `cleanroom/20261130T151141Z-12322`, session
`s-20261130T151122Z-f3329215`. The independent reviewer read the complete
session record and classified it as public. Verified SHA-256
`6791b6c4eb7717eb7e26351158fa98e720cc8244b0eea3569d62cc987ccabe20`.
The [verification register](../../../verification-status.md) records the
pending integration coverage.
