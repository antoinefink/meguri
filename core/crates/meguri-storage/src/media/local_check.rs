//! Report-only inspection. Unlike registration, this never repairs names,
//! recovers receipts, updates facts, or advances a feed/scan marker.
use super::{MediaEntry, MediaError, MediaStore, MediaSyncState, Result, case_fold::*, folder, journal_db};
use std::{collections::{BTreeMap, BTreeSet}, fs, os::unix::fs::MetadataExt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalMediaHold {
    Unsupported,
    Ambiguous,
    Pending,
    Changed,
    Gone,
}

/// Sealed evidence: callers cannot manufacture a move from a filename alone.
#[derive(Clone, Debug)]
pub struct LocalMediaFile {
    pub name: String,
    pub sha1: String,
    pub size: u64,
    entry: MediaEntry,
    metadata: fs::Metadata,
    directory: (u64, u64),
}

#[derive(Debug, Default)]
pub struct LocalMediaInspection {
    pub files: Vec<LocalMediaFile>,
    pub held: Vec<(String, LocalMediaHold)>,
    /// Exact disk names skipped from candidate hashing because the caller
    /// already protects them (referenced, static, LaTeX, dynamic or attached).
    pub skipped: Vec<String>,
    /// Exact disk spellings (including unsupported entries) and outstanding
    /// download names. Both are excluded from missing-note media.
    pub present: Vec<String>,
    seal: Option<InspectionSeal>,
}

#[derive(Debug)]
struct InspectionSeal {
    directory: fs::Metadata,
    journal: (u64, i64),
}

fn journal_version(db: &rusqlite::Connection) -> Result<(u64, i64)> {
    // data_version observes other connections; total_changes observes this
    // shared connection, including acknowledgements and download intents.
    Ok((db.total_changes(), db.pragma_query_value(None, "data_version", |r| r.get(0))?))
}

/// A folder listing captured off the writer. Any directory change invalidates
/// it. A move attempt consumes it: a rename's timestamp advance cannot prove
/// that no external change happened in the same interval.
#[derive(Debug)]
pub struct LocalMediaMoveGuard {
    directory: fs::Metadata,
    cases: BTreeMap<String, usize>,
    consumed: bool,
    pending: Option<LocalMediaTrashMismatch>,
}

/// A failed post-rename check is not a removal. The writer transfers this
/// sealed recovery work to the manual worker, with the receipt still pending.
#[derive(Debug)]
pub(super) struct LocalMediaTrashMismatch {
    pub owner: std::sync::Arc<super::Inner>,
    pub entry: super::TrashEntry,
    pub checked: Result<bool>,
}

fn same_directory(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    b.is_dir() && !b.file_type().is_symlink() && folder::unchanged_file(a, b)
        && (a.ctime(), a.ctime_nsec()) == (b.ctime(), b.ctime_nsec())
}

fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    // rename changes ctime on Linux. Inode, size and mtime must survive it;
    // the pre-rename checks below still compare ctime as well.
    b.is_file() && b.nlink() == 1 && a.dev() == b.dev() && a.ino() == b.ino()
        && a.len() == b.len() && folder::stamp(a) == folder::stamp(b)
}

impl MediaStore {
    pub fn prepare_local_media_moves(&self) -> Result<LocalMediaMoveGuard> {
        let directory = fs::symlink_metadata(self.media_dir())?;
        if !directory.is_dir() || directory.file_type().is_symlink() { return Err(MediaError::InvalidName); }
        let mut cases = BTreeMap::<String, usize>::new();
        for item in fs::read_dir(self.media_dir())? {
            if let Some(name) = item?.file_name().to_str() {
                *cases.entry(case_key(&meguri_text::normalize::nfc(name))).or_default() += 1;
            }
        }
        if !same_directory(&directory, &fs::symlink_metadata(self.media_dir())?) {
            return Err(MediaError::NameTaken);
        }
        Ok(LocalMediaMoveGuard { directory, cases, consumed: false, pending: None })
    }

    pub fn inspect_local_media(&self, keep_going: &mut dyn FnMut() -> bool) -> Result<LocalMediaInspection> {
        self.inspect_local_media_candidates(keep_going, &|_| true)
    }

    /// Inspect local media without locking the journal during per-file checks
    /// or hashing files the caller already protects (`needs_evidence == false`).
    pub fn inspect_local_media_candidates(
        &self,
        keep_going: &mut dyn FnMut() -> bool,
        needs_evidence: &dyn Fn(&str) -> bool,
    ) -> Result<LocalMediaInspection> {
        // import_db is deliberately used instead of db: reads must not replay
        // pending removal receipts. Their existence instead holds every move.
        let (entries, downloads, journal, staged, has_removal_intents) = {
            let db = self.import_db()?;
            let journal = journal_version(&db)?;
            let entries = journal_db::entries(&db)?.into_iter().map(|e| (e.name.clone(), e)).collect::<BTreeMap<_, _>>();
            let downloads = db.prepare("SELECT name FROM media_downloads ORDER BY name")?
                .query_map([], |r| r.get::<_, String>(0))?.collect::<std::result::Result<Vec<_>, _>>()?;
            let staged: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM staged_ops)", [], |r| r.get(0))?;
            let has_removal_intents = !self.inner.removal_intents.lock()
                .map_err(|_| MediaError::Database("media receipts poisoned".into()))?
                .is_empty();
            if journal_version(&db)? != journal { return Err(MediaError::NameTaken); }
            (entries, downloads, journal, staged, has_removal_intents)
        };
        let pending_cases: BTreeSet<String> = entries
            .values()
            .filter(|e| {
                e.dirty
                    || e.pending_download
                    || matches!(e.sync_state, MediaSyncState::Awaiting | MediaSyncState::Deleted)
                    || !e.live
            })
            .map(|e| case_key(&e.name))
            .collect();
        let directory = fs::symlink_metadata(self.media_dir())?;
        if !directory.is_dir() || directory.file_type().is_symlink() { return Err(MediaError::InvalidName); }
        let mut report = LocalMediaInspection::default();
        let mut listed = fs::read_dir(self.media_dir())?.collect::<std::io::Result<Vec<_>>>()?;
        listed.sort_by_key(|e| e.file_name());
        let mut cases = BTreeMap::<String, usize>::new();
        for item in &listed {
            if !keep_going() { return Err(MediaError::Cancelled); }
            if let Some(name) = item.file_name().to_str() {
                *cases.entry(case_key(&meguri_text::normalize::nfc(name))).or_default() += 1;
                report.present.push(name.to_owned());
            }
        }
        // Download intents describe expected bytes even when no directory
        // entry exists. They are pending, never missing-note media.
        let pending = entries.values().filter(|e| e.pending_download || e.sync_state == MediaSyncState::Awaiting)
            .map(|e| e.name.clone()).chain(downloads).collect::<BTreeSet<_>>();
        let mut present_cases: BTreeSet<String> = cases.keys().cloned().collect();
        for name in pending {
            if present_cases.insert(case_key(&name)) {
                report.held.push((name.clone(), LocalMediaHold::Pending));
                report.present.push(name);
            }
        }
        for item in listed {
            if !keep_going() { return Err(MediaError::Cancelled); }
            let disk = item.file_name();
            let Some(name) = disk.to_str() else {
                report.held.push((disk.to_string_lossy().into_owned(), LocalMediaHold::Unsupported));
                continue;
            };
            if ignored(name) { continue; }
            let metadata = fs::symlink_metadata(item.path())?;
            let key = case_key(name);
            let hold = if !normalized(name) || meguri_text::normalize::nfc(name) != name
                || !metadata.is_file() || metadata.nlink() != 1 || !(1..=104_857_600).contains(&metadata.len()) {
                Some(LocalMediaHold::Unsupported)
            } else if cases.get(&key).copied().unwrap_or(0) != 1 {
                Some(LocalMediaHold::Ambiguous)
            } else if !entries.contains_key(name) {
                Some(LocalMediaHold::Pending)
            } else { None };
            if let Some(reason) = hold {
                report.held.push((name.into(), reason));
                continue;
            }
            let entry = entries[name].clone();
            if !entry.live || entry.sha1.is_none() || entry.size != metadata.len()
                || entry.mtime_secs != metadata.mtime()
                || i64::from(entry.mtime_nanos) != metadata.mtime_nsec() {
                report.held.push((name.into(), LocalMediaHold::Changed));
                continue;
            }
            if staged || has_removal_intents || pending_cases.contains(&key)
                || entry.dirty || entry.pending_download
                || matches!(entry.sync_state, MediaSyncState::Awaiting | MediaSyncState::Deleted) {
                report.held.push((name.into(), LocalMediaHold::Pending));
                continue;
            }
            if !needs_evidence(name) {
                report.skipped.push(name.into());
                continue;
            }
            let mut file = LocalMediaFile {
                name: name.into(), sha1: entry.sha1.clone().unwrap_or_default(), size: metadata.len(),
                entry, metadata, directory: (directory.dev(), directory.ino()),
            };
            // Hash away from the journal and collection writer. Check the
            // exact inode/stamps again after hashing and at the final move.
            meguri_model::faultpoint!("media.local_check.before_hash")?;
            let hash = folder::hash_file_cancellable(&item.path(), &mut *keep_going)?;
            if file.sha1 != hash {
                report.held.push((name.into(), LocalMediaHold::Changed));
                continue;
            }
            file.sha1 = hash;
            let current_dir = fs::symlink_metadata(self.media_dir())?;
            if !current_dir.is_dir() || current_dir.file_type().is_symlink()
                || (current_dir.dev(), current_dir.ino()) != file.directory {
                report.held.push((name.into(), LocalMediaHold::Changed));
                continue;
            }
            match folder::regular(&item.path())? {
                None => report.held.push((name.into(), LocalMediaHold::Gone)),
                Some(current) if !same_file(&file.metadata, &current)
                    || (current.ctime(), current.ctime_nsec()) != (file.metadata.ctime(), file.metadata.ctime_nsec()) => {
                    report.held.push((name.into(), LocalMediaHold::Changed));
                }
                Some(_) => report.files.push(file),
            }
        }
        if !keep_going() { return Err(MediaError::Cancelled); }
        report.seal = Some(InspectionSeal { directory, journal });
        self.with_current_local_inspection(&report, || ())?;
        Ok(report)
    }

    /// Keep publication serialized with journal mutations without per-file SQLite
    /// scans or hashing. The journal version, directory stamp, stage table and
    /// removal intents are checked once; only unused candidate files in
    /// `report.files` have their inode and timestamps re-statted to reject
    /// in-place external edits before publication.
    pub fn with_current_local_inspection<T>(&self, report: &LocalMediaInspection, publish: impl FnOnce() -> T) -> Result<T> {
        let db = self.import_db()?;
        let seal = report.seal.as_ref().ok_or(MediaError::NameTaken)?;
        if journal_version(&db)? != seal.journal
            || !same_directory(&seal.directory, &fs::symlink_metadata(self.media_dir())?) {
            return Err(MediaError::NameTaken);
        }
        if !report.files.is_empty() {
            let staged: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM staged_ops)", [], |r| r.get(0))?;
            let removing = !self.inner.removal_intents.lock()
                .map_err(|_| MediaError::Database("media receipts poisoned".into()))?
                .is_empty();
            if staged || removing {
                return Err(MediaError::NameTaken);
            }
            for file in &report.files {
                let Some(current) = folder::regular(&self.media_dir().join(&file.name))? else {
                    return Err(MediaError::NameTaken);
                };
                if !same_file(&file.metadata, &current)
                    || (current.ctime(), current.ctime_nsec()) != (file.metadata.ctime(), file.metadata.ctime_nsec()) {
                    return Err(MediaError::NameTaken);
                }
            }
            if journal_version(&db)? != seal.journal
                || !same_directory(&seal.directory, &fs::symlink_metadata(self.media_dir())?) {
                return Err(MediaError::NameTaken);
            }
        }
        Ok(publish())
    }

    fn local_media_status_locked(&self, db: &rusqlite::Connection, file: &LocalMediaFile, check_case: bool) -> Result<Option<LocalMediaHold>> {
        let directory = fs::symlink_metadata(self.media_dir())?;
        if !directory.is_dir() || directory.file_type().is_symlink()
            || (directory.dev(), directory.ino()) != file.directory {
            return Ok(Some(LocalMediaHold::Changed));
        }
        let Some(current) = folder::regular(&self.media_dir().join(&file.name))? else {
            return Ok(Some(LocalMediaHold::Gone));
        };
        if !same_file(&file.metadata, &current)
            || (current.ctime(), current.ctime_nsec()) != (file.metadata.ctime(), file.metadata.ctime_nsec()) {
            return Ok(Some(LocalMediaHold::Changed));
        }
        let entry = journal_db::entry(db, &file.name)?;
        let Some(entry) = entry else { return Ok(Some(LocalMediaHold::Gone)); };
        if entry != file.entry || !entry.live || entry.size != file.size || entry.sha1.as_deref() != Some(&file.sha1)
            || entry.mtime_secs != current.mtime() || i64::from(entry.mtime_nanos) != current.mtime_nsec() {
            return Ok(Some(LocalMediaHold::Changed));
        }
        // A stage may reuse already-live bytes without a staged_files row.
        // Its lifetime therefore holds all candidates, including empty stages.
        let staged: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM staged_ops)", [], |r| r.get(0))?;
        let pending_case: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM media WHERE case_key=?1 AND (dirty=1 OR pending_download=1 OR sync_state IN (2,3) OR live=0))",
            [case_key(&file.name)], |r| r.get(0))?;
        if staged || pending_case || entry.dirty || entry.pending_download
            || matches!(entry.sync_state, MediaSyncState::Awaiting | MediaSyncState::Deleted)
            || !self.inner.removal_intents.lock().map_err(|_| MediaError::Database("media receipts poisoned".into()))?.is_empty() {
            return Ok(Some(LocalMediaHold::Pending));
        }
        // An external writer can introduce a case variant after the report.
        if check_case {
        for item in fs::read_dir(self.media_dir())? {
            let disk = item?.file_name();
            if let Some(name) = disk.to_str()
                && name != file.name && case_key(&meguri_text::normalize::nfc(name)) == case_key(&file.name) {
                return Ok(Some(LocalMediaHold::Ambiguous));
            }
        }
        }
        Ok(None)
    }

    pub fn local_media_status(&self, file: &LocalMediaFile) -> Result<Option<LocalMediaHold>> {
        self.local_media_status_locked(&*self.import_db()?, file, true)
    }

    /// Reuse one off-writer directory listing for the whole preflight.
    pub fn local_media_preflight(&self, file: &LocalMediaFile, guard: &LocalMediaMoveGuard) -> Result<Option<LocalMediaHold>> {
        if guard.consumed || !same_directory(&guard.directory, &fs::symlink_metadata(self.media_dir())?) {
            return Ok(Some(LocalMediaHold::Changed));
        }
        if guard.cases.get(&case_key(&file.name)).copied().unwrap_or(0) != 1 {
            return Ok(Some(LocalMediaHold::Ambiguous));
        }
        self.local_media_status_locked(&*self.import_db()?, file, false)
    }

    /// Caller holds the collection writer and has checked current references.
    /// The journal guard spans both the last fact check and the exact move.
    /// Always return the guard to the worker and call finish_local_media_move
    /// outside the writer, before reporting this file's outcome.
    pub fn trash_local_media(&self, file: &LocalMediaFile, guard: &mut LocalMediaMoveGuard) -> Result<Option<LocalMediaHold>> {
        let mut db = self.db()?;
        if guard.consumed || !same_directory(&guard.directory, &fs::symlink_metadata(self.media_dir())?) {
            return Ok(Some(LocalMediaHold::Changed));
        }
        if guard.cases.get(&case_key(&file.name)).copied().unwrap_or(0) != 1 {
            return Ok(Some(LocalMediaHold::Ambiguous));
        }
        if let Some(reason) = self.local_media_status_locked(&db, file, false)? { return Ok(Some(reason)); }
        // Even a failed move can change the directory and then roll back. Never
        // bless its resulting stamps with the earlier case inventory. Callers
        // prepare the next name-only listing off the collection writer; no
        // media content is reread here.
        guard.consumed = true;
        let source = self.media_dir().join(&file.name);
        let verify = |path: &std::path::Path| -> Result<bool> {
            Ok(folder::regular(path)?.is_some_and(|m| same_file(&file.metadata, &m)
                && (path != source || ((m.ctime(), m.ctime_nsec()) == (file.metadata.ctime(), file.metadata.ctime_nsec())
                    && fs::symlink_metadata(self.media_dir()).is_ok_and(|d| same_directory(&guard.directory, &d))))))
        };
        let mut pending = None;
        let moved = self.move_to_trash_deferred_locked(&mut db, &file.name, &file.sha1, file.size, &source, true, &mut false, Some(&verify), Some(&mut pending));
        guard.pending = pending;
        match moved {
            Ok(_) => Ok(None),
            Err(MediaError::NameTaken) => Ok(Some(LocalMediaHold::Changed)),
            Err(e) => Err(e),
        }
    }

    /// Manual cleanup worker only, under the media job and a collection reader.
    /// File-sized recovery must never run in a collection op or its hooks.
    pub fn finish_local_media_move(&self, guard: LocalMediaMoveGuard) -> Result<()> {
        let Some(pending) = guard.pending else { return Ok(()); };
        if !std::sync::Arc::ptr_eq(&self.inner, &pending.owner) { return Err(MediaError::NameTaken); }
        meguri_model::faultpoint!("media.local_check.before_mismatch_recovery")?;
        self.recover_local_media_mismatch(pending)
    }
}
