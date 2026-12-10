# Meguri Sync backup storage

Spec: servers/meguri-sync-backup-storage
Requirements: One-way S3-compatible storage for Meguri Sync recovery points, 2026-12-10
Anki: none
Scenarios: server/tests/backup_storage.rs, server/web/tests/browser/backup-storage.spec.ts
Related: servers/meguri-sync-web#W11, sync/server-lifecycle#L9

## S1. Choose a destination once

A new server stores online collection backups on its local volume. Under
Administration, an enabled administrator can open Backup storage and save an
S3-compatible HTTPS endpoint, bucket, signing region, access key ID and secret
access key. Support the standard S3 API with a custom endpoint and path-style
addressing. For Cloudflare R2, use the account's S3 API endpoint and region
`auto`. Use a private, server-specific namespace in the supplied bucket.

The settings page explains the permanent change before Save. The server must
prove it can write, read back and delete a private test object before accepting
the destination. A failed test leaves disk storage active. Concurrent saves
can commit at most one destination. Revalidate the original administrator's
session and role before committing. The saved destination survives restart.
This version has no destination update, credential update or remove operation.
Read responses and logs never expose the access key or secret. Store credentials
only in the private server state.

Both methods on `/api/admin/backup-storage` follow W3's browser admission,
security headers and response envelope. Both require a current browser session
for an enabled administrator and reject query strings.

| Method | Input | Success |
| --- | --- | --- |
| `GET` | No body. | HTTP 200 with the current status. |
| `POST` | Exact configured Origin and a JSON object with `endpoint`, `bucket`, `region`, `access_key_id` and `secret_access_key`. All five are required strings. Extra and duplicate members are rejected. | HTTP 200 with the saved status after the provider test. |

Status contains `previous_storage` (`disk`), `current_storage` (`disk` or
`s3`), `destination` (`null` on disk, otherwise an object with `endpoint`,
`bucket` and `region`), `remaining_local_points` and `remote_points`.
The two counts are nonnegative integers across all accounts. The settings page
shows the saved destination and migration counts.

In addition to the W3 errors, POST can return `invalid_request` (400) for
invalid values, `busy` (409) for an in-progress save,
`backup_storage_permanent` (409) once configured, and
`backup_storage_unavailable` (503) if the provider test fails. An administrator
whose authority changed during the test cannot commit the destination.

## S2. Move online recovery points

Move retained recovery points in bounded background work, including their
collection database and all referenced media. Keep history and restore usable
while points move. Verify remote bytes before publishing the point's new
location or reclaiming its local backup-only bytes. A failed or interrupted
copy keeps the local point recoverable and is attempted again in a later sweep.
Keep media required by live account state or an unfinished restore on disk.
Use transfer sizes bounded independently of collection size. Workers must not
hold a metadata writer or account publication lock across network requests.

New daily and pre-restore safety points use the saved destination. Scratch
files may live on disk while the server creates or restores a point. Once a
point is remote, verify the collection and media before preparing the existing
restore intent. Replaying a committed intent needs only local durable state.
An unavailable bucket must not block server startup or live sync. It must not
publish a partial point, bypass a safety copy or silently switch back to disk.

Keep the existing history IDs, retention, restore safety and account isolation.
Scope remote objects to this server and the owning account. Retention and account
reset or deletion retire the corresponding remote backup objects. Retry failed
remote reclamation from durable state, including after restart. Never remove an
object required by another retained point.

## S3. Operator backup and recovery

L5 continues to govern offline operator recovery. A stopped volume copy includes
the backup catalog and credentials. Retention and account erasure still retire
remote objects. Capturing a volume does not pin the objects in its catalog.
To recover the online history from a volume snapshot, the operator must also
preserve and verify the referenced remote objects at their catalog keys. If an
object is missing, use a matching object copy or a different complete backup
before certifying that history as recovered. Meguri verifies the remote bytes
before accepting any individual online restore.

Use a single running server per saved namespace. Stop the previous owner
before starting a replacement. A recovery rehearsal that can run in parallel
needs its own isolated copy of the object storage.
