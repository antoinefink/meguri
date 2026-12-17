// SPDX-License-Identifier: MIT
//! Recovery payloads are complete immutable VFS files; metadata is never restored.
use super::*;
use sha2::{Digest, Sha256};

const DAY: i64 = 86_400_000;
const MAX_NAMES: usize = 8192;
const MAX_MANIFEST_BYTES: u64 = 128 * 1024 * 1024;
#[derive(Serialize)]
pub(super) struct Summary {
    id: String,
    created_at: i64,
    kind: String,
    size_bytes: u64,
}
#[derive(Clone)]
struct Media {
    name: String,
    blob: String,
    size: u64,
    sha1: String,
    digest: Vec<u8>,
}

fn fingerprint(file: &File, limit: u64) -> Result<(u64, Vec<u8>)> {
    let size = file.len()?;
    if size > limit {
        return Err(unavailable());
    }
    let mut hash = Sha256::new();
    let mut bytes = [0u8; 64 * 1024];
    let mut at = 0;
    while at < size {
        let n = (size - at).min(bytes.len() as u64) as usize;
        file.read_at(at, &mut bytes[..n])?;
        hash.update(&bytes[..n]);
        at += n as u64;
    }
    Ok((size, hash.finalize().to_vec()))
}
fn equal(a: &File, b: &File, size: u64) -> Result<bool> {
    let (mut left, mut right) = ([0u8; 64 * 1024], [0u8; 64 * 1024]);
    let mut at = 0;
    while at < size {
        let n = (size - at).min(left.len() as u64) as usize;
        a.read_at(at, &mut left[..n])?;
        b.read_at(at, &mut right[..n])?;
        if left[..n] != right[..n] {
            return Ok(false);
        }
        at += n as u64;
    }
    Ok(true)
}
fn validate(file: &File) -> Result<()> {
    let db = authority::connection(&file.name, false)?;
    // Shared validator rejects executable schema before integrity scans and
    // preserves unrelated tables, records, opaque JSON and integer values.
    crate::collection::validation::validate(&db).map_err(|_| unavailable())
}
fn live_media(c: &Connection, account: &str) -> Result<Vec<Media>> {
    let mut q=c.prepare("SELECT n.name,n.blob,b.size,b.sha1,b.sha256 FROM media_names n LEFT JOIN media_blobs b ON b.account=n.account AND b.blob=n.blob WHERE n.account=?1 AND n.blob IS NOT NULL ORDER BY n.name LIMIT ?2")?;
    let mut rows = q.query(params![account, (MAX_NAMES + 1) as i64])?;
    let mut manifest = Vec::new();
    let mut size = 0u64;
    while let Some(row) = rows.next()? {
        let item = Media {
            name: row.get(0)?,
            blob: row.get(1)?,
            size: row.get(2)?,
            sha1: row.get(3)?,
            digest: row.get(4)?,
        };
        size = size.checked_add(item.size).ok_or_else(unavailable)?;
        if manifest.len() == MAX_NAMES || size > MAX_MANIFEST_BYTES || item.name.len() > 1024 {
            return Err(Error::new("request_too_large"));
        }
        manifest.push(item);
    }
    Ok(manifest)
}
fn saved_media(c: &Connection, id: &str) -> Result<Vec<Media>> {
    let mut q=c.prepare("SELECT name,blob,size,sha1,digest FROM data_point_media WHERE point=?1 ORDER BY name LIMIT ?2")?;
    let values = q
        .query_map(params![id, (MAX_NAMES + 1) as i64], |r| {
            Ok(Media {
                name: r.get(0)?,
                blob: r.get(1)?,
                size: r.get(2)?,
                sha1: r.get(3)?,
                digest: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if values.len() > MAX_NAMES {
        return Err(unavailable());
    }
    Ok(values)
}
fn verify_media(items: &[Media]) -> Result<u64> {
    let mut unique = BTreeMap::new();
    let mut total = 0u64;
    for item in items {
        if let Some((size, digest, sha1)) = unique.get(&item.blob) {
            if *size != item.size || digest != &item.digest || sha1 != &item.sha1 {
                return Err(unavailable());
            }
            continue;
        }
        let file = File::open(&item.blob)?;
        let size = file.len()?;
        if size > crate::MEDIA_LIMIT || size != item.size || item.digest.len() != 32 {
            return Err(unavailable());
        }
        // Verify both digests during the same bounded read of each unique blob.
        let mut hash = sha1::Sha1::new();
        let mut sha256 = Sha256::new();
        let mut bytes = [0u8; 64 * 1024];
        let mut at = 0;
        while at < size {
            let n = (size - at).min(bytes.len() as u64) as usize;
            file.read_at(at, &mut bytes[..n])?;
            hash.update(&bytes[..n]);
            sha256.update(&bytes[..n]);
            at += n as u64;
        }
        let digest = sha256.finalize().to_vec();
        let text = hash
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        if digest != item.digest || text != item.sha1 {
            return Err(unavailable());
        }
        total = total.checked_add(size).ok_or_else(unavailable)?;
        if total > MAX_MANIFEST_BYTES {
            return Err(Error::new("request_too_large"));
        }
        unique.insert(item.blob.clone(), (size, digest, item.sha1.clone()));
    }
    Ok(total)
}

/// Policy hook: before the first live mutation in a UTC day, save the previous
/// committed state. Normal-round staging is private; invoke before staging and
/// again at publication if that can fall on a different day. No stamp changes.
pub(crate) fn snapshot(c: &Connection, a: &Authority, now: i64) -> Result<()> {
    fence(c, a, true)?;
    daily(c, a, now, true)
}
fn daily(c: &Connection, a: &Authority, now: i64, enabled: bool) -> Result<()> {
    if now < 0 {
        return Err(unavailable());
    }
    let start = now / DAY * DAY;
    let exists=c.query_row("SELECT 1 FROM data_points WHERE account=?1 AND kind!='before_restore' AND created>=?2 AND created<?3 LIMIT 1",
        params![a.id,start,start.checked_add(DAY).ok_or_else(unavailable)?],|_|Ok(())).optional()?.is_some();
    if !exists {
        capture(c, a, now, "daily", enabled)?;
    }
    retention::prune(c, &a.id, now, None)?;
    cleanup(c, &a.id)
}
fn capture(c: &Connection, a: &Authority, now: i64, kind: &str, enabled: bool) -> Result<String> {
    fence(c, a, enabled)?;
    let manifest = live_media(c, &a.id)?;
    let media_bytes = verify_media(&manifest)?;
    let payload = File::open(&a.current)?.copy()?;
    validate(&payload)?;
    let (bytes, digest) = fingerprint(&payload, crate::COLLECTION_LIMIT)?;
    let mut q =
        c.prepare("SELECT file FROM data_payloads WHERE account=?1 AND size=?2 AND digest=?3")?;
    let candidates = q
        .query_map(params![a.id, bytes, &digest], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    let mut file = payload.name.clone();
    for candidate in candidates {
        let old = File::open(&candidate)?;
        if old.len()? == bytes && equal(&old, &payload, bytes)? {
            file = candidate;
            break;
        }
    }
    fence(c, a, enabled)?;
    if file == payload.name {
        crate::web::register_file(c, &a.id, &payload.name)?;
        payload.publish()?;
        c.execute(
            "INSERT INTO data_payloads VALUES(?1,?2,?3,?4)",
            params![a.id, file, bytes, digest],
        )?;
    } else {
        payload.retire()?;
    }
    let id = files::token();
    let size = bytes.checked_add(media_bytes).ok_or_else(unavailable)?;
    c.execute(
        "INSERT INTO data_points VALUES(?1,?2,?3,?4,?5,?6)",
        params![id, a.id, now, kind, file, size],
    )?;
    for item in manifest {
        c.execute("INSERT INTO data_media_files VALUES(?1,?2,?3,?4,?5) ON CONFLICT(account,blob) DO NOTHING",params![a.id,item.blob,item.size,item.sha1,item.digest])?;
        c.execute(
            "INSERT INTO data_point_media VALUES(?1,?2,?3,?4,?5,?6)",
            params![id, item.name, item.blob, item.size, item.sha1, item.digest],
        )?;
    }
    Ok(id)
}
pub(super) fn history(c: &Connection, account: &str) -> Result<Vec<Summary>> {
    let mut q=c.prepare("SELECT id,created,kind,size FROM data_points WHERE account=?1 ORDER BY created DESC,id DESC")?;
    Ok(q.query_map([account], |r| {
        Ok(Summary {
            id: r.get(0)?,
            created_at: r.get::<_, i64>(1)? / 1000,
            kind: r.get(2)?,
            size_bytes: r.get(3)?,
        })
    })?
    .collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(super) fn restore(c: &Connection, a: &Authority, id: &str, now: i64) -> Result<()> {
    fence(c, a, true)?;
    let selected:Option<(String,u64,Vec<u8>,u64)>=c.query_row("SELECT p.file,b.size,b.digest,p.size FROM data_points p JOIN data_payloads b ON b.account=p.account AND b.file=p.file WHERE p.account=?1 AND p.id=?2",params![a.id,id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
    let (name, size, digest, reported_size) = selected.ok_or(Error::new("route_not_found"))?;
    let source = File::open(&name)?;
    let actual = fingerprint(&source, crate::COLLECTION_LIMIT)?;
    if actual != (size, digest) {
        return Err(unavailable());
    }
    validate(&source)?;
    let manifest = saved_media(c, id)?;
    let media_bytes = verify_media(&manifest)?;
    if size.checked_add(media_bytes) != Some(reported_size) {
        return Err(unavailable());
    }
    // Selected point is not pruned while the safety point is being captured.
    // A verified recovery point remains usable when the live collection is
    // unreadable. Only skip the safety capture after read-only validation; an
    // error once capture starts still rolls back the whole host transaction.
    let live = File::open(&a.current).and_then(|f| validate(&f));
    let safety = if live.is_ok() {
        Some(capture(c, a, now, "before_restore", true)?)
    } else {
        None
    };
    let replacement = source.copy()?;
    let db = authority::connection(&replacement.name, false)?;
    let old = authority::connection(&a.current, false).ok();
    let stamps = |db: &Connection| -> Result<(i64, i64)> {
        Ok(db.query_row("SELECT scm,mod FROM col WHERE id=1", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?)
    };
    let (live_scm, live_mod) = old.as_ref().and_then(|c| stamps(c).ok()).unwrap_or((0, 0));
    let (saved_scm, saved_mod) = stamps(&db)?;
    let stamp = now
        .max(live_scm)
        .max(live_mod)
        .max(saved_scm)
        .max(saved_mod)
        .checked_add(1)
        .ok_or_else(unavailable)?;
    let epoch = a.epoch.checked_add(1).ok_or_else(unavailable)?;
    let revision = a.revision.checked_add(1).ok_or_else(unavailable)?;
    let mut usn: i64 = c.query_row("SELECT media_usn FROM accounts WHERE id=?1", [&a.id], |r| {
        r.get(0)
    })?;
    let original_usn = usn;
    let old_manifest = live_media(c, &a.id)?;
    let before: BTreeMap<_, _> = old_manifest
        .iter()
        .map(|m| (m.name.as_str(), m.blob.as_str()))
        .collect();
    let after: BTreeMap<_, _> = manifest
        .iter()
        .map(|m| (m.name.as_str(), m.blob.as_str()))
        .collect();
    let changes = before
        .keys()
        .chain(after.keys())
        .copied()
        .collect::<std::collections::BTreeSet<_>>();
    let changes: Vec<_> = changes
        .into_iter()
        .filter(|name| before.get(name) != after.get(name))
        .collect();
    // Native cursors are signed i32 USNs. Refuse exhaustion before publishing.
    if usn < 0
        || usn
            .checked_add(changes.len() as i64)
            .is_none_or(|n| n > i64::from(i32::MAX))
    {
        return Err(unavailable());
    }
    db.execute("UPDATE col SET scm=?1,mod=?1 WHERE id=1", [stamp])?;
    drop(db);
    drop(old);
    fence(c, a, true)?;
    replacement.publish()?;
    for item in &manifest {
        // U1 may reclaim backup-only metadata; reintroduce the verified record.
        let previous: Option<(u64, String, Vec<u8>)> = c
            .query_row(
                "SELECT size,sha1,sha256 FROM media_blobs WHERE account=?1 AND blob=?2",
                params![a.id, item.blob],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        if previous
            .as_ref()
            .is_some_and(|p| p != &(item.size, item.sha1.clone(), item.digest.clone()))
        {
            return Err(unavailable());
        }
        c.execute(
            "INSERT INTO media_blobs VALUES(?1,?2,?3,?4,?5) ON CONFLICT(account,blob) DO NOTHING",
            params![a.id, item.blob, item.size, item.sha1, item.digest],
        )?;
    }
    for name in changes {
        usn += 1;
        c.execute("INSERT INTO media_names VALUES(?1,?2,?3,?4) ON CONFLICT(account,name) DO UPDATE SET usn=excluded.usn,blob=excluded.blob",
            params![a.id,name,usn,after.get(name).copied()])?;
    }
    if c.execute("UPDATE accounts SET current=?1,epoch=?2,revision=?3,media_usn=?4 WHERE id=?5 AND generation=?6 AND epoch=?7 AND current=?8 AND revision=?9 AND media_usn=?10",
        params![replacement.name,epoch,revision,usn,a.id,a.generation,a.epoch,a.current,a.revision,original_usn])?!=1 {return Err(busy());}
    crate::web::register_file(c, &a.id, &replacement.name)?;
    if let Ok(file) = File::open(&a.current) {
        file.retire()?;
    }
    crate::oauth::collection_replaced(c, &a.id)?;
    crate::oauth::revoke_account(c, &a.id)?;
    for item in &old_manifest {
        crate::media::retire_unreferenced(c, &a.id, &item.blob)?;
    }
    retention::prune(c, &a.id, now, safety.as_deref().map(|s| (id, s)))?;
    cleanup(c, &a.id)
}

/// Call during U1 media GC before retiring a blob, including replacement and
/// tombstone paths. Account is mandatory: a digest alone never confers ownership.
pub(crate) fn retained_blob(c: &Connection, account: &str, blob: &str) -> Result<bool> {
    Ok(c.query_row("SELECT 1 FROM data_point_media m JOIN data_points p ON p.id=m.point WHERE p.account=?1 AND m.blob=?2 LIMIT 1",params![account,blob],|_|Ok(())).optional()?.is_some())
}
pub(super) fn cleanup(c: &Connection, account: &str) -> Result<()> {
    let mut q=c.prepare("SELECT file FROM data_payloads b WHERE account=?1 AND NOT EXISTS(SELECT 1 FROM data_points p WHERE p.account=b.account AND p.file=b.file)")?;
    let files = q
        .query_map([account], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    for name in files {
        if let Ok(file) = File::open(&name) {
            file.retire()?;
        }
        c.execute(
            "DELETE FROM data_payloads WHERE account=?1 AND file=?2",
            params![account, name],
        )?;
    }
    // Only catalogued, generated blob files are candidates, never a host scan.
    let mut q=c.prepare("SELECT blob FROM data_media_files b WHERE account=?1 AND NOT EXISTS(SELECT 1 FROM data_point_media m JOIN data_points p ON p.id=m.point WHERE p.account=b.account AND m.blob=b.blob)")?;
    let blobs = q
        .query_map([account], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    for name in blobs {
        // Drop backup ownership even while a live alias still owns the file.
        // Otherwise a later replacement retires it behind this stale catalog.
        let live:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM media_names n JOIN accounts a ON a.id=n.account WHERE n.account=?1 AND n.blob=?2)",params![account,name],|r|r.get(0))?;
        if !live {
            if let Ok(file) = File::open(&name) {
                file.retire()?;
            }
            c.execute(
                "DELETE FROM media_blobs WHERE account=?1 AND blob=?2",
                params![account, name],
            )?;
        }
        c.execute(
            "DELETE FROM data_media_files WHERE account=?1 AND blob=?2",
            params![account, name],
        )?;
    }
    Ok(())
}
/// Invoke before account reset/deletion, in that operation's host transaction.
/// U1 still retires live collection/media/stages and revokes account authority.
pub(crate) fn erase_account(c: &Connection, account: &str) -> Result<()> {
    c.execute(
        "DELETE FROM data_point_media WHERE point IN(SELECT id FROM data_points WHERE account=?1)",
        [account],
    )?;
    c.execute("DELETE FROM data_points WHERE account=?1", [account])?;
    cleanup(c, account)?;
    // Live blobs are U1's responsibility after the erase hook. Do not retain
    // tracking rows that could later try to retire an already deleted file.
    c.execute("DELETE FROM data_media_files WHERE account=?1", [account])?;
    Ok(())
}
/// Keyset startup / five-minute sweep, at most 32 accounts per page. Each account
/// gets a separate host transaction; errors roll back before the next account.
pub(crate) fn maintenance_accounts(c: &Connection, after: &str) -> Result<Vec<Authority>> {
    let mut q=c.prepare("SELECT id,generation,epoch,current,revision FROM accounts WHERE id>?1 ORDER BY id LIMIT 32")?;
    Ok(q.query_map([after], |r| {
        Ok(Authority {
            id: r.get(0)?,
            generation: r.get(1)?,
            epoch: r.get(2)?,
            current: r.get(3)?,
            revision: r.get(4)?,
        })
    })?
    .collect::<rusqlite::Result<Vec<_>>>()?)
}
pub(crate) fn maintain_account(c: &Connection, a: &Authority, now: i64) -> Result<()> {
    fence(c, a, false)?;
    // daily() checks the published point before capture touches live files.
    // Capture errors propagate to the per-account host rollback boundary, so
    // local history is never pruned without today's replacement point (L9).
    daily(c, a, now, false)?;
    crate::web::reconcile_files(c, &a.id)
}
/// Defensive orphan cleanup for a deletion whose integration forgot to erase
/// history. Call before generation/blob GC and before accepting requests.
pub(crate) fn sweep_orphans(c: &Connection) -> Result<usize> {
    let mut q=c.prepare("SELECT DISTINCT account FROM data_points WHERE NOT EXISTS(SELECT 1 FROM accounts WHERE accounts.id=data_points.account) UNION SELECT DISTINCT account FROM data_payloads WHERE NOT EXISTS(SELECT 1 FROM accounts WHERE accounts.id=data_payloads.account) UNION SELECT DISTINCT account FROM data_media_files WHERE NOT EXISTS(SELECT 1 FROM accounts WHERE accounts.id=data_media_files.account) LIMIT 32")?;
    let ids = q
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    let count = ids.len();
    for id in ids {
        c.execute_batch("SAVEPOINT orphan_account")?;
        match erase_account(c, &id) {
            Ok(()) => c.execute_batch("RELEASE orphan_account")?,
            Err(e) => {
                c.execute_batch("ROLLBACK TO orphan_account; RELEASE orphan_account")?;
                return Err(e);
            }
        }
    }
    Ok(count)
}
