// SPDX-License-Identifier: MIT
//! Feedback that agents send about the MCP tools (M17), in its own private
//! database. It never enters collections, transfers or safety points. A plain
//! rollback journal keeps the idle database in one file for the operator.
use super::root::DataRoot;
use crate::{Error, Result};
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use std::{fs::{File, OpenOptions}, os::unix::fs::OpenOptionsExt, path::{Path, PathBuf}, time::Duration};

/// Each account keeps its newest entries; older ones are dropped on insert.
const MAX_ACCOUNT_ROWS: i64 = 500;
const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS mcp_feedback(id INTEGER PRIMARY KEY,created INTEGER NOT NULL,account TEXT NOT NULL,client TEXT NOT NULL,category TEXT NOT NULL,tool TEXT,message TEXT NOT NULL) STRICT;
    CREATE INDEX IF NOT EXISTS mcp_feedback_account ON mcp_feedback(account,id);";

pub(crate) struct Entry { pub account: String, pub client: String, pub category: &'static str, pub tool: Option<String>, pub message: String }

pub(crate) fn path(root: &DataRoot) -> PathBuf { root.state().join("mcp-feedback.sqlite") }

fn connect(path: &Path, wait: Duration) -> Result<Connection> {
    match OpenOptions::new().write(true).create_new(true).mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC).open(path) {
        Ok(file) => {
            file.sync_all()?;
            File::open(path.parent().ok_or(Error::new("storage_unavailable"))?)?.sync_all()?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    super::private_collection_file(path)?;
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_NOFOLLOW | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    c.busy_timeout(wait)?;
    c.pragma_update(None, "trusted_schema", false)?;
    c.pragma_update(None, "secure_delete", true)?;
    c.pragma_update(None, "temp_store", 2)?;
    c.pragma_update(None, "synchronous", "FULL").map_err(contended)?;
    Ok(c)
}
/// `check` runs under the write lock. Account deletion and reset commit their
/// metadata before `purge_account` takes that lock, so an entry is either
/// refused here or removed by the purge.
pub(crate) fn insert(path: &Path, entry: &Entry, check: impl FnOnce() -> Result<()>) -> Result<()> {
    let mut c = connect(path, Duration::from_secs(1))?;
    let tx = c.transaction_with_behavior(TransactionBehavior::Immediate).map_err(contended)?;
    check()?;
    tx.execute_batch(SCHEMA)?;
    tx.execute("INSERT INTO mcp_feedback(created,account,client,category,tool,message) VALUES(?1,?2,?3,?4,?5,?6)",
        params![crate::accounts::now(), entry.account, entry.client, entry.category, entry.tool, entry.message])?;
    tx.execute("DELETE FROM mcp_feedback WHERE account=?1 AND id<=(SELECT id FROM mcp_feedback WHERE account=?1 ORDER BY id DESC LIMIT 1 OFFSET ?2)",
        params![entry.account, MAX_ACCOUNT_ROWS])?;
    tx.commit().map_err(contended)?;
    Ok(())
}
/// Someone reading or copying the file holds it up: worth a retry.
fn contended(error: rusqlite::Error) -> Error {
    match error.sqlite_error_code() {
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) => Error::new("busy"),
        _ => error.into(),
    }
}
pub(crate) fn purge_account(path: &Path, account: &str) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        found => { found?; }
    }
    let mut c = connect(path, Duration::from_secs(5))?;
    let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch(SCHEMA)?;
    tx.execute("DELETE FROM mcp_feedback WHERE account=?1", [account])?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn entry(account: &str, message: String) -> Entry {
        Entry { account: account.into(), client: "generated-client".into(), category: "bug", tool: None, message }
    }
    fn messages(path: &Path, account: &str) -> Vec<String> {
        let c = Connection::open(path).unwrap();
        let mut q = c.prepare("SELECT message FROM mcp_feedback WHERE account=?1 ORDER BY id").unwrap();
        q.query_map([account], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
    }
    #[test]
    fn entries_are_private_capped_per_account_and_purged_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mcp-feedback.sqlite");
        purge_account(&path, "a").unwrap();
        assert!(!path.exists());
        insert(&path, &entry("b", "other".into()), || Ok(())).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        {
            let mut c = connect(&path, Duration::ZERO).unwrap();
            let tx = c.transaction().unwrap();
            for i in 0..MAX_ACCOUNT_ROWS {
                tx.execute("INSERT INTO mcp_feedback(created,account,client,category,message) VALUES(1,'a','c','bug',?1)", [i.to_string()]).unwrap();
            }
            tx.commit().unwrap();
        }
        insert(&path, &entry("a", "newest".into()), || Ok(())).unwrap();
        let kept = messages(&path, "a");
        assert_eq!(kept.len() as i64, MAX_ACCOUNT_ROWS);
        assert_eq!((kept[0].as_str(), kept.last().unwrap().as_str()), ("1", "newest"));
        assert_eq!(messages(&path, "b"), ["other"]);
        purge_account(&path, "a").unwrap();
        assert!(messages(&path, "a").is_empty());
        assert_eq!(messages(&path, "b"), ["other"]);
        assert!(!std::fs::read(&path).unwrap().windows(6).any(|w| w == b"newest"));
    }
    #[test]
    fn a_refused_check_stores_nothing_and_an_interrupted_first_open_recovers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mcp-feedback.sqlite");
        assert_eq!(insert(&path, &entry("a", "refused".into()), || Err(Error::new("invalid_token"))).unwrap_err().code, "invalid_token");
        // The file exists without a schema, as after a crash.
        purge_account(&path, "a").unwrap();
        insert(&path, &entry("a", "kept".into()), || Ok(())).unwrap();
        assert_eq!(messages(&path, "a"), ["kept"]);
        let reader = Connection::open(&path).unwrap();
        reader.execute_batch("BEGIN;SELECT count(*) FROM mcp_feedback").unwrap();
        assert_eq!(insert(&path, &entry("a", "blocked".into()), || Ok(())).unwrap_err().code, "busy");
        drop(reader);
        assert_eq!(messages(&path, "a"), ["kept"]);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(insert(&path, &entry("a", "shared".into()), || Ok(())).is_err());
    }
}
