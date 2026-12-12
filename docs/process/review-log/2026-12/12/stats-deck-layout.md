# Index deck membership when building the statistics table

Started at `c619e0b6e456246a2c73249db5cae3a630c78927` against `stats/history-reads#H10`. The filtered implementer session
`s-20261212T161610Z-b7ffd503` exported `cleanroom/20261212T162441Z-80885`.

## Independent review

The independent implementation reviewer caught repeated hashing after
an ancestor match in deep trees. Row selection excludes nested matches,
so the final implementation stops on the first selected ancestor. A later
alias still replaces an earlier match in the index. The reviewer confirmed
that fix and approved the complete synthetic test file as public.
The coordinator verified `core/crates/meguri-stats/tests/support/by_deck_layout.rs`
at SHA-256 `1d9ad8794ccff4b20680dd8f59288a37ab315e95865d44da72dc0d2feafe142e`.

The independent source reviewer checked the complete session record and
classified it as public operational metadata. The coordinator verified
SHA-256 `5a834d5e460462f61310a19d7624541b18a235fca56286687d1ee1cfd82561bf`.

## Focused evidence

- The same three fixture tests passed on the parent
  (`core-test/20261212T162600Z-81325`) and with the index
  (`core-test/20261212T162634Z-81699`). Layout for 4,096 rows over 16,384
  decks took 241.85 ms and 3.29 ms respectively. Individual and leaf scopes
  and all three scopes on a 1,024-level chain took under 1 ms on both.
  These single Docker samples exclude fixture setup and assertions.
- `core-test/20261212T162654Z-82191` passed 39 statistics cases.
- `core-lint/20261212T162659Z-82506` passed.

The commit hooks and static checks cover privacy and provenance. The PR
carries the Linux similarity result. The [shared Rust batch gate](../../../verification/gates.md#rust-performance-batch)
failed on December 12. Unit acceptance remains open.

## Test isolation review

PR #331 identified an integration-only timing helper in the unit target.
Starting at `2a7f0be3350cbedfef775d2922a312927dc49ee9`, fixer session
`s-20261212T165202Z-4f384e13` exported `cleanroom/20261212T165221Z-88146`.
It moved the layout checks beside the implementation and removed the
timers here and in the [outgoing sync fixture](sync-sent-batches.md).
The measurements above describe the instrumented builds.

The independent reviewer confirmed every assertion remains in both
targets and approved the complete public files. The coordinator verified
the following SHA-256 values.

- Session record at `8b5b130d7d0d858bf72d2aea26caf9a084f92446ec3749d17ba1c07f0e03bc1d`
- `core/crates/meguri-stats/src/parts/by_deck/layout_tests.rs` at
  `5b9f5dac67ba969e92d76c313382240d9a939ecc44b4ba8202a718dedda0b9d6`

`core-test/20261212T165414Z-89087` passed 45 cases and
`core-lint/20261212T165418Z-89377` passed.
