# Limit the Browse streaming threshold probe to one returned row

Started at `18f636a71773719f5b9b3b4aff72cb461ad9a4e1` against `search/query-model#Q10, browser/result-sets#H3, browser/result-sets#H16`. The filtered implementer session
`s-20261212T135554Z-656171b0` exported `cleanroom/20261212T135602Z-43616`.

## Independent review

The independent implementation reviewer checked the shared worker and
one-shot paths, strict threshold, cancellation and error handling. No
blocking findings. SQLite still walks up to 300,001 rows. The caller now
receives at most one integer instead of decoding every row along the way.

The independent source reviewer checked the complete session record and
classified it as public operational metadata. The coordinator verified
SHA-256 `ae1175c43fe9689513f8bc72ecf66dea94d4ebdbd3574d17a2dc1bac542c18b9`.

## Focused evidence

- `core-test/20261212T140007Z-44258` passed 37 focused cases including
  gapped IDs in both tables, the exact threshold boundary, pinned snapshots,
  cancellation before and during the offset scan, reader reuse and bypasses.
- `conformance/20261212T140224Z-45636` passed all 32 selected Docker T0
  scenarios for Browse modes, regular expressions and text searches.
- `core-lint/20261212T140211Z-45295` passed.

The commit hooks and static checks cover privacy and provenance. The PR
carries the Linux similarity result. The [shared Rust batch gate](../../../verification/gates.md#rust-performance-batch)
failed on December 12. Unit acceptance remains open.
