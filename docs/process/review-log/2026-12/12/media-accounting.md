# Batch routine media checks and index pending names during sync

Started at `1d5591c4c9d33fb6eeb9eda3d244730f7a4c6e0d` against `sync/meguri-provider#MP5`. The filtered implementer session
`s-20261212T142415Z-274d5f8c` exported `cleanroom/20261212T143450Z-52690`.

## Independent review

The independent sync reviewer checked the lease, journal guards, exact-name
comparisons, duplicates, ordering and failure behavior. A second reviewer
confirmed the corrected fixtures and the empty-pending fast path. The sync
reviewer verified that the pause fixture still stops at the download
response and retains all assertions. No blocking findings.

The independent source reviewer checked the complete session record and
classified it as public operational metadata. The coordinator verified
SHA-256 `f6330911514348c9b34557a3aec856d218a8bab0bcede67f447a0a05e28ad7cb`.

## Focused evidence

- `core-test/20261212T143042Z-49428` found two invalid fixture inserts
  and a pause callback racing the test's own job registration. The latter
  passed alone in `core-test/20261212T143139Z-50412`. The two inserts now
  specify columns. The mock transport waits for registration to return
  before pausing, as the native maintenance lane does.
- `core-test/20261212T143541Z-53153` passed 54 cases including parity with
  individual journal lookups over 513 files, ordered deduplication for
  100,000 dirty names, failure accounting, pause and no-change results.
- `core-lint/20261212T143549Z-53760` passed. For 100,000 supported files
  the page limit implies 391 guards and statement preparations. Individual
  indexed lookups still run for each supported file.

The commit hooks and static checks cover privacy and provenance. The PR
carries the Linux similarity result. The [shared Rust batch gate](../../../verification/gates.md#rust-performance-batch)
failed on December 12. Unit acceptance remains open.
