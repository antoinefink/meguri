# Join continuous export cleanup through retry

This unit starts at `8d7883099627fb5edd016234bd69e940f31f35fe`.
[Export completion](../../../specs/package/transfer-sheets.md#x73-export-prepare-then-the-save-dialog)
removes the prepared artifact and closes the sheet after a successful
save or native cancellation. [Provider lifetime](../../../specs/package/file-export.md#e4-native-destination-and-lifetime)
keeps that file available until native access ends.

A successful cleanup retry now finishes the original continuous export.
It releases its provider lease, removes the prepared artifact and closes
the sheet. Collection close and backgrounding can join the retry task
through removal. The busy reservation also stays held through synchronous
sheet observers. The retry clears its task before releasing that reservation.

The earlier repair cleared its task before removal. A late submission could
reach Core after close reopened job admission and escape the shutdown drain.
The explicit Done or Cancel action has a separate discard path on the base.
This unit covers the automatic completion after Retry Export Cleanup.

## Verification

The synthetic collection fixture exercises app-controlled save, a native
save completion callback, and native cancellation in both export modes.
Each case fails the first provider release and then lets a real Core lease
finish. The saved cases compare files on disk before and after the retry.
The fixture also observes admission synchronously when the sheet closes.

An additional case holds the real artifact removal just before its Core
call. It begins the same drain used by collection close and backgrounding
while the prepared file is still present. The old one-line implementation
with the same fixture and disposal seam returned from the drain while
removal was held in `swift-test/20261201T061154Z-71379`. It also failed the
busy admission check at sheet dismissal in all three continuous cases.
The pull request records checks on the exact fixed commit.
