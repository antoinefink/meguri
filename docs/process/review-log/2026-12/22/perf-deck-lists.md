# Fewer redraws and scans in deck lists

Last of six performance pull requests. Started at
`0336eb80c2190f0ce5b2fd2fc464c2551ec8261f` against `decks/deck-list`. The
filtered implementer session `s-20261222T110941Z-f07969a1` exported
`cleanroom/20261222T111005Z-84886`.

## Change

- Scrolling the deck list no longer redraws it. One small view observes the
  row positions and saves the scroll anchor.
- Finding a deck or its full name is one lookup in an index that is rebuilt
  when the decks change. It was a walk of the whole tree each time.
- The Browse sidebar keeps its filtered decks until the text, the decks or
  the match on the section's own name changes.
- The media maintenance timer lets the system group its wakeups.

This branch also cached the Mac heatmap's tooltip dates. Pull request 385
removed those tooltips, so the merge dropped the cache. In `Home.swift` the
merge keeps that pull request's day details beside the scroll watcher.

## Unreliable tests fixed

- `cancelledBackupInspectionReattachesProviderBeforeLifecycleDrain` failed in
  full runs on this Mac. A Browse test outside the serialized suite closed the
  collection the process holds while this one used it. The Browse test moves
  into the suite. Pull request 385 landed the same move first.
- `quitBudgetCancelsTheHeldOperationAndStillWaitsForItsTerminalResult` timed a
  real two-second wait. Quit's wait is now passed in, and the test checks that
  it asks for two seconds.
- `browseNoteMenuHeldNextReadCannotDeleteEitherSingleCardNoteOnTheRealCore`
  read a Browse mode that other suites could save in the shared preferences.
  It and the Browse command tests no longer use them.

## Independent review

- An independent Opus reviewer's findings are fixed. The main one: a scroll
  to the top could be lost while an anchor save waited.
- Antigravity found that the first fix still left a gap, that a removed row
  could save an anchor from an old list, and that the sidebar cache trusted a
  version number over the decks it was given. The anchor is now saved in the
  view update, as on `master`, and the cache compares the decks. Its second
  pass found no defects, and neither did its pass over the test fixes.
- Session record SHA-256 (verified by the coordinator):
  `e06da50afa97591615fc87f37b97eb456aff6ed148428fc3b4ef27370c003ed0`.
  Antigravity classified it as public operational metadata. Before the first
  push, a rewrite of commit messages gave the session's base commit a new id
  with the same tree, so the record's `base_commit` was corrected to it. No
  other field changed.

## Evidence

- `swift-test/20261222T153419Z-32083` (MeguriKit): all 2,506 tests passed,
  on the branch merged with pull request 385. `swift-test/20261222T160816Z-7933`: all 2,527
  passed after pull request 389 was merged in too.
- `build-app/20261222T161911Z-33437` (Mac, final code) and
  `lint-ui/20261222T155102Z-68691` passed.
- Tests cover the index against a full walk, the caches and which reads
  observe a change. No timing was measured. Scrolling was not checked by
  eye.

GitHub Actions carries the broad Linux suites and the similarity result. It
does not run MeguriKit, so those tests ran only on this Mac. The inherited integration gate failure in
[verification status](../../../verification-status.md) is unchanged.
