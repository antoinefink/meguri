# Integration gate history

[Integration status](../verification-status.md) · [Review notes](../review-log/)

These entries report what ran at the time. Each result applies to its recorded scope.

## December 2026

### Rust performance batch

**December 12, 2026 — failed.** `gate/20261212T170121Z-95673` tested clean
`ed3877bd28dc8e8ca8080dbf16c3004f2cc9ba9e` from batch base
`c3dea3d5a60323e1a2c4783552c9296469497b6b`. The [process reorganization](../review-log/2026-12/12/process-library.md)
also falls in this range. Three jobs failed, one errored, and ten T1 checks
did not start. Whole-tree static checks and similarity were deferred to
the main checkout. Each PR has its own hosted checks. The results below
leave formal acceptance open.

| Unit and review | PR | Started at |
| --- | ---: | --- |
| [Scheduler deck lookups](../review-log/2026-12/12/scheduler-deck-index.md) | [#322](https://github.com/antoinefink/meguri/pull/322) | `c3dea3d5a` |
| [Review queue prediction](../review-log/2026-12/12/session-prediction.md) | [#324](https://github.com/antoinefink/meguri/pull/324) | `f443cc968` |
| [Browse metadata](../review-log/2026-12/12/browse-metadata.md) | [#325](https://github.com/antoinefink/meguri/pull/325) | `6982f2b39` |
| [Search threshold](../review-log/2026-12/12/search-stream-threshold.md) | [#326](https://github.com/antoinefink/meguri/pull/326) | `18f636a71` |
| [Media accounting](../review-log/2026-12/12/media-accounting.md) | [#327](https://github.com/antoinefink/meguri/pull/327) | `1d5591c4c` |
| [Sync snapshot writes](../review-log/2026-12/12/sync-snapshot-inserts.md) | [#328](https://github.com/antoinefink/meguri/pull/328) | `792426704` |
| [Outgoing sync batches](../review-log/2026-12/12/sync-sent-batches.md) | [#329](https://github.com/antoinefink/meguri/pull/329) | `4d99044be` |
| [Download cancellation](../review-log/2026-12/12/media-download-cancel.md) | [#330](https://github.com/antoinefink/meguri/pull/330) | `0d5c911b0` |
| [Statistics by deck](../review-log/2026-12/12/stats-deck-layout.md) | [#331](https://github.com/antoinefink/meguri/pull/331) | `c619e0b6e` |
| [Change Deck membership](../review-log/2026-12/12/change-deck-membership.md) | [#332](https://github.com/antoinefink/meguri/pull/332) | `2a7f0be33` |

#### What passed

- `core-test/20261212T170713Z-3854` passed 6,566 tests with 12 skipped.
  This includes the 10,000-session prediction test and both 150,000-row sync
  tests. Native durability passed all 349 in `20261212T174850Z-8285`.
  Conformance passed the active T0 checks in `20261212T175534Z-11862`.
- Both app builds passed. The Profile deck-tree conversion met its 5 ms
  budget in `swift-test/20261212T190339Z-69469`. Both iPhone smoke suites
  passed in `perf-ui/20261212T193511Z-5042`. `perf-gate/20261212T194449Z-9560`
  warned that the synthetic delay probe lacks a baseline on this simulator.
  The comparison is unchecked.

#### Follow-up on the tested commit

- The sparse checkout lacks files needed by the server reference job
  (`20261212T182720Z-16767`) and one of 1,166 tooling tests
  (`20261212T182721Z-17111`). Separate runs reproduced the missing files
  in `20261212T182813Z-18001` and `20261212T184615Z-39318`.
  In a full checkout, `sync-server-reference/20261212T182843Z-18481`
  passed all 86 checks and `selftest/20261212T184730Z-40420` passed
  the scanner suite.
- Supplementary `gate/20261212T183548Z-20496` passed four server reference
  suites. Missing web dependencies blocked packaging and the candidate
  build, leaving three interoperability runs without a binary.
  `sync-web-verify/20261212T184830Z-41327` and
  `sync-server-package/20261212T185225Z-48242` restored those prerequisites.
  `gate/20261212T185600Z-49839` then passed the provider, candidate build
  and all three interoperability jobs.
- Live conformance had a cleanup error in `20261212T184148Z-25842`.
  The isolated parallel job `20261212T185853Z-55974` reported 17 worker
  exits and a cleanup error. The same selection with `--jobs 1` passed in
  `20261212T190356Z-71520` with 1,179 passes, two references and six
  pending scenarios. No worker containers remained. Retain the two earlier
  runs' uncertainty records and investigate parallel worker retirement.
- [Swift results and next checks](collection.md)
  cover the three failed methods and their individual runs.

**2026-12-01 cumulative collection checks**

The MeguriKit selection at clean `3bae06d730fa46613e97841a29fabd5e5f12cf98`
returned 2,180 passes and three failures in
`swift-test/20261201T004810Z-70997` under
`gate/20261201T004808Z-70289`. The retained import recovery case passed.
The Deck Import log paging and Browse progress methods passed individually
on the same commit in `swift-test/20261201T005716Z-78161` and
`swift-test/20261201T005731Z-80008`.

The background argument of
`cancelledBackupInspectionReattachesProviderBeforeLifecycleDrain`
reported Unavailable before creating a provider backend or starting
the restore. All three arguments passed together in an isolated run on
the same commit in `swift-test/20261201T005745Z-81729`. Earlier startup
failures had already attached the provider. The Core lifecycle read in
this run remains undetermined. The known WebKit memory issue is still
recorded.

The revised clean commit `21e435f690cb2668978ffc75274164c961bb45d4`
ran the same MeguriKit selection. It returned 2,181 passes and two
failures in `swift-test/20261201T011041Z-97284` under
`gate/20261201T011038Z-91372`. Both retained import recovery arguments
and all three backup cancellation arguments passed. Deck Import log
paging and Browse progress failed again under load. Both passed
individually at that commit in `swift-test/20261201T011927Z-2777` and
`swift-test/20261201T011945Z-4584`. The two fixtures assume that a fixed
sleep or timer orders separate asynchronous work.

The Deck Import fixture repair starts at
`a1d2521e0cb0eebc67c3cc111fceda7643b2f71f`. It requires each log page to
enter loading and waits for that page's completion before checking its
contents and whether more rows remain. It then checks the Browse handoff.
The focused fixture passed on the working tree in
`swift-test/20261201T044106Z-27342`.

The Browse progress fixture repair starts at
`e6b67eff2b8c151b52b41619ba070ccb47702056`. It controls the delay and search
events independently, then checks the progress states before the delay,
during the search and after completion. The app still waits with its
cancellable 500 ms timer. The focused fixture passed on the working tree
in `swift-test/20261201T050542Z-37172`.

The combined MeguriKit selection passed on clean
`822155d29e0adbc57b132292e88c3997f57cea5d`. The child run
`swift-test/20261201T050912Z-40920` recorded 2,190 passes, including Deck
Import log paging and Browse progress. Parent `gate/20261201T050909Z-39964`
selected the Swift job against `d6636d48a42f8ad4f254434f81ca5710d44d3b4c`
and left 61 checks unselected. The log still recorded the known WebKit
memory issue. The full gate remains failed.

## November 2026

**2026-11-30 cumulative Swift fixtures:** The T0-selected MeguriKit run
at `40fb870e20954e07711919cf6e63eab1599167ad` against
`981cea5ef74035816f02ab29b3ec8e300912f40f` ran 1,283 tests and found two
failures. Parent `gate/20261130T191936Z-76278`, child
`swift-test/20261130T191938Z-76933`. After the test-only repairs,
58 focused tests passed on the working tree in
`swift-test/20261130T193911Z-92862`. The clean MeguriKit rerun on exact
`7ec3cd51ff60a30b6391cf4ff5dd754897339013`, child
`swift-test/20261130T194221Z-98827` during #285, passed both repaired
fixtures. A separate Backup Cancellation startup case failed. One of three
arguments of
`ReviewCollectionStartupTests.cancelledBackupInspectionReattachesProviderBeforeLifecycleDrain`
observed `.loading` at initial readiness after provider attachment, before
restore or cancel. The unchanged isolated exact filter passed all three
arguments in `swift-test/20261130T195050Z-9487`. A delayed Opening
event can overwrite Ready during startup. The new startup test reproduced
Loading and lost Browse access with the original handler. The repair stayed
Ready and passed the adjacent real Core tests on the working tree. The
first clean rerun on `3d3c9abfb` in `swift-test/20261130T210554Z-23361`
reached backup preparation. The owner was back on an older generation
when the list read cancelled. The new control reproduces that failure by
delivering an older Ready event. The Deck Import log and Browse progress
fixtures passed separately and in the next run. That run on `731c419c`
(`swift-test/20261130T212445Z-68459`) found Unopened after startup had
attached the provider. The lifecycle guard now covers the older close
notification. The final clean MeguriKit run on `32830aa6` passed 1,285
test methods and 2,150 reported outcomes in
`swift-test/20261130T214227Z-96590`. The selection in
`gate/20261130T214225Z-95911` ran the MeguriKit job. The existing known
WebKit memory issue is still recorded, and the full integration gate
remains unverified. [Startup review](../review-log/2026-11/30/startup-lifecycle-generation-20261130.md)
[Prior fixture review and receipts](../review-log/2026-11/30/cumulative-swift-fixtures-20261130.md).

**2026-11-30 FieldEditor Add-to-Study fixture:** The inherited isolated
`preparedAddDraftFlushFeedsOneDurableU27WriteAndExistingStudy` test now
passes after installing its fake reviewer before warmup. The
[review log](../review-log/2026-11/30/field-editor-review-warmup-20261130.md) records
the reproduced failure and focused pass. Full integration remains pending.

**2026-11-30 review batch:** The full gate attempt
`gate/20261130T150935Z-6578` ran on clean `ae88d2d83` from `981cea5ef`.
Static checks, both canaries and core lint passed. Core reported 6,473
passed and 12 skipped, with all three scale cases passing
(`core-test/20261130T151452Z-15339`). The gate stopped during native
durability when free disk space fell to 3.9 GiB. Native durability then
passed all 349 tests in a standalone run on the same clean commit
(`native-durability/20261130T160551Z-35548`). Standalone T0 conformance
passed with zero active failures in the macOS and Linux lanes
(`conformance/20261130T160946Z-36515`). Native UI lint passed
(`lint-ui/20261130T164537Z-64455`). The remaining Apple and VM matrix
and the T1 live reference checks still need evidence from this batch.

## Earlier gate attempts

Last complete gate: `gate/20261116T005859Z-94440`, clean `35323460b`.
Keep integration base `1416a520542a8c5daa38a23bfe398da704c3d6c9`.
Its result records 26 passing jobs, 11 failed jobs, one error and pending work.
T1 checks skipped after T0 did not run.

Latest attempt: `gate/20261118T233158Z-35777` on clean `1881a469d`, from the
same integration base. All 26 completed T0 jobs passed. Full Rust reported
5,616 passed, zero failed and 10 skipped, and all 40 failures from the previous
full Rust run passed. The server ran 193 tests, the exact package passed four
smoke cases, and native durability passed 320 tests. Conformance passed its
gate, including both formerly failing macOS cases, with 409 scenarios pending.
The host rebuild and cache check passed. Swift Core passed 690 tests and the
Swift Profile performance check passed.

MeguriKit `swift-test/20261119T011750Z-98342` printed passes for the five prior
failed methods and the two previously unfinished methods. It then stopped
producing output for over five minutes after starting
`intentionalCloseRefusesOriginalReadWithoutStickyFailureAndFencesLateProvider`.
The gate joined with exit 2 after intentional SIGINT. The gate and MeguriKit
receipts have incomplete totals, and T1 did not run. Source inspection shows
that this fixture disables the provider, skips discovery, requests an account
read and waits without a deadline for resolver admission. The production
provider guard can refuse that read before reaching the held resolver. The
adjacent sticky-failure fixture uses the same setup.

Previous attempt: `gate/20261118T182457Z-10002` on clean `b14752095`, from the same
integration base. The gate joined with exit 2 after the MeguriKit child stopped
producing output for over five minutes. The gate recorded 21 passing and five
failing T0 jobs before cancellation, with no T1 jobs run. The gate and child
cancellation receipts have incomplete totals. The unfinished checks remain required.
The completed server suite passed 193 cases, the ARM64 package smoke passed all
four cases, and native durability passed 320 cases on this source.

Earlier attempt: `gate/20261118T170640Z-84436` on clean `11692b9ad`, from the same
integration base. Static checks, static tree, both canary jobs, browser
verification, Core lint and dependency checks passed. The gate joined with
exit 2 after the Core child stalled on the unbounded account-read barrier in
`foreign_collection_arriving_during_account_read_is_preserved_and_never_opened`.
The retained Core log `core-test/20261118T171335Z-53601` contains 1,283 pass and
308 fail events for 5,598 selected cases. The cancellation receipts report
incomplete totals. The remaining jobs did not finish under this gate.

## Scope of earlier passes

The original register also records passes for both app builds, native durability, Core Swift tests,
iPhone accessibility, iPad UI tests and performance smoke. Those results do not
clear the failed groups. Existing optional and human-only exceptions keep their
documented scope. This register grants no waiver or unit acceptance.
Update a row only from actual verification evidence.
