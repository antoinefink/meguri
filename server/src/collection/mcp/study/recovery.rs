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
#[cfg(test)]
mod tests;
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
        // Startup only: serialize the one-time backfill with every receipt writer.
        // DDL, totals and their bootstrap marker commit together, so a crash can
        // leave neither partially installed accounting nor double-counted rows.
        let tx = rusqlite::Transaction::new_unchecked(
            &self.0,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS study_receipts(account TEXT NOT NULL,generation TEXT NOT NULL,id TEXT NOT NULL,request BLOB NOT NULL,created INTEGER NOT NULL,pending INTEGER NOT NULL,body TEXT NOT NULL,PRIMARY KEY(account,generation,id)) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS study_pending ON study_receipts(account,pending);
             CREATE INDEX IF NOT EXISTS study_expiry ON study_receipts(created) WHERE pending=0;
             CREATE INDEX IF NOT EXISTS study_account_id ON study_receipts(account,id);
             CREATE TABLE IF NOT EXISTS review_receipts(account TEXT NOT NULL,id BLOB NOT NULL,content BLOB NOT NULL,created INTEGER NOT NULL,body TEXT NOT NULL,PRIMARY KEY(account,id)) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS review_expiry ON review_receipts(created);
             CREATE TABLE IF NOT EXISTS study_receipt_totals(
                 singleton INTEGER PRIMARY KEY CHECK(singleton=1),
                 count INTEGER NOT NULL CHECK(count>=0),
                 bytes INTEGER NOT NULL CHECK(bytes>=0));
             CREATE TABLE IF NOT EXISTS study_receipt_accounts(
                 account TEXT PRIMARY KEY,
                 count INTEGER NOT NULL CHECK(count>=0),
                 bytes INTEGER NOT NULL CHECK(bytes>=0)) WITHOUT ROWID;
             CREATE TRIGGER IF NOT EXISTS study_receipt_insert AFTER INSERT ON study_receipts BEGIN
                 UPDATE study_receipt_totals SET count=count+1,
                     bytes=bytes+octet_length(NEW.body)+octet_length(NEW.request)+512
                     WHERE singleton=1;
                 INSERT INTO study_receipt_accounts VALUES(
                     NEW.account,1,octet_length(NEW.body)+octet_length(NEW.request)+512)
                     ON CONFLICT(account) DO UPDATE SET count=count+1,bytes=bytes+excluded.bytes;
             END;
             CREATE TRIGGER IF NOT EXISTS study_receipt_delete AFTER DELETE ON study_receipts BEGIN
                 UPDATE study_receipt_totals SET count=count-1,
                     bytes=bytes-octet_length(OLD.body)-octet_length(OLD.request)-512
                     WHERE singleton=1;
                 UPDATE study_receipt_accounts SET count=count-1,
                     bytes=bytes-octet_length(OLD.body)-octet_length(OLD.request)-512
                     WHERE account=OLD.account;
                 DELETE FROM study_receipt_accounts WHERE account=OLD.account AND count=0;
             END;
             CREATE TRIGGER IF NOT EXISTS study_receipt_update AFTER UPDATE OF account,body,request ON study_receipts BEGIN
                 UPDATE study_receipt_totals SET
                     bytes=bytes+octet_length(NEW.body)+octet_length(NEW.request)
                         -octet_length(OLD.body)-octet_length(OLD.request)
                     WHERE singleton=1;
                 UPDATE study_receipt_accounts SET count=count-1,
                     bytes=bytes-octet_length(OLD.body)-octet_length(OLD.request)-512
                     WHERE account=OLD.account;
                 DELETE FROM study_receipt_accounts WHERE account=OLD.account AND count=0;
                 INSERT INTO study_receipt_accounts VALUES(
                     NEW.account,1,octet_length(NEW.body)+octet_length(NEW.request)+512)
                     ON CONFLICT(account) DO UPDATE SET count=count+1,bytes=bytes+excluded.bytes;
             END;",
        )?;
        if !tx
            .prepare("SELECT 1 FROM study_receipt_totals WHERE singleton=1")?
            .exists([])?
        {
            tx.execute_batch(
                "DELETE FROM study_receipt_accounts;
                 INSERT INTO study_receipt_accounts
                     SELECT account,count(*),sum(octet_length(body)+octet_length(request)+512)
                     FROM study_receipts GROUP BY account;
                 INSERT INTO study_receipt_totals
                     SELECT 1,coalesce(sum(count),0),coalesce(sum(bytes),0)
                     FROM study_receipt_accounts;",
            )?;
        }
        tx.commit()?;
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
        let (count, own, bytes, own_bytes): (i64, i64, i64, i64) = tx.query_row(
            "SELECT total.count,coalesce(own.count,0),total.bytes,coalesce(own.bytes,0)
             FROM study_receipt_totals AS total
             LEFT JOIN study_receipt_accounts AS own ON own.account=?1
             WHERE total.singleton=1",
            [account],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        let added = body
            .len()
            .checked_add(request.len())
            .and_then(|n| n.checked_add(512))
            .and_then(|n| i64::try_from(n).ok())
            .ok_or_else(unavailable)?;
        if count >= 100_000
            || own >= 10_000
            || added > 128 * 1024 * 1024 - bytes
            || added > 16 * 1024 * 1024 - own_bytes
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
        if let Some(reviews) = outcome[REVIEWS].as_array() {
            return self.keep_reviews(account, generation, id, reviews);
        }
        self.0.execute("UPDATE study_receipts SET pending=0,body=?4 WHERE account=?1 AND generation=?2 AND id=?3",params![account,generation,id,serde_json::to_string(outcome).map_err(|_|unavailable())?])?;
        Ok(())
    }
    /// M18. The intent of a batch turns into one lasting receipt per review.
    fn keep_reviews(
        &self,
        account: &str,
        generation: &str,
        id: &str,
        reviews: &[Value],
    ) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        for review in reviews {
            let review: SavedReview =
                serde_json::from_value(review.clone()).map_err(|_| unavailable())?;
            tx.execute(
                "INSERT INTO review_receipts VALUES(?1,?2,?3,?4,?5)",
                params![
                    account,
                    review.id.as_slice(),
                    review.content.as_slice(),
                    review.at,
                    review.outcome.to_string()
                ],
            )?;
        }
        tx.execute(
            "DELETE FROM study_receipts WHERE account=?1 AND generation=?2 AND id=?3",
            params![account, generation, id],
        )?;
        tx.commit()?;
        Ok(())
    }
    /// The content digest and first outcome of a recorded review.
    pub fn review(&self, account: &str, id: &[u8; 32]) -> Result<Option<(Vec<u8>, Value)>> {
        let row: Option<(Vec<u8>, String)> = self
            .0
            .query_row(
                "SELECT content,body FROM review_receipts WHERE account=?1 AND id=?2",
                params![account, id.as_slice()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        row.map(|(content, body)| {
            Ok((
                content,
                serde_json::from_str(&body).map_err(|_| unavailable())?,
            ))
        })
        .transpose()
    }
    /// Expire old receipts, keep the IDs without one, and refuse a batch that
    /// could not be remembered. A repeat needs no room.
    pub fn admit_reviews(
        &self,
        account: &str,
        now: i64,
        mut ids: std::collections::BTreeSet<[u8; 32]>,
    ) -> Result<std::collections::BTreeSet<[u8; 32]>> {
        self.0.execute(
            "DELETE FROM review_receipts WHERE created<?1",
            [now - REVIEW_MILLIS],
        )?;
        let mut known = self
            .0
            .prepare("SELECT 1 FROM review_receipts WHERE account=?1 AND id=?2")?;
        for id in ids.clone() {
            if known.exists(params![account, id.as_slice()])? {
                ids.remove(&id);
            }
        }
        let held: i64 = self.0.query_row(
            "SELECT count(*) FROM review_receipts WHERE account=?1",
            [account],
            |r| r.get(0),
        )?;
        if !ids.is_empty() && held + ids.len() as i64 > REVIEW_LIMIT {
            return Err(Error::new("review_capacity"));
        }
        Ok(ids)
    }
}
/// The member that marks an intent as a batch of submitted reviews.
pub(crate) const REVIEWS: &str = "submitted_reviews";
const REVIEW_MILLIS: i64 = 30 * 86_400_000;
const REVIEW_LIMIT: i64 = 100_000;
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct SavedReview {
    pub id: [u8; 32],
    pub content: [u8; 32],
    pub at: i64,
    pub outcome: Value,
}
/// Account deletion only: these receipts outlive a data reset and a restore.
/// Deletion can resume before `startup` has upgraded an older file.
pub(crate) fn purge_reviews(path: &Path, account: &str) -> Result<()> {
    if !path.try_exists()? {
        return Ok(());
    }
    Journal::initialize(path)?
        .0
        .execute("DELETE FROM review_receipts WHERE account=?1", [account])?;
    Ok(())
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
/// Background recovery of an intent whose request already ended. The caller
/// holds the account's publication barrier, so no study write is in flight.
/// Native sync never waits for a restart or another study visit to continue.
pub(crate) fn settle(root: &crate::DataRoot, account: &str, epoch: i64) -> Result<()> {
    let path = root.state().join("study.sqlite");
    if check(&path, account).is_ok() {
        return Ok(());
    }
    let journal = Journal::connect(&path, std::time::Duration::ZERO)?;
    let current = generation(root, account, epoch)?;
    let collection = root.collection_path(account)?;
    let _pin = root.pin_collection(&collection)?;
    let c = crate::collection::schema::open_mcp(&collection, false)?;
    journal.reconcile(&c, account, &current)
}
/// Before a data reset removes the collection and its intents. A batch of
/// submitted reviews that did commit still turns into its lasting receipts.
/// The reset has already ended the old epoch, so use each intent's own name.
pub(crate) fn settle_removed(root: &crate::DataRoot, account: &str) -> Result<()> {
    let path = root.state().join("study.sqlite");
    if check(&path, account).is_ok() {
        return Ok(());
    }
    let journal = Journal::initialize(&path)?;
    let generations = journal
        .0
        .prepare("SELECT DISTINCT generation FROM study_receipts WHERE account=?1 AND pending=1")?
        .query_map([account], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    let c = crate::collection::schema::open_mcp(&root.collection_path(account)?, false)?;
    for generation in generations {
        journal.reconcile(&c, account, &generation)?;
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
        // Failure leaves a durable account fence, which the background sweep
        // tries again. It never keeps the server or other accounts from starting.
        let _ = recover(root, &journal, &metadata, &account, &old);
    }
    Ok(())
}
fn recover(
    root: &crate::DataRoot,
    journal: &Journal,
    metadata: &Connection,
    account: &str,
    old: &str,
) -> Result<()> {
    if crate::accounts::read_account(metadata, account)?.is_none() {
        purge_reviews(&root.state().join("study.sqlite"), account)?;
        return purge(&root.state().join("study.sqlite"), account);
    }
    let epoch = crate::storage::reset::admitted_epoch(metadata, account)?;
    let current = generation(root, account, epoch)?;
    if old != current {
        journal.0.execute(
            "DELETE FROM study_receipts WHERE account=?1 AND generation=?2",
            params![account, old],
        )?;
        return Ok(());
    }
    let c = crate::collection::schema::open_mcp(&root.collection_path(account)?, false)?;
    journal.reconcile(&c, account, &current)
}
