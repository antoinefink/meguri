use super::{MediaEntry, MediaError, MediaStore, MediaSyncState, Result, case_fold::*, journal_db};
use crate::atomic_file::{AtomicFile, Purpose};
use rusqlite::Connection;
use sha1::{Digest, Sha1};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, Metadata, OpenOptions},
    io::{Read, Seek, Write},
    os::fd::{AsRawFd, FromRawFd},
    os::unix::{fs::MetadataExt, fs::OpenOptionsExt},
    path::Path,
    sync::atomic::Ordering,
};

pub(super) fn ensure_directory(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() && !m.file_type().is_symlink() => Ok(()),
        Ok(_) => Err(MediaError::InvalidName),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(fs::create_dir(path)?),
        Err(e) => Err(e.into()),
    }
}
pub(super) fn probe_case_sensitivity(path: &Path) -> Result<bool> {
    let probe = tempfile::Builder::new()
        .prefix(".meguri-tmp-media-case-")
        .tempfile_in(path)?;
    let name = probe
        .path()
        .file_name()
        .ok_or(MediaError::InvalidName)?
        .to_string_lossy();
    Ok(!path.join(name.to_uppercase()).exists())
}
pub(super) fn sidecar(path: &Path, suffix: &str) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}
pub(super) fn stamp(m: &Metadata) -> String {
    format!("{}:{}", m.mtime(), m.mtime_nsec())
}
pub(super) fn regular(path: &Path) -> Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(m) => Ok(m.is_file().then_some(m)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
pub(super) fn hash_bytes(bytes: &[u8]) -> String {
    format!("{:x}", Sha1::digest(bytes))
}
pub(super) fn hash_file(path: &Path) -> Result<String> {
    hash_file_cancellable(path, || true)
}
pub(super) fn hash_file_cancellable(path: &Path, mut keep_going: impl FnMut() -> bool) -> Result<String> {
    let mut file = open_regular(path)?;
    hash_reader(&mut file, &mut keep_going)
}
pub(super) fn hash_reader(file: &mut fs::File, keep_going: &mut dyn FnMut() -> bool) -> Result<String> {
    let mut hash = Sha1::new();
    let mut bytes = [0_u8; 65_536];
    loop {
        if !keep_going() {
            return Err(MediaError::Cancelled);
        }
        let n = file.read(&mut bytes)?;
        if n == 0 {
            break;
        }
        hash.update(&bytes[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}
fn open_regular(path: &Path) -> Result<fs::File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(MediaError::InvalidName);
    }
    Ok(file)
}

/// Keep the descriptor, not a borrowed temporary path. The caller retains its
/// path and cleanup responsibility; publication always uses independent bytes.
pub(super) struct DownloadSource {
    file: fs::File,
    metadata: Metadata,
    pub hash: String,
}
/// Use U32's owned staging namespace on the media volume. Launch sweeps these
/// directories under the engine's advisory lock after a crash. M13 recovery
/// skips directories, keeping a live copy private without the journal mutex.
pub(super) struct DownloadFile {
    _directory: tempfile::TempDir,
    pub path: std::path::PathBuf,
}
pub(super) fn unchanged_file(before: &Metadata, after: &Metadata) -> bool {
    before.dev() == after.dev()
        && before.ino() == after.ino()
        && before.len() == after.len()
        && stamp(before) == stamp(after)
        && before.ctime() == after.ctime()
        && before.ctime_nsec() == after.ctime_nsec()
}
impl DownloadSource {
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_cancellable(path, &mut || true)
    }
    pub fn open_cancellable(path: &Path, keep_going: &mut dyn FnMut() -> bool) -> Result<Self> {
        let mut file = open_regular(path)?;
        let metadata = file.metadata()?;
        if !(1..=104_857_600).contains(&metadata.len()) {
            return Err(MediaError::Io("download payload is not syncable".into()));
        }
        let hash = Self::copy_bounded(&mut file, &mut std::io::sink(), keep_going)?;
        if !unchanged_file(&metadata, &file.metadata()?) {
            return Err(MediaError::Io("download payload changed".into()));
        }
        Ok(Self { file, metadata, hash })
    }
    fn copy_bounded(file: &mut fs::File, output: &mut impl Write, keep_going: &mut dyn FnMut() -> bool) -> Result<String> {
        let mut hash = Sha1::new();
        let mut bytes = [0_u8; 65_536];
        let mut size = 0_u64;
        loop {
            if !keep_going() {
                return Err(MediaError::Cancelled);
            }
            // Read at most the bound plus one, including a concurrently grown
            // input. Never trust the caller's size or the initial stat alone.
            let limit = bytes.len().min((104_857_601 - size) as usize);
            let n = file.read(&mut bytes[..limit])?;
            if n == 0 {
                break;
            }
            size += n as u64;
            if size > 104_857_600 {
                return Err(MediaError::Io("download payload exceeds media size limit".into()));
            }
            output.write_all(&bytes[..n])?;
            hash.update(&bytes[..n]);
        }
        if size == 0 {
            return Err(MediaError::Io("download payload is empty".into()));
        }
        Ok(format!("{:x}", hash.finalize()))
    }
    pub fn stage(&mut self, staging: &Path) -> Result<DownloadFile> {
        self.stage_cancellable(staging, &mut || true)
    }
    pub fn stage_cancellable(&mut self, staging: &Path, keep_going: &mut dyn FnMut() -> bool) -> Result<DownloadFile> {
        if !unchanged_file(&self.metadata, &self.file.metadata()?) {
            return Err(MediaError::Io("download payload changed".into()));
        }
        self.file.rewind()?;
        let directory = crate::leftovers::staging_directory(staging)?;
        let path = directory.path().join("payload");
        let mut staged = AtomicFile::new(&path, Purpose::Media)?;
        let hash = Self::copy_bounded(&mut self.file, staged.file_mut(), keep_going)?;
        if hash != self.hash || !unchanged_file(&self.metadata, &self.file.metadata()?) {
            return Err(MediaError::Io("download payload changed".into()));
        }
        // U32 synchronizes the independently owned bytes and directory before
        // any existing media can be trashed. Its final same-volume move goes
        // through install_existing_locked, while this directory stays owned.
        staged.publish_new(|_| Ok(()))?;
        Ok(DownloadFile {
            _directory: directory,
            path,
        })
    }
}

pub(super) struct FileInstallation {
    pub name: String,
    pub write: bool,
    pub replacements: Vec<(String, String)>,
}

/// A listing is valid only for this native directory and both full timestamps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DirectoryStamp {
    dev: u64,
    ino: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
}
impl DirectoryStamp {
    /// False on volumes with whole-second times (HFS+, exFAT), where a listing cannot
    /// show that something else changed the folder.
    fn fine(&self) -> bool {
        self.mtime.1 != 0 || self.ctime.1 != 0
    }
    fn of(m: &Metadata) -> Self {
        Self {
            dev: m.dev(), ino: m.ino(),
            mtime: (m.mtime(), m.mtime_nsec()),
            ctime: (m.ctime(), m.ctime_nsec()),
        }
    }
}
#[derive(Debug)]
pub(super) struct DirectoryListing {
    stamp: DirectoryStamp,
    names: BTreeMap<String, Vec<(usize, String)>>,
    entries: usize,
}
impl DirectoryListing {
    fn matching(&self, keys: &[String]) -> Vec<(usize, String)> {
        let mut names = Vec::new();
        for key in keys.iter().collect::<BTreeSet<_>>() {
            if let Some(matches) = self.names.get(key) {
                names.extend(matches.iter().cloned());
            }
        }
        names.sort_by_key(|(index, _)| *index);
        names
    }
    fn insert(&mut self, index: usize, name: String) {
        self.names.entry(case_key(&name)).or_default().push((index, name));
    }
}

/// A short journal snapshot followed by descriptor-based filesystem reads.
/// The publisher checks both again before using these hashes under its guard.
pub(super) struct DownloadObservation {
    counter: u64,
    staged: Vec<(String, String)>,
    directory: Metadata,
    files: Vec<(String, Metadata, String)>,
}
fn staged_candidates(db: &Connection) -> Result<Vec<(String, String)>> {
    Ok(db
        .prepare("SELECT name,sha1 FROM staged_files ORDER BY name,sha1")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?)
}
fn same_stat(entry: &MediaEntry, m: &Metadata) -> bool {
    entry.live
        && entry.size == m.len()
        && entry.mtime_secs == m.mtime()
        && i64::from(entry.mtime_nanos) == m.mtime_nsec()
}
pub(super) fn live(db: &Connection, name: &str, hash: String, m: &Metadata, force_dirty: bool) -> Result<()> {
    let old = journal_db::entry(db, name)?;
    let syncable = (1..=104_857_600).contains(&m.len());
    if !syncable && old.as_ref().is_some_and(|o| o.sync_state == MediaSyncState::Awaiting) {
        return super::feed::independent_present(db, name, &hash, m);
    }
    let state = if syncable {
        MediaSyncState::Live
    } else if old
        .as_ref()
        .is_some_and(|o| matches!(o.sync_state, MediaSyncState::Live | MediaSyncState::Deleted))
    {
        MediaSyncState::Deleted
    } else {
        MediaSyncState::None
    };
    let dirty = old.as_ref().is_some_and(|o| o.dirty)
        || (syncable
            && (force_dirty
                || old
                    .as_ref()
                    .is_none_or(|o| o.sync_state != MediaSyncState::Live || o.sha1.as_ref() != Some(&hash))))
        || old
            .as_ref()
            .is_some_and(|o| o.sync_state == MediaSyncState::Live && !syncable);
    let entry = MediaEntry {
        name: name.into(),
        sha1: Some(hash),
        size: m.len(),
        mtime_secs: m.mtime(),
        mtime_nanos: m.mtime_nsec() as u32,
        live: true,
        dirty,
        change_counter: 0,
        pending_download: old.as_ref().is_some_and(|o| o.pending_download),
        sync_state: state,
    };
    journal_db::save_file(db, &entry)
}
pub(super) fn deleted(db: &Connection, name: &str) -> Result<()> {
    super::feed::independent_absent(db, name)?;
    let Some(mut entry) = journal_db::entry(db, name)? else {
        return Ok(());
    };
    if !entry.live {
        return Ok(());
    }
    if entry.sync_state == MediaSyncState::None {
        return journal_db::remove(db, name);
    }
    if entry.sync_state == MediaSyncState::Live {
        entry.sync_state = MediaSyncState::Deleted;
        entry.dirty = true;
    }
    entry.live = false;
    entry.sha1 = None;
    entry.size = 0;
    entry.mtime_secs = 0;
    entry.mtime_nanos = 0;
    journal_db::save(db, &entry)
}

/// The folder before and after one install; none when it could not be read.
type Stamps = Option<(DirectoryStamp, DirectoryStamp)>;
enum Publication {
    Temporary(AtomicFile),
    Existing(std::path::PathBuf),
}
impl Publication {
    /// Returns the folder's stamps right before and right after the rename, with no
    /// flush between them: an outside change during a flush must not pass for ours.
    fn publish(self, destination: &Path) -> std::result::Result<Stamps, crate::StorageError> {
        let stamp = || {
            let m = fs::symlink_metadata(crate::atomic_file::parent(destination)).ok()?;
            m.is_dir().then(|| DirectoryStamp::of(&m))
        };
        let (mut before, mut after) = (None, None);
        match self {
            Self::Temporary(file) => file.publish_new_then(
                |_| {
                    before = stamp();
                    Ok(())
                },
                || after = stamp(),
            )?,
            Self::Existing(source) => {
                before = stamp();
                crate::atomic_file::move_new_then(&source, destination, || after = stamp())?;
            }
        }
        Ok(before.zip(after))
    }
}

// Bound both the journal hold and the work lost on interruption. Rehashed
// files still commit immediately; only verified cached facts wait in this batch.
const CACHED_REGISTRATION_BATCH: usize = 128;
struct CachedRegistration {
    name: String,
    path: std::path::PathBuf,
    metadata: Metadata,
    hash: String,
    old: Option<MediaEntry>,
    independent: Option<(u64, Option<super::MediaFileFacts>)>,
}

impl MediaStore {
    fn flush_cached_registrations(
        &self,
        pending: &mut Vec<CachedRegistration>,
        stable: &mut bool,
        report: &mut super::MediaCheckReport,
        before_effect: &mut dyn FnMut() -> Result<()>,
    ) -> Result<()> {
        // Take ownership before any fallible work: a failed batch is never
        // retried by the scan's cancellation/error cleanup.
        let batch = std::mem::take(pending);
        if batch.is_empty() {
            return Ok(());
        }
        let mut db = self.db_with_boundary(before_effect)?;
        before_effect()?;
        let tx = db.savepoint()?;
        let mut added = 0;
        let result = (|| {
            for item in batch {
                // Delaying publication must not weaken T7: a newer journal write,
                // independent observation or physical edit wins, even in-place.
                if journal_db::entry(&tx, &item.name)? != item.old
                    || super::feed::independent(&tx, &item.name)? != item.independent
                    || regular(&item.path)
                        .map_err(|error| MediaError::Io(format!("{}: {error}", item.name)))?
                        .is_none_or(|m| !unchanged_file(&item.metadata, &m))
                {
                    *stable = false;
                    continue;
                }
                live(&tx, &item.name, item.hash, &item.metadata, false)?;
                if (1..=104_857_600).contains(&item.metadata.len()) {
                    // Cached live rows were skipped by the scan. Every syncable
                    // registration here therefore transitions to pending live.
                    added += 1;
                }
            }
            Ok(())
        })();
        // As with immediate registrations, an entry I/O failure retains the
        // successful registrations preceding it, without advancing the marker.
        tx.commit()?;
        report.added += added;
        result
    }
    /// A matching folder marker performs no enumeration or hashing.
    pub fn check_changes(&self) -> Result<()> {
        self.check_changes_report().map(|_| ())
    }
    pub fn check_changes_report(&self) -> Result<super::MediaCheckReport> {
        self.check_changes_report_with_progress(|_, _| true)
    }
    /// A matching marker skips file work; otherwise the callback can cancel
    /// between files and while hashing, outside the journal guard.
    pub fn check_changes_report_with_progress(
        &self,
        progress: impl FnMut(usize, usize) -> bool,
    ) -> Result<super::MediaCheckReport> {
        self.check_changes_report_with_boundary(progress, &mut || Ok(()))
    }
    pub fn check_changes_with_boundary(&self, before_effect: &mut dyn FnMut() -> Result<()>) -> Result<()> {
        self.check_changes_report_with_boundary(|_, _| true, before_effect)
            .map(|_| ())
    }
    fn check_changes_report_with_boundary(
        &self,
        progress: impl FnMut(usize, usize) -> bool,
        before_effect: &mut dyn FnMut() -> Result<()>,
    ) -> Result<super::MediaCheckReport> {
        self.check_changes_report_inner(progress, before_effect, true)
    }
    pub(super) fn check_changes_per_file(&self, before_effect: &mut dyn FnMut() -> Result<()>) -> Result<()> {
        self.check_changes_report_inner(|_, _| true, before_effect, false).map(|_| ())
    }
    fn check_changes_report_inner(
        &self,
        progress: impl FnMut(usize, usize) -> bool,
        before_effect: &mut dyn FnMut() -> Result<()>,
        persist_marker_hit: bool,
    ) -> Result<super::MediaCheckReport> {
        // Refuse suspended stores before touching the folder or callbacks.
        drop(self.db_with_boundary(before_effect)?);
        let current = match fs::metadata(self.media_dir()) {
            Ok(metadata) => stamp(&metadata),
            Err(error) => {
                // No scan ran: replace any previous report with this failure's
                // zero counts before callers recover progress from the journal.
                let mut report = super::MediaCheckReport::started(self.inner.clock.now_ms());
                self.finish_check_report_with_boundary(&mut report, before_effect)?;
                return Err(error.into());
            }
        };
        if journal_db::marker(&*self.db_with_boundary(before_effect)?)?.as_deref() == Some(&current) {
            let mut report = super::MediaCheckReport::started(self.inner.clock.now_ms());
            report.completed = true;
            if persist_marker_hit {
                self.finish_check_report_with_boundary(&mut report, before_effect)?;
            } else {
                // Retain the report path's guard/recovery and boundary ordering.
                let _db = self.db_with_boundary(before_effect)?;
                before_effect()?;
            }
            return Ok(report);
        }
        self.register_full_report_with_boundary(progress, before_effect)
    }
    /// The callback cancels by returning false; completed records remain valid.
    pub fn register_full(&self, progress: impl FnMut(usize, usize) -> bool) -> Result<()> {
        self.register_full_report(progress).map(|_| ())
    }
    pub fn register_full_report(&self, progress: impl FnMut(usize, usize) -> bool) -> Result<super::MediaCheckReport> {
        self.register_full_report_with_boundary(progress, &mut || Ok(()))
    }
    fn register_full_report_with_boundary(
        &self,
        mut progress: impl FnMut(usize, usize) -> bool,
        before_effect: &mut dyn FnMut() -> Result<()>,
    ) -> Result<super::MediaCheckReport> {
        // Refuse suspended stores before touching the folder or callbacks.
        drop(self.db_with_boundary(before_effect)?);
        let mut report = super::MediaCheckReport::started(self.inner.clock.now_ms());
        let result = self.scan(&mut progress, &mut report, before_effect);
        report.completed = result.is_ok();
        self.finish_check_report_with_boundary(&mut report, before_effect)?;
        result?;
        Ok(report)
    }
    fn scan(
        &self,
        progress: &mut impl FnMut(usize, usize) -> bool,
        report: &mut super::MediaCheckReport,
        before_effect: &mut dyn FnMut() -> Result<()>,
    ) -> Result<()> {
        let before = stamp(&fs::metadata(self.media_dir())?);
        let (cutoff, epoch) = {
            let db = self.db_with_boundary(before_effect)?;
            let cutoff = journal_db::counter(&db)?;
            meguri_model::faultpoint!("media.scan.after_cutoff")?;
            (cutoff, super::sync_state::epoch(&db)?)
        };
        self.inner.scans.fetch_add(1, Ordering::Relaxed);
        report.listed = true;
        let files = fs::read_dir(self.media_dir())?.collect::<std::io::Result<Vec<_>>>()?;
        let total = files.len();
        let mut found = BTreeSet::new();
        let mut stable = true;
        let mut pending = Vec::new();
        let result = (|| {
            for (index, file) in files.into_iter().enumerate() {
                if !progress(index, total) {
                    return Err(MediaError::Cancelled);
                }
                report.seen += 1;
                let disk = file.file_name();
                let Some(disk) = disk.to_str() else {
                    report.skipped += 1;
                    continue;
                };
                let name = meguri_text::normalize::nfc(disk).into_owned();
                if !normalized(&name) || ignored(&name) {
                    report.skipped += 1;
                    continue;
                }
                let Some(m) = regular(&file.path())? else {
                    report.skipped += 1;
                    continue;
                };
                let (old, independent) = {
                    let db = self.db_with_boundary(before_effect)?;
                    (journal_db::entry(&db, &name)?, super::feed::independent(&db, &name)?)
                };
                let mut path = file.path();
                if name != disk && !old.as_ref().is_some_and(|e| same_stat(e, &m)) {
                    let canonical = self.media_dir().join(&name);
                    before_effect()?;
                    match crate::atomic_file::move_new(&path, &canonical) {
                        Ok(()) => {
                            path = canonical;
                            report.renamed += 1;
                        }
                        Err(_) => {
                            // Apple can resolve both spellings to the same inode.
                            if regular(&canonical)?.is_some_and(|c| c.ino() == m.ino() && c.dev() == m.dev()) {
                                path = canonical;
                            } else {
                                report.skipped += 1;
                                continue;
                            }
                        }
                    }
                }
                found.insert(name.clone());
                let independent_facts = independent.as_ref().and_then(|(_, facts)| facts.as_ref());
                let same = old.as_ref().is_some_and(|o| same_stat(o, &m))
                    || independent_facts.is_some_and(|f| {
                        f.size == m.len() && f.mtime_secs == m.mtime() && i64::from(f.mtime_nanos) == m.mtime_nsec()
                    });
                if same
                    && old
                        .as_ref()
                        .is_some_and(|o| o.sync_state == MediaSyncState::Live || !(1..=104_857_600).contains(&m.len()))
                {
                    continue;
                }
                // No lock across hashing or the external progress callback.
                let hash = if same {
                    old.as_ref()
                        .filter(|e| e.live)
                        .and_then(|e| e.sha1.clone())
                        .or_else(|| independent_facts.map(|f| f.sha1.clone()))
                        .ok_or_else(|| MediaError::Database("missing media hash".into()))?
                } else {
                    // Preserve registration order and partial durability before
                    // doing potentially long, fallible work on another file.
                    self.flush_cached_registrations(&mut pending, &mut stable, report, before_effect)?;
                    self.inner.hashes.fetch_add(1, Ordering::Relaxed);
                    report.hashed += 1;
                    meguri_model::faultpoint!("media.scan.before_hash")?;
                    match hash_file_cancellable(&path, || progress(index, total)) {
                        Ok(hash) => hash,
                        Err(MediaError::Cancelled) => return Err(MediaError::Cancelled),
                        Err(_) if regular(&path)?.is_none() => {
                            found.remove(&name);
                            continue;
                        }
                        Err(error) => return Err(MediaError::Io(format!("{name}: {error}"))),
                    }
                };
                let Some(after) = regular(&path)? else {
                    found.remove(&name);
                    continue;
                };
                if stamp(&after) != stamp(&m) || after.len() != m.len() || after.ino() != m.ino() || after.dev() != m.dev()
                {
                    stable = false;
                    continue;
                }
                if same {
                    pending.push(CachedRegistration {
                        name,
                        path,
                        metadata: after,
                        hash,
                        old,
                        independent,
                    });
                    if pending.len() == CACHED_REGISTRATION_BATCH {
                        self.flush_cached_registrations(&mut pending, &mut stable, report, before_effect)?;
                    }
                    continue;
                }
                let db = self.db_with_boundary(before_effect)?;
                if journal_db::entry(&db, &name)? != old || super::feed::independent(&db, &name)? != independent {
                    stable = false;
                    continue;
                }
                before_effect()?;
                live(&db, &name, hash.clone(), &after, false)?;
                let new = journal_db::entry(&db, &name)?;
                if let Some(new) = new.filter(|e| old.as_ref().is_none_or(|o| o.change_counter != e.change_counter)) {
                    if new.sync_state == MediaSyncState::Live {
                        if old.as_ref().is_none_or(|e| e.sync_state != MediaSyncState::Live) {
                            report.added += 1;
                        } else if old.as_ref().and_then(|e| e.sha1.as_ref()) != Some(&hash) {
                            report.changed += 1;
                        }
                    } else if old.as_ref().is_some_and(|e| e.sync_state == MediaSyncState::Live) {
                        report.removed += 1;
                    }
                }
            }
            Ok(())
        })();
        // Cancellation and entry I/O errors retain already verified work,
        // including a short final batch. They never reach marker/deletion work.
        self.flush_cached_registrations(&mut pending, &mut stable, report, before_effect)?;
        result?;
        if !progress(total, total) {
            return Err(MediaError::Cancelled);
        }
        let mut db = self.db_with_boundary(before_effect)?;
        before_effect()?;
        let tx = db.savepoint()?;
        super::feed::observe_registered(&tx, self.media_dir(), &found, cutoff)?;
        super::feed::independent_missing(&tx, &found, cutoff)?;
        for entry in journal_db::entries(&tx)? {
            if entry.live && entry.change_counter <= cutoff && !found.contains(&entry.name) {
                if entry.sync_state == MediaSyncState::Live {
                    report.removed += 1;
                }
                deleted(&tx, &entry.name)?;
            }
        }
        // Save the time read BEFORE listing, even if a rename moved it.
        // A racing reset must retain its unset marker.
        if stable && super::sync_state::epoch(&tx)? == epoch {
            journal_db::set_marker(&tx, Some(&before))?;
            if fs::metadata(self.media_dir()).is_ok_and(|m| stamp(&m) == before) {
                super::feed::complete_registration(&tx)?;
            }
        }
        tx.commit()?;
        Ok(())
    }
    pub fn lookup(&self, name: &str) -> Result<Option<String>> {
        // Direct store clones cannot read a partially merged R6 view either.
        drop(self.db()?);
        let name = meguri_text::normalize::nfc(name);
        if !safe_component(&name) || ignored(&name) {
            return Ok(None);
        }
        let exact = regular(&self.media_dir().join(name.as_ref()))?.is_some();
        if exact && self.inner.case_sensitive {
            return Ok(Some(name.into_owned()));
        }
        let db = self.db()?;
        let mut variants = Vec::new();
        for entry in journal_db::variants(&db, &name)? {
            if regular(&self.media_dir().join(&entry.name))?.is_some() {
                variants.push(entry);
            }
        }
        if exact && variants.is_empty() {
            return Ok(Some(name.into_owned()));
        }
        let key = case_key(&name);
        Ok(variants
            .iter()
            .find(|e| e.name == name)
            .or_else(|| variants.iter().find(|e| e.name == key))
            .or_else(|| variants.first())
            .map(|e| e.name.clone()))
    }
    /// Renderers read the returned descriptor, never reopen the resolved path.
    /// Symlinks and non-regular files swapped in after lookup are refused.
    pub fn open_file(&self, name: &str) -> Result<Option<fs::File>> {
        let Some(name) = self.lookup(name)? else {
            return Ok(None);
        };
        let directory = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(self.media_dir())?;
        let name = std::ffi::CString::new(name).map_err(|_| MediaError::InvalidName)?;
        // The component was validated by lookup. Both the directory and
        // terminal entry are opened without following symbolic links.
        let fd = unsafe {
            libc::openat(
                directory.as_raw_fd(),
                name.as_ptr(),
                libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        // SAFETY: openat returned a new descriptor owned only by this File.
        let file = unsafe { fs::File::from_raw_fd(fd) };
        if !file.metadata()?.is_file() {
            return Err(MediaError::InvalidName);
        }
        Ok(Some(file))
    }
    pub(super) fn candidates(&self, db: &mut Connection, name: &str) -> Result<Vec<(String, String)>> {
        self.candidates_with_staged(db, name, None)
    }
    pub(super) fn candidates_with_staged(
        &self,
        db: &mut Connection,
        name: &str,
        own: Option<(i64, &super::staging::StagedNames)>,
    ) -> Result<Vec<(String, String)>> {
        let mut files = journal_db::variants(db, name)?;
        files.sort_by(|a, b| a.name.cmp(&b.name));
        let mut result = Vec::new();
        for entry in files {
            let path = self.media_dir().join(&entry.name);
            let Some(m) = regular(&path)? else {
                deleted(db, &entry.name)?;
                continue;
            };
            let hash = if same_stat(&entry, &m) {
                entry.sha1.unwrap_or_default()
            } else {
                self.inner.hashes.fetch_add(1, Ordering::Relaxed);
                let hash = hash_file(&path)?;
                live(db, &entry.name, hash.clone(), &m, false)?;
                hash
            };
            result.push((entry.name, hash));
        }
        let key = case_key(name);
        let staged = if let Some((id, names)) = own {
            let mut rows = names.get(&key).cloned().unwrap_or_default();
            // Two primary-key ranges avoid even scanning this op's rows.
            let mut q = db.prepare_cached(
                "SELECT rowid,name,sha1 FROM staged_files WHERE op_id<?1
                 UNION ALL SELECT rowid,name,sha1 FROM staged_files WHERE op_id>?1",
            )?;
            for value in q.query_map([id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))? {
                let row = value?;
                self.inner.staged_rows_read.fetch_add(1, Ordering::Relaxed);
                if case_key(&row.1) == key {
                    rows.push(row);
                }
            }
            // staged_name orders equal names by rowid, including interleaved ops.
            rows.sort_by(|a, b| (&a.1, a.0).cmp(&(&b.1, b.0)));
            rows
        } else {
            let mut q = db.prepare_cached("SELECT rowid,name,sha1 FROM staged_files ORDER BY name")?;
            let mut rows = Vec::new();
            for value in q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))? {
                let row = value?;
                self.inner.staged_rows_read.fetch_add(1, Ordering::Relaxed);
                if case_key(&row.1) == key {
                    rows.push(row);
                }
            }
            rows
        };
        result.extend(staged.into_iter().map(|(_, name, hash)| (name, hash)));
        Ok(result)
    }
    pub(super) fn choose(&self, db: &mut Connection, desired: &str, hash: &str) -> Result<(String, bool)> {
        self.choose_with_staged(db, desired, hash, None)
    }
    pub(super) fn choose_with_staged(
        &self,
        db: &mut Connection,
        desired: &str,
        hash: &str,
        own: Option<(i64, &super::staging::StagedNames)>,
    ) -> Result<(String, bool)> {
        let name = meguri_text::media_name::safe_media_name(desired);
        if name.is_empty() {
            return Err(MediaError::InvalidName);
        }
        if ignored(&name) {
            return Err(MediaError::IgnoredName);
        }
        let lower = lowercase_candidate(&name);
        let mut variants = self.candidates_with_staged(db, &name, own)?;
        for value in self.candidates_with_staged(db, &lower, own)? {
            if !variants.contains(&value) {
                variants.push(value);
            }
        }
        choose_from(&name, &lower, hash, &variants)
    }
    pub(super) fn write_bytes(&self, destination: &Path, bytes: &[u8]) -> Result<()> {
        let mut file = AtomicFile::new(destination, Purpose::Media)?;
        file.file_mut().write_all(bytes)?;
        file.publish_new(|_| Ok(())).map_err(MediaError::from)
    }
    fn install_locked(
        &self,
        db: &mut Connection,
        name: &str,
        bytes: &[u8],
        replacements: &[(String, String)],
    ) -> Result<()> {
        let target = self.media_dir().join(name);
        let marker = stamp(&fs::metadata(self.media_dir())?);
        let mut file = AtomicFile::new(&target, Purpose::Media)?;
        file.file_mut().write_all(bytes)?;
        self.install_publication_locked(
            db,
            name,
            hash_bytes(bytes),
            Publication::Temporary(file),
            replacements,
            &marker,
        )
    }
    pub(super) fn install_existing_locked(
        &self,
        db: &mut Connection,
        name: &str,
        source: &Path,
        hash: &str,
        replacements: &[(String, String)],
    ) -> Result<()> {
        let marker = stamp(&fs::metadata(self.media_dir())?);
        self.install_publication_locked(
            db,
            name,
            hash.to_owned(),
            Publication::Existing(source.to_owned()),
            replacements,
            &marker,
        )
    }
    fn install_publication_locked(
        &self,
        db: &mut Connection,
        name: &str,
        hash: String,
        publication: Publication,
        replacements: &[(String, String)],
        marker: &str,
    ) -> Result<()> {
        let target = self.media_dir().join(name);
        let mut stamps = None;
        db.execute_batch("SAVEPOINT media_install")?;
        let outcome = (|| {
            let mut moved = Vec::new();
            let result = (|| {
                for (old, old_hash) in replacements {
                    let Some(m) = regular(&self.media_dir().join(old))? else {
                        continue;
                    };
                    let entry = self.trash_one_locked(db, old, old_hash, &m)?;
                    moved.push((old.clone(), entry));
                }
                meguri_model::faultpoint!("media.install.before_publish")?;
                // A failed stat only discards an optimization.
                stamps = publication.publish(&target)?;
                live(db, name, hash.clone(), &fs::symlink_metadata(&target)?, true)?;
                self.advance_marker(db, marker)?;
                Ok(())
            })();
            match result {
                Ok(()) => {
                    db.execute_batch("RELEASE media_install")?;
                    Ok(())
                }
                Err(error) => {
                    let published = !matches!(error, MediaError::NameTaken)
                        && regular(&target)?.is_some()
                        && hash_file(&target)? == hash;
                    if published {
                        // A rename can succeed before directory sync fails. Keep
                        // both new bytes and the old version's trash metadata.
                        let recorded = live(db, name, hash, &fs::symlink_metadata(&target)?, true);
                        db.execute_batch("RELEASE media_install")?;
                        journal_db::set_marker(db, None)?;
                        recorded?;
                    } else {
                        let mut restored = true;
                        for (old, entry) in moved.into_iter().rev() {
                            if self.restore_original_locked(db, &entry, &old).is_err() {
                                restored = false;
                            }
                        }
                        if restored {
                            db.execute_batch("ROLLBACK TO media_install; RELEASE media_install")?;
                        } else {
                            db.execute_batch("RELEASE media_install")?;
                            journal_db::set_marker(db, None)?;
                            return Err(MediaError::Io(
                                "media publication failed; prior bytes remain in the trash".into(),
                            ));
                        }
                    }
                    Err(error)
                }
            }
        })();
        // No error path may leave a journal transaction open for later ops.
        if !db.is_autocommit() {
            db.execute_batch("ROLLBACK")?;
        }
        // Never bless a changed listing after a failed or replacing install.
        let stamps = stamps.filter(|_| outcome.is_ok() && replacements.is_empty());
        self.advance_download_listing(stamps, name);
        outcome
    }
    fn advance_download_listing(&self, stamps: Stamps, name: &str) {
        let Ok(mut listing) = self.inner.download_listing.lock() else { return; };
        if let (Some((before, after)), Some(cached)) = (stamps, listing.as_mut())
            && cached.stamp == before
            // Our rename left the times equal, so they cannot show another change either.
            && after != before
        {
            if !cached.names.get(&case_key(name)).is_some_and(|names| names.iter().any(|(_, n)| n == name)) {
                cached.insert(cached.entries, name.to_owned());
                cached.entries += 1;
            }
            cached.stamp = after;
        } else {
            *listing = None;
        }
    }
    pub(super) fn add_installation_locked(
        &self,
        db: &mut Connection,
        desired: &str,
        hash: &str,
        force_hash: bool,
    ) -> Result<FileInstallation> {
        let hashed = hash_name(
            &lowercase_candidate(&meguri_text::media_name::safe_media_name(desired)),
            hash,
        );
        let (name, write) = if force_hash {
            (hashed.clone(), true)
        } else {
            self.choose(db, desired, hash)?
        };
        let mut plan = FileInstallation {
            name,
            write,
            replacements: Vec::new(),
        };
        if !write && regular(&self.media_dir().join(&plan.name))?.is_some() {
            return Ok(plan);
        }
        plan.write = true;
        if plan.name == hashed {
            let mut variants = self.candidates(db, &plan.name)?;
            if regular(&self.media_dir().join(&plan.name))?.is_some() && !variants.iter().any(|(n, _)| n == &plan.name)
            {
                variants.push((plan.name.clone(), hash_file(&self.media_dir().join(&plan.name))?));
            }
            if let Some((found, _)) = variants
                .iter()
                .filter(|(_, h)| h == hash)
                .min_by_key(|(n, _)| (n != &plan.name, n.as_bytes()))
                && regular(&self.media_dir().join(found))?.is_some()
            {
                plan.name = found.clone();
                plan.write = false;
            } else {
                plan.replacements = variants.into_iter().filter(|(_, h)| h != hash).collect();
            }
        }
        Ok(plan)
    }
    pub(super) fn observe_download(&self, desired: &str, hash: &str, keep_going: &mut dyn FnMut() -> bool) -> Result<DownloadObservation> {
        let (counter, staged) = {
            let db = self.db()?;
            (journal_db::counter(&db)?, staged_candidates(&db)?)
        };
        let safe = meguri_text::media_name::safe_media_name(desired);
        let lower = lowercase_candidate(&safe);
        let hashed = hash_name(&lower, hash);
        let keys = [case_key(desired), case_key(&safe), case_key(&lower), case_key(&hashed)];
        let directory = fs::symlink_metadata(self.media_dir())?;
        if !directory.is_dir() {
            return Err(MediaError::InvalidName);
        }
        let directory_stamp = DirectoryStamp::of(&directory);
        let cached = {
            let mut listing = self.inner.download_listing.lock()
                .map_err(|_| MediaError::Database("media listing mutex poisoned".into()))?;
            if listing.as_ref().is_some_and(|l| l.stamp != directory_stamp) {
                *listing = None;
            }
            listing.as_ref().map(|l| (l.entries, l.matching(&keys)))
        };
        let mut files = Vec::new();
        let mut observe = |name: String, cached: bool, keep_going: &mut dyn FnMut() -> bool| -> Result<()> {
            let path = self.media_dir().join(&name);
            // Names only are cached. Exclude symlinks and other nonregular
            // entries at use time, then open without following links as before.
            if cached && regular(&path)?.is_none() {
                return Ok(());
            }
            let mut file = open_regular(&path)?;
            let before = file.metadata()?;
            let mut digest = Sha1::new();
            let mut bytes = [0_u8; 65_536];
            loop {
                if !keep_going() {
                    return Err(MediaError::Cancelled);
                }
                let n = file.read(&mut bytes)?;
                if n == 0 {
                    break;
                }
                meguri_model::faultpoint!("media.download.existing_hash")?;
                digest.update(&bytes[..n]);
            }
            if !unchanged_file(&before, &file.metadata()?) {
                return Err(MediaError::NameTaken);
            }
            files.push((name, before, format!("{:x}", digest.finalize())));
            Ok(())
        };
        if let Some((entries, names)) = cached {
            let mut names = names.into_iter().peekable();
            for index in 0..entries {
                // Preserve per-entry cancellation, interleaved with hashing,
                // including entries that cannot match this download.
                if !keep_going() {
                    return Err(MediaError::Cancelled);
                }
                if names.peek().is_some_and(|(slot, _)| *slot == index) {
                    observe(names.next().expect("peeked name").1, true, keep_going)?;
                }
            }
        } else {
            let mut listing = DirectoryListing { stamp: directory_stamp, names: BTreeMap::new(), entries: 0 };
            for entry in fs::read_dir(self.media_dir())? {
                let entry = entry?;
                self.inner.directory_entries_visited.fetch_add(1, Ordering::Relaxed);
                if !keep_going() {
                    return Err(MediaError::Cancelled);
                }
                let index = listing.entries;
                listing.entries += 1;
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                listing.insert(index, name.clone());
                if keys.contains(&case_key(&name)) && entry.file_type()?.is_file() {
                    // Only actual names from the listing establish spelling,
                    // including on case-insensitive Apple volumes.
                    observe(name, false, keep_going)?;
                }
            }
            // A callback may suspend the store during hashing. Never repopulate
            // its cache while closed; take locks in journal -> listing order.
            let db = self.inner.db.lock()
                .map_err(|_| MediaError::Database("media mutex poisoned".into()))?;
            let mut cached = self.inner.download_listing.lock()
                .map_err(|_| MediaError::Database("media listing mutex poisoned".into()))?;
            *cached = if db.is_some() && directory_stamp.fine() && fs::symlink_metadata(self.media_dir())
                .is_ok_and(|m| m.is_dir() && DirectoryStamp::of(&m) == directory_stamp) {
                Some(listing)
            } else {
                None
            };
        }
        Ok(DownloadObservation {
            counter,
            staged,
            directory,
            files,
        })
    }
    pub(super) fn download_installation_locked(
        &self,
        db: &Connection,
        desired: &str,
        hash: &str,
        force_hash: bool,
        observed: &DownloadObservation,
    ) -> Result<FileInstallation> {
        // No hashing here, including the M3 fallback and hash-name collisions.
        // Re-decide after any journal or filesystem change during observation.
        if journal_db::counter(db)? != observed.counter
            || staged_candidates(db)? != observed.staged
            || !unchanged_file(&observed.directory, &fs::symlink_metadata(self.media_dir())?)
        {
            return Err(MediaError::NameTaken);
        }
        for (name, before, _) in &observed.files {
            if regular(&self.media_dir().join(name))?.is_none_or(|after| !unchanged_file(before, &after)) {
                return Err(MediaError::NameTaken);
            }
        }
        let actual = |name: &str| observed.files.iter().find(|(n, _, _)| n == name).map(|(_, _, h)| h);
        if normalized(desired) && !ignored(desired) {
            let exact = actual(desired);
            if exact.is_some() || !observed.files.iter().any(|(n, _, _)| case_key(n) == case_key(desired)) {
                return Ok(FileInstallation {
                    name: desired.into(),
                    write: exact.is_none_or(|h| h != hash),
                    replacements: exact
                        .filter(|h| *h != hash)
                        .map(|h| vec![(desired.into(), h.clone())])
                        .unwrap_or_default(),
                });
            }
        }
        let safe = meguri_text::media_name::safe_media_name(desired);
        let lower = lowercase_candidate(&safe);
        let hashed = hash_name(&lower, hash);
        let candidates = |name: &str| {
            let key = case_key(name);
            let mut values = observed
                .files
                .iter()
                .filter(|(n, _, _)| case_key(n) == key)
                .map(|(n, _, h)| (n.clone(), h.clone()))
                .collect::<Vec<_>>();
            for (n, h) in &observed.staged {
                if case_key(n) == key && !values.contains(&(n.clone(), h.clone())) {
                    values.push((n.clone(), h.clone()));
                }
            }
            values
        };
        let mut variants = candidates(&safe);
        for value in candidates(&lower) {
            if !variants.contains(&value) {
                variants.push(value);
            }
        }
        let same = variants.iter().filter(|(_, h)| h == hash).min_by_key(|(n, _)| {
            (
                if n == &safe {
                    0
                } else if n == &lower {
                    1
                } else {
                    2
                },
                n.as_bytes(),
            )
        });
        let name = if force_hash {
            hashed.clone()
        } else if let Some((name, _)) = same {
            name.clone()
        } else if !variants.iter().any(|(n, _)| case_key(n) == case_key(&lower)) {
            lower
        } else {
            hashed.clone()
        };
        let mut plan = FileInstallation {
            write: actual(&name).is_none_or(|h| h != hash),
            name,
            replacements: Vec::new(),
        };
        if plan.write && plan.name == hashed {
            let variants = candidates(&hashed);
            if let Some((found, _)) = variants
                .iter()
                .filter(|(n, h)| h == hash && actual(n) == Some(h))
                .min_by_key(|(n, _)| (n != &hashed, n.as_bytes()))
            {
                plan.name = found.clone();
                plan.write = false;
            } else {
                plan.replacements = observed
                    .files
                    .iter()
                    .filter(|(n, _, h)| case_key(n) == case_key(&hashed) && h != hash)
                    .map(|(n, _, h)| (n.clone(), h.clone()))
                    .collect();
            }
        }
        Ok(plan)
    }
    pub fn add(&self, desired: &str, bytes: &[u8]) -> Result<String> {
        self.check_changes()?;
        let hash = hash_bytes(bytes);
        // M9: decide again after registration, then use the hash name.
        for attempt in 0..3 {
            let result = {
                let mut db = self.db()?;
                let plan = self.add_installation_locked(&mut db, desired, &hash, attempt == 2)?;
                if !plan.write {
                    return Ok(plan.name);
                }
                self.install_locked(&mut db, &plan.name, bytes, &plan.replacements)
                    .map(|_| plan.name)
            };
            match result {
                Err(MediaError::NameTaken) if attempt < 2 => self.register_full(|_, _| true)?,
                other => return other,
            }
        }
        Err(MediaError::NameTaken)
    }
    /// Whether the folder holds a present case variant of `name`, or an
    /// uncommitted op has staged one (`media/media-files` M2).
    pub fn case_variant_present(&self, name: &str) -> Result<bool> {
        self.check_changes()?;
        let db = self.db()?;
        self.occupied_locked(&db, name)
    }
    /// Presence only, never content: a tracked case variant whose file is
    /// there, a name an uncommitted op staged, or anything at the exact
    /// path (registration may not track it, M7.1).
    fn occupied_locked(&self, db: &Connection, name: &str) -> Result<bool> {
        for entry in journal_db::variants(db, name)? {
            if regular(&self.media_dir().join(&entry.name))?.is_some() {
                return Ok(true);
            }
        }
        let mut staged = db.prepare("SELECT name FROM staged_files")?;
        for other in staged.query_map([], |r| r.get::<_, String>(0))? {
            if case_key(&other?) == case_key(name) {
                return Ok(true);
            }
        }
        Ok(self.media_dir().join(name).symlink_metadata().is_ok())
    }
    /// An exact-name write (M6 step 4) that never replaces: `None` when a
    /// case variant of `name` is present, whatever its content. A deck
    /// package's static entry (`package/apkg-import` I12.3).
    pub fn write_static_if_absent(&self, name: &str, bytes: &[u8]) -> Result<Option<String>> {
        if !normalized(name) {
            return Err(MediaError::InvalidName);
        }
        if ignored(name) {
            return Err(MediaError::IgnoredName);
        }
        self.check_changes()?;
        // The check and the write share one hold of the journal, so no add
        // of this store can take the name in between.
        let mut db = self.db()?;
        if self.occupied_locked(&db, name)? {
            return Ok(None);
        }
        self.install_locked(&mut db, name, bytes, &[])?;
        Ok(Some(name.into()))
    }
    pub fn ensure_static_media(&self, name: &str, bytes: &[u8]) -> Result<String> {
        if !normalized(name) {
            return Err(MediaError::InvalidName);
        }
        if ignored(name) {
            return Err(MediaError::IgnoredName);
        }
        self.check_changes()?;
        let mut db = self.db()?;
        let hash = hash_bytes(bytes);
        let candidates = self.candidates(&mut db, name)?;
        if let Some((found, _)) = candidates.iter().find(|(_, h)| h == &hash)
            && regular(&self.media_dir().join(found))?.is_some()
        {
            return Ok(found.clone());
        }
        if candidates
            .iter()
            .any(|(n, h)| h != &hash && !self.media_dir().join(n).exists())
        {
            return Err(MediaError::NameTaken);
        }
        let replacements = candidates.into_iter().filter(|(_, h)| h != &hash).collect::<Vec<_>>();
        self.install_locked(&mut db, name, bytes, &replacements)?;
        Ok(name.into())
    }
    pub(super) fn advance_marker(&self, db: &Connection, before: &str) -> Result<()> {
        if journal_db::marker(db)?.as_deref() == Some(before) {
            journal_db::set_marker(db, Some(&stamp(&fs::metadata(self.media_dir())?)))?;
        }
        Ok(())
    }
}

/// Collision selection shared by ordinary publication and descriptor-bound restore.
pub(super) fn choose_from(name: &str, lower: &str, hash: &str, variants: &[(String, String)]) -> Result<(String, bool)> {
    let same = variants
            .iter()
            .filter(|(_, h)| h == hash)
            .map(|(n, _)| n)
            .min_by_key(|n| {
                (
                    if n.as_str() == name {
                        0
                    } else if n.as_str() == lower {
                        1
                    } else {
                        2
                    },
                    n.as_bytes(),
                )
            });
        if let Some(same) = same {
            return Ok((same.clone(), false));
        }
        if !variants.iter().any(|(n, _)| case_key(n) == case_key(lower)) {
            return Ok((lower.to_owned(), true));
        }
        Ok((hash_name(lower, hash), true))
    }
