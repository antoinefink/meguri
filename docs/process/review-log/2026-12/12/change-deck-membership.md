# Read FSRS Change Deck membership once per phase

Started at `2a7f0be3350cbedfef775d2922a312927dc49ee9` against `browser/bulk-actions#B7, search/card-extractors#X4`. The filtered implementer session
`s-20261212T164433Z-4c777b39` exported `cleanroom/20261212T165358Z-88623`.

## Independent review

The independent reviewer flagged column access inside a SQLite trace
callback. The revised test counts row events without calling SQLite
from the callback and checks exact IDs through the typed reader. Each
connection owns its trace context through close. A separate case changes
only a previously excluded card between planning and commit. The reviewer
confirmed the corrections and found no blockers.

Both phases stream directly into the sorted set. The query keeps the
deck and nonzero original-deck predicates and the X4 stability rule.
There is no lower bound, including for the minimum card ID. The writer
still rechecks live membership before accepting the snapshot.

The independent source reviewer checked the complete session record and
classified it as public operational metadata. The coordinator verified
SHA-256 `003028a4356fac0cac3fd59dfb5027378dcb93bffb0b52456cf3cb4f1dafe342`.

## Focused evidence

- `core-test/20261212T165812Z-91537` passed all 16 B7.2 cases.
  The trace counted two membership statements over 3,000 matches.
  The previous loop required four per phase, including an empty page.
  Cancellation at 1,000, 2,000 and 3,000 matches left the data and
  undo history intact. The completed operation round-tripped undo and redo.
- `core-test/20261212T170004Z-92886` passed all 26 bulk action cases.
- `core-lint/20261212T165820Z-92156` passed.

The commit hooks and static checks cover privacy and provenance. The PR
carries the Linux similarity result. The [shared Rust batch gate](../../../verification/gates.md#rust-performance-batch)
failed on December 12. Unit acceptance remains open.

## Hosted review follow-up

On `05265fca6`, [review feedback](https://github.com/antoinefink/meguri/pull/332#pullrequestreview-6315294417)
identified two gaps in the regression test. A count of two queries did
not say which connection ran them. The last cancellation could also pass
at a later check after the full scan. The test now records the connection
role at initialization, verifies reader then writer and uses a stepped
clock to check that cancellation precedes the expanded planning total.
Fixture updates use bound values. The obsolete paged reader had no
remaining callers and was removed. The streaming query is unchanged.

The independent Browse reviewer checked the assertions, query removal
and final API correction. The independent source reviewer approved the
complete fixer record `s-20261212T204320Z-25cadd12` as public operational
metadata. The coordinator verified SHA-256
`5fa52a2c941dde7f2e2405d4999bb12b3e65d69ecf3772fcdbfecadcd10a1257`.

- `core-test/20261212T204550Z-47372` found a missing import in the test.
  The revised export `cleanroom/20261212T204654Z-48028` uses
  `MAIN_DB` from the pinned SQLite binding.
- `core-test/20261212T204735Z-48478` passed all 26 selected bulk action
  cases. `core-lint/20261212T204918Z-49323` passed all three checks.
- These focused results postdate the batch and leave its verdict unchanged.

## Batch record

The independent source reviewer read each complete revised file below
and approved its public contents. The coordinator verified the staged
bytes before refreshing the two existing entries and adding the gate history.

| Path | SHA-256 |
| --- | --- |
| `docs/process/verification-status.md` | `9a4c2eac0a0e5abb977b44e41a888811fd28a8b62a05ac22657b43119be495da` |
| `docs/process/verification/gates.md` | `12f82b3a75398390f9af924466e7cd05d025a2d3281c6651c4f75fa9885066cb` |
| `docs/process/review-log/2026-12/12/media-download-cancel.md` | `b078e771e8f4860acc1c2a59d9df82041ab41f22cb426721861558007a8811db` |
