//! Meguri's flat media store and independent journal (media/media-journal).
mod case_fold;
mod bound_directory;
mod cloud;
pub use cloud::{CloudInstall, CloudMoveEvidence};
mod check_report;
mod collection_import;
pub mod export;
mod feed;
mod folder;
mod inventory;
mod local_check;
mod journal_db;
mod staging;
mod status;
mod sync_state;
mod trash;
pub use collection_import::{
    CollectionMediaIntent, ImportMediaBackup, ImportMediaCounts, IncomingMedia, InitialMediaState, MediaImportOwner,
    MediaPreparationFailure, validate_incoming_name,
};
pub use feed::{
    MediaAbsenceCause, MediaFeedId, MediaFeedItem, MediaFeedSnapshot, MediaFeedStatus, MediaFileFacts, MediaFileState,
};
pub use status::recorded_sizes;

pub use check_report::MediaCheckReport;
pub use inventory::{INVENTORY_JOURNAL_PAGE_SIZE, InventoryFile, MediaInventory, UnsupportedMedia};
pub use local_check::{LocalMediaFile, LocalMediaHold, LocalMediaInspection, LocalMediaMoveGuard};
pub use journal_db::{MediaEntry, MediaSyncState, PendingChange, TrackedMediaName};
use meguri_model::{clock::Clock, rng::RandomSource};
use rusqlite::Connection;
pub use staging::{NoteReference, RecoveryReport, StagedOp};
use std::{
    collections::BTreeMap,
    fmt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, Weak,
        atomic::{AtomicU64, Ordering},
    },
};
pub use sync_state::*;
pub use trash::{TrashEntry, TrashSummary};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaError {
    InvalidName,
    IgnoredName,
    NameTaken,
    Cancelled,
    DiskFull,
    /// A published download receipt no longer describes the current row/file.
    StaleDownload,
    Io(String),
    Database(String),
    InvalidManifest(String),
}
impl fmt::Display for MediaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName => f.write_str("invalid media name"),
            Self::IgnoredName => f.write_str("ignored media name"),
            Self::NameTaken => f.write_str("media name is occupied"),
            Self::Cancelled => f.write_str("media scan cancelled"),
            Self::DiskFull => f.write_str("media storage is full"),
            Self::StaleDownload => f.write_str("download publication changed"),
            Self::Io(s) | Self::Database(s) | Self::InvalidManifest(s) => f.write_str(s),
        }
    }
}
impl std::error::Error for MediaError {}
impl From<std::io::Error> for MediaError {
    fn from(e: std::io::Error) -> Self {
        Self::from(crate::StorageError::from(e))
    }
}
impl From<rusqlite::Error> for MediaError {
    fn from(e: rusqlite::Error) -> Self {
        if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull) {
            Self::DiskFull
        } else {
            Self::Database(e.to_string())
        }
    }
}
impl From<crate::StorageError> for MediaError {
    fn from(e: crate::StorageError) -> Self {
        match e {
            crate::StorageError::DestinationExists => Self::NameTaken,
            crate::StorageError::InsufficientSpace { .. } => Self::DiskFull,
            crate::StorageError::Sqlite { code, .. } if code == rusqlite::ffi::SQLITE_FULL => Self::DiskFull,
            other => Self::Io(other.to_string()),
        }
    }
}
pub type Result<T> = std::result::Result<T, MediaError>;

#[derive(Debug)]
struct Inner {
    db: Mutex<Option<Connection>>,
    journal: PathBuf,
    journal_native: (u64, u64),
    journal_generation: AtomicU64,
    // Access while holding db: registration and recovery share one boundary.
    active_stages: Mutex<BTreeMap<i64, Weak<()>>>,
    media: PathBuf,
    media_native: (u64, u64),
    trash: PathBuf,
    staging: PathBuf,
    clock: Arc<dyn Clock>,
    random: Arc<dyn RandomSource>,
    removal_intents: Mutex<std::collections::BTreeSet<String>>,
    scans: AtomicU64,
    hashes: AtomicU64,
    directory_entries_visited: AtomicU64,
    staged_rows_read: AtomicU64,
    // Lock order: journal, then listing. Never hold the listing across callbacks.
    download_listing: Mutex<Option<folder::DirectoryListing>>,
    case_sensitive: bool,
    importing: std::sync::atomic::AtomicBool,
}
/// Clone this handle; do not open competing stores for the same collection.
#[derive(Clone, Debug)]
pub struct MediaStore {
    inner: Arc<Inner>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Diagnostics {
    pub scans: u64,
    pub hashes: u64,
    /// Entries enumerated by download observations, excluding cache hits.
    pub directory_entries_visited: u64,
    /// Staged candidate rows materialized from SQLite (not the op-local map).
    pub staged_rows_read: u64,
    pub case_sensitive: bool,
}

impl MediaStore {
    pub fn open(collection: &Path, clock: Arc<dyn Clock>, random: Arc<dyn RandomSource>) -> Result<Self> {
        Self::open_checked(collection, clock, random, &|| false, None, None)
    }
    fn open_checked(
        collection: &Path,
        clock: Arc<dyn Clock>,
        random: Arc<dyn RandomSource>,
        cancel: &dyn Fn() -> bool,
        admission: Option<&str>,
        empty_native: Option<(u64, u64)>,
    ) -> Result<Self> {
        Self::open_checked_with_boundary(collection, clock, random, cancel, admission, empty_native, &mut || {
            Ok(())
        })
    }
    /// Only the original media owner may call this; the gate runs immediately
    /// before creating its persistent store, after the owner's acquisition.
    pub fn open_with_boundary(
        collection: &Path,
        clock: Arc<dyn Clock>,
        random: Arc<dyn RandomSource>,
        before_effect: &mut dyn FnMut() -> Result<()>,
    ) -> Result<Self> {
        Self::open_checked_with_boundary(collection, clock, random, &|| false, None, None, before_effect)
    }
    fn open_checked_with_boundary(
        collection: &Path,
        clock: Arc<dyn Clock>,
        random: Arc<dyn RandomSource>,
        cancel: &dyn Fn() -> bool,
        admission: Option<&str>,
        empty_native: Option<(u64, u64)>,
        before_effect: &mut dyn FnMut() -> Result<()>,
    ) -> Result<Self> {
        let root = collection.parent().unwrap_or(Path::new("."));
        InitialMediaState::check_pending(root, admission)?;
        let media = root.join("collection.media");
        let trash = root.join("media.trash");
        let staging = root.join("media.staging");
        for dir in [&media, &trash, &staging] {
            if std::fs::symlink_metadata(dir).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
                before_effect()?;
            }
            folder::ensure_directory(dir)?;
        }
        let journal = root.join("meguri-media.db");
        if std::fs::symlink_metadata(&journal).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(MediaError::InvalidName);
        }
        let db = journal_db::open_initial_owned_with_boundary(&journal, empty_native, random.as_ref(), before_effect)?;
        use std::os::unix::fs::MetadataExt;
        let journal_metadata = std::fs::symlink_metadata(&journal)?;
        if !journal_metadata.is_file() || journal_metadata.nlink() != 1 {
            return Err(MediaError::InvalidName);
        }
        let journal_native = (journal_metadata.dev(), journal_metadata.ino());
        meguri_model::faultpoint!("replace.media.after_journal_open")?;
        let device = std::fs::metadata(&media)?.dev();
        for dir in [&trash, &staging] {
            if std::fs::metadata(dir)?.dev() != device {
                return Err(MediaError::Io("media directories must share a volume".into()));
            }
        }
        let case_sensitive = folder::probe_case_sensitivity(&staging)?;
        let store = Self {
            inner: Arc::new(Inner {
                db: Mutex::new(Some(db)),
                journal,
                journal_native,
                journal_generation: AtomicU64::new(0),
                active_stages: Mutex::new(BTreeMap::new()),
                media_native: { let m = std::fs::symlink_metadata(&media)?; (m.dev(), m.ino()) },
                media,
                trash,
                staging,
                clock,
                random,
                removal_intents: Mutex::new(Default::default()),
                scans: AtomicU64::new(0),
                hashes: AtomicU64::new(0),
                directory_entries_visited: AtomicU64::new(0),
                staged_rows_read: AtomicU64::new(0),
                download_listing: Mutex::new(None),
                case_sensitive,
                importing: std::sync::atomic::AtomicBool::new(false),
            }),
        };
        store.load_removal_intents()?;
        store.reconcile_trash_checked(cancel)?;
        Ok(store)
    }
    fn db(&self) -> Result<JournalGuard<'_>> {
        self.db_with_boundary(&mut || Ok(()))
    }
    fn db_with_boundary(&self, before_effect: &mut dyn FnMut() -> Result<()>) -> Result<JournalGuard<'_>> {
        if self.inner.importing.load(Ordering::Acquire) {
            return Err(MediaError::InvalidManifest(
                "collection media replacement owns the store".into(),
            ));
        }
        let guard = self.import_db()?;
        if self.inner.importing.load(Ordering::Acquire) {
            return Err(MediaError::InvalidManifest(
                "collection media replacement owns the store".into(),
            ));
        }
        self.recover_removal_intents_with_boundary(&guard, before_effect)?;
        Ok(guard)
    }
    fn import_db(&self) -> Result<JournalGuard<'_>> {
        let guard = self
            .inner
            .db
            .lock()
            .map_err(|_| MediaError::Database("media mutex poisoned".into()))?;
        if guard.is_none() {
            return Err(MediaError::Database("media journal is closed".into()));
        }
        use std::os::unix::fs::MetadataExt;
        let bound = std::fs::symlink_metadata(&self.inner.journal)?;
        if !bound.is_file() || bound.nlink() != 1 || (bound.dev(), bound.ino()) != self.inner.journal_native {
            return Err(MediaError::InvalidManifest(
                "media journal native identity changed".into(),
            ));
        }
        Ok(JournalGuard(guard))
    }

    /// Close the shared connection only when no operation holds its guard.
    /// The engine supplies the deadline and waits outside the mutex.
    pub fn try_close(&self) -> Result<bool> {
        let mut guard = match self.inner.db.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::WouldBlock) => return Ok(false),
            Err(_) => return Err(MediaError::Database("media mutex poisoned".into())),
        };
        *self.inner.download_listing.lock()
            .map_err(|_| MediaError::Database("media listing mutex poisoned".into()))? = None;
        if let Some(db) = guard.take()
            && let Err((db, error)) = db.close()
        {
            *guard = Some(db);
            return Err(error.into());
        }
        Ok(true)
    }

    /// Rebind every clone after the engine has reopened the collection.
    pub fn resume(&self) -> Result<()> {
        let mut guard = self
            .inner
            .db
            .lock()
            .map_err(|_| MediaError::Database("media mutex poisoned".into()))?;
        if guard.is_none() {
            if std::fs::symlink_metadata(&self.inner.journal).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err(MediaError::InvalidName);
            }
            *guard = Some(journal_db::open(&self.inner.journal, self.inner.random.as_ref())?);
            self.inner.journal_generation.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }
    pub fn media_dir(&self) -> &Path {
        &self.inner.media
    }
    pub fn trash_dir(&self) -> &Path {
        &self.inner.trash
    }
    pub fn staging_dir(&self) -> &Path {
        &self.inner.staging
    }
    pub fn diagnostics(&self) -> Diagnostics {
        Diagnostics {
            scans: self.inner.scans.load(Ordering::Relaxed),
            hashes: self.inner.hashes.load(Ordering::Relaxed),
            directory_entries_visited: self.inner.directory_entries_visited.load(Ordering::Relaxed),
            staged_rows_read: self.inner.staged_rows_read.load(Ordering::Relaxed),
            case_sensitive: self.inner.case_sensitive,
        }
    }
    pub fn change_counter(&self) -> Result<u64> {
        journal_db::counter(&*self.db()?)
    }
    pub fn pending(&self) -> Result<Vec<PendingChange>> {
        journal_db::pending(&*self.db()?, i64::MAX as u64)
    }
    /// Oldest stamps first, up to the requested limit and Y10's 25 entries.
    pub fn pending_batch(&self, limit: u32) -> Result<Vec<PendingChange>> {
        journal_db::pending(&*self.db()?, u64::from(limit.min(25)))
    }
    pub fn pending_any(&self) -> Result<bool> {
        journal_db::pending_any(&*self.db()?)
    }
    pub fn acknowledge(&self, name: &str, counter: u64) -> Result<bool> {
        Ok(self.db()?.execute(
            "UPDATE media SET dirty=0 WHERE name=?1 AND change_counter=?2 AND dirty=1",
            rusqlite::params![name, journal_db::sqlite_integer(counter)?],
        )? != 0)
    }
    /// One journal guard covers the entire query; no filesystem work.
    pub fn tracked_names(&self) -> Result<Vec<TrackedMediaName>> {
        journal_db::tracked_names(&*self.db()?)
    }
    pub fn entries(&self) -> Result<Vec<MediaEntry>> {
        journal_db::entries(&*self.db()?)
    }
    /// Live empty or oversized file facts only; callers choose their name ordering.
    pub fn exclusion_candidates(&self, max_size: u64) -> Result<Vec<(String, u64)>> {
        journal_db::exclusion_candidates(&*self.db()?, max_size)
    }
}

struct JournalGuard<'a>(MutexGuard<'a, Option<Connection>>);
impl std::ops::Deref for JournalGuard<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.0.as_ref().expect("an open journal guard")
    }
}
impl std::ops::DerefMut for JournalGuard<'_> {
    fn deref_mut(&mut self) -> &mut Connection {
        self.0.as_mut().expect("an open journal guard")
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    #[test]
    fn release_never_waits_on_an_active_journal_operation_and_resume_preserves_pending() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(meguri_model::clock::FixedClock::new(
            0,
            meguri_model::clock::UtcOffset::UTC,
        ));
        let store = MediaStore::open(
            &dir.path().join("collection.anki2"),
            clock,
            Arc::new(meguri_model::rng::SeededRandom::new(7)),
        )
        .unwrap();
        store.add("owned.txt", b"synthetic").unwrap();
        let before = store.pending().unwrap();
        let held = store.db().unwrap();
        assert!(!store.try_close().unwrap());
        drop(held);
        assert!(store.try_close().unwrap());
        assert!(store.clone().pending().is_err());
        store.resume().unwrap();
        assert_eq!(store.pending().unwrap(), before);
    }
}
