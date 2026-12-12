# Verification status

**Integration status: failed.** No current passing full gate is established.

Keep the integration base `1416a520542a8c5daa38a23bfe398da704c3d6c9`.
The last complete gate recorded here, `gate/20261116T005859Z-94440` on
`35323460b`, had 11 failed jobs, one error and pending work. Later attempts
and focused repairs have narrower coverage.

## Where to resume

- Check the [gate history](verification/gates.md) for the batch, receipts and
  incomplete runs. The December 1 MeguriKit selection passed 2,190 cases.
  Its parent selected one job. The remaining Apple and VM matrix, notices
  and T1 checks still need evidence.
- Check the relevant groups below before starting work. Repair required
  failures first and report inherited failures on the PR. The tables include
  focused repairs, known limits, retired checks and open failures. A recorded
  failure may predate the current branch.
- Follow the [repair rule](merge.md#failure-register) and [verification tiers](tiers.md).
  Queued work remains incomplete. This register grants no waiver or unit acceptance.

## Check groups

| Area | Includes |
| --- | --- |
| [App and accessibility](verification/app.md) | Review, navigation, snapshots, device layouts, UI tests |
| [Collection and study data](verification/collection.md) | Browse, search, packages, statistics, attachments |
| [Sync and recovery](verification/sync.md) | Accounts, Meguri Sync, media, signed workflows, retired iCloud checks |
| [Builds and suites](verification/infrastructure.md) | Host and VM tooling, CI, Xcode, conformance, remaining jobs |

## Recording results

After a required gate, update the verdict above, add the tested commit, base
and receipt to [gate history](verification/gates.md), and update the affected
rows with their status and next check. Keep earlier receipts. Put focused
unit results in the [review note](review-log/) and link it from an affected
row when it changes the finding. [Earlier focused reports](verification/focused.md)
remain available through December 12, 2026.
