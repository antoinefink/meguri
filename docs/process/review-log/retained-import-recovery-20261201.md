# Retry setup for an activated import

A collection import can activate the new collection and then fail
during app setup. If that failure follows provider attachment, the
recovery sheet can reopen after the provider hold was released. The
original editor reservation names the predecessor generation. Reusing
it to take the hold again could leave Continue Recovery unable to start
its provider drain.

The recovery path now checks the confirmed activation receipt, the
same pending import and editor reservation, and the current Ready
generation before retaking the hold. Normal editor admission still
checks the reservation's generation.

The test activates a real synthetic collection, then refuses one deck
tree read after provider attachment. It clears that fault and calls
Continue Recovery once. On the original handler, the provider accepted
foreground work and Continue returned without retrying setup in
`swift-test/20261201T004132Z-58308`. The control checks that the same
generation becomes ready and that the safety backup, original package
and retained import receipt survive. It also checks one source release.

The filtered export `cleanroom/20261201T004002Z-57825` has SHA-256
`c8284e7e6e7331300e199d2e7b367251d060ee86ca141db0011cb1eab24e183c`.
The corresponding implementer record has SHA-256
`e4af14d36935769b97710bb5172b13cb64c34bb0f15b5a4c8c49e869e27a9288`.

One Continue completed setup on the original activation in the repaired
test. All 147 selected Swift methods passed in
`swift-test/20261201T004215Z-60142`.

Review identified a second Continue while the provider drain is still
pending. The first revision let both actions reset navigation and
start setup. The held test observed two navigation resets in
`swift-test/20261201T010158Z-85064`.

Continue now admits one active recovery. A separate control refuses a
drain and confirms a legitimate later action can finish setup. The
tests also check the retained safety backup and exactly one source release.

The admission export `cleanroom/20261201T005838Z-84028` has SHA-256
`37b74c1c9374214133b18d3cb8446914c0668773537a484cce81f65382c32e96`.
The fixer record has SHA-256
`31659219906c58db7e2710d3ea64a9ec9f9c321acb3ca3601642a380dd03a494`.

Both admission controls passed alongside the Startup suite in
`swift-test/20261201T010247Z-87125`. See the verification register for
the separate cumulative package run and isolated checks.

The final export `cleanroom/20261201T010529Z-89759` removes the obsolete
comment above the revision check. Its SHA-256 is
`62f22a467d3a939b1ef7ac5668b14e7557cd75a07a5702d4fede4c8e0783aac9`.
