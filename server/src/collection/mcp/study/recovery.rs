// SPDX-License-Identifier: MIT
//! External write-ahead receipts. Intent is FULL-synchronous before collection
//! COMMIT; uncertain outcomes fence every other writer until exact reconciliation.
use super::*;
use rusqlite::{OpenFlags, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};
#[derive(Serialize, Deserialize)]
struct Intent {
    changes: Vec<history::Change>,
    outcome: Value,
}
pub(crate) struct Journal(Connection);
fn unavailable() -> Error {
    Error::new("storage_unavailable")
}
impl Journal {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let created = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(path)
        {
            Ok(f) => {
                f.sync_all()?;
                File::open(path.parent().ok_or_else(unavailable)?)?.sync_all()?;
                true
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(e) => return Err(e.into()),
        };
        let journal = Self::connect(path, std::time::Duration::from_millis(100))?;
        if created {
            journal.ensure_schema()?;
        }
        Ok(journal)
    }
    fn connect(path: &Path, wait: std::time::Duration) -> Result<Self> {
        crate::storage::private_collection_file(path)?;
        let c = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_NOFOLLOW
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        c.busy_timeout(wait)?;
        c.pragma_update(None, "trusted_schema", false)?;
        c.pragma_update(None, "secure_delete", true)?;
        c.pragma_update(None, "temp_store", 2)?;
        c.pragma_update(None, "journal_mode", "WAL")?;
        c.pragma_update(None, "synchronous", "FULL")?;
        c.pragma_update(None, "wal_autocheckpoint", 0)?;
        c.set_db_config(
            rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE,
            true,
        )?;
        if c.pragma_query_value::<String, _>(None, "journal_mode", |r| r.get(0))? != "wal"
            || c.pragma_query_value::<i64, _>(None, "synchronous", |r| r.get(0))? != 2
        {
            return Err(unavailable());
        }
        Ok(Self(c))
    }
    fn initialize(path: &Path) -> Result<Self> {
        let journal = Self::open(path)?;
        // Also finish a first-start crash between private file creation and DDL.
        journal.ensure_schema()?;
        Ok(journal)
    }
    fn ensure_schema(&self) -> Result<()> {
        self.0.execute_batch("CREATE TABLE IF NOT EXISTS study_receipts(account TEXT NOT NULL,generation TEXT NOT NULL,id TEXT NOT NULL,request BLOB NOT NULL,created INTEGER NOT NULL,pending INTEGER NOT NULL,body TEXT NOT NULL,PRIMARY KEY(account,generation,id)) WITHOUT ROWID; CREATE INDEX IF NOT EXISTS study_pending ON study_receipts(account,pending); CREATE INDEX IF NOT EXISTS study_expiry ON study_receipts(created) WHERE pending=0;")?;
        Ok(())
    }
    pub fn reconcile(&self, c: &Connection, account: &str, generation: &str) -> Result<()> {
        let mut q=self.0.prepare("SELECT id,body FROM study_receipts WHERE account=?1 AND generation=?2 AND pending=1 LIMIT 2")?;
        let rows = q
            .query_map(params![account, generation], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if rows.len() > 1 {
            return Err(unavailable());
        }
        for (id, body) in rows {
            if body.len() > 8 * 1024 * 1024 {
                return Err(unavailable());
            }
            let intent: Intent = serde_json::from_str(&body).map_err(|_| unavailable())?;
            if super::super::management::images::check(c, &intent.changes, true).is_ok() {
                self.complete(account, generation, &id, &intent.outcome)?;
            } else if super::super::management::images::check(c, &intent.changes, false).is_ok() {
                self.0.execute("DELETE FROM study_receipts WHERE account=?1 AND generation=?2 AND id=?3 AND pending=1",params![account,generation,id])?;
            } else {
                return Err(unavailable());
            }
        }
        Ok(())
    }
    pub fn replay(
        &self,
        account: &str,
        generation: &str,
        id: &str,
        request: &[u8],
    ) -> Result<Option<Value>> {
        let row:Option<(Vec<u8>,bool,String)>=self.0.query_row("SELECT request,pending,body FROM study_receipts WHERE account=?1 AND generation=?2 AND id=?3",params![account,generation,id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
        let Some((stored, pending, body)) = row else {
            if self
                .0
                .prepare("SELECT 1 FROM study_receipts WHERE account=?1 AND id=?2 LIMIT 1")?
                .exists(params![account, id])?
            {
                return Err(Error::new("generation_changed"));
            }
            return Ok(None);
        };
        if !crate::crypto::same_digest(&stored, request) {
            return Err(Error::new("invalid_request"));
        }
        if pending {
            return Err(unavailable());
        }
        Ok(Some(
            serde_json::from_str(&body).map_err(|_| unavailable())?,
        ))
    }
    pub fn prepare(
        &self,
        account: &str,
        generation: &str,
        id: &str,
        request: &[u8],
        now: i64,
        changes: Vec<history::Change>,
        outcome: Value,
    ) -> Result<()> {
        let body =
            serde_json::to_string(&Intent { changes, outcome }).map_err(|_| unavailable())?;
        let tx = self.0.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM study_receipts WHERE pending=0 AND created<?1",
            [now - 86_400_000],
        )?;
        let (count,own,bytes,own_bytes):(i64,i64,i64,i64)=tx.query_row("SELECT count(*),coalesce(sum(account=?1),0),coalesce(sum(octet_length(body)+octet_length(request)+512),0),coalesce(sum(CASE WHEN account=?1 THEN octet_length(body)+octet_length(request)+512 ELSE 0 END),0) FROM study_receipts",[account],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
        let added = body.len() as i64 + 1024;
        if count >= 100_000
            || own >= 10_000
            || bytes + added > 128 * 1024 * 1024
            || own_bytes + added > 16 * 1024 * 1024
        {
            return Err(unavailable());
        }
        tx.execute(
            "INSERT INTO study_receipts VALUES(?1,?2,?3,?4,?5,1,?6)",
            params![account, generation, id, request, now, body],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn complete(
        &self,
        account: &str,
        generation: &str,
        id: &str,
        outcome: &Value,
    ) -> Result<()> {
        self.0.execute("UPDATE study_receipts SET pending=0,body=?4 WHERE account=?1 AND generation=?2 AND id=?3",params![account,generation,id,serde_json::to_string(outcome).map_err(|_|unavailable())?])?;
        Ok(())
    }
}
/// One fail-fast checkpoint per background sweep, outside publication and all
/// request paths. Contending readers/writers defer truncation to a later sweep.
/// No receipt is expired or reconciled here: unresolved intents remain durable.
pub(crate) fn maintain(path: &Path) -> Result<()> {
    if !path.try_exists()? {
        return Ok(());
    }
    let journal = Journal::connect(path, std::time::Duration::ZERO)?;
    let (busy, _, _): (i64, i64, i64) =
        journal
            .0
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
    if busy != 0 {
        return Err(unavailable());
    }
    Ok(())
}
/// Shared by the existing MCP/native/Browse writer fence. Missing is an upgrade.
pub(crate) fn check(path: &Path, account: &str) -> Result<()> {
    if !path.try_exists()? {
        return Ok(());
    }
    crate::storage::private_collection_file(path)?;
    let c = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NOFOLLOW
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    c.busy_timeout(std::time::Duration::from_millis(100))?;
    if c.prepare("SELECT 1 FROM study_receipts WHERE account=?1 AND pending=1 LIMIT 1")?
        .exists([account])?
    {
        return Err(unavailable());
    }
    Ok(())
}
pub(crate) fn purge(path: &Path, account: &str) -> Result<()> {
    if !path.try_exists()? {
        return Ok(());
    }
    let journal = Journal::open(path)?;
    journal
        .0
        .execute("DELETE FROM study_receipts WHERE account=?1", [account])?;
    journal.0.execute_batch("VACUUM")?;
    let (busy, _, _): (i64, i64, i64) =
        journal
            .0
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
    if busy != 0 {
        return Err(unavailable());
    }
    Ok(())
}
pub(crate) fn generation(root: &crate::DataRoot, account: &str, epoch: i64) -> Result<String> {
    let path = root.collection_path(account)?;
    let dir = path
        .parent()
        .and_then(Path::file_name)
        .and_then(|n| n.to_str())
        .ok_or_else(unavailable)?;
    Ok(format!("{epoch}:{dir}"))
}
pub(crate) fn startup(root: &crate::DataRoot) -> Result<()> {
    let journal = Journal::initialize(&root.state().join("study.sqlite"))?;
    let metadata = crate::storage::inspect(root.database())?;
    let mut q = journal
        .0
        .prepare("SELECT DISTINCT account,generation FROM study_receipts WHERE pending=1")?;
    let records = q
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    for (account, old) in records {
        if crate::crypto::bearer(&account).is_err() {
            continue;
        }
        let Some(_) = crate::accounts::read_account(&metadata, &account)? else {
            purge(&root.state().join("study.sqlite"), &account)?;
            continue;
        };
        let epoch = crate::storage::reset::admitted_epoch(&metadata, &account)?;
        let current = generation(root, &account, epoch)?;
        if old != current {
            journal.0.execute(
                "DELETE FROM study_receipts WHERE account=?1 AND generation=?2",
                params![account, old],
            )?;
        } else {
            let c = crate::collection::schema::open_mcp(&root.collection_path(&account)?, false)?;
            // Failure leaves a durable account fence. Other accounts may start.
            let _ = journal.reconcile(&c, &account, &current);
        }
    }
    Ok(())
}
