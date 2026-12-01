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
