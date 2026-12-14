# Stale review saves

Started at `868b7136db79421249d517c26ac5b17896927c3d` under
`sched/review-session#C11`, `sched/answering#A13` and R362.
The spec requires a changed card row to reject the save. Applying an earlier
rating again automatically could answer a different version of the card.

## Reproduction

A synthetic writer holds a sync acknowledgment while the session accepts a
rating. It changes only the card's update sequence number. The actual engine
reports a stale card key, writes zero review logs and restores the head.
After a manual re-answer, the test finds one log and a repetition count of one.
The test does not identify which update occurred on the phone.

- `core-test/20261214T071634Z-77675` passed all three C11 cases in
  `session_faults`, including the new reproduction.
- `core-test/20261214T070811Z-70399` passed both selected tests in `engine_it`
  for digest identity and rapid repeated answers.

## Review and provenance

The filtered runner exported `cleanroom/20261214T070717Z-68694` (reproduction)
and `cleanroom/20261214T070501Z-64830` (initial Swift changes).
Independent `agy -p` review found no blocking Rust issue. The declared delay
tracks the active writer. The test compares the entire row and requires the
actual stale precondition event. A separate complete review confirmed that
session `s-20261214T070330Z-69d7cb27` contains public operational metadata
only after comparing the checkout path with two admitted records on master.
Verified SHA-256 `cdcea7bd94fb17d258b75a918f90ff0852e1d9c483e02a28a2ef330b9ae651d1`.

Independent `agy -p` Swift review found a lingering warning when the restored
head changed and an early failed leech that could still record a suspension.
The first Swift build (`swift-test/20261214T071506Z-75279`) also exposed an
incorrect raw test event initializer. The follow-up filtered run
`cleanroom/20261214T071956Z-78718` uses the bridge test event, scopes the
warning to its notice revision and records suspension only for an answer
still pending when the result arrives. A later notice wins even with identical
text. The next accepted rating clears the prior conflict warning.

The staged privacy scan `private/20261214T073251Z-86819` passed. No public
artifact exemption was added or refreshed. Hosted Linux similarity and
provenance results belong to the PR. These are focused checks. The inherited
[full gate](../../../verification-status.md) remains open.

The second independent `agy -p` review cleared the recovery changes.
`swift-test/20261214T073234Z-84927` and `swift-test/20261214T073904Z-91279`
each passed 197 cases with zero skips, including early and late conflicts,
restoration to a different question, newer errors and the saved record.
The wide iPhone review and Custom Study UI cases passed on the base
(`ui-test/20261214T072012Z-79071`) and revised app
(`ui-test/20261214T073501Z-87780`). These are synthetic simulator checks.

## PR review follow-up

CodeRabbit identified a missing isolation rule for the five-second writer
readiness limit. Starting at `9e7ec10b49ab4d2ed6532cc7e5594dc1cdb53c5f`,
`cleanroom/20261214T080035Z-599` added an exact nextest override for this
case in the standalone `session_faults` binary. The same filter selected
one passing test in `core-test/20261214T080212Z-1147`. All assertions
and deadlines are unchanged.

Independent `agy -p` review checked the override and the complete session
record `s-20261214T080011Z-88b7a4af` against a previously admitted path.
Only public operational metadata was present. Verified SHA-256
`83995b99b58eb87c97bfa3e5e4d9aa0bd6d19f91909fc3fdcab5c6c4bef9a492`.
