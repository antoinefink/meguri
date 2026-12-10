# Meguri Sync backup storage

Spec: servers/meguri-sync-backup-storage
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
only in the private server state. Use the existing browser Origin, strict JSON,
authority and response rules for `GET` and `POST /api/admin/backup-storage`.
The settings page shows the current destination and remaining local points.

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
object required by another retained point. Operator volume backup and recovery
remain governed by `sync/server-lifecycle#L5`; preserve the local metadata,
including the backup catalog, when recovering the service.
