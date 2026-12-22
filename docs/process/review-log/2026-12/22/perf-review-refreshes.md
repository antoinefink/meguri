# Less hidden work during a review

Fifth of six performance pull requests. Started at
`6978a529a3d312970d2a00a589d8d2111c20c2e9` against `sched/counts#C6`,
`render/media-serving#M5`, `stats/widget-families#F0`,
`browser/workspace#V17` and R1813. The filtered implementer session
`s-20261222T102257Z-a34f4d55` exported `cleanroom/20261222T103808Z-36031` for
the deck count part.

## Change

- An answer or its undo no longer counts every deck while the review covers
  the counts. They are read on the review's last screen and when it closes.
  Structural edits and sync still refresh at once.
- The next card shows as soon as its own page is ready. Later cards' pages
  and the second save of the session record follow it, in order.
- The media index is read again only after something may have changed it: a
  media event, media maintenance or a sync round. Bursts of arrivals read it
  at most once a second, and Study never waits for that delay.
- The widget file waits for the review to close. `stats/widget-families#F0`
  says so.
- A Browse table that has left the screen reads no rows until it returns. A
  new search still reads its first rows before its table appears.

## Independent review

- An independent Opus reviewer found six defects. Fixed: Home's launch
  snapshot was not saved after a review, Study could wait an extra second for
  each replaced index read, restored media stayed unknown, a failed second
  record save stopped the review, and a quick reveal cancelled the next
  card's preparation. Accepted: the media index read shares the serial query
  lane with Browse and statistics.
- Antigravity found six more, all fixed. Routine sync rounds did not end the
  reuse of the media index, and a count read refused or dropped while the
  collection was busy could be lost. Its second pass found two follow-ups,
  also fixed.
- The coordinator found that the Browse pause delayed a new search's first
  rows, and that it could stick if a new table appeared before the old one
  left. Both are fixed, and the second has a test in that order.
- Accepted: a second sync round that ends during the repeated media read is
  not read again, as on `master`.
- Session record SHA-256 (verified by the coordinator):
  `3611c009e95310fac9568532c3882a242e02e2ddc450d866b796b067cd73ec39`.
  Antigravity classified it as public operational metadata.

## Evidence

- `swift-test/20261222T134437Z-12566` (MeguriKit): 2,450 of 2,451 tests
  passed. `cancelledBackupInspectionReattachesProviderBeforeLifecycleDrain`
  fails in full runs on this Mac on unrelated branches too, and
  passes alone. Its cause is in `perf-deck-lists.md`.
- `build-app/20261222T140858Z-68456` (Mac) and
  `lint-ui/20261222T141404Z-79927` passed.
- The bundled math path test no longer fails in a checkout under
  `/private/tmp`.
- Tests count reads and check their order; no timing was measured. No test
  drives a real sync round, only the signal that one ended. The app was not
  exercised by hand.

GitHub Actions carries the broad Linux suites and the similarity result. It
does not run MeguriKit; this note first said that it did. The inherited integration gate failure in
[verification status](../../../verification-status.md) is unchanged.
