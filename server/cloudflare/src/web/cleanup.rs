// SPDX-License-Identifier: MIT
//! Transactional deletion intents. Physical retirement happens AFTER commit,
//! through the host's idempotent, snapshot-safe file retirement operation.
use super::*;

fn generated(name: &str) -> bool {
    name != "metadata" && files::valid_name(name)
}
fn opaque(id: &str) -> Result<()> {
    credential::bearer(id)
        .map(|_| ())
        .map_err(|_| Error::new("storage_unavailable"))
}
fn referenced_by_other(db: &Connection, account: &str, file: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM accounts WHERE current=?1 AND id<>?2 UNION ALL SELECT 1 FROM stages WHERE id=?1 AND (account IS NULL OR account<>?2) UNION ALL SELECT 1 FROM media_blobs WHERE blob=?1 AND account<>?2 UNION ALL SELECT 1 FROM media_names WHERE blob=?1 AND account<>?2 UNION ALL SELECT 1 FROM web_files WHERE file=?1 AND account<>?2)",
        params![file,account], |r|r.get(0))?)
}

/// Required at each U1/U2b/U2c publication, in the same tx, before a historical
/// collection/stage/blob loses its last metadata reference. Ownership never
/// changes. No caller-supplied path or logical media name is a physical file.
pub(crate) fn register_file(db: &Connection, account: &str, file: &str) -> Result<()> {
    opaque(account)?;
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?1)",
        [account],
        |r| r.get(0),
    )?;
    if !exists {
        return Err(Error::new("storage_unavailable"));
    }
    if !generated(file) || referenced_by_other(db, account, file)? {
        return Err(Error::new("storage_unavailable"));
    }
    let pending:bool = db.query_row("SELECT EXISTS(SELECT 1 FROM web_retirements WHERE file=?1 UNION ALL SELECT 1 FROM web_deletions WHERE account=?2)", params![file,account], |r|r.get(0))?;
    if pending {
        return Err(Error::new("storage_unavailable"));
    }
    db.execute(
        "INSERT INTO web_files VALUES(?1,?2) ON CONFLICT(file) DO NOTHING",
        params![file, account],
    )?;
    Ok(())
}

/// Reconcile historical ownership only after the host confirms physical
/// reclamation. Exclude every live/recovery reference and deletion intent;
/// an expired or unreadable file can still own blocks and must stay tracked.
pub(crate) fn reconcile_files(db: &Connection, account: &str) -> Result<()> {
    reconcile_files_with(db, account, files::File::reclaimed)
}
pub(super) fn reconcile_files_with(
    db: &Connection,
    account: &str,
    mut reclaimed: impl FnMut(&str) -> Result<bool>,
) -> Result<()> {
    let mut q=db.prepare("SELECT file FROM web_files f WHERE account=?1 AND NOT EXISTS(SELECT 1 FROM accounts WHERE current=f.file UNION ALL SELECT 1 FROM stages WHERE id=f.file UNION ALL SELECT 1 FROM media_blobs WHERE blob=f.file UNION ALL SELECT 1 FROM media_names WHERE blob=f.file UNION ALL SELECT 1 FROM data_payloads WHERE file=f.file UNION ALL SELECT 1 FROM data_points WHERE file=f.file UNION ALL SELECT 1 FROM data_media_files WHERE blob=f.file UNION ALL SELECT 1 FROM data_point_media WHERE blob=f.file UNION ALL SELECT 1 FROM web_retirements WHERE file=f.file UNION ALL SELECT 1 FROM web_deletions WHERE account=f.account)")?;
    let names = q
        .query_map([account], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    for name in names {
        if !generated(&name) || referenced_by_other(db, account, &name)? {
            return Err(Error::new("storage_unavailable"));
        }
        // A failed probe is never evidence of absence; retain ownership.
        if reclaimed(&name).unwrap_or(false) {
            db.execute(
                "DELETE FROM web_files WHERE account=?1 AND file=?2",
                params![account, name],
            )?;
        }
    }
    Ok(())
}

fn account_files(db: &Connection, id: &str) -> Result<Vec<String>> {
    let mut q = db.prepare("SELECT file FROM web_files WHERE account=?1 UNION SELECT current FROM accounts WHERE id=?1 AND current<>'' UNION SELECT id FROM stages WHERE account=?1 UNION SELECT blob FROM media_blobs WHERE account=?1 UNION SELECT blob FROM media_names WHERE account=?1 AND blob IS NOT NULL")?;
    let files = q
        .query_map([id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for file in &files {
        if !generated(file) || referenced_by_other(db, id, file)? {
            return Err(Error::new("storage_unavailable"));
        }
    }
    Ok(files)
}

pub(super) fn delete(db: &Connection, actor: &BrowserAuthority, id: &str, now: i64) -> Result<()> {
    administrator(db, actor, now)?;
    let admin: Option<bool> = db
        .query_row(
            "SELECT administrator FROM accounts WHERE id=?1",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(admin) = admin else {
        let pending: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM web_deletions WHERE account=?1)",
            [id],
            |r| r.get(0),
        )?;
        return if pending {
            Ok(())
        } else {
            Err(Error::new("route_not_found"))
        };
    };
    if admin {
        return Err(Error::new("permission_denied"));
    }
    // New intent admission validates the entire committed journal once.
    // Exact-ID retries above only drain that already admitted intent.
    pending_retirements(db)?;
    opaque(id)?;
    // A member must never issue an administrator capability. Do not silently
    // turn inconsistent metadata into a broader cascade.
    let issued: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM web_capabilities WHERE issuer=?1)",
        [id],
        |r| r.get(0),
    )?;
    if issued {
        return Err(Error::new("storage_unavailable"));
    }
    crate::data::erase_account(db, id)?;
    crate::oauth::revoke_account(db, id)?;
    crate::oauth::erase_account(db, id)?;
    reconcile_files(db, id)?;
    let files = account_files(db, id)?;
    db.execute("INSERT INTO web_deletions VALUES(?1)", [id])?;
    for file in files {
        db.execute(
            "INSERT INTO web_files VALUES(?1,?2) ON CONFLICT(file) DO NOTHING",
            params![file, id],
        )?;
        db.execute(
            "INSERT INTO web_retirements VALUES(?1,?2) ON CONFLICT(file) DO NOTHING",
            params![file, id],
        )?;
    }
    revoke(db, id)?;
    db.execute("DELETE FROM web_capabilities WHERE target=?1", [id])?;
    passkeys::clear(db, id)?;
    db.execute(
        "DELETE FROM web_session_proofs WHERE session IN (SELECT digest FROM web_sessions WHERE account=?1)",
        [id],
    )?;
    db.execute("DELETE FROM web_sessions WHERE account=?1", [id])?;
    db.execute("DELETE FROM media_names WHERE account=?1", [id])?;
    db.execute("DELETE FROM media_blobs WHERE account=?1", [id])?;
    db.execute("DELETE FROM stages WHERE account=?1", [id])?;
    if db.execute("DELETE FROM accounts WHERE id=?1 AND administrator=0", [id])? != 1 {
        return Err(Error::new("storage_unavailable"));
    }
    Ok(())
}

/// Validate all journal rows before retiring ANY file. Invoke at startup too,
/// even while closed (validation only; closed admission returns an empty list).
/// Returned tuples are (opaque account, generated physical file).
pub(crate) fn pending_retirements(db: &Connection) -> Result<Vec<(String, String)>> {
    let mut q = db.prepare("SELECT account,file FROM web_retirements ORDER BY account,file")?;
    let rows = q
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (account, file) in &rows {
        validate_retirement(db, account, file)?;
    }
    let mut q = db.prepare("SELECT account FROM web_deletions")?;
    let ids = q
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        opaque(&id)?;
        let invalid:bool = db.query_row("SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?1 UNION ALL SELECT 1 FROM stages WHERE account=?1 UNION ALL SELECT 1 FROM media_blobs WHERE account=?1 UNION ALL SELECT 1 FROM media_names WHERE account=?1 UNION ALL SELECT 1 FROM web_files f WHERE account=?1 AND NOT EXISTS(SELECT 1 FROM web_retirements r WHERE r.file=f.file AND r.account=f.account))", [&id], |r|r.get(0))?;
        if invalid {
            return Err(Error::new("storage_unavailable"));
        }
    }
    let closed: bool = db.query_row("SELECT closed FROM installation WHERE id=1", [], |r| {
        r.get(0)
    })?;
    if closed {
        return Ok(Vec::new());
    }
    Ok(rows)
}

fn validate_retirement(db: &Connection, account: &str, file: &str) -> Result<()> {
    opaque(account)?;
    if !generated(file) || referenced_by_other(db, account, file)? {
        return Err(Error::new("storage_unavailable"));
    }
    let valid:bool=db.query_row(
        "SELECT EXISTS(SELECT 1 FROM web_retirements r JOIN web_deletions d ON d.account=r.account JOIN web_files f ON f.file=r.file AND f.account=r.account WHERE r.account=?1 AND r.file=?2) AND NOT EXISTS(SELECT 1 FROM accounts WHERE id=?1) AND NOT EXISTS(SELECT 1 FROM accounts WHERE current=?2 UNION ALL SELECT 1 FROM stages WHERE id=?2 UNION ALL SELECT 1 FROM media_blobs WHERE blob=?2 UNION ALL SELECT 1 FROM media_names WHERE blob=?2)",
        params![account,file],|r|r.get(0))?;
    if valid {
        Ok(())
    } else {
        Err(Error::new("storage_unavailable"))
    }
}

/// Startup configuration and deletion admission validate the entire journal
/// once through pending_retirements(). Under the same host publication gate,
/// subsequent drain commands validate only their bounded batch before I/O.
pub(crate) fn retirement_batch(db: &Connection) -> Result<Vec<(String, String)>> {
    authority::serving(db)?;
    let mut q = db.prepare("SELECT account,file FROM web_retirements ORDER BY file LIMIT 32")?;
    let rows = q
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (account, file) in &rows {
        validate_retirement(db, account, file)?;
    }
    Ok(rows)
}

/// Call only after a committed intent and successful idempotent host retirement
/// (or confirmed already absent), while holding global publication exclusion.
pub(crate) fn acknowledge_retirement(db: &Connection, account: &str, file: &str) -> Result<()> {
    authority::serving(db)?;
    validate_retirement(db, account, file)?;
    db.execute(
        "DELETE FROM web_retirements WHERE account=?1 AND file=?2",
        params![account, file],
    )?;
    db.execute(
        "DELETE FROM web_files WHERE account=?1 AND file=?2",
        params![account, file],
    )?;
    Ok(())
}

/// Finish only fully drained intents, without rescanning the remaining journal.
/// Each acknowledged row was independently checked while publication was held.
pub(crate) fn finish_deletions(db: &Connection) -> Result<()> {
    authority::serving(db)?;
    db.execute("DELETE FROM web_deletions WHERE NOT EXISTS(SELECT 1 FROM web_retirements r WHERE r.account=web_deletions.account) AND NOT EXISTS(SELECT 1 FROM web_files f WHERE f.account=web_deletions.account)", [])?;
    Ok(())
}

pub(crate) fn deletions_pending(db: &Connection) -> Result<bool> {
    Ok(
        db.query_row("SELECT EXISTS(SELECT 1 FROM web_deletions)", [], |r| {
            r.get(0)
        })?,
    )
}

/// Check the exact requested opaque ID before acknowledging deletion success.
pub(crate) fn deletion_pending(db: &Connection, account: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM web_deletions WHERE account=?1)",
        [account],
        |r| r.get(0),
    )?)
}
