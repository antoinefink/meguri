# Startup lifecycle generation

Core publishes Opening and Upgrading on the predecessor generation.
The open job and the main-actor event consumer finish independently,
so a direct Ready read can publish the current generation before
those earlier events arrive. A late transition could replace Ready
with Loading. Startup then returned with Browse unavailable.

The owner now ignores Opening and Upgrading events from generations
older than its current Core generation. The same-generation controls
still enter Loading and return to Ready.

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
close and reopen with real Core. The clean cumulative MeguriKit rerun
will verify the repair with the rest of the package.

Two independent Codex sessions reviewed the full source and test
files and confirmed the implementation and its provenance. The
filtered export `cleanroom/20261130T205826Z-5698` has SHA-256
`88ecb08beaab69b4d012b0a1452c2b041d86a46dd9a8cb03a194a833c385e797`.
The independently reviewed role record has SHA-256
`a62fa80f6b5b156d966f814a83020091395fd5c346c06bcba63825d9d5a45345`.
