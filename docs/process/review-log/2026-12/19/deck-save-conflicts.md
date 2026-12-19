# Deck Options save conflicts

Unit `deck-save-conflicts` started on 2026-12-19 at
`6bd878437043424334668a8358fe5c9da69344c3`.

## Finding

The core checks whether another operation touched the decks, presets or
configuration tables since the draft opened. The page observes only some
changes and ignores notifications during Save. If the core caught a conflict
first, the page silently discarded edits and showed a generic failure.

A stale save now follows [O17.7](../../../../../specs/sched/deck-options.md#o177-status-rows-save-and-refusals-4a).
The user can discard edits with Reload or move them to a fresh draft with
Keep Editing. Save checks that draft again. No write retries automatically.
The original transient message was unavailable, so its cause remains unknown.

The sidebar includes waiting intraday learning cards. They use neither
daily limit under [L1](../../../../../specs/sched/limits.md#l1-terms).
The change leaves counts and scheduling alone.

## Verification and review

Filtered fix `20261219T190419Z-19499` and independent read-only review
`20261219T190802Z-24887` covered both conflict choices, the two pending
limits, preservation of a fresh unrelated value and other save refusals.
The reviewer found no correctness issues. The staged Swift privacy scan
passed in `20261219T190753Z-24344`.

Review session `s-20261219T190734Z-2cfd4de0` classified all four complete
files as PUBLIC. The following SHA-256 values match the reviewed bytes.

```
734e1a97fb54c26ce93ac044f2d6801c47a0d29a6d803c276aa28e9a2bd4b217  app/Packages/MeguriKit/Sources/AppModel/DeckOptions/DeckOptionsPageModel.swift
c00e42bdc527b7571267027b478cf33d00862f4c54db75b7d9229293648a37e5  app/Packages/MeguriKit/Tests/AppModelTests/DeckOptionsPageModelTests.swift
ebfbd56ae8f486fefcbd628fae3db7bdc7c5c2a36788a0af1348012e963a73fa  docs/process/provenance/sessions/s-20261219T190333Z-cb51cc95.json
d8897b9161249ea6b783fcb5e2d91810d8e6e705b35dc5bdddb560d098ea7b2b  docs/process/provenance/sessions/s-20261219T190734Z-2cfd4de0.json
```

Antigravity flagged the order of the conflict guard and a missing preset.
The core requires each original preset before it checks table versions.
Follow-up `20261219T191356Z-31227` preserves the draft with Reload only
when a preset has disappeared. Save now checks for an outstanding conflict
before it commits field text. The missing-deck path is unchanged.

Antigravity found no blockers on the follow-up. O17.7 explicitly reapplies
the selected preset. The production session's cancellation method only
affects a save job, and the fresh draft has no such job during Keep Editing.
Independent review `20261219T191627Z-33276` found no correctness issues
and classified the full revised files as PUBLIC. Both session records
were unchanged. The staged scan passed in `20261219T191616Z-32247`.

```
846a0a0b11aaafc326c4fc2fda234777bf79d42ceb29ff0b3be16bded571b19f  app/Packages/MeguriKit/Sources/AppModel/DeckOptions/DeckOptionsPageModel.swift
31dd5de555f6466a12270873703052edf8d7b47016b30b68b631aa575665a7db  app/Packages/MeguriKit/Tests/AppModelTests/DeckOptionsPageModelTests.swift
```

## Focused checks

- Mac Debug core build `20261219T190528Z-20816` passed.
- MeguriKit DeckOptions filter passed 56 tests in `20261219T190919Z-26182`
  and 58 on `e8aefdef0` in `20261219T191625Z-32658`. The latter includes
  the new conflict tests and a temporary collection save and reopen.
- [PR #362](https://github.com/antoinefink/meguri/pull/362) carries the
  hosted similarity and Linux checks. [Integration status](../../../verification-status.md)
  remains separate. This unit awaits its batch gate.
- Mac VM `ui-test/20261219T191706Z-32657` built the Debug app and passed
  `DeckOptionsUITests/testBothSaveShortcutsSaveACorrectionTypedAfterAnError`
  with no skips. It used the synthetic local-review fixture from
  `fixtures/20261219T190955Z-28948`. Conflict injection is model-level.
- CodeRabbit requested this note. The [first smoke run](https://github.com/antoinefink/meguri/actions/runs/50527829001/job/155907477733)
  passed 130 browser cases but timed out waiting for Collection database
  in `accounts.spec.ts:606`. The [base run](https://github.com/antoinefink/meguri/actions/runs/50524334275)
  passed with identical server and browser sources. The PR changes no
  server inputs, test expectations, timeouts or retries.
