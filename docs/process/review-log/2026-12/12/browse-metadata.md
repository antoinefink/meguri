# Reuse decoded note types and decks within a Browse row request

Started at `6982f2b398d786f2be17ea7a8726d55727164b22` against `browser/columns#C1, browser/columns#C3, browser/result-sets#H7`. The filtered implementer session
`s-20261212T132942Z-807e4440` exported `cleanroom/20261212T132959Z-38497`.

## Independent review

The independent Browse reviewer checked error precedence, cancellation,
the SQL trace callback lifetime and each cell that uses the secondary
card-data parse. No blocking findings. Only successful reads are shared.
Each request retains at most 64 note types and 64 decks. Normal card
decoding and rendering's separate home-deck lookup are unchanged.

The independent source reviewer checked the complete session record and
classified it as public operational metadata. The coordinator verified
SHA-256 `14dac8524565f1fa74451333616adfb0d356d420812a40509d8c8f37b45ecddb`.

## Focused evidence

- `core-test/20261212T133445Z-39168` passed 46 focused cases. SQL tracing
  on 400 rows sharing metadata counted one query each for note types,
  fields, templates and decks in both modes. Filtered cards needed a
  second deck lookup. Previously those reads ran per row. Later calls saw
  renamed records and unreadable metadata still failed each affected row.
- `conformance/20261212T133724Z-40455` passed the 28 Docker T0 scenarios
  for browser columns and modes.

The commit hooks and static checks cover privacy and provenance. The PR
carries the Linux similarity result. The [shared Rust batch gate](../../../verification/gates.md#rust-performance-batch)
failed on December 12. Unit acceptance remains open.
