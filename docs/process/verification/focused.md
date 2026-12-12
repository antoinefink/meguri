# Focused checks through December 12, 2026

[Integration status](../verification-status.md) · [Review notes](../review-log/)

These entries report what ran at the time. Each result applies to its recorded scope.

## December 2026

**2026-12-12 PR #321 Mac Card Preview inline audio:** Clicking a play button
inside a card requests that clip and keeps the current side visible.
62 focused Browse Swift tests passed (`swift-test/20261212T085341Z-88410`).
The [review log](../review-log/2026-12/12/card-preview-inline-audio-20261212.md) records
the independent review and Mac build. The [PR](https://github.com/antoinefink/meguri/pull/321)
records the Mac VM and hosted verification.

**2026-12-10 PR #316 Sync backup storage:** The focused server runs
covered configuring the destination, verified migration, retry, restore
after restart, and storage cleanup. The browser and frontend suites passed
119 checks. The signed synthetic endpoint used the R2 signing region
`auto`. No live bucket was used. See the
[review log](../review-log/2026-12/10/backup-storage-20261210.md) for run IDs.

On the AWS-LC candidate based on `6c75e8696`, the concurrent server selection
passed 65 of 66 cases (`sync-server-test/20261210T113046Z-13367`).
The interrupted-restore case timed out while waiting for the child process
to reach its phase. It passed alone
(`sync-server-test/20261210T113237Z-16151`). The later hosted
[full server suite](https://github.com/antoinefink/meguri/actions/runs/48538166413/job/149123213159)
passed at `d5228c1c0`.

**2026-12-07 Browse native results table (stacked on #312):** On the Mac,
Browse's results are drawn by AppKit's `NSTableView` instead of SwiftUI's
`Table`. In the test VM on the 150k collection, a scroller drag of 60 frames
took 2.3–2.5 s, with the slowest frame at 21–45 ms. SwiftUI's table took
30–102 s, with frames up to 2.5 s (`perf-ui/20261206T232929Z-38571`). The
jump case's memory peak fell from about 1 GB to about 500 MB. 74 Browse model
tests passed. The Browse UI suites passed, except five cases that fail the
same way on master: the header drag, the bitmap paste, the pinned-preview
resize and two ReviewEditor window-close cases. A real scroller drag and
VoiceOver remain to be checked. See the
[review log](../review-log/2026-12/07/browse-native-table-20261207.md).

**2026-12-06 PR #312 Browse whole-list read:** Once a table shows the
list, Browse reads the rest of it in the background, nearest page first.
It keeps up to 250,000 rows and about 256 MB on the Mac, and 50,000 rows
and 64 MB on iPhone and iPad. 73 Browse model tests passed
(`swift-test/20261206T181145Z-79894`). On the 150k collection, the test
VM showed 0 blank frames and a memory peak about 50–60 MB above master
(`perf-ui/20261206T181228Z-81983`). A real scroller drag remains to be
checked by Antoine. See the
[review log](../review-log/2026-12/06/browse-whole-list-20261206.md).

**2026-12-06 PR #308 Media settings redesign:** Settings → Collection →
Media now shows the result first, with Media Files and Media Trash groups and
sheets for file lists. The media UI suite passed 3/3 on iPhone
(`ui-test/20261206T164612Z-87880`) and on the Mac
(`ui-test/20261206T165028Z-98636`), both on clean `ae2ba70`. It covers light
and dark appearance, the largest text size, the move confirmation, and restore.
An agent review, two Codex cleanroom reviews (`cleanroom/20261206T145921Z-69676`,
`cleanroom/20261206T163607Z-44974`) and CodeRabbit found issues, and all are
fixed or verified. The iPad and the opened Duo were not run. The model is
unchanged, so its Swift tests were not rerun.

**2026-12-06 PR #314 Card Preview instant stepping:** In Cards mode, the
Mac Card Preview window renders the next row's card as soon as Next or
Previous changes the selection. Play stays before Front | Back, dimmed
without sound. 60 focused Swift cases passed
(`swift-test/20261206T193206Z-51026`), and the Mac UI journey passed in
light and dark (`ui-test/20261206T193306Z-54251`). Antoine still needs to
check the speed on his own collection. See the
[review log](../review-log/2026-12/06/card-preview-instant-20261206.md).

**2026-12-06 PR #309 Browse scroll read-ahead:** The Mac Browse table
reports the rows it shows as it scrolls. The model reads three pages ahead
in the direction of the scroll. 69 Browse model tests passed
(`swift-test/20261206T164720Z-90673`). In the 150k scroll performance test,
0 of 240 frames were blank (`perf-ui/20261206T163212Z-39219`). That test
also showed almost none before the change, so it does not reproduce the
report. A real trackpad scroll remains to be checked by Antoine. See the
[review log](../review-log/2026-12/06/browse-scroll-read-ahead-20261206.md).

**2026-12-06 PR #307:** The focused run
passed 85 Core cases, 48 app-model cases, and 11 Swift bridge and
instrumentation cases. The native journeys checked deck-scoped Statistics,
Deck Options, landscape review controls, Custom Study, and Collection settings.
The opened iPhone Duo posture remains unverified. The server passed 13
maintenance cases. See the [app review log](../review-log/2026-12/06/deck-context-and-media-20261206.md)
and [PR #307](https://github.com/antoinefink/meguri/pull/307) for receipts and
native captures.

**2026-12-01 Widget line with today and best:** The widget's line reads
"23 days · 48 today · best 61". 254 focused Swift Testing cases passed
(`swift-test/20261130T225025Z-64948`), lint-ui passed, and the snapshot
matrix re-recorded 12 renders and passed 32/32 on compare
(`snapshots/20261130T225701Z-84234`). Not yet verified on a real Home
Screen.

## November 2026

**2026-11-30 Home Screen streak widget:** The medium widget (heatmap and
current streak) on iPhone and iPad, fed by the app-written
`widget-activity.json`. After simplification and review fixes, 475
focused Swift Testing cases passed (`swift-test/20261130T214504Z-98905`),
lint-ui passed, the iOS simulator and Mac Debug builds passed, and a
compare-only snapshot run passed all 32 widget renders
(`snapshots/20261130T212401Z-64407`).
Not yet verified: the widget on a real Home Screen (adding it, the
timeline across a rollover, tinted and clear modes as the system draws
them).

**2026-11-29 Browse image occlusion preview editing:** In the Mac Browse
inspector the Preview's pencil swaps the rendered card for the mask canvas
while the fields stay editable. Both Mac VM journeys (light, dark;
`ui-test/20261129T113937Z-5571`) and 94 focused Swift Testing cases passed
after review fixes. `FieldEditorTests` stalled as a group on a loaded Mac
and passed when its affected cases ran alone; the [unit review
log](../review-log/2026-11/29/browse-occlusion-preview-20261129.md) records the receipts
and the open recheck.

**2026-11-27 iCloud retirement:** The removal supersedes the former pause
and retires the CloudKit account, adoption, recovery and signed test paths.
The iCloud migration, local recovery and Meguri Sync paths passed 252
focused Rust cases. The Mac Account & Sync and Settings navigation
journeys passed in the test VM. Both app targets and the remaining
verification tooling passed focused package and VM-dispatch selftests.
The [unit review log](../review-log/2026-11/27/remove-icloud-20261127.md) identifies the
receipts. [PR #246](https://github.com/antoinefink/meguri/pull/246) records
subsequent Swift, simulator and hosted verification. Shared collection,
media, hold-back and Meguri Sync requirements remain active.

Deck Options follow-up (aligned scope captions, no Advanced summary, explained Advanced page with All Decks): 7 string tests and 54 model tests passed; the Mac (5 of 5), iPhone (2 of 2) and iPad (3 of 3) Deck Options journeys passed in the test VM, the iPhone one also at the largest text size. The [review log](../review-log/2026-11/29/deck-options-follow-up-20261129.md) holds the receipts and the help-text corrections; [PR #263](https://github.com/antoinefink/meguri/pull/263) carries the screenshots.

Deck Options redesign (owner's picks 1B, 2C, 3B, 4A) and its Save fixes:
- 25 focused Rust tests passed, including a descending-retrievability order test that saves through the page's draft.
- 54 model tests and 6 string tests passed, and 211 neighbouring MeguriKit tests passed.
- The Mac, iPhone and iPad Deck Options journeys passed in the test VM.
- `FieldEditorTests` `preparedAddDraftFlushFeedsOneDurableU27WriteAndExistingStudy` stalls in the same way with master's resume logic, so it is recorded as inherited.

The [review log](../review-log/2026-11/29/deck-options-redesign-20261129.md) holds the receipts. [PR #262](https://github.com/antoinefink/meguri/pull/262) carries the screenshots.

The main navigation change is tracked in [PR #245](https://github.com/antoinefink/meguri/pull/245). The [navigation review log](../review-log/2026-11/26/instant-navigation-20261126.md) records focused test results, native rendering checks and their scope.

Filtered decks and Custom Study passed 239 focused Rust tests, 152 Swift
tests and both end-to-end Mac journeys. The Mac journeys compared stored
home schedules before and after a timed preview and relaunch. The iOS
simulator app and UI test bundle also built successfully. The
[feature review log](../review-log/2026-11/26/filtered-study-20261126.md) records the
receipts. [PR #237](https://github.com/antoinefink/meguri/pull/237) carries
the native screenshots and device-specific verification results.

The macOS Option B image occlusion editor created two cards from two drawn
masks. Moving one mask, saving, and reopening from Review retained both
positions, the Header, and the tag. The ordinary-note keyboard reopen test
also passed (`ui-test/20261126T151205Z-38579`). Nine Swift bridge tests
and 15 Rust media tests passed, and the iOS Simulator build passed
(`build-app/20261126T141020Z-4293`). [PR #232](https://github.com/antoinefink/meguri/pull/232)
contains the four native screenshots and subsequent verification.

Device backup and restore passed 38 focused Swift tests across six suites
(`swift-test/20261126T165621Z-20752`). Four restore tests on a collection linked
to Meguri Sync and 13 retention tests passed in the Rust core. The native
journeys exercise cancellation, restoring an older backup and recovering the
preceding collection from its safety copy. See the [backup verification
record](../review-log/2026-11/26/backups-preview-evidence-20261126.md) for the per-platform
results, screenshots and limits of coverage.

The selected-deck package branch passed 25 focused package, host and FFI cases
(`core-test/20261126T121257Z-27087`), five associated unit cases and 21
media-capture and package cases after the final protection change
(`core-test/20261126T121753Z-50849`). The fresh-import check covers all eight
scheduling, presets and media combinations. See the [deck export review log](../review-log/2026-11/26/selected-deck-export-20261126.md)
and [PR #235](https://github.com/antoinefink/meguri/pull/235) for native verification.

The tag and note type deletion branch passed 44 focused Swift tests
(`swift-test/20261126T075530Z-61387`) and 40 provider and FFI tests
(`core-test/20261126T074341Z-34877`). The iPad deletion journeys passed
all four cases (`ui-test/20261126T071556Z-86434`). The macOS tag menu
journeys passed both cases (`ui-test/20261126T073941Z-29697`).
Both Mac note type alert entry points passed together. The list test
verified Return, Escape, Cancel, deletion and Undo restoring 90 notes and
180 cards (`ui-test/20261126T080259Z-77935`). The three TLS scenarios
also passed from the FFI integration target (`core-test/20261126T080852Z-89165`).
The branch's independent review is in
[the deletion review log](../review-log/2026-11/26/delete-tags-note-types-20261126.md).
