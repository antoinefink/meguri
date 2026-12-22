// SPDX-License-Identifier: MIT
//! File-compatible collections; account identity and publication live elsewhere.
use crate::{Error, Result};
use rusqlite::{Connection, OpenFlags, config::DbConfig, params};
use std::{fs::File, path::Path, time::Duration};

pub const TABLES: &[&str] = &["col", "notes", "cards", "revlog", "graves", "deck_config", "config", "tags", "fields", "templates", "notetypes", "decks"];
pub(crate) fn invalid() -> Error { Error::new("invalid_collection") }

/// Uploaded triggers, views and foreign-key actions stay disabled, including
/// during integrity checking, backup and the owned stamp update. Keep their bytes.
pub fn open(path: &Path, writable: bool) -> Result<Connection> {
    crate::storage::private_collection_file(path)?;
    let flags = OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW
        | if writable { OpenFlags::SQLITE_OPEN_READ_WRITE } else { OpenFlags::SQLITE_OPEN_READ_ONLY };
    configure(Connection::open_with_flags(path, flags)?, writable)
}

/// A freshly staged main-file upload has no auxiliary database files. Immutable
/// read-only access also handles WAL-format main files without creating WAL/SHM
/// or changing their journal mode. Integrity-check temporary tables stay in RAM.
/// This connection must close before the candidate is published or mutated.
pub(crate) fn open_upload(path: &Path) -> Result<Connection> {
    crate::storage::private_collection_file(path)?;
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut name=path.as_os_str().to_os_string();name.push(suffix);
        if Path::new(&name).try_exists()? { return Err(invalid()); }
    }
    let mut uri=url::Url::from_file_path(path).map_err(|_|invalid())?;
    uri.query_pairs_mut().append_pair("immutable","1");
    let c=configure(Connection::open_with_flags(uri.as_str(), OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW | OpenFlags::SQLITE_OPEN_URI)?,false)?;
    c.pragma_update(None,"temp_store",2)?;
    if c.pragma_query_value(None,"temp_store",|r|r.get::<_,i64>(0))?!=2 { return Err(Error::new("storage_unavailable")); }
    Ok(c)
}

/// Page-local request open: no integrity scan, copy, hash, or migration. The
/// publication adapter has already admitted and pinned a verified schema-18 file.
pub(crate) fn open_mcp(path: &Path, writable: bool) -> Result<Connection> {
    use crate::error::McpDiagnosticDetail as Detail;
    crate::storage::private_collection_file(path).map_err(|e| e.mcp_storage_detail(Detail::CollectionStorage))?;
    let flags = OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW
        | if writable { OpenFlags::SQLITE_OPEN_READ_WRITE } else { OpenFlags::SQLITE_OPEN_READ_ONLY };
    let c = Connection::open_with_flags(path, flags).map_err(super::mcp::sql_open_error)?;
    // Request latency must not inherit a large native WAL. Maintenance owns
    // checkpointing outside point operations, including the last-handle close.
    c.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true).map_err(super::mcp::sql_open_error)?;
    let c = configure_timeout_with(c, false, Duration::ZERO, super::mcp::sql_open_storage_error)
        .map_err(|e| e.mcp_storage_detail(Detail::CollectionOpen))?;
    if writable {
        c.pragma_update(None, "wal_autocheckpoint", 0).map_err(super::mcp::sql_open_error)?;
        c.pragma_update(None, "journal_mode", "WAL").map_err(super::mcp::sql_open_error)?;
        c.pragma_update(None, "synchronous", "FULL").map_err(super::mcp::sql_open_error)?;
        let mode: String = c.pragma_query_value(None, "journal_mode", |r|r.get(0)).map_err(super::mcp::sql_open_error)?;
        let sync: i64 = c.pragma_query_value(None, "synchronous", |r|r.get(0)).map_err(super::mcp::sql_open_error)?;
        if mode != "wal" || sync != 2 { return Err(Error::new("storage_unavailable").with_mcp_detail(Detail::CollectionOpen)); }
    }
    Ok(c)
}
fn configure(c: Connection, writable: bool) -> Result<Connection> {
    configure_timeout(c, writable, Duration::from_secs(5))
}
fn configure_timeout(c: Connection, writable: bool, timeout: Duration) -> Result<Connection> {
    configure_timeout_with(c, writable, timeout, Error::from)
}
fn configure_timeout_with(c: Connection, writable: bool, timeout: Duration,
    sql_error: fn(rusqlite::Error) -> Error) -> Result<Connection> {
    // Set this before any SQL can inspect a locked schema. A request connection
    // must never use rusqlite's default five-second wait during configuration.
    c.busy_timeout(timeout).map_err(sql_error)?;
    // Extension loading is absent from the selected rusqlite features; do not
    // enable its API merely to disable it. SQLite connections start disabled.
    c.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_FKEY, false).map_err(sql_error)?;
    if c.pragma_query_value(None,"foreign_keys",|r|r.get::<_,i64>(0)).map_err(sql_error)?!=0 { return Err(Error::new("storage_unavailable")); }
    c.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false).map_err(sql_error)?;
    c.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false).map_err(sql_error)?;
    c.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false).map_err(sql_error)?;
    c.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true).map_err(sql_error)?;
    c.pragma_update(None,"ignore_check_constraints",true).map_err(sql_error)?;
    super::unicase::register(&c)?;
    if writable {
        c.pragma_update(None, "journal_mode", "WAL").map_err(sql_error)?;
        c.pragma_update(None, "synchronous", "FULL").map_err(sql_error)?;
        let mode: String = c.pragma_query_value(None, "journal_mode", |r| r.get(0)).map_err(sql_error)?;
        let sync: i64 = c.pragma_query_value(None, "synchronous", |r| r.get(0)).map_err(sql_error)?;
        if mode != "wal" || sync != 2 { return Err(Error::new("storage_unavailable")); }
    }
    Ok(c)
}

/// The caller exclusively created this empty private file. No stock content is
/// reconstructed. The minimal empty schema is valid independently of clients'
/// UI defaults; current-client acceptance is established by the interop lane.
pub fn create_blank(path: &Path, seconds: i64, millis: i64) -> Result<()> {
    let mut c = open(path, true)?;
    c.pragma_update(None, "max_page_count", 128)?;
    let tx = c.transaction()?;
    tx.execute_batch(include_str!("schema.sql"))?;
    tx.execute("INSERT INTO col VALUES(1,?1,0,?2,18,0,0,0,'','','','','')", params![seconds,millis])?;
    tx.commit()?;
    c.execute_batch("ANALYZE;")?;
    checkpoint(&c)?;
    drop(c);
    File::open(path)?.sync_all()?;
    Ok(())
}

/// Native finish/download may not hide a committed C7 change when the clock
/// repeats a tick or moves backward. Full upload starts a different publication.
pub(crate) fn sync_stamp(c: &Connection, sampled: i64) -> Result<i64> {
    let committed: i64 = c.query_row("SELECT mod FROM col WHERE id=1", [], |r|r.get(0))?;
    Ok(sampled.max(committed))
}

pub fn checkpoint(c: &Connection) -> Result<()> {
    let (busy, _, _): (i64,i64,i64) = c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    if busy != 0 { return Err(Error::new("storage_unavailable")); }
    Ok(())
}

pub use super::validation::validate;

/// Checked scratch bound shared by collection exports, captures and restores.
pub(crate) fn snapshot_reservation_bytes(pages: i64, page_size: i64) -> Option<u64> {
    let pages = u64::try_from(pages).ok().filter(|n| *n > 0)?;
    let page_size = u64::try_from(page_size).ok().filter(|n| *n > 0)?;
    // Checkpoint can retain the full destination WAL beside the main file.
    // Include both page bodies, 24 bytes per WAL frame and its 32-byte header.
    // WAL-index mappings grow in 32 KiB blocks (about 4,096 frames each);
    // 16 bytes per page plus 64 KiB bounds mapping rounding with spare margin.
    let bodies = pages.checked_mul(page_size)?.checked_mul(2)?;
    let frames = pages.checked_mul(24)?;
    let wal_index = pages.checked_mul(16)?.checked_add(64 * 1024)?;
    bodies.checked_add(frames)?.checked_add(wal_index)?.checked_add(32)
}
/// SQLite backup includes committed WAL pages without regenerating records or
/// running VACUUM's schema programs. Destination was exclusively created by us.
pub fn snapshot(source: &Connection, destination: &Path) -> Result<()> {
    crate::storage::private_collection_file(destination)?;
    let flags = OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW | OpenFlags::SQLITE_OPEN_READ_WRITE;
    let target = configure(Connection::open_with_flags(destination, flags)?, false)?;
    // WAL fixes the empty destination's page size; match the source first.
    let page_size: i64 = source.pragma_query_value(None, "page_size", |r| r.get(0))?;
    target.pragma_update(None, "page_size", page_size)?;
    let mut target = configure(target, true)?;
    #[cfg(all(test,feature="test-hooks"))]
    crate::accounts::phase("snapshot_before_backup")?;
    let backup = rusqlite::backup::Backup::new(source, &mut target)?;
    loop {
        use rusqlite::backup::StepResult;
        match backup.step(128)? {
            StepResult::More => {},
            StepResult::Busy | StepResult::Locked => {
                #[cfg(all(test,feature="test-hooks"))]
                crate::accounts::phase("snapshot_backup_retry")?;
                std::thread::sleep(Duration::from_millis(5));
            },
            StepResult::Done => break,
            _ => unreachable!("unknown SQLite backup step result"),
        }
    }
    drop(backup);
    checkpoint(&target)?;
    target.pragma_update(None, "journal_mode", "DELETE")?;
    drop(target);
    File::open(destination)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn private_file(path:&Path) {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(path).unwrap();
    }
    fn snapshot_source(path:&Path) -> Connection {
        private_file(path);
        let c=Connection::open(path).unwrap();
        c.execute_batch("PRAGMA page_size=4096; CREATE TABLE payload(id INTEGER PRIMARY KEY,bytes BLOB NOT NULL);
            WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<1200)
            INSERT INTO payload SELECT i,CAST(printf('%08d',i) || zeroblob(4096) AS BLOB) FROM n;").unwrap();
        assert!(c.pragma_query_value(None,"page_count",|r|r.get::<_,i64>(0)).unwrap()>1000);
        c
    }
    fn payload(c:&Connection) -> Vec<(i64,Vec<u8>)> {
        c.prepare("SELECT id,bytes FROM payload ORDER BY id").unwrap()
            .query_map([],|r|Ok((r.get(0)?,r.get(1)?))).unwrap().map(|r|r.unwrap()).collect()
    }
    #[test]
    fn snapshot_over_a_thousand_pages_preserves_schema_and_committed_wal_rows() {
        let temp=tempfile::tempdir().unwrap();
        let source=snapshot_source(&temp.path().join("source"));
        source.pragma_update(None,"journal_mode","WAL").unwrap();
        source.execute("UPDATE payload SET bytes=?1 WHERE id=1",[b"committed WAL".as_slice()]).unwrap();
        let destination=temp.path().join("snapshot");private_file(&destination);
        snapshot(&source,&destination).unwrap();
        let copy=Connection::open(&destination).unwrap();
        assert_eq!(payload(&copy),payload(&source));
        let schema=|c:&Connection|c.query_row("SELECT sql FROM sqlite_schema WHERE name='payload'",[],|r|r.get::<_,String>(0)).unwrap();
        assert_eq!(schema(&copy),schema(&source));
        assert_eq!(copy.query_row("PRAGMA integrity_check",[],|r|r.get::<_,String>(0)).unwrap(),"ok");
    }
    #[cfg(feature="test-hooks")]
    #[test]
    fn snapshot_retries_a_locked_source_until_the_writer_releases_it() {
        use std::sync::mpsc;
        let temp=tempfile::tempdir().unwrap();
        let path=temp.path().join("source");
        let source=snapshot_source(&path);
        source.busy_timeout(Duration::ZERO).unwrap();
        let expected=payload(&source);
        let (start_tx,start_rx)=mpsc::channel();
        let (locked_tx,locked_rx)=mpsc::channel();
        let (release_tx,release_rx)=mpsc::channel();
        let writer=std::thread::spawn(move || {
            let c=Connection::open(path).unwrap();
            start_rx.recv().unwrap();
            c.execute_batch("BEGIN EXCLUSIVE").unwrap();
            locked_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            c.execute_batch("COMMIT").unwrap();
        });
        let destination=temp.path().join("snapshot");private_file(&destination);
        let mut release=Some(release_tx);
        let result=crate::test_hooks::observe_storage(move |name| {
            if name=="snapshot_before_backup" {
                start_tx.send(()).unwrap();locked_rx.recv().unwrap();
            } else if name=="snapshot_backup_retry" {
                if let Some(tx)=release.take() {tx.send(()).unwrap();}
            }
        },||snapshot(&source,&destination));
        writer.join().unwrap();result.unwrap();
        assert_eq!(payload(&Connection::open(destination).unwrap()),expected);
    }

    #[test]
    fn snapshot_reservation_covers_wal_overhead_and_refuses_overflow() {
        // 10,000 frames need three 32 KiB WAL-index mappings.
        let reserved = snapshot_reservation_bytes(10_000, 4096).unwrap();
        let two_main_files = 2 * 10_000 * 4096_u64;
        assert!(reserved >= two_main_files + 10_000 * 24 + 3 * 32 * 1024 + 32);
        assert!(snapshot_reservation_bytes(1, 4096).unwrap() >= 2 * 4096 + 24 + 32 * 1024 + 32);
        for (pages, page_size) in [(i64::MAX, 65536), (i64::MAX, 1), (1, i64::MAX),
            (0, 4096), (-1, 4096), (1, 0), (1, -1)] {
            assert_eq!(snapshot_reservation_bytes(pages, page_size), None);
        }
    }
    #[test]
    fn collection_stamp_preserves_foreign_key_rows_and_disables_actions_on_every_open() {
        use std::os::unix::fs::OpenOptionsExt;
        let temp=tempfile::tempdir().unwrap();let path=temp.path().join("owned.anki2");
        std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();
        create_blank(&path,123,456).unwrap();
        let raw=Connection::open(&path).unwrap();
        raw.execute_batch("CREATE UNIQUE INDEX owned_stamp ON col(mod);
            CREATE TABLE owned_child(stamp INTEGER REFERENCES col(mod) ON UPDATE CASCADE);
            INSERT INTO owned_child VALUES(0);").unwrap();
        drop(raw);
        let c=open(&path,true).unwrap();validate(&c).unwrap();
        c.execute("UPDATE col SET mod=789,usn=usn+1 WHERE id=1",[]).unwrap();
        assert_eq!(c.query_row("SELECT stamp FROM owned_child",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        assert_eq!(c.pragma_query_value(None,"foreign_keys",|r|r.get::<_,i64>(0)).unwrap(),0);
        checkpoint(&c).unwrap();drop(c);
        let c=open(&path,false).unwrap();validate(&c).unwrap();
        assert_eq!(c.pragma_query_value(None,"foreign_keys",|r|r.get::<_,i64>(0)).unwrap(),0);
        assert_eq!(c.query_row("SELECT stamp FROM owned_child",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    }
}
