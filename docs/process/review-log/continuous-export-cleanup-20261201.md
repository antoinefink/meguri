# End continuous export after a cleanup retry

This unit starts at `a1d2521e0cb0eebc67c3cc111fceda7643b2f71f`.
[The export sheet contract](../../design/native-interface-contract.md#n173-exporting-the-collection)
ends a continuous export after a completed save or native cancellation.
[The provider lifetime contract](../../../specs/package/file-export.md#e4-native-destination-and-lifetime)
keeps its prepared file available while the provider holds it.

If releasing the provider fails, the export sheet shows Retry Export
Cleanup and keeps the prepared file. After a successful retry, the old
code released the provider but skipped the step that discards the prepared
file and closes the sheet. The retry now calls the same completion step as
a successful save or cancellation. The existing completion checks still
require the provider to be released and the result to be safe to finalize.

## Verification

The synthetic collection fixture exercises app-controlled save, a native
save completion callback, and native cancellation in both export modes.
Each case fails the first cleanup attempt and then releases a real Core
lease on retry. Saved cases compare the published file with the prepared
source before the retry and a separate on-disk copy afterward.

An earlier fixture held its own lease through the file check
(`swift-test/20261201T041122Z-7552`), which deferred Core's removal after
coordinator completion. The native adapters keep the coordinator as the
lease owner. The final fixture keeps only the URL and the lease identity
for its assertions and checks for file removal immediately after retry.

The test-only control `swift-test/20261201T041504Z-11578` ran all six cases on
the old coordinator. All three continuous cases retained the artifact and
failed the idle completion assertion after retry. That stopped each
compound assertion before its file or sheet check. The three noncontinuous
cases completed without issues. The PR records the checks on the fixed
commit.
