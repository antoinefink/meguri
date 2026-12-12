# Browse selection during a same-query refresh

The unit starts at `7ce5ded0881cefaeb62e7dd8a1f978f50d84131e`.
It covers R1154 and [H12](../../../../../specs/browser/result-sets.md#h12-selection-by-id-and-index).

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
the pull request. The [verification register](../../../verification-status.md)
records the inherited timing failures in the cumulative package run.

## Empty corrective matches

Review of the first PR commit found that an empty corrective match could
select the first row of the replacement. The outgoing table's selected card
can be missing from the new search or still ahead of the published prefix.
Both cases gave Browse commands an unrelated card in the held revision.

H12 now leaves the model selection and command target empty while a late
corrective map has no match among the published rows. It retains the map so
an exact card can appear at Progress or Complete. Ordinary mappings use the
existing first-row rule. The opened wide Duo can also make its existing
default note choice outside Select, which supersedes a pending mapping.

In `swift-test/20261201T021617Z-38441`, the chosen synthetic card ID 1041
produced command target ID 1001 when absent from the complete replacement,
and ID 340 before the streaming prefix reached it. The regression checks
both initial cases and confirms that the surviving streaming card regains
the command target at completion. It exercises an intermediate progress
update and records the targets the observer actually sees. The model tests
use synthetic data.
