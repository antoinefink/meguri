# Startup lifecycle generation

Core publishes Opening and Upgrading on the predecessor generation.
The open job and the main-actor event consumer finish independently,
so a direct Ready read can publish the current generation before
those earlier events arrive. A late transition could replace Ready
with Loading. Startup then returned with Browse unavailable.

The owner now ignores lifecycle events from earlier Core generations.
Core stamps a normal close with the generation it closes. A reopen
advances the generation, so a delayed close from the previous collection
cannot put the new owner back into Unopened.

The clean MeguriKit rerun in `swift-test/20261130T194221Z-98827` exposed
Loading after provider attachment. The Backup Cancellation method
passed all three arguments alone in `swift-test/20261130T195050Z-9487`.

The new regression opens a bundled synthetic collection in Core.
It delivers predecessor Opening and Upgrading, then the current
Ready, while the app is still finishing startup. With the guard
removed, the regression observed Loading and Browse unavailable
after startup in `swift-test/20261130T210114Z-9720`.

The repaired regression and both same-generation controls passed in
`swift-test/20261130T210301Z-15756`. The same run passed all three
Backup Cancellation arguments, first deck tree presentation, and
close and reopen with real Core.

The package rerun on `3d3c9abfb` reached backup preparation. The
owner used generation 1 while the deck tree used generation 2. The
backup list read cancelled and restore had no selection. The new
control delivers the predecessor's Ready during the Core snapshot
read. With only the Ready guard
removed, it reproduced the empty list, cancelled read and refused restore
in `swift-test/20261130T212025Z-56501`.

Two independent Codex sessions reviewed the full source and test
files and confirmed the implementation and its provenance. The
filtered export `cleanroom/20261130T205826Z-5698` has SHA-256
`88ecb08beaab69b4d012b0a1452c2b041d86a46dd9a8cb03a194a833c385e797`.
The independently reviewed role record has SHA-256
`a62fa80f6b5b156d966f814a83020091395fd5c346c06bcba63825d9d5a45345`.

With the Ready guard in place, the exact backup entry was selected
and the cancellation and reattachment journey completed. The
five focused methods passed in `swift-test/20261130T212132Z-59136`.

Codex reviewed the full source, test and role record in separate
sessions and confirmed public content. The filtered export
`cleanroom/20261130T211754Z-55316` has SHA-256
`a179ca8bee26ad9404631e17296dfde51fb51eeac8d93ec0ef0460300d3d71e0`.
The fixer role record has SHA-256
`a9288f4c1d56f5345dd9b4358dbace7a86b1da5bfbad7fdc4282b0982f5cd641`.

The clean run on `731c419c` still found Unopened after provider attachment
(`swift-test/20261130T212445Z-68459`). During startup, a stale NoCollection
event can produce that state. The extended control introduced an older
NoCollection before current Ready. With the earlier guard, it reproduced
Unopened at the end of startup in `swift-test/20261130T213837Z-89695`.

The complete guard passed all five focused methods in
`swift-test/20261130T214010Z-92753`. Core's real close event carried the
generation it closed. The reopened owner reported Ready at a newer
generation. The startup and Browse tests checked Browse access. The
backup list, restore, cancellation and reattachment also passed.

The final clean MeguriKit run passed all 2,150 reported outcomes in
`swift-test/20261130T214227Z-96590`. [Hosted verification](https://github.com/antoinefink/meguri/actions/runs/46519549790)

Separate Codex reviews covered the final source, tests and role record
in full. The last filtered export `cleanroom/20261130T213627Z-87276`
has SHA-256 `a69ee7e55eef44cd919ee33da7baac1bd9aec0d00390dc63402719d9636de73d`.
The corresponding role record has SHA-256
`053d06aa166bd508e886020f59d210c696fc7f88320fb0dba903ef72ab4b2f7d`.
