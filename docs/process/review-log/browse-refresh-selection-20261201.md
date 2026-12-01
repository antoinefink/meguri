# Browse selection during a same-query refresh

The unit starts at `7ce5ded0881cefaeb62e7dd8a1f978f50d84131e`.
It covers R1154 and [H12](../../../specs/browser/result-sets.md#h12-selection-by-id-and-index).

Adding or removing a tag in the registry runs the same Browse query again.
The outgoing table remains selectable until the new first page is ready.
If the selection changes during the read, Browse maps the latest selection
from the outgoing handle to the new one. If a deletion changes the current
card at the same row index, the outgoing handle revision also invalidates the
earlier mapping. Live handle ranges include selected cards outside the rows
loaded by the table. The new list and final selection reach command observers
together.

Browse makes one corrective mapping attempt. A second change during that
attempt discards the correction and shows the new table with no selection carried forward.
The correction covers ordinary same-query searches in the same mode. A
streaming result applies the known prefix and can map the remaining rows
when it completes.

## Failing controls

In `swift-test/20261201T013610Z-12039`, the prior source accepted a selection
of two cards while the page was held. It cleared both on publication, leaving
no target for Browse commands. The streaming case stayed empty at completion.

In `swift-test/20261201T014709Z-17539`, the prior source finished an
optimistic map before the selected card was removed. The outgoing table
moved the selection to card ID 42 at the same index and user revision.
The new table selected the first scripted row, ID 0. The controls
used only synthetic rows.

## Verification

The reviewed working tree passed the three focused suites in
`swift-test/20261201T014438Z-14729`, with 58 tests. The tests cover the
held first page, loaded and unloaded selected IDs, observer targets, streaming
completion, a new choice or deselection during correction, and deletion
during either read. The run also passed the real Core Browse sheet journey
with synthetic data, including Add Tags, Remove Tags, undo and redo.

The filtered final export `cleanroom/20261201T015128Z-22918` reuses the
existing read-only user revision accessor. Exact PR checks are recorded on
the pull request. The [verification register](../verification-status.md)
records the inherited timing failures in the cumulative package run.
