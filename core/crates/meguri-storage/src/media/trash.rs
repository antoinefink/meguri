use super::{MediaError, MediaStore, Result, case_fold::*, folder, journal_db};
use crate::atomic_file::move_new;
use rusqlite::{Connection, params};
use std::{fs, io::Write, path::Path};

type TrashVerifier<'a> = &'a (dyn Fn(&Path) -> Result<bool> + 'a);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashEntry {
    pub id: i64,
    pub name: String,
    pub sha1: String,
    pub size: u64,
    pub trashed_ms: i64,
    pub(super) path: String,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrashSummary {
    pub entries: usize,
    pub bytes: u64,
}

fn identity(path: &str) -> Option<(i64, i64, &str)> {
    let (prefix, name) = path.split_once('/').or_else(|| path.split_once("--"))?;
    if !safe_component(prefix) || !safe_component(name) {
        return None;
    }
    let (time, id) = prefix.rsplit_once('-')?;
    let id: i64 = id.parse().ok()?;
    (id > 0).then_some((time.parse().ok()?, id, name))
}
fn remove_empty_parent(root: &Path, relative: &str) -> Result<()> {
    if let Some((parent, _)) = relative.split_once('/') {
        // The payload is already restored/deleted (or was never moved).
        if let Some(directory) = receipt_directory(&root.join(parent))? {
            for name in [REMOVAL_INTENT, LOCAL_VALIDATION_PENDING] {
                match fs::remove_file(directory.join(name)) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                }
            }
            match fs::remove_dir(directory) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::DirectoryNotEmpty => {}
                Err(e) => return Err(e.into()),
            }
            crate::atomic_file::sync_directory(&root.join(parent))?;
        }
        match fs::remove_dir(root.join(parent)) {
            Ok(()) => crate::atomic_file::sync_directory(root)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound || e.kind() == std::io::ErrorKind::DirectoryNotEmpty => {
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}
fn list(db: &Connection) -> Result<Vec<TrashEntry>> {
    let entries = db.prepare("SELECT id,name,sha1,size,trashed_ms,path FROM trash_entries WHERE path IS NOT NULL ORDER BY trashed_ms DESC,id DESC")?
        .query_map([], |r|Ok(TrashEntry{id:r.get(0)?,name:r.get(1)?,sha1:r.get(2)?,size:journal_db::unsigned(r,3)?,trashed_ms:r.get(4)?,path:r.get(5)?}))?
        .collect::<std::result::Result<Vec<_>,_>>()?;
    for entry in &entries {
        if !safe_component(&entry.name) || identity(&entry.path).is_none_or(|(_, _, name)| name != entry.name) {
            return Err(MediaError::InvalidManifest("invalid trash path".into()));
        }
    }
    Ok(entries)
}
pub(super) fn cloud_move_entries(db: &Connection) -> Result<Vec<TrashEntry>> {
    list(db)
}
impl MediaStore {
    pub fn trash_entries(&self) -> Result<Vec<TrashEntry>> {
        list(&*self.db()?)
    }
    pub fn trash_summary(&self) -> Result<TrashSummary> {
        let entries = self.trash_entries()?;
        Ok(TrashSummary {
            entries: entries.len(),
            bytes: entries.iter().map(|e| e.size).sum(),
        })
    }
    pub(super) fn trash_one_locked(
        &self,
        db: &mut Connection,
        name: &str,
        hash: &str,
        m: &fs::Metadata,
    ) -> Result<TrashEntry> {
        self.move_to_trash_locked(db, name, hash, m.len(), &self.media_dir().join(name), true)
    }
    pub(super) fn move_to_trash_locked(
        &self,
        db: &mut Connection,
        name: &str,
        hash: &str,
        size: u64,
        source: &Path,
        record_deletion: bool,
    ) -> Result<TrashEntry> {
        self.move_to_trash_observed_locked(db, name, hash, size, source, record_deletion, &mut false)
    }
    // Report a retained file move even if a subsequent directory sync fails.
    // A vanished source alone is not evidence: match the held inode in trash.
    #[allow(clippy::too_many_arguments)] // Extends the common move with its retained effect.
    pub(super) fn move_to_trash_observed_locked(
        &self,
        db: &mut Connection,
        name: &str,
        hash: &str,
        size: u64,
        source: &Path,
        record_deletion: bool,
        moved: &mut bool,
    ) -> Result<TrashEntry> {
        self.move_to_trash_checked_locked(db, name, hash, size, source, record_deletion, moved, None)
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn move_to_trash_checked_locked(
        &self,
        db: &mut Connection,
        name: &str,
        hash: &str,
        size: u64,
        source: &Path,
        record_deletion: bool,
        moved: &mut bool,
        verify: Option<TrashVerifier<'_>>,
    ) -> Result<TrashEntry> {
        self.move_to_trash_deferred_locked(db, name, hash, size, source, record_deletion, moved, verify, None)
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn move_to_trash_deferred_locked(
        &self,
        db: &mut Connection,
        name: &str,
        hash: &str,
        size: u64,
        source: &Path,
        record_deletion: bool,
        moved: &mut bool,
        verify: Option<TrashVerifier<'_>>,
        pending: Option<&mut Option<super::local_check::LocalMediaTrashMismatch>>,
    ) -> Result<TrashEntry> {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(source)?;
        if !file.metadata()?.is_file() {
            return Err(MediaError::InvalidName);
        }
        crate::atomic_file::full_sync(&file)?;
        let now = self.inner.clock.now_ms();
        let entry = loop {
            db.execute(
                "INSERT INTO trash_entries(name,sha1,size,trashed_ms,path) VALUES(?1,?2,?3,?4,NULL)",
                params![name, hash, journal_db::sqlite_integer(size)?, now],
            )?;
            let id = db.last_insert_rowid();
            // The full original basename may already use NAME_MAX. Put the
            // identity in its parent so the bytes remain self-describing.
            let parent = format!("{now}-{id}");
            match fs::create_dir(self.trash_dir().join(&parent)) {
                Ok(()) => crate::atomic_file::sync_directory(self.trash_dir())?,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    db.execute("DELETE FROM trash_entries WHERE id=?1", [id])?;
                    continue;
                }
                Err(e) => return Err(e.into()),
            }
            let path = format!("{parent}/{name}");
            db.execute("UPDATE trash_entries SET path=?1 WHERE id=?2", params![path, id])?;
            break TrashEntry {
                id,
                name: name.into(),
                sha1: hash.into(),
                size,
                trashed_ms: now,
                path,
            };
        };
        let destination = self.trash_dir().join(&entry.path);
        let identity = file.metadata()?;
        // SQL here may be inside a caller's savepoint. A separately synced
        // filesystem receipt must precede the rename; uncommitted SQL cannot
        // preserve its cause across rollback or process death.
        if source == self.media_dir().join(name) {
            self.prepare_removal_intent(db, &entry, &identity)?;
            if pending.is_some() { self.set_local_removal_validation_pending(&entry, true)?; }
        }
        meguri_model::faultpoint!("media.trash.before_move")?;
        if let Some(verify) = verify {
            let checked: Result<bool> = (|| {
                Ok(
                    folder::regular(source)?.is_some_and(|m| folder::unchanged_file(&identity, &m))
                        && verify(source)?
                        && folder::unchanged_file(&identity, &file.metadata()?),
                )
            })();
            if !matches!(checked, Ok(true)) {
                db.execute("DELETE FROM trash_entries WHERE id=?1", [entry.id])?;
                remove_empty_parent(self.trash_dir(), &entry.path)?;
                checked?;
                return Err(MediaError::NameTaken);
            }
        }
        let outcome = move_new(source, &destination);
        *moved = fs::symlink_metadata(&destination)
            .is_ok_and(|m| m.is_file() && m.dev() == identity.dev() && m.ino() == identity.ino());
        if verify.is_some() && *moved {
            meguri_model::faultpoint!("media.trash.after_move_before_verify")?;
        }
        if let Some(verify) = verify.filter(|_| outcome.is_ok() || destination.exists()) {
            let checked = verify(&destination);
            if !*moved || !matches!(checked, Ok(true)) {
                if let Some(pending) = pending {
                    // The durable receipt is still validation-pending. Neither
                    // replay nor this writer may call these changed bytes a
                    // confirmed removal. Hashing/restoration belongs to the
                    // worker, even when the collection op later fails.
                    *pending = Some(super::local_check::LocalMediaTrashMismatch {
                        owner: self.inner.clone(), entry, checked,
                    });
                    *moved = false;
                    return Err(MediaError::NameTaken);
                }
                // Restore with the observed facts; the expected version no longer owns these bytes.
                let metadata = fs::symlink_metadata(&destination)?;
                let actual_hash = folder::hash_file(&destination)?;
                let mut actual = entry.clone();
                actual.sha1 = actual_hash;
                actual.size = metadata.len();
                db.execute(
                    "UPDATE trash_entries SET sha1=?2,size=?3 WHERE id=?1",
                    params![actual.id, actual.sha1, journal_db::sqlite_integer(actual.size)?],
                )?;
                self.restore_original_locked(db, &actual, name).map_err(|_| {
                    MediaError::Io("changed media retained in trash; restoration needs recovery".into())
                })?;
                *moved = false;
                checked?;
                return Err(MediaError::NameTaken);
            }
        }
        if pending.is_some() && *moved {
            self.set_local_removal_validation_pending(&entry, false)?;
        }
        // Deterministic crash boundary: durable move, no observation SQL yet.
        if *moved {
            meguri_model::faultpoint!("media.trash.after_move_before_observation")?;
        }
        let source_absent =
            *moved && fs::symlink_metadata(source).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
        if *moved && source_absent && source == self.media_dir().join(name) {
            db.execute_batch("SAVEPOINT media_trash_cause")?;
            let recorded: Result<()> = (|| {
                super::feed::observe_removal(db, name)?;
                if outcome.is_ok() && record_deletion {
                    folder::deleted(db, name)?;
                }
                Ok(())
            })();
            if recorded.is_err() {
                db.execute_batch("ROLLBACK TO media_trash_cause")?;
            }
            db.execute_batch("RELEASE media_trash_cause")?;
            recorded?;
        }
        if let Err(e) = outcome {
            if source.exists() {
                db.execute("DELETE FROM trash_entries WHERE id=?1", [entry.id])?;
                remove_empty_parent(self.trash_dir(), &entry.path)?;
            }
            return Err(e.into());
        }
        Ok(entry)
    }
    pub(super) fn restore_original_locked(&self, db: &mut Connection, entry: &TrashEntry, name: &str) -> Result<()> {
        use super::bound_directory::BoundDirectory;
        use std::os::unix::fs::MetadataExt;
        let media = BoundDirectory::open(self.media_dir())?;
        let metadata = media.file.metadata()?;
        if (metadata.dev(), metadata.ino()) != self.inner.media_native { return Err(MediaError::NameTaken); }
        let parent = Path::new(&entry.path).parent().filter(|p| !p.as_os_str().is_empty());
        let source = BoundDirectory::open(&parent.map_or_else(|| self.trash_dir().to_owned(), |p| self.trash_dir().join(p)))?;
        let source_name = Path::new(&entry.path).file_name().and_then(|n| n.to_str()).ok_or(MediaError::InvalidName)?;
        let mut file = source.open_file(source_name)?.ok_or(MediaError::NameTaken)?;
        media.copy_new(&mut file, name, self.inner.random.as_ref())?;
        media.validate()?;
        let target = media.open_file(name)?.ok_or(MediaError::NameTaken)?;
        folder::live(db, name, entry.sha1.clone(), &target.metadata()?, false)?;
        media.validate()?;
        source.validate()?;
        source.unlink(source_name)?;
        remove_empty_parent(self.trash_dir(), &entry.path)?;
        db.execute("DELETE FROM trash_entries WHERE id=?1", [entry.id])?;
        Ok(())
    }

    /// Local maintenance alone defers a rejected post-rename check. Hash the
    /// retained descriptor off the collection writer, reconcile its actual
    /// facts, then roll back with a descriptor-relative no-replace rename.
    pub(super) fn recover_local_media_mismatch(&self, pending: super::local_check::LocalMediaTrashMismatch) -> Result<()> {
        use super::bound_directory::BoundDirectory;
        use std::os::unix::fs::MetadataExt;
        let mut entry = pending.entry;
        let (parent, name) = entry.path.split_once('/').ok_or(MediaError::InvalidName)?;
        let source = BoundDirectory::open(&self.trash_dir().join(parent))?;
        let mut file = source.open_file(name)?.ok_or(MediaError::NameTaken)?;
        let before = file.metadata()?;
        entry.sha1 = folder::hash_reader(&mut file, &mut || true)?;
        entry.size = before.len();
        crate::atomic_file::full_sync(&file)?;
        let db = self.db()?;
        source.validate()?;
        let named = source.open_file(name)?.ok_or(MediaError::NameTaken)?;
        if !folder::unchanged_file(&before, &file.metadata()?)
            || !folder::unchanged_file(&before, &named.metadata()?) {
            return Err(MediaError::NameTaken);
        }
        db.execute(
            "UPDATE trash_entries SET sha1=?2,size=?3 WHERE id=?1 AND path=?4",
            params![entry.id, entry.sha1, journal_db::sqlite_integer(entry.size)?, entry.path],
        )?;
        let restored: Result<()> = (|| {
            let media = BoundDirectory::open(self.media_dir())?;
            let metadata = media.file.metadata()?;
            if (metadata.dev(), metadata.ino()) != self.inner.media_native || before.nlink() != 1 {
                return Err(MediaError::NameTaken);
            }
            // A concurrently created original name is never replaced. On any
            // refusal the payload and its corrected journal facts stay in trash.
            crate::atomic_file::move_new_between(&source.file, name.as_ref(), &media.file, entry.name.as_ref())?;
            source.validate()?;
            media.validate()?;
            let target = media.open_file(&entry.name)?.ok_or(MediaError::NameTaken)?;
            let current = target.metadata()?;
            if current.dev() != before.dev() || current.ino() != before.ino() || current.nlink() != 1
                || current.len() != before.len() || folder::stamp(&current) != folder::stamp(&before) {
                return Err(MediaError::NameTaken);
            }
            folder::live(&db, &entry.name, entry.sha1.clone(), &current, false)?;
            remove_empty_parent(self.trash_dir(), &entry.path)?;
            db.execute("DELETE FROM trash_entries WHERE id=?1", [entry.id])?;
            Ok(())
        })();
        restored.map_err(|_| MediaError::Io("changed media retained; restoration needs recovery".into()))?;
        pending.checked?;
        Ok(())
    }
    pub fn trash(&self, names: &[String]) -> Result<()> {
        self.check_changes()?;
        for requested in names {
            let found = self.lookup(requested)?;
            let mut db = self.db()?;
            let marker = folder::stamp(&fs::metadata(self.media_dir())?);
            if let Some(name) = found {
                if let Some(m) = folder::regular(&self.media_dir().join(&name))? {
                    let hash = folder::hash_file(&self.media_dir().join(&name))?;
                    self.trash_one_locked(&mut db, &name, &hash, &m)?;
                }
            } else {
                folder::deleted(&db, requested)?;
            }
            self.advance_marker(&db, &marker)?;
        }
        Ok(())
    }
    pub fn restore(&self) -> Result<()> {
        use super::bound_directory::BoundDirectory;
        use std::{io::Seek, os::unix::fs::MetadataExt};
        let media = BoundDirectory::open(self.media_dir())?;
        let identity = media.file.metadata()?;
        if (identity.dev(), identity.ino()) != self.inner.media_native { return Err(MediaError::NameTaken); }
        // Pin before even consulting/recovering the journal. No registration,
        // collision check or installation below reopens collection.media.
        for mut entry in self.trash_entries()? {
            media.validate()?;
            meguri_model::faultpoint!("media.restore.before_registration")?;
            let inventory = self.restore_inventory(&media)?;
            let source_parent = if let Some((parent, _)) = entry.path.split_once('/') {
                BoundDirectory::open(&self.trash_dir().join(parent))?
            } else { BoundDirectory::open(self.trash_dir())? };
            let source_name = entry.path.rsplit('/').next().ok_or(MediaError::InvalidName)?;
            let Some(mut source) = source_parent.open_file(source_name)? else { continue; };
            let before = source.metadata()?;
            let hash = folder::hash_reader(&mut source, &mut || true)?;
            if !folder::unchanged_file(&before, &source.metadata()?) { return Err(MediaError::NameTaken); }
            if self.local_removal_validation_pending(&entry)? {
                // A worker interrupted before reconciling its typed mismatch
                // left an explicitly unvalidated receipt. The user's Restore
                // may recover the observed payload; it is never a removal.
                entry.sha1 = hash.clone();
                entry.size = before.len();
                self.db()?.execute("UPDATE trash_entries SET sha1=?2,size=?3 WHERE id=?1 AND path=?4",
                    params![entry.id, entry.sha1, journal_db::sqlite_integer(entry.size)?, entry.path])?;
            } else if hash != entry.sha1 || before.len() != entry.size { return Err(MediaError::NameTaken); }
            source.rewind()?;
            let mut db = self.db()?;
            // Hashing happened without the journal mutex. Recheck every
            // observed descriptor/name before registering its file facts.
            let mut files = Vec::new();
            for (name, hash, metadata) in inventory {
                let current = media.open_file(&name)?.ok_or(MediaError::NameTaken)?;
                if !folder::unchanged_file(&metadata, &current.metadata()?) { return Err(MediaError::NameTaken); }
                media.validate()?;
                folder::live(&db, &name, hash.clone(), &metadata, false)?;
                files.push((name, hash));
            }
            let desired = meguri_text::media_name::safe_media_name(&entry.name);
            let lower = lowercase_candidate(&desired);
            let mut variants = files.iter().filter(|(n, _)| case_key(n) == case_key(&desired)
                || case_key(n) == case_key(&lower)).cloned().collect::<Vec<_>>();
            // Staged-only reuse is still not an independent published copy.
            let mut query = db.prepare("SELECT name,sha1 FROM staged_files ORDER BY name")?;
            for row in query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
                let (name, hash) = row?;
                if case_key(&name) == case_key(&desired) || case_key(&name) == case_key(&lower) {
                    variants.push((name, hash));
                }
            }
            drop(query);
            // Legacy hash names may be safe components but not normalized
            // (for example, a trailing dot), so the inventory omits them.
            let name = if variants.is_empty() && media.open_file(&entry.name)?.is_none() { entry.name.clone() }
                else { folder::choose_from(&desired, &lower, &entry.sha1, &variants)?.0 };
            let same = files.iter().any(|(n, h)| n == &name && h == &entry.sha1);
            if !same {
                let expected_hash_name = hash_name(&lower, &entry.sha1);
                if name == expected_hash_name {
                    for (old, hash) in files.iter().filter(|(n, h)| case_key(n) == case_key(&name) && h != &entry.sha1) {
                        self.trash_restore_collision_locked(&mut db, &media, old, hash)?;
                    }
                }
                media.validate()?;
                media.copy_new(&mut source, &name, self.inner.random.as_ref())?;
                if !folder::unchanged_file(&before, &source.metadata()?) { return Err(MediaError::NameTaken); }
            }
            // Revalidate the actual target descriptor before discarding the
            // retained trash bytes. Binding loss at any earlier boundary leaves
            // the entry recoverable, even if a copy was already published.
            let Some(mut target) = media.open_file(&name)? else { return Err(MediaError::NameTaken); };
            let target_before = target.metadata()?;
            if folder::hash_reader(&mut target, &mut || true)? != entry.sha1
                || !folder::unchanged_file(&target_before, &target.metadata()?) { return Err(MediaError::NameTaken); }
            media.validate()?;
            source_parent.validate()?;
            folder::live(&db, &name, entry.sha1.clone(), &target_before, true)?;
            media.validate()?;
            source_parent.unlink(source_name)?;
            db.execute("DELETE FROM trash_entries WHERE id=?1", [entry.id])?;
            remove_empty_parent(self.trash_dir(), &entry.path)?;
            // Leave ordinary registration to reconcile the folder on its next
            // pass; a restore never claims a complete scan of racing changes.
            journal_db::set_marker(&db, None)?;
        }
        Ok(())
    }

    fn restore_inventory(&self, media: &super::bound_directory::BoundDirectory) -> Result<Vec<(String, String, fs::Metadata)>> {
        let mut files = Vec::new();
        for name in media.names()? {
            if !normalized(&name) || ignored(&name) { continue; }
            let Some(mut file) = media.open_file(&name)? else { continue; };
            let before = file.metadata()?;
            let hash = folder::hash_reader(&mut file, &mut || true)?;
            if !folder::unchanged_file(&before, &file.metadata()?) { return Err(MediaError::NameTaken); }
            media.validate()?;
            files.push((name, hash, before));
        }
        media.validate()?;
        Ok(files)
    }

    /// Keep displaced hash-name bytes in the same recoverable trash format.
    /// Both sides of the move are pinned; the usual durable removal receipt
    /// precedes the move just as it does in the ordinary trash path.
    fn trash_restore_collision_locked(&self, db: &mut Connection, media: &super::bound_directory::BoundDirectory, name: &str, hash: &str) -> Result<()> {
        use super::bound_directory::BoundDirectory;
        let Some(file) = media.open_file(name)? else { return Err(MediaError::NameTaken); };
        let metadata = file.metadata()?;
        crate::atomic_file::full_sync(&file)?;
        let now = self.inner.clock.now_ms();
        let entry = loop {
            db.execute("INSERT INTO trash_entries(name,sha1,size,trashed_ms,path) VALUES(?1,?2,?3,?4,NULL)",
                params![name, hash, journal_db::sqlite_integer(metadata.len())?, now])?;
            let id = db.last_insert_rowid();
            let parent = format!("{now}-{id}");
            match fs::create_dir(self.trash_dir().join(&parent)) {
                Ok(()) => crate::atomic_file::sync_directory(self.trash_dir())?,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    db.execute("DELETE FROM trash_entries WHERE id=?1", [id])?;
                    continue;
                }
                Err(e) => return Err(e.into()),
            }
            let entry = TrashEntry { id, name: name.into(), sha1: hash.into(), size: metadata.len(), trashed_ms: now, path: format!("{parent}/{name}") };
            db.execute("UPDATE trash_entries SET path=?2 WHERE id=?1", params![id, entry.path])?;
            break entry;
        };
        self.prepare_removal_intent(db, &entry, &metadata)?;
        let parent = Path::new(&entry.path).parent().ok_or(MediaError::InvalidName)?;
        let destination = BoundDirectory::open(&self.trash_dir().join(parent))?;
        media.validate()?;
        crate::atomic_file::move_new_between(&media.file, name.as_ref(), &destination.file, name.as_ref())?;
        media.validate()?;
        super::feed::observe_removal(db, name)?;
        folder::deleted(db, name)?;
        Ok(())
    }
    /// Only a user request calls this; no timer or open path empties the trash.
    pub fn empty_trash(&self) -> Result<()> {
        let db = self.db()?;
        for entry in list(&db)? {
            let path = self.trash_dir().join(&entry.path);
            if path.symlink_metadata().is_ok() {
                fs::remove_file(&path)?;
            }
            db.execute("DELETE FROM trash_entries WHERE id=?1", [entry.id])?;
            remove_empty_parent(self.trash_dir(), &entry.path)?;
        }
        crate::atomic_file::sync_directory(self.trash_dir())?;
        Ok(())
    }
    pub(super) fn reconcile_trash_checked(&self, cancel: &dyn Fn() -> bool) -> Result<()> {
        let db = self.db()?;
        for entry in list(&db)? {
            if cancel() {
                return Err(super::MediaError::Cancelled);
            }
            if folder::regular(&self.trash_dir().join(&entry.path))?.is_none() {
                db.execute("DELETE FROM trash_entries WHERE id=?1", [entry.id])?;
            }
        }
        let mut files = Vec::new();
        for file in fs::read_dir(self.trash_dir())? {
            if cancel() {
                return Err(super::MediaError::Cancelled);
            }
            let file = file?;
            let Some(name) = file.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if file.file_type()?.is_dir() {
                for child in fs::read_dir(file.path())? {
                    if cancel() {
                        return Err(super::MediaError::Cancelled);
                    }
                    let child = child?;
                    let Some(child_name) = child.file_name().to_str().map(str::to_owned) else {
                        continue;
                    };
                    let path = format!("{name}/{child_name}");
                    if identity(&path).is_some() {
                        files.push(path);
                    }
                }
            } else if identity(&name).is_some() {
                // Preserve journals created with the earlier flat layout.
                files.push(name);
            }
        }
        files.sort_by_key(|name| {
            let key = identity(name)
                .map(|(time, id, _)| (time, id))
                .unwrap_or((i64::MIN, i64::MIN));
            (key, name.clone())
        });
        for path in files {
            let Some((time, _, name)) = identity(&path) else {
                continue;
            };
            let file = self.trash_dir().join(&path);
            let Some(m) = folder::regular(&file)? else {
                continue;
            };
            let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM trash_entries WHERE path=?1)",
                [&path],
                |r| r.get(0),
            )?;
            if !exists {
                db.execute(
                    "INSERT INTO trash_entries(name,sha1,size,trashed_ms,path) VALUES(?1,?2,?3,?4,?5)",
                    params![
                        name,
                        folder::hash_file_cancellable(&file, || !cancel())?,
                        journal_db::sqlite_integer(m.len())?,
                        time,
                        path
                    ],
                )?;
            }
        }
        db.execute("DELETE FROM trash_entries WHERE path IS NULL", [])?;
        Ok(())
    }
}

const REMOVAL_DIRECTORIES: [&str; 2] = [".meguri-removal", ".meguri-removal-alt"];
const REMOVAL_INTENT: &str = "intent.json";
const LOCAL_VALIDATION_PENDING: &str = "local-validation-pending";
fn local_validation_pending(directory: &Path) -> Result<bool> {
    match fs::symlink_metadata(directory.join(LOCAL_VALIDATION_PENDING)) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}
fn receipt_directory(parent: &Path) -> Result<Option<std::path::PathBuf>> {
    let mut found = None;
    for name in REMOVAL_DIRECTORIES {
        let path = parent.join(name);
        match fs::symlink_metadata(&path) {
            Ok(m) if m.is_dir() && !m.file_type().is_symlink() => {
                if found.is_some() {
                    return Err(MediaError::InvalidManifest("ambiguous media removal receipt".into()));
                }
                found = Some(path);
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(found)
}
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RemovalIntent {
    version: u8,
    origin: String,
    path: String,
    name: String,
    feed_id: [u8; 16],
    counter: u64,
    entry_counter: Option<u64>,
    journal_native: (u64, u64),
    source_native: (u64, u64),
    size: u64,
    mtime_secs: i64,
    mtime_nanos: i64,
}
impl MediaStore {
    pub(super) fn load_removal_intents(&self) -> Result<()> {
        let mut pending = self
            .inner
            .removal_intents
            .lock()
            .map_err(|_| MediaError::Database("media intent mutex poisoned".into()))?;
        for entry in fs::read_dir(self.trash_dir())? {
            let entry = entry?;
            if entry.file_type()?.is_dir()
                && receipt_directory(&entry.path())?.is_some()
                && let Some(name) = entry.file_name().to_str()
                && safe_component(name)
            {
                pending.insert(name.to_owned());
            }
        }
        Ok(())
    }

    fn prepare_removal_intent(&self, db: &Connection, entry: &TrashEntry, m: &fs::Metadata) -> Result<()> {
        use std::os::unix::fs::MetadataExt;
        let entry_counter = match super::feed::independent(db, &entry.name)? {
            Some((counter, _)) => Some(counter),
            None => journal_db::entry(db, &entry.name)?.map(|e| e.change_counter),
        };
        let counter = entry_counter.unwrap_or(journal_db::counter(db)?);
        let (parent, _) = entry.path.split_once('/').ok_or(MediaError::InvalidName)?;
        let receipt = RemovalIntent {
            version: 1,
            origin: "collection.media".into(),
            path: entry.path.clone(),
            name: entry.name.clone(),
            feed_id: super::feed::status(db)?.feed_id.0,
            counter,
            entry_counter,
            journal_native: self.inner.journal_native,
            source_native: (m.dev(), m.ino()),
            size: m.len(),
            mtime_secs: m.mtime(),
            mtime_nanos: m.mtime_nsec(),
        };
        let metadata_name = if entry.name == REMOVAL_DIRECTORIES[0] {
            REMOVAL_DIRECTORIES[1]
        } else {
            REMOVAL_DIRECTORIES[0]
        };
        let directory = self.trash_dir().join(parent).join(metadata_name);
        fs::create_dir(&directory)?;
        crate::atomic_file::sync_directory(&self.trash_dir().join(parent))?;
        let path = directory.join(REMOVAL_INTENT);
        self.inner
            .removal_intents
            .lock()
            .map_err(|_| MediaError::Database("media intent mutex poisoned".into()))?
            .insert(parent.into());
        let mut output = crate::atomic_file::AtomicFile::new(&path, crate::atomic_file::Purpose::Media)?;
        output
            .file_mut()
            .write_all(&serde_json::to_vec(&receipt).map_err(|e| MediaError::InvalidManifest(e.to_string()))?)?;
        output.publish_new(|_| Ok(()))?;
        Ok(())
    }

    fn set_local_removal_validation_pending(&self, entry: &TrashEntry, pending: bool) -> Result<()> {
        use std::os::fd::{AsRawFd, FromRawFd};
        let (parent, _) = entry.path.split_once('/').ok_or(MediaError::InvalidName)?;
        let parent_path = self.trash_dir().join(parent);
        let parent = super::bound_directory::BoundDirectory::open(&parent_path)?;
        let directory = receipt_directory(&parent_path)?.ok_or(MediaError::NameTaken)?;
        let bound = super::bound_directory::BoundDirectory::open(&directory)?;
        parent.validate()?;
        if pending {
            // SAFETY: pinned directory and a static single-component name.
            // O_EXCL never clobbers a concurrently created entry.
            let fd = unsafe { libc::openat(bound.file.as_raw_fd(), c"local-validation-pending".as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o600) };
            if fd < 0 { return Err(std::io::Error::last_os_error().into()); }
            // SAFETY: openat returned a new descriptor owned here.
            let file = unsafe { fs::File::from_raw_fd(fd) };
            crate::atomic_file::full_sync(&file)?;
            bound.file.sync_all()?;
        } else {
            bound.unlink(LOCAL_VALIDATION_PENDING)?;
        }
        bound.validate()?;
        parent.validate()
    }

    fn local_removal_validation_pending(&self, entry: &TrashEntry) -> Result<bool> {
        let Some((parent, _)) = entry.path.split_once('/') else { return Ok(false); };
        let Some(directory) = receipt_directory(&self.trash_dir().join(parent))? else { return Ok(false); };
        local_validation_pending(&directory)
    }

    /// Called under the shared journal guard before another operation may
    /// change a protocol stamp. Receipts remain until committed SQL or physical
    /// restoration makes them obsolete, so outer SQL rollback is harmless.
    pub(super) fn recover_removal_intents_with_boundary(
        &self,
        db: &Connection,
        before_effect: &mut dyn FnMut() -> Result<()>,
    ) -> Result<()> {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        let mut pending = self
            .inner
            .removal_intents
            .lock()
            .map_err(|_| MediaError::Database("media intent mutex poisoned".into()))?;
        let mut settled = Vec::new();
        for parent in pending.iter() {
            let parent_directory = self.trash_dir().join(parent);
            if !fs::symlink_metadata(&parent_directory).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink()) {
                settled.push(parent.clone());
                continue;
            }
            let Some(directory) = receipt_directory(&parent_directory)? else {
                settled.push(parent.clone());
                continue;
            };
            let path = directory.join(REMOVAL_INTENT);
            let file = match fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(&path)
            {
                Ok(file) if file.metadata()?.is_file() && file.metadata()?.len() <= 16384 => file,
                Ok(_) => return Err(MediaError::InvalidManifest("invalid media removal receipt".into())),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    settled.push(parent.clone());
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            let intent: RemovalIntent =
                serde_json::from_reader(file).map_err(|e| MediaError::InvalidManifest(e.to_string()))?;
            if intent.version != 1
                || intent.origin != "collection.media"
                || !safe_component(&intent.name)
                || intent.entry_counter.is_some_and(|c| c != intent.counter)
                || intent.path != format!("{parent}/{}", intent.name)
                || identity(&intent.path).is_none_or(|(_, _, name)| name != intent.name)
            {
                return Err(MediaError::InvalidManifest(
                    "invalid media removal receipt ownership".into(),
                ));
            }
            // Only the explicit cleanup/restore worker may resolve this local
            // receipt. Ordinary journal reads must retain its uncertainty,
            // including across restart or a failed collection op.
            if local_validation_pending(&directory)? {
                match fs::symlink_metadata(self.trash_dir().join(&intent.path)) {
                    // A crash before rename left no payload. Retire only the
                    // marker; ordinary receipt replay still proves no removal.
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        before_effect()?;
                        super::bound_directory::BoundDirectory::open(&directory)?.unlink(LOCAL_VALIDATION_PENDING)?;
                    }
                    Err(e) => return Err(e.into()),
                    Ok(_) => continue,
                }
            }
            let current = super::feed::status(db)?;
            let row = journal_db::entry(db, &intent.name)?;
            let independent = super::feed::independent(db, &intent.name)?;
            let stamp = independent
                .as_ref()
                .map(|(c, _)| *c)
                .or_else(|| row.as_ref().map(|e| e.change_counter));
            let already_observed: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM media WHERE name=?1 AND live=1 AND explicit_removal=1
                    UNION ALL SELECT 1 FROM media_feed_facts WHERE name=?1 AND live=1 AND explicit_removal=1)",
                [&intent.name],
                |r| r.get(0),
            )?;
            let moved = folder::regular(&self.trash_dir().join(&intent.path))?.is_some_and(|m| {
                (m.dev(), m.ino()) == intent.source_native
                    && m.len() == intent.size
                    && m.mtime() == intent.mtime_secs
                    && m.mtime_nsec() == intent.mtime_nanos
            });
            // A missing source, an old namesake in trash, or matching bytes
            // alone never prove a move of this receipt's original inode.
            let source_absent = match fs::symlink_metadata(self.media_dir().join(&intent.name)) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
                Err(e) => return Err(e.into()),
                Ok(_) => false,
            };
            let valid = current.feed_id.0 == intent.feed_id
                && self.inner.journal_native == intent.journal_native
                && intent.counter <= current.counter
                && moved
                && source_absent;
            if valid && (stamp == intent.entry_counter || already_observed) {
                before_effect()?;
                super::feed::observe_removal(db, &intent.name)?;
            } else if db.is_autocommit() {
                if !source_absent
                    && current.feed_id.0 == intent.feed_id
                    && self.inner.journal_native == intent.journal_native
                {
                    before_effect()?;
                    db.execute_batch("SAVEPOINT media_restored_cause")?;
                    let clear: Result<()> = (|| {
                        db.execute("UPDATE media SET explicit_removal=0 WHERE name=?1", [&intent.name])?;
                        db.execute(
                            "UPDATE media_feed_facts SET explicit_removal=0 WHERE name=?1",
                            [&intent.name],
                        )?;
                        Ok(())
                    })();
                    if clear.is_err() {
                        db.execute_batch("ROLLBACK TO media_restored_cause")?;
                    }
                    db.execute_batch("RELEASE media_restored_cause")?;
                    clear?;
                }
                // Never delete a receipt based on uncommitted SQL, which an
                // outer savepoint might still discard. Physical restoration
                // and a committed later stamp both invalidate this ownership.
                before_effect()?;
                match fs::remove_file(&path) {
                    Ok(()) => {
                        fs::remove_dir(&directory)?;
                        crate::atomic_file::sync_directory(&parent_directory)?;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                }
                settled.push(parent.clone());
            }
        }
        for parent in settled {
            before_effect()?;
            pending.remove(&parent);
        }
        Ok(())
    }
}

#[cfg(test)]
mod feed_rollback_tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn media_feed_unregistered_original_move_recovers_before_complete_registration() {
        let root = tempfile::tempdir().unwrap();
        let random = Arc::new(meguri_model::rng::SeededRandom::new(7));
        let clock = Arc::new(meguri_model::clock::FixedClock::new(
            0,
            meguri_model::clock::UtcOffset::UTC,
        ));
        let media = MediaStore::open(&root.path().join("collection.anki2"), clock.clone(), random.clone()).unwrap();
        fs::write(media.media_dir().join("unregistered.png"), b"original").unwrap();
        {
            let mut db = media.db().unwrap();
            let m = fs::metadata(media.media_dir().join("unregistered.png")).unwrap();
            meguri_model::faultpoint::arm(
                "media.trash.after_move_before_observation",
                meguri_model::faultpoint::Fault::IoError(std::io::ErrorKind::Other),
            );
            let result = media.trash_one_locked(&mut db, "unregistered.png", &folder::hash_bytes(b"original"), &m);
            meguri_model::faultpoint::disarm("media.trash.after_move_before_observation");
            assert!(result.is_err());
            assert!(journal_db::entries(&db).unwrap().is_empty());
        }
        drop(media);
        let media = MediaStore::open(&root.path().join("collection.anki2"), clock, random).unwrap();
        let snapshot = media.media_feed_snapshot().unwrap();
        assert!(!snapshot.status.complete);
        assert_eq!(snapshot.items.len(), 1);
        assert_eq!(
            snapshot.items[0].state,
            super::super::MediaFileState::Absent(super::super::MediaAbsenceCause::Removed)
        );
        assert_eq!(media.media_feed_snapshot().unwrap(), snapshot);
    }

    #[test]
    fn media_feed_outer_sql_rollback_keeps_durable_move_ownership() {
        let root = tempfile::tempdir().unwrap();
        let random = Arc::new(meguri_model::rng::SeededRandom::new(7));
        let clock = Arc::new(meguri_model::clock::FixedClock::new(
            0,
            meguri_model::clock::UtcOffset::UTC,
        ));
        let media = MediaStore::open(&root.path().join("collection.anki2"), clock.clone(), random.clone()).unwrap();
        media.add("a.png", b"original").unwrap();
        let status = media.media_feed_status().unwrap();
        media
            .set_media_feed_floor(status.feed_id, Some(status.counter))
            .unwrap();
        let before = media.entries().unwrap();
        {
            let mut db = media.db().unwrap();
            db.execute_batch("SAVEPOINT protocol_outer").unwrap();
            let m = fs::metadata(media.media_dir().join("a.png")).unwrap();
            media
                .trash_one_locked(&mut db, "a.png", before[0].sha1.as_deref().unwrap(), &m)
                .unwrap();
            assert!(!journal_db::entry(&db, "a.png").unwrap().unwrap().live);
            db.execute_batch("ROLLBACK TO protocol_outer; RELEASE protocol_outer")
                .unwrap();
            assert_eq!(journal_db::entries(&db).unwrap(), before);
            assert!(
                !db.query_row("SELECT explicit_removal FROM media WHERE name='a.png'", [], |r| r
                    .get::<_, bool>(0))
                    .unwrap()
            );
        }
        // Both trash SQL and cause SQL rolled back; only the synced filesystem
        // intent and the exact original inode survived.
        drop(media);
        let media = MediaStore::open(&root.path().join("collection.anki2"), clock, random).unwrap();
        media.register_full(|_, _| true).unwrap();
        let snapshot = media.media_feed_snapshot().unwrap();
        assert_eq!(
            snapshot.items[0].state,
            super::super::MediaFileState::Absent(super::super::MediaAbsenceCause::Removed)
        );
        assert!(snapshot.items[0].change_counter > status.counter);
        media.register_full(|_, _| true).unwrap();
        assert_eq!(media.media_feed_snapshot().unwrap(), snapshot);
    }
}
