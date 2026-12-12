# Commit outgoing sync bookkeeping once per batch

Started at `4d99044bec190be6471d98762bc1aed6a0904ffb` against `sync/hold-back#H5, sync/hold-back#H10, sync/hold-back#H12`. The filtered implementer session
`s-20261212T152148Z-bd968345` exported `cleanroom/20261212T153130Z-65558`.

## Independent review

The independent sync reviewer checked all three callers and the test-only
lint correction. No blockers. Only consumed rows enter the sent tables.
Each synchronous transaction ends before network work. A failure drops
the active batch and a later round failure discards the scratch database.

The independent source reviewer checked the complete session record and
classified it as public operational metadata. The coordinator verified
SHA-256 `6def9514b757f8cd2ae56dfd29d07fe86471046150dfdaf14dfa5fb53cc75a4e`.

## Focused evidence

- Generation for 12,000 synthetic rows took 207.41 ms before
  (`core-test/20261212T152835Z-63566`) and 35.09 ms after
  (`core-test/20261212T152905Z-63993`). These single Docker samples
  cover reading, writing sent images and encoding. Both checked all
  request IDs, exact images, read-ahead and the final empty request.
- `core-test/20261212T153210Z-65985` passed 52 focused storage and sync
  tests including rollback, reuse, mixed graves and metadata boundaries.
- `core-lint/20261212T153007Z-65143` flagged a clone in an assertion.
  The borrowed comparison passed `core-lint/20261212T153217Z-66592`.

The commit hooks and static checks cover privacy and provenance. The PR
carries the Linux similarity result. The [shared Rust batch gate](../../../verification/gates.md#rust-performance-batch)
failed on December 12. Unit acceptance remains open.
