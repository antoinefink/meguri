# Fewer reads to build a study queue and Today's counts

Fourth of six performance pull requests. Started at
`ab3469507d5052399d624a4f5b67f90d32dd05d0` against `sched/counts#C6, #C7`,
`sched/queue-building#B4, #B5, #B8, #B9` and `sched/answering#A6`. The
filtered implementer session `s-20261222T104147Z-614888c5` exported
`cleanroom/20261222T104155Z-43564`.

## Change

- The home decks of a study queue come from two index lookups instead of
  reading every card. With more than 2,000 filtered cards the old query runs,
  because scanning the filtered entries could then cost more.
- Queue candidates no longer carry each card's data text, and the filtered
  deck list comes from the environment already read.
- Answering finds a deck's ancestors by name through the unique index instead
  of reading all decks. Setting due dates reads each home preset once.
- The deck name index is not rebuilt when a deck row changed but its name and
  kind did not.
- The deck tree carries `next_learning_ready_at`, so Today no longer runs a
  second study-state read. Cached counts also expire when the next learning
  card is due. `sched/counts#C6` says both.

## Independent review

- An independent Opus reviewer found the Rust change correct. Fixed: a deck
  name read did not refresh Today's numbers, large filtered decks needed the
  fallback, and some new assertions could not fail.
- Antigravity found no defects. It pointed out that the C6 text named the
  wrong expiry instant; the text now matches the code.
- Session record SHA-256 (verified by the coordinator):
  `054a7a544c80b32ff163e6735f0a8e1df89bba9ffbea1cd25908e871fbea19b7`.
  Antigravity classified it as public operational metadata.

## Evidence

- `core-test/20261222T111433Z-88177`: 713 of 714 scheduling, storage and
  bridge cases passed. The other expected different words for the same query
  plan. The corrected assertion requires the index and its deck seek, and
  passed in `core-test/20261222T113216Z-10717`.
- `core-lint/20261222T113342Z-11704` passed.
- `core-test/20261222T122639Z-77123`: the folded deck name case, which the
  first filter had left out, passed. Every new Rust test is confirmed to have
  run.
- `swift-test/20261222T120348Z-50999` (MeguriKit): 2,424 of 2,426 tests
  passed. `bundledMathRoutesAreConfinedAndNeverUseCollectionMedia` fails for
  any checkout under `/private/tmp`, because it compares two spellings of
  that folder; the next pull request fixes the test.
  `cancelledBackupInspectionReattachesProviderBeforeLifecycleDrain` fails in
  full runs on unrelated branches too, and passed alone in
  `swift-test/20261222T121756Z-67479`. Two suites that share the one core in
  the process can overlap; that is the likely cause, not a proven one.
- `swift-test/20261222T114151Z-26195` (MeguriCore): 201 of 202 passed.
  `deckPackageIsInspectedAppliedAndClosedThroughTheCore` expects Meguri's
  type for deck packages, and this Mac gives them another installed app's
  type. Nothing here touches that code.
- Query plans and read counts are tested; no timing was measured.

GitHub Actions carries the broad Linux suites and the similarity result. The
inherited integration gate failure in
[verification status](../../../verification-status.md) is unchanged.
