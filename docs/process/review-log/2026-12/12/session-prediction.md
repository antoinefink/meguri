# Bound main queue copies when predicting the next review card

Started at `f443cc968d1f3723326a905f0231d4c1c81ed500` against `sched/review-session#C8, sched/review-session#P4, sched/review-session#P5, sched/review-session#P7`. The filtered implementer session
`s-20261212T124014Z-141a0fd5` exported `cleanroom/20261212T124055Z-17730`.

## Independent review

An independent implementer checked both production callers and the
admission, requeue, burial and undo rules. No blocking findings. The reduced queue
keeps the card being answered, the first other card before sibling burial,
and the next card still eligible after burial. Undo may change learning
order, so the copy keeps all learning entries. Scans can still extend
across a long run of buried cards.

The same reviewer read both complete files below and approved only the
public bytes at these coordinator-verified SHA-256 digests.

- `core/crates/meguri-sched/src/session/mod.rs` at `f1a3b51b305b5853104b2f4f9a064d4b8569c90e1560dee1b1c45937cc8b725b`
- `core/crates/meguri-sched/src/session/prediction_tests.rs` at `ddda912eb19101e60c24ee46ee37297b640cfc55da674ec5290b5f135c393411`

The independent source reviewer checked the complete session record and
classified it as public operational metadata. The coordinator verified
SHA-256 `726924ee50a7b56fec54f5ee31ff86d0b7e1558e61cbadc02f94c7cc51226c38`.

## Focused evidence

- `core-test/20261212T124624Z-19390` passed 11 scheduler tests including
  10,000 seeded queues and comparisons against full-copy answer and read.
  For the first three projections on 150,000 main entries with no buried
  siblings the selector visited 2, 2 and 3 entries and retained two for each.
- `core-test/20261212T130456Z-32524` passed 48 engine session cases.
- `core-test/20261212T130525Z-32923` passed the production C8 stress job.
  It exercises all four answers and committed undo in 10,000 sessions.

The commit hooks and static checks cover privacy and provenance. The PR
carries the Linux similarity result. The [shared Rust batch gate](../../../verification/gates.md#rust-performance-batch)
failed on December 12. Unit acceptance remains open.
