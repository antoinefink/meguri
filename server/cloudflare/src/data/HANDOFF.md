<!-- SPDX-License-Identifier: MIT -->
# Data persistence contract

The data module supplies Browse, logical storage accounting, automatic recovery
points and restore through the production browser API. See
[API.md](../../API.md) for routes and protocol ceilings.

## Transaction and identity

Every call runs in the synchronous host transaction spanning metadata, VFS
blocks, publication and retirement. An error rolls back all four, including
private collection commits. No asynchronous gap may separate final authority
checks from publication.

Full replacement, reset and restore advance data epoch. Incremental writes
advance revision and may replace the current file while preserving epoch.
Search and revision tokens bind stable account identity and credential
generation plus epoch. Current-file and revision publication fences remain
separate. Account IDs are never reused.

Before committed mutation, snapshot policy captures the previous published
state once per UTC day. Private staging is never a recovery point. Publication
rechecks the day when staging crosses midnight. Startup and periodic maintenance
prune history and reclaim orphans independently of opening backup history.
Account reset and deletion erase history in the same transaction as authority
changes. Media retirement respects both live names and recovery references.

## Recovery behavior

Recovery points preserve whole schema-18 collection files, unknown tables,
opaque bytes and exact i64 values. Payload deduplication is account-local and
requires size, SHA-256 and exact byte comparison. Capture validates integrity
and media digests.

Restore validates the selected payload and manifest before replacement. When
the live state is readable, it first captures a safety point. It advances
collection stamps above both versions and sampled time, advances epoch and
revision, and applies media changes with monotonic cursors. Unchanged media
names retain their USNs. Corrupt live bytes do not prevent a verified restore.
A failed operation rolls back completely. Retention uses UTC days, Monday weeks
and calendar months and normally keeps three safety points.

Recovery points share the installation's Durable Object and quotas. They cannot
recover a deleted namespace or provide independent disaster recovery. Before a
restore, retain an independent collection/media export where possible, stop
other clients' sync and decide which copy is authoritative. Follow
[operator recovery](../../OPERATOR.md) for service lockout or full-service restore.

## Accounting and limitations

Live accounting counts the current collection and distinct live media.
Recovery accounting adds unique snapshot files and backup-only media. Physical
blocks, metadata, staging, retained responses and copy headroom require additional
space. Media and recovery copies reduce the useful capacity below platform
storage allowances. A smaller operation can still fail for lack of headroom.

External backup storage and attachment URL imports are disabled. Backup-storage
GET uses the browser API's `disk` value for Durable Object blocks. Configuration
POST refuses without saving credentials or making an external request. These
recovery points must not be presented as remote backups.
