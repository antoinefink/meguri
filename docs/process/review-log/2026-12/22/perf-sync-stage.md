# Faster normal sync rounds

First of six performance pull requests from a read-only investigation of the
Rust core, the sync server and the Swift app. Started at
`6978a529a3d312970d2a00a589d8d2111c20c2e9` against `sync/hold-back#H4, #H6,
#H9, #H12` and `sync/media-tracking#T4`. The filtered implementer session
`s-20261222T100844Z-0e7cc406` exported `cleanroom/20261222T100905Z-20783`.

## Change

- The snapshot copy into the scratch stage uses one transaction instead of
  one per 250 rows. A failed page or a cancel discards the whole copy.
- The stage drops six `ddl18.sql` indexes that no stage statement reads. The
  live collection schema is unchanged.
- The check for unsent rows before the sanity check (H9) finds each sent row
  by primary key. The sent key columns are untyped, so SQLite could not use
  that key for a typed column and scanned every sent row for each pending row.
- Media rounds query only live empty or oversized files instead of reading
  the whole journal at least twice.
- Per-file and per-row statements in the media scan and the incoming merge
  are cached.

## Independent review

- An independent Opus reviewer found no regression. It found the quadratic
  unsent check, which predates this branch. Fixed here, and the plan test
  now requires a primary key search on the sent table.
- Antigravity found that the plan test named the templates table, which has
  no pending rows, so it would panic: removed. It also noted that a caller
  could commit a batch after a failed page: the batch now refuses to commit,
  with a test.
- CodeRabbit found that an oversized page was refused without marking the
  batch as failed: fixed, with a case in the failed-batch test.
- Session record SHA-256 (verified by the coordinator):
  `ea27c63315d3f994678b3d458be678a3cd069da769ee3aae8b2218e00f904a60`.
  Antigravity objected to its local `checkout` path. That field is part of
  the record format and is in 585 admitted records; everything else in the
  record is operational metadata.

## Evidence

Single Docker samples of synthetic data, for scale only:

| Measurement | Before | After |
|---|---|---|
| Copy 20,000 cards and 100,000 reviews to the stage | 254 ms | 84 ms |
| Unsent check with 20,000 sent reviews | 3,558 ms | 2.4 ms |
| `merge_150k_updates…_at_150k` test, whole run | 552 s | 24 s |

The first two compare `core-test/20261222T103530Z-33418` (old SQL and
indexes, page copies) with `core-test/20261222T103606Z-33968`. The merge test
"before" already had the single transaction and the dropped indexes, so its
gain is the unsent check. On `master` the same test took 846 s in the
2026-12-22 scale run.

- `core-test/20261222T103606Z-33968`: 20 storage cases passed.
- `core-test/20261222T103900Z-37617`: 101 sync cases passed, including both
  150,000-row cases.
- `core-lint/20261222T103720Z-35053` passed.

GitHub Actions carries the broad Linux suites and the similarity result. The
inherited integration gate failure in
[verification status](../../../verification-status.md) is unchanged.
