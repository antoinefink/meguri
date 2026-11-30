# Statistics By Deck lookup

Starting commit `981cea5ef74035816f02ab29b3ec8e300912f40f`.
Scope is `stats/history-reads` H10.1 and `sched/counts` C1.

Statistics assigned each home deck by scanning the full deck list once per
row. Independent review confirmed the quadratic cost and approved indexing
the selected rows by folded name.
The lookup uses whole path components and keeps row order, missing
parents, filtered membership, and the scope's own-cards row.

The six existing By Deck tests passed on the baseline
(`core-test/20261130T113943Z-25848`). They passed with the fix and three new
layout tests (`core-test/20261130T114514Z-31612`). The same run compared
the complete layout outputs and timed both implementations in one process.
Median of nine runs per input, using the optimized Docker test profile:

| Synthetic flat decks | Before | After |
| --- | ---: | ---: |
| 1,000 | 2.63 ms | 0.123 ms |
| 10,000 | 258.66 ms | 1.51 ms |

The measurement covers layout only. The timing probe is absent from the
committed tests. The inherited full integration status remains recorded
in [verification status](../verification-status.md).

Clean-room implementation `cleanroom/20261130T113930Z-25396`, session
`s-20261130T113832Z-7fc62d9b`. A separate agent classified
the complete session record as PUBLIC. Reviewed SHA-256
`f738677b84858835413475e3957fc546d90b5c387a8f4acb5dc88b9a0a46c193`.
