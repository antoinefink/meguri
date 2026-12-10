# S3 storage for Meguri Sync backups

The task started at `292f4d0e6` and integrated master at `e595398d3`.
The contract is `servers/meguri-sync-backup-storage#S1`, S2 and S3.
The schema 8 upgrade follows the schema 7 media retention upgrade.

## Source and independent review

| Role and scope | Filtered export |
| --- | --- |
| Implementer `s-20261210T103207Z-0bec2efc` | `cleanroom/20261210T103432Z-69674` |
| Fixer `s-20261210T105623Z-c6b9b6ab`, activation and restore | `cleanroom/20261210T105634Z-83914` |
| Fixer `s-20261210T110444Z-96ca78f4`, schema and media integration | `cleanroom/20261210T110524Z-89118` |
| Fixer `s-20261210T110658Z-c790320e`, transient restore quota | `cleanroom/20261210T110711Z-89938` |
| Fixer `s-20261210T111259Z-f0a695cf`, reclamation and settings | `cleanroom/20261210T111308Z-96216` |
| Fixer `s-20261210T112006Z-9229c702`, retirement boundary fixture | `cleanroom/20261210T112014Z-3005` |

Independent durability, security, and standards reviews checked the application
and storage code. They led to changes in the first-save race, migration order,
restore scratch handling, remote erasure, native media reference retirement,
and keyboard focus. The reviews classified all six session records as public
operational metadata. The privacy scan pins only files whose complete admitted
contents were independently reviewed at their exact digests.

## Verification

The synthetic S3 server verifies SigV4 with the R2 signing region `auto`,
exercises migration and remote-only restore of collection and media after
restart, and checks retry, isolation and reclamation. Cloudflare R2 endpoint,
token and operation requirements were checked against its published API
contract. No live bucket was used. [R2 API](https://developers.cloudflare.com/r2/api/s3/api/)
[R2 authentication](https://developers.cloudflare.com/r2/api/tokens/)

The baseline's date-sensitive retention fixture failed locally, in isolation
and on the early PR. Its fixed synthetic date preserves the existing assertions.
The inherited Rust advisory gate passed after updating existing dependency
versions. `core-deny/20261210T104140Z-75858` and
`sync-server-deps/20261210T104224Z-76926` recorded the audits.

The final Docker runs passed all 66 selected backup and media recovery tests
with zero retries, both server Clippy passes, 102 browser tests and 17 frontend
tests. The retirement fixture derives its cutoff from the first sweep's
persisted retirement timestamp and checks both sides of the 30-day boundary.

| Job | Run |
| --- | --- |
| `sync-server-test` | `20261210T112130Z-4049` |
| `sync-server-lint` | `20261210T112128Z-3752` |
| `sync-web-verify` | `20261210T111711Z-98903` |

## Privacy review

The independent durability reviewer (`backup_durability_review`) examined the
full catalog, media maintenance and both versions of the storage integration
test. The independent specification reviewer (`backup_spec_review`) examined
the full operator README, backup-storage agent guidance, specifications and
session records. The independent API reviewer (`backup_api_review`) covered
the HTTP, browser and build changes. The five admitted implementation file
digests are listed below.

| File | SHA-256 |
| --- | --- |
| `server/README.md` | `81aa4d8239ea17074e83c63c825cf3922692b2b8fd7faeee59bc696c49bd06fd` |
| `server/src/backup_storage/AGENTS.md` | `279645f261b85a1f3431b6315888ea889a489129cfc6d2263bb5a9522734b6e9` |
| `server/src/backup_storage/catalog.rs` | `079bdd5636e4b58afa711a93f267bf13aa0a6a9ffdd6344d55e43672994f6cea` |
| `server/src/media/maintenance.rs` | `9063db401c58e5282ff4e6d744e18876d3c5e781665525e546b949753632f9fb` |
| `server/tests/backup_storage.rs` | `79e16c38348a189a3520dc53164ccfa945a6e99a3d683c311a8a55d16d1a5833` |

The independent specification reviewer (`backup_spec_review`) reviewed each
specification in full and classified the exact revisions below as public.

| Specification | SHA-256 |
| --- | --- |
| `specs/servers/meguri-sync-web.md` | `a3f3a7f7e74eff0d37295a6a045eebb72ad2ba514cc94b2b9b0be9aeee1a77bb` |
| `specs/sync/server-lifecycle.md` | `39d7cba06f56ac7ea9e3eaace07a593ba6cbf946320622c4ede739a100649c3c` |

The same reviewer classified the complete S3 retention revision of
`specs/sync/server-lifecycle.md` as public at
`c66f06426d7aa4d8f44c11ce01768f0e01982c24041e9074d76a6b2eb79d37b0`.

## Signing dependency review

The final signing change uses the AWS-LC library that the existing HTTPS
client already builds. The locked audit found the same 219 packages and
features across the normal and build graph for all targets.
`sync-server-deps/20261210T113042Z-13063` records the graph and notices.
The filtered source changes came from fixer
`s-20261210T112843Z-5b0ced57` in `cleanroom/20261210T112853Z-11927`.
Server Clippy passed in `sync-server-lint/20261210T113046Z-13532`.
The AWS and RFC signature vectors and signed S3 server scenarios passed
among 65 of 66 cases in `sync-server-test/20261210T113046Z-13367`.
The existing interrupted-restore case timed out in that concurrent run
and passed in isolation in `sync-server-test/20261210T113237Z-16151`.
The independent API reviewer confirmed the graph and signature behavior
and classified the session record as public at
`9aed58f2b7ec903e4909a445de6dfd50b521507bf5cb4e4b4ddd66dd156fb1b3`.

## Hosted review fixes

The S3 restore uses the downloaded, pinned collection generation directly.
It adopts each verified media file under account publication and releases
that file's scratch reservation before downloading the next. The existing
restore intent controls when the live collection and media names change.
Startup reconciles redundant copies locally using the verified ledger.
Native retirement still follows its existing time window once the last
remote reference expires. Cleanup preserves failed deletion cursors and
advances the durable attempt order. Graceful shutdown joins admitted work and
stops opening new provider requests. S3 retention runs after failed captures.

| Filtered work | Export |
| --- | --- |
| `s-20261210T115423Z-b9a678c7` | `cleanroom/20261210T115553Z-38712` |
| `s-20261210T120909Z-bf3c40fc` | `cleanroom/20261210T120952Z-42185` |
| `s-20261210T121214Z-8610fc4b` | `cleanroom/20261210T121229Z-44600` |
| `s-20261210T121621Z-3a31cd77` | `cleanroom/20261210T121646Z-47734` |

The independent API and durability reviewers verified the transfers,
retention, shutdown and reclamation. The independent specification reviewer
classified the operator README and the session records as public. The
independently reviewed complete public snapshots used for the refreshed
admissions are listed below.

| File | Reviewer | SHA-256 |
| --- | --- | --- |
| `server/README.md` | `backup_spec_review` | `1a955df9295da1df41813cbd6cc3bd54e2a764c5d7288204cb74bf94ed640e89` |
| `server/src/backup_storage/catalog.rs` | `backup_durability_review` | `c2334b3fbfbc2b626a04ede308de17817333e22aea4b89aef390b0214e9c4859` |
| `server/tests/backup_storage.rs` | `backup_durability_review` | `95b1002142682ea0f24a669ec0a2c6f1803c48e34626417040a4cc66784aa7a0` |

The focused backup, media recovery and shutdown selection passed 80 of 80
before the final reservation-lifetime change (`20261210T121450Z-45704`).
With that change, the concurrent run passed 79 of 80
(`20261210T121754Z-48261`). The existing interrupted-restore case timed out
at its child phase and passed alone (`20261210T122058Z-52206`). Final browser
and frontend verification passed all 119 cases (`20261210T121809Z-48899`).
Server Clippy passed (`20261210T121808Z-48675`).
