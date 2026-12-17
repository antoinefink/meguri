# Mac Review Activity widget (U165)

Started from `5b5c4d846819fd616c3ee3fb77831636372e964a`. Antoine asked for
the iOS streak widget on macOS. See `stats/widget-families` F0 and N31.
[PR #345](https://github.com/antoinefink/meguri/pull/345) includes the design
log update from master at `1d24d7d8d`.

The Mac extension offers the same medium widget and Home link. Both Mac
processes check their own App Group entitlement before looking up the
container. Publishing still uses the Home read and the existing file format.
Quit waits for pending activity after review and sync settle, before close.

## Review and verification

- Isolated implementation `150501Z-96081` and independent read-only review
  `150750Z-3835` on December 17. The latter found no issues.
- Antigravity flagged missing Mac baselines, a failed read that could leave
  the file stale during quit, and gaps in shutdown and entitlement coverage.
  Added the images, rechecked failure after awaiting publication, and tested
  a held write during actual collection shutdown and a synthetic bundle
  without an entitlement. Antigravity confirmed those fixes and suggested
  covering another queued write and releasing the held read on test failure.
- `swift-test/20261217T152539Z-45058` passed 48 focused tests. The iOS
  simulator Debug build passed in `build-app/20261217T151859Z-26848`.
- `snapshots/20261217T150801Z-5274` built the team-signed Mac Debug app and
  embedded widget. The built plists and signing inputs agreed on the Dev
  group. The guest refused launch with RunningBoard error 5 before any
  tests ran, as in the [existing report](../../../verification/app.md).
  Neither installed Dev profile listed the guest destination.
- For visual evidence only, a temporary local MG job ran ScreenSnapshots,
  WidgetSnapshotTests and StateCoverageTests with ad hoc signing in the
  same VM. It used the existing renderer and comparison for
  `widget.heatmap/*`. Recorded 10 images in `widget-render/20261217T152558Z-47016`
  and compared all 10 successfully in `20261217T152906Z-55137`. Inspected
  light and dark activity, monochrome, broken streak, empty and missing
  states. The streak and counts fit on one line. Removed the diagnostic.
- Staged privacy scans cover the changes. Hosted similarity and CI results
  belong to the PR. The full integration gate remains open. Live WidgetKit
  installation, App Group transfer and clicking through to Home remain
  device checks. No change to the installed app or user data.

## Final follow-up

The publisher now waits until the queue stops changing while it awaits a
write. It still makes at most one fresh attempt on failure. The extended
test holds three successive reads, checks the intermediate file and
releases held continuations on teardown. Antigravity found no further
issues in the follow-up. All 48 tests passed again in
`swift-test/20261217T153115Z-63180`. The final signed Mac Debug build passed
in `build-app/20261217T153115Z-62848`.

## PR review

CodeRabbit identified a change arriving during the flush's own write and
a test that could release a read before it parked. The publisher now checks
the queue and pending events after every awaited write, with no repeat on
failure alone after its own attempt. The test checks the parked continuation
before each release. An additional test changes the count during an active
flush and verifies the updated file before the flush returns.

All 49 focused tests passed in `swift-test/20261217T155042Z-87801`. The
team-signed Mac Debug and iOS Simulator builds passed in
`build-app/20261217T155042Z-87995` and `build-app/20261217T155115Z-91484`.

Antigravity identified redundant reads when a newer write had already
queued after a failure, and sensitivity to slow disk I/O in the test.
The publisher now drains the existing chain before deciding on a read.
The fake service signals each parked read by number, and the test awaits
that signal with a cancellation-safe timeout. The revised patch passed
49 tests in `swift-test/20261217T155606Z-98373` and both builds in
`build-app/20261217T155607Z-98898` and `build-app/20261217T155642Z-3212`.
