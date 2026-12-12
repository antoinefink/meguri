# Working on Meguri

Start with [the repository rules](../../AGENTS.md), your [role](roles/) and
[verification status](verification-status.md). The [delivery scope](review-first-delivery.md)
puts daily reviews and Meguri Sync first. The [standing decisions](standing-decisions.md)
record dated exceptions and changes of direction.

## From task to pull request

| Task | Read |
| --- | --- |
| Understand the feature | [Product plan](../plans/2026-10-12-1926-feat-meguri-anki-compatible-apple-app-plan.md), [specifications](../../specs/), [UI workflow](../design/workflow.md) |
| Work on review or import | [Review integration](review-first-contract.md), [collection entry](review-first-entry-contract.md) |
| Choose a role | [Implementer or fixer](roles/implementer.md), [spec writer](roles/spec-writer.md), [oracle maintainer](roles/oracle-maintainer.md), [design critic](roles/critic.md) |
| Record a session and check privacy | [Provenance](provenance.md), [isolated implementation](../../tools/cleanroom/README.md) |
| Select checks and interpret results | [Test tiers](tiers.md), [verification status](verification-status.md), [MG jobs](../../tools/AGENTS.md) |
| Record evidence and integrate | [Review notes](review-log/), [merging a unit](merge.md) |

## Run the tools

- [New machine](new-machine.md) covers the checkout and tool environment.
  [One-time setup](one-time-setup.md) is for the owner.
- [Mac test VM](mac-ui-vm.md) covers UI runs and simulator leases.
  [Duo posture](sim-posture.md) covers the foldable simulator.
- [Phone smoke endpoint](sync-server-mobile-smoke.md) is a temporary diagnostic.

## Find a record

| Record | Location |
| --- | --- |
| Unit decisions, independent reviews and focused tests | [Dated review notes](review-log/) |
| Required gate outcomes and outstanding checks | [Verification register](verification-status.md) |
| Milestone definitions and receipts | [Definitions](milestones.yaml) and [records](milestone-records/) |
| Comparative timings | [Performance measurements](perf-ratio.csv) |
| Session records and escalations | [Provenance ledgers](provenance/) |
| Earlier work orders and retired workflows | [Archive](archive/) |

Keep machine-managed records at their existing paths. Use the job that owns
each record. A review note links to evidence and never replaces an MG receipt.
