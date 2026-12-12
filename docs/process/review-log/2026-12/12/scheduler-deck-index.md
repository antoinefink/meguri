# Index scheduler deck lookups and build count trees without repeated scans

Started at `c3dea3d5a60323e1a2c4783552c9296469497b6b` against `sched/counts#C1, sched/counts#C2, sched/counts#C3, sched/limits#L3`. The filtered implementer session
`s-20261212T122239Z-62428b43` exported `cleanroom/20261212T122257Z-9024`.

## Independent review

The independent implementer reviewer checked first folded matches, prefix
neighbors, detached branches, sibling order, Default visibility, filtered
decks, limits and cache expiry. No findings. Session overlays replace rows
without changing deck IDs or vector positions.

The independent source reviewer checked the complete session record and
classified it as public operational metadata. The coordinator verified
SHA-256 `d1c68a209eb9cbbc087afa4531fe1801f4ed5a1c02308208ab2bcbd2dc1d9726`.

The independent implementer reviewer checked the complete public file
`core/crates/meguri-engine/tests/sched_queue.rs` including existing code, comments,
paths and literals. The coordinator verified the approved whole-file
SHA-256 `199d48cb25162f6998452f558e8895a4a8aa8feaacc6809f64719f1eba2a4a65`.

## Focused evidence

On 128 roots with 64 children each plus Default, the same four new tests
passed before and after the change. The optimized Docker test profile
reported the following single samples in milliseconds.

| core-test run | Environment read | Count tree from supplied aggregates |
| --- | ---: | ---: |
| 20261212T122802Z-11064 (baseline) | 697.40 | 128.87 |
| 20261212T122929Z-11619 | 10.78 | 1.51 |

Reproduce with `tools/mg core-test -- --test engine_it --success-output immediate -E 'test(/hierarchy_many_decks_synthetic_measurement/)'`.
Fixture creation, card aggregation and rendering are outside these intervals.
The assertions cover results without a timing threshold.

Run `core-test/20261212T123121Z-12014` passed 48 queue, filtered study and
session prediction cases (the separate session stress job was excluded).

The commit hooks and static checks cover privacy and provenance. The PR
carries the Linux similarity result. The [shared Rust batch gate](../../../verification/gates.md#rust-performance-batch)
failed on December 12. Unit acceptance remains open.
