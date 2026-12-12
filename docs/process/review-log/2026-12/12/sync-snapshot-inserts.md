# Reuse one insert statement per normal sync snapshot page

Started at `7924267041cc9f214adbe8b6aa6903e92ce7ddc1` against `sync/hold-back#H4, sync/hold-back#H12`. The filtered implementer session
`s-20261212T145331Z-718808e3` exported `cleanroom/20261212T145345Z-56817`.

## Independent review

The independent sync reviewer checked the validation order, transaction
lifetime and single-row saves. No blocking findings. Empty pages still
begin a transaction. Rows bind directly and any width or SQLite failure
rolls back earlier writes in that page.

The independent source reviewer checked the complete session record and
classified it as public operational metadata. The coordinator verified
SHA-256 `330be819584b1c87b97f1ef24704d4f46ae1e9b3c8221ab6dd5f920329c37a99`.

## Focused evidence

- The same synthetic 10,000-card fixture over 40 pages measured 36.86 ms
  with the parent implementation (`core-test/20261212T145715Z-57374`) and
  16.27 ms with statement reuse (`core-test/20261212T145757Z-57804`).
  These are single Docker samples of copying only. Each run checked every
  image after timing. SQL construction and cache calls drop from 10,000
  to 40 for these cards.
- `core-test/20261212T145820Z-58613` passed 49 storage and sync cases,
  including the 150,000-row merge with live answers and suspend rollback
  with five queued answers, plus duplicate replacement and failed pages.
- `core-lint/20261212T145824Z-58936` passed.

The commit hooks and static checks cover privacy and provenance. The PR
carries the Linux similarity result. The [shared Rust batch gate](../../../verification/gates.md#rust-performance-batch)
failed on December 12. Unit acceptance remains open.
