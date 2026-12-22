use super::{Result, case_fold::case_key};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::path::Path;

pub(super) const COLUMNS: &str =
    "name,sha1,size,mtime_secs,mtime_nanos,live,dirty,change_counter,pending_download,sync_state";
/// File presence (`MediaEntry::live`) is independent of this protocol state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i64)]
pub enum MediaSyncState {
    None = 0,
    Live = 1,
    Deleted = 2,
    Awaiting = 3,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaEntry {
    pub name: String,
    pub sha1: Option<String>,
    pub size: u64,
    pub mtime_secs: i64,
    pub mtime_nanos: u32,
    pub live: bool,
    pub dirty: bool,
    pub change_counter: u64,
    pub pending_download: bool,
    pub sync_state: MediaSyncState,
}
impl MediaEntry {
    pub fn syncable(&self) -> bool {
        self.live && (1..=104_857_600).contains(&self.size)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingChange {
    pub name: String,
    pub sha1: Option<String>,
    pub change_counter: u64,
}
pub(super) fn open(path: &Path, random: &dyn meguri_model::rng::RandomSource) -> Result<Connection> {
    open_initial_owned(path, None, random)
}
pub(super) fn open_initial_owned(
    path: &Path,
    empty_native: Option<(u64, u64)>,
    random: &dyn meguri_model::rng::RandomSource,
) -> Result<Connection> {
    open_initial_owned_with_boundary(path, empty_native, random, &mut || Ok(()))
}
pub(super) fn open_initial_owned_with_boundary(
    path: &Path,
    empty_native: Option<(u64, u64)>,
    random: &dyn meguri_model::rng::RandomSource,
    before_effect: &mut dyn FnMut() -> Result<()>,
) -> Result<Connection> {
    use std::os::unix::fs::MetadataExt;
    let owned_empty = if let Some(expected) = empty_native {
        let m = std::fs::symlink_metadata(path)?;
        if !m.is_file() || m.nlink() != 1 || m.len() != 0 || (m.dev(), m.ino()) != expected {
            return Err(super::MediaError::InvalidName);
        }
        true
    } else {
        false
    };
    const APPLICATION_ID: i64 = 0x4d47524d;
    const VERSION: i64 = 3;
    let mut old_version = 0;
    let exists = path.try_exists()?;
    if !owned_empty && exists {
        // Probe a copy when SQLite might need sidecar recovery. Even a refused
        // foreign WAL database must not acquire new sidecars in its directory.
        let temporary = tempfile::tempdir()?;
        let probe_path = temporary.path().join("probe.db");
        std::fs::copy(path, &probe_path)?;
        for suffix in ["-wal", "-journal"] {
            let source = super::folder::sidecar(path, suffix);
            if source.try_exists()? {
                std::fs::copy(source, super::folder::sidecar(&probe_path, suffix))?;
            }
        }
        let probe = Connection::open(&probe_path)?;
        let application_id: i64 = probe.pragma_query_value(None, "application_id", |row| row.get(0))?;
        old_version = probe.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if application_id != APPLICATION_ID || !(1..=VERSION).contains(&old_version) {
            return Err(super::MediaError::Database(
                "unsupported media journal format or version".into(),
            ));
        }
        meguri_model::faultpoint!("media.journal.after_probe")?;
    }
    // Creation is the first effect for a missing journal. For an existing one,
    // connection setup grants no authority to mutate it after the private probe.
    if !exists {
        before_effect()?;
    }
    let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)?;
    db.set_prepared_statement_cache_capacity(32);
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    #[cfg(target_vendor = "apple")]
    db.execute_batch("PRAGMA fullfsync=ON; PRAGMA checkpoint_fullfsync=ON;")?;
    // WAL setup may recover/write the original journal; admission belongs here,
    // after the private probe and read-only connection configuration.
    before_effect()?;
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;")?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if old_version == 0 {
        tx.execute_batch(
            "CREATE TABLE meta(key TEXT PRIMARY KEY,value TEXT NOT NULL);
            INSERT INTO meta VALUES('counter','0'),('last_usn','0');
            CREATE TABLE media(
                name TEXT PRIMARY KEY,case_key TEXT NOT NULL,sha1 TEXT,size INTEGER NOT NULL,
                mtime_secs INTEGER NOT NULL,mtime_nanos INTEGER NOT NULL,live INTEGER NOT NULL,
                dirty INTEGER NOT NULL,change_counter INTEGER NOT NULL,pending_download INTEGER NOT NULL DEFAULT 0,
                sync_state INTEGER NOT NULL DEFAULT 0 CHECK(sync_state BETWEEN 0 AND 3));
            CREATE INDEX media_case ON media(case_key) WHERE live=1;
            CREATE TABLE staged_ops(id INTEGER PRIMARY KEY AUTOINCREMENT,refs TEXT NOT NULL DEFAULT '[]');
            CREATE TABLE staged_files(op_id INTEGER NOT NULL,idx INTEGER NOT NULL,name TEXT NOT NULL,
                sha1 TEXT NOT NULL,size INTEGER NOT NULL,path TEXT NOT NULL,replace_existing INTEGER NOT NULL DEFAULT 0,PRIMARY KEY(op_id,idx));
            CREATE INDEX staged_name ON staged_files(name);
            CREATE TABLE trash_entries(id INTEGER PRIMARY KEY AUTOINCREMENT,name TEXT NOT NULL,
                sha1 TEXT NOT NULL,size INTEGER NOT NULL,trashed_ms INTEGER NOT NULL,path TEXT UNIQUE);",
        )?;
    } else if old_version == 1 {
        tx.execute_batch(
            "ALTER TABLE media ADD COLUMN sync_state INTEGER NOT NULL DEFAULT 0 CHECK(sync_state BETWEEN 0 AND 3);
            UPDATE media SET sync_state=CASE
                WHEN pending_download=1 AND live=0 AND dirty=0 THEN 3
                WHEN live=1 AND size BETWEEN 1 AND 104857600 THEN 1
                WHEN live=0 OR dirty=1 THEN 2 ELSE 0 END;
            DROP INDEX media_dirty;
            DROP INDEX media_download;",
        )?;
    }
    tx.execute_batch(
        "CREATE INDEX IF NOT EXISTS media_dirty ON media(change_counter,name) WHERE dirty=1;
        CREATE INDEX IF NOT EXISTS media_download ON media(case_key,name) WHERE sync_state=3;
        CREATE INDEX IF NOT EXISTS media_held_case ON media(case_key) WHERE dirty=1 OR pending_download=1 OR sync_state IN (2,3) OR live=0;
        CREATE TABLE IF NOT EXISTS media_downloads(name TEXT PRIMARY KEY,sha1 TEXT,usn INTEGER);
        CREATE INDEX IF NOT EXISTS media_download_usn ON media_downloads(usn);
        INSERT OR IGNORE INTO meta VALUES('baseline_epoch','0');",
    )?;
    if old_version == 1 {
        // v1 had no server USN per download. Keep that unknown, pinning the
        // cursor until the caller resets/binds or re-lists this intent.
        tx.execute_batch("INSERT INTO media_downloads SELECT name,CASE WHEN live=0 THEN sha1 ELSE NULL END,NULL FROM media WHERE pending_download=1;")?;
    }
    if old_version == 1 {
        meguri_model::faultpoint!("media.sync.migration.before_commit")?;
    }
    if old_version < 3 {
        super::feed::migrate(&tx, random)?;
    }
    tx.pragma_update(None, "application_id", APPLICATION_ID)?;
    tx.pragma_update(None, "user_version", VERSION)?;
    tx.commit()?;
    Ok(db)
}
pub(super) fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<MediaEntry> {
    Ok(MediaEntry {
        name: row.get(0)?,
        sha1: row.get(1)?,
        size: unsigned(row, 2)?,
        mtime_secs: row.get(3)?,
        mtime_nanos: row.get(4)?,
        live: row.get(5)?,
        dirty: row.get(6)?,
        change_counter: unsigned(row, 7)?,
        pending_download: row.get(8)?,
        sync_state: match row.get::<_, i64>(9)? {
            0 => MediaSyncState::None,
            1 => MediaSyncState::Live,
            2 => MediaSyncState::Deleted,
            3 => MediaSyncState::Awaiting,
            value => return Err(rusqlite::Error::IntegralValueOutOfRange(9, value)),
        },
    })
}
pub(super) fn counter(db: &Connection) -> Result<u64> {
    db.prepare_cached("SELECT value FROM meta WHERE key='counter'")?.query_row([], |r| {
        r.get::<_, String>(0)
    })?
    .parse()
    .map_err(|_| super::MediaError::Database("invalid media change counter".into()))
}
pub(super) fn entry(db: &Connection, name: &str) -> Result<Option<MediaEntry>> {
    const SQL: &str = "SELECT name,sha1,size,mtime_secs,mtime_nanos,live,dirty,change_counter,pending_download,sync_state FROM media WHERE name=?1";
    Ok(db
        .prepare_cached(SQL)?
        .query_row([name], row)
        .optional()?)
}
pub(super) fn variants(db: &Connection, name: &str) -> Result<Vec<MediaEntry>> {
    Ok(db
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM media WHERE live=1 AND case_key=?1 ORDER BY name"
        ))?
        .query_map([case_key(name)], row)?
        .collect::<std::result::Result<Vec<_>, _>>()?)
}
pub(super) fn entries(db: &Connection) -> Result<Vec<MediaEntry>> {
    Ok(db
        .prepare(&format!("SELECT {COLUMNS} FROM media ORDER BY name"))?
        .query_map([], row)?
        .collect::<std::result::Result<Vec<_>, _>>()?)
}
pub(super) fn exclusion_candidates(db: &Connection, max_size: u64) -> Result<Vec<(String, u64)>> {
    Ok(db
        .prepare_cached("SELECT name,size FROM media WHERE live=1 AND (size=0 OR size>?1)")?
        .query_map([sqlite_integer(max_size)?], |row| Ok((row.get(0)?, unsigned(row, 1)?)))?
        .collect::<std::result::Result<Vec<_>, _>>()?)
}
/// Spelling and case key are journal bytes, not reconstructed by clients.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackedMediaName {
    pub name: String,
    pub case_key: String,
}
pub(super) fn tracked_names(db: &Connection) -> Result<Vec<TrackedMediaName>> {
    Ok(db
        .prepare("SELECT name,case_key FROM media WHERE live=1 AND sync_state!=3 ORDER BY name")?
        .query_map([], |row| {
            Ok(TrackedMediaName {
                name: row.get(0)?,
                case_key: row.get(1)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?)
}
pub(super) fn save(db: &Connection, value: &MediaEntry) -> Result<()> {
    save_observed(db, value, false)
}
/// A file was actually observed/published, rather than protocol bookkeeping
/// merely retaining its previous facts. Clear any interrupted trash intent.
pub(super) fn save_file(db: &Connection, value: &MediaEntry) -> Result<()> {
    save_observed(db, value, true)
}
fn save_observed(db: &Connection, value: &MediaEntry, file_observed: bool) -> Result<()> {
    if meguri_text::normalize::nfc(&value.name) != value.name
        || value.dirty && !matches!(value.sync_state, MediaSyncState::Live | MediaSyncState::Deleted)
        || value.sync_state == MediaSyncState::Live && !value.syncable()
        || value.sync_state == MediaSyncState::Deleted && value.syncable()
        || value.sync_state == MediaSyncState::Awaiting && value.live
        || value.sync_state == MediaSyncState::None && !value.live
    {
        return Err(super::MediaError::Database("invalid media entry state".into()));
    }
    // T8 assigns the next global stamp when saving a row. This savepoint
    // also undoes that allocation if SQL fails; an outer transaction may
    // still discard the completed save.
    db.prepare_cached("SAVEPOINT media_entry_write")?.execute([])?;
    let outcome = (|| {
        let counter = next_counter(db)?;
        db.prepare_cached(
            "INSERT INTO media(name,case_key,sha1,size,mtime_secs,mtime_nanos,live,dirty,change_counter,pending_download,sync_state,absence_cause)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,
                CASE WHEN ?7 THEN 'missing' ELSE COALESCE((SELECT absence_cause FROM media_feed_removals
                    WHERE name=?1 ORDER BY change_counter DESC LIMIT 1),'missing') END)
            ON CONFLICT(name) DO UPDATE SET
            case_key=excluded.case_key,sha1=excluded.sha1,size=excluded.size,mtime_secs=excluded.mtime_secs,
            mtime_nanos=excluded.mtime_nanos,live=excluded.live,dirty=excluded.dirty,change_counter=excluded.change_counter,
            pending_download=excluded.pending_download,sync_state=excluded.sync_state,
            absence_cause=CASE WHEN excluded.live=1 THEN 'missing' WHEN media.live=0 THEN media.absence_cause
                WHEN media.explicit_removal=1 THEN 'removed' ELSE 'missing' END,
            explicit_removal=CASE WHEN excluded.live=1 AND NOT ?12 THEN media.explicit_removal ELSE 0 END",
        )?.execute(
            params![value.name,case_key(&value.name),value.sha1,sqlite_integer(value.size)?,value.mtime_secs,
                value.mtime_nanos,value.live,value.dirty,sqlite_integer(counter)?,value.pending_download,value.sync_state as i64,file_observed],
        )?;
        if file_observed {
            db.prepare_cached("DELETE FROM media_feed_facts WHERE name=?1")?.execute([&value.name])?;
        }
        if value.live {
            db.prepare_cached("DELETE FROM media_feed_removals WHERE name=?1")?.execute([&value.name])?;
        }
        Ok(())
    })();
    if outcome.is_err() {
        db.prepare_cached("ROLLBACK TO media_entry_write")?.execute([])?;
    }
    db.prepare_cached("RELEASE media_entry_write")?.execute([])?;
    outcome
}
pub(super) fn next_counter(db: &Connection) -> Result<u64> {
    let next = counter(db)?
        .checked_add(1)
        .ok_or_else(|| super::MediaError::Database("media counter exhausted".into()))?;
    sqlite_integer(next)?;
    db.prepare_cached("UPDATE meta SET value=?1 WHERE key='counter'")?.execute([next.to_string()])?;
    Ok(next)
}
/// The J6 deletion trigger also covers bulk clears. It allocates the same T8
/// global stamp as before; already absent rows retain their OLD stamp in the
/// removal item, independently of the allocation that invalidates callbacks.
pub(super) fn remove(db: &Connection, name: &str) -> Result<()> {
    db.execute_batch("SAVEPOINT media_entry_remove")?;
    let outcome = (|| {
        db.execute("DELETE FROM media WHERE name=?1", [name])?;
        Ok(())
    })();
    if outcome.is_err() {
        db.execute_batch("ROLLBACK TO media_entry_remove")?;
    }
    db.execute_batch("RELEASE media_entry_remove")?;
    outcome
}
pub(super) fn pending(db: &Connection, limit: u64) -> Result<Vec<PendingChange>> {
    Ok(db
        .prepare(
            "SELECT name,CASE WHEN sync_state=1 THEN sha1 ELSE NULL END,change_counter
        FROM media INDEXED BY media_dirty WHERE dirty=1 ORDER BY change_counter,name LIMIT ?1",
        )?
        .query_map([sqlite_integer(limit)?], |r| {
            Ok(PendingChange {
                name: r.get(0)?,
                sha1: r.get(1)?,
                change_counter: unsigned(r, 2)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?)
}
pub(super) fn pending_any(db: &Connection) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM media INDEXED BY media_dirty WHERE dirty=1)",
        [],
        |r| r.get(0),
    )?)
}
pub(super) fn marker(db: &Connection) -> Result<Option<String>> {
    Ok(db
        .prepare_cached("SELECT value FROM meta WHERE key='folder_mtime'")?
        .query_row([], |r| r.get(0))
        .optional()?)
}
pub(super) fn set_marker(db: &Connection, value: Option<&str>) -> Result<()> {
    match value {
        Some(value) => {
            db.prepare_cached(
                "INSERT INTO meta VALUES('folder_mtime',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            )?.execute([value])?;
        }
        None => {
            db.prepare_cached("DELETE FROM meta WHERE key='folder_mtime'")?.execute([])?;
        }
    }
    Ok(())
}

pub(super) fn sqlite_integer(value: u64) -> Result<i64> {
    i64::try_from(value).map_err(|_| super::MediaError::Database("media integer exceeds SQLite range".into()))
}
pub(super) fn unsigned(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<u64> {
    let value: i64 = row.get(index)?;
    u64::try_from(value).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(index, value))
}
