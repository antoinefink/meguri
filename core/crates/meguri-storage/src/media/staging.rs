use super::{MediaError, MediaStore, Result, case_fold::*, folder, journal_db};
use meguri_model::note::Note;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    sync::{Arc, atomic::Ordering},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoteReference {
    pub note_id: i64,
    pub mtime: i64,
    pub fields_sha256: String,
}
impl NoteReference {
    pub fn of(note: &Note) -> Self {
        Self {
            note_id: note.id.0,
            mtime: note.mtime.0,
            fields_sha256: Sha256::digest(note.fields.as_bytes())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
        }
    }
    pub fn matches(&self, note: &Note) -> bool {
        self == &Self::of(note)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecoveryReport {
    pub published: usize,
    pub trashed: usize,
}
#[derive(Debug)]
pub struct StagedOp {
    store: MediaStore,
    id: i64,
    finished: bool,
    _live: Arc<()>,
    // Only this non-Clone handle inserts these rows (in autocommit). Its id is
    // AUTOINCREMENT; publish/rollback consume it, and recovery excludes _live.
    // No outer transaction can roll back an INSERT behind this private map.
    // External SQL edits/reopening are detected separately and reload the rows.
    own_files: StagedNames,
    journal_revision: (u64, i64),
}
pub(super) type StagedNames = BTreeMap<String, Vec<(i64, String, String)>>;
enum Source<'a> {
    Bytes(&'a [u8]),
    File(&'a std::path::Path),
}
#[derive(Debug)]
struct FileRecord {
    idx: i64,
    name: String,
    sha1: String,
    path: String,
    replace_existing: bool,
}
fn files(db: &Connection, id: i64) -> Result<Vec<FileRecord>> {
    Ok(db
        .prepare("SELECT idx,name,sha1,path,replace_existing FROM staged_files WHERE op_id=?1 ORDER BY idx")?
        .query_map([id], |r| {
            Ok(FileRecord {
                idx: r.get(0)?,
                name: r.get(1)?,
                sha1: r.get(2)?,
                path: r.get(3)?,
                replace_existing: r.get(4)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?)
}
fn validate(file: &FileRecord) -> Result<()> {
    if !safe_component(&file.name)
        || !safe_component(&file.path)
        || file.sha1.len() != 40
        || !file.sha1.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(MediaError::InvalidManifest("invalid staged file manifest".into()));
    }
    Ok(())
}
fn delete_manifest(db: &Connection, id: i64) -> Result<()> {
    let tx = db.unchecked_transaction()?;
    tx.execute("DELETE FROM staged_files WHERE op_id=?1", [id])?;
    tx.execute("DELETE FROM staged_ops WHERE id=?1", [id])?;
    tx.commit()?;
    Ok(())
}
fn require_manifest(db: &Connection, id: i64) -> Result<()> {
    let exists: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM staged_ops WHERE id=?1)", [id], |r| {
        r.get(0)
    })?;
    if !exists {
        return Err(MediaError::InvalidManifest("staged media manifest is missing".into()));
    }
    Ok(())
}
impl StagedOp {
    pub fn collection_directory(&self) -> &std::path::Path {
        self.store.media_dir().parent().expect("media root has a parent")
    }
    pub fn add(&mut self, desired: &str, bytes: &[u8]) -> Result<String> {
        let hash = folder::hash_bytes(bytes);
        self.add_source(desired, &Source::Bytes(bytes), &hash).map(|(name, _)| name)
    }
    /// [`StagedOp::add`] for content already decoded into `file`, whose
    /// SHA-1 is `sha1` (lower-case hex): a deck package's payload, never held
    /// in memory whole (`package/apkg-import` I12.4). `file` must lie on the
    /// collection's file system; it is moved into staging when the content
    /// is to be written and left in place otherwise. Returns the stored
    /// name and whether this op staged the content.
    pub fn add_file(&mut self, desired: &str, file: &std::path::Path, sha1: &str) -> Result<(String, bool)> {
        if sha1.len() != 40 || !sha1.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(MediaError::InvalidManifest("staged file digest".into()));
        }
        self.add_source(desired, &Source::File(file), sha1)
    }
    fn add_source(&mut self, desired: &str, source: &Source<'_>, hash: &str) -> Result<(String, bool)> {
        self.store.check_changes_per_file(&mut || Ok(()))?;
        for attempt in 0..3 {
            match self.add_checked(desired, source, hash, attempt == 2) {
                Err(MediaError::NameTaken) if attempt < 2 => self.store.register_full(|_, _| true)?,
                other => return other,
            }
        }
        Err(MediaError::NameTaken)
    }
    fn add_checked(&mut self, desired: &str, source: &Source<'_>, hash: &str, force_hash: bool) -> Result<(String, bool)> {
        let mut db = self.store.db()?;
        require_manifest(&db, self.id)?;
        let revision = self.store.staging_revision(&db)?;
        if revision != self.journal_revision {
            let mut names = StagedNames::new();
            let mut q = db.prepare_cached("SELECT rowid,name,sha1 FROM staged_files WHERE op_id=?1 ORDER BY name")?;
            for row in q.query_map([self.id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))? {
                let (rowid, name, hash) = row?;
                self.store.inner.staged_rows_read.fetch_add(1, Ordering::Relaxed);
                names.entry(case_key(&name)).or_default().push((rowid, name, hash));
            }
            self.own_files = names;
            self.journal_revision = revision;
        }
        let hash = hash.to_owned();
        let (mut name, write) = self.store.choose_with_staged(&mut db, desired, &hash, Some((self.id, &self.own_files)))?;
        if !write {
            let own: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM staged_files WHERE op_id=?1 AND name=?2)",
                params![self.id, name],
                |r| r.get(0),
            )?;
            if own || folder::regular(&self.store.media_dir().join(&name))?.is_some() {
                return Ok((name, false));
            }
            // Another uncommitted op owns the same bytes: keep our own copy,
            // so its rollback cannot remove this operation's attachment.
        }
        let hash_name = hash_name(
            &lowercase_candidate(&meguri_text::media_name::safe_media_name(desired)),
            &hash,
        );
        if force_hash {
            name = hash_name.clone();
        }
        let mut target = self.store.media_dir().join(&name);
        if target.symlink_metadata().is_ok() && folder::regular(&target)?.is_none() {
            name = hash_name.clone();
            target = self.store.media_dir().join(&name);
            if target.symlink_metadata().is_ok() && folder::regular(&target)?.is_none() {
                return Err(MediaError::NameTaken);
            }
        }
        if name == hash_name {
            let variants = self.store.candidates_with_staged(&mut db, &name, Some((self.id, &self.own_files)))?;
            for (candidate, candidate_hash) in variants {
                if candidate_hash == hash && folder::regular(&self.store.media_dir().join(&candidate))?.is_some() {
                    return Ok((candidate, false));
                }
            }
        }
        let replace_existing = name == hash_name;
        if folder::regular(&target)?.is_some() {
            if folder::hash_file(&target)? == hash {
                return Ok((name, false));
            }
            if name != hash_name {
                return Err(MediaError::NameTaken);
            }
        }
        let index: i64 = db.query_row(
            "SELECT COALESCE(MAX(idx),0)+1 FROM staged_files WHERE op_id=?1",
            [self.id],
            |r| r.get(0),
        )?;
        let path = format!("{}-{index}--{name}", self.id);
        let staged = self.store.staging_dir().join(&path);
        let size = match source {
            Source::Bytes(bytes) => {
                self.store.write_bytes(&staged, bytes)?;
                bytes.len() as u64
            }
            Source::File(file) => {
                let handle = fs::File::open(file)?;
                crate::atomic_file::full_sync(&handle)?;
                let size = handle.metadata()?.len();
                drop(handle);
                fs::rename(file, &staged)?;
                crate::atomic_file::sync_directory(self.store.staging_dir())?;
                size
            }
        };
        meguri_model::faultpoint!("media.stage.after_write")?;
        db.execute(
            "INSERT INTO staged_files(op_id,idx,name,sha1,size,path,replace_existing) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![
                self.id,
                index,
                name,
                hash,
                journal_db::sqlite_integer(size)?,
                path,
                replace_existing
            ],
        )?;
        self.own_files.entry(case_key(&name)).or_default()
            .push((db.last_insert_rowid(), name.clone(), hash));
        Ok((name, true))
    }
    pub fn names(&self) -> Result<Vec<String>> {
        let db = self.store.db()?;
        require_manifest(&db, self.id)?;
        Ok(files(&db, self.id)?.into_iter().map(|f| f.name).collect())
    }
    pub fn set_references(&mut self, references: &[NoteReference]) -> Result<()> {
        if references.is_empty()
            || references.iter().any(|r| {
                r.note_id <= 0 || r.fields_sha256.len() != 64 || !r.fields_sha256.bytes().all(|b| b.is_ascii_hexdigit())
            })
        {
            return Err(MediaError::InvalidManifest(
                "staged media needs valid note post-images".into(),
            ));
        }
        let refs = serde_json::to_string(references).map_err(|e| MediaError::InvalidManifest(e.to_string()))?;
        let changed = self
            .store
            .db()?
            .execute("UPDATE staged_ops SET refs=?1 WHERE id=?2", params![refs, self.id])?;
        if changed != 1 {
            return Err(MediaError::InvalidManifest("staged media manifest is missing".into()));
        }
        Ok(())
    }
    /// Call only after the collection commit. An error retains recovery data.
    pub fn publish(mut self) -> Result<usize> {
        self.finished = true;
        self.store.publish_stage(self.id)
    }
    pub fn rollback(mut self) -> Result<()> {
        self.finished = true;
        self.store.abort_stage(self.id)
    }
}
impl Drop for StagedOp {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.store.abort_stage(self.id);
        }
    }
}
impl MediaStore {
    fn staging_revision(&self, db: &Connection) -> Result<(u64, i64)> {
        // data_version observes other connections, not our own autocommit writes.
        // Its values are connection-local, so pair it with the reopen generation.
        let version = db.prepare_cached("PRAGMA data_version")?.query_row([], |r| r.get(0))?;
        Ok((self.inner.journal_generation.load(Ordering::Relaxed), version))
    }
    pub fn begin_staging(&self) -> Result<StagedOp> {
        self.check_changes()?;
        let db = self.db()?;
        let journal_revision = self.staging_revision(&db)?;
        db.execute("INSERT INTO staged_ops DEFAULT VALUES", [])?;
        let id = db.last_insert_rowid();
        let live = Arc::new(());
        let mut active = self
            .inner
            .active_stages
            .lock()
            .map_err(|_| MediaError::Database("media stage mutex poisoned".into()))?;
        active.retain(|_, stage| stage.strong_count() != 0);
        active.insert(id, Arc::downgrade(&live));
        Ok(StagedOp {
            store: self.clone(),
            id,
            finished: false,
            _live: live,
            own_files: BTreeMap::new(),
            journal_revision,
        })
    }
    fn abort_stage(&self, id: i64) -> Result<()> {
        let db = self.db()?;
        for entry in fs::read_dir(self.staging_dir())? {
            let entry = entry?;
            if entry
                .file_name()
                .to_str()
                .is_some_and(|s| s.starts_with(&format!("{id}-")))
                && entry.file_type()?.is_file()
            {
                fs::remove_file(entry.path())?;
            }
        }
        crate::atomic_file::sync_directory(self.staging_dir())?;
        delete_manifest(&db, id)
    }
    fn publish_stage(&self, id: i64) -> Result<usize> {
        let mut db = self.db()?;
        require_manifest(&db, id)?;
        let records = files(&db, id)?;
        if !records.is_empty() {
            let refs: String = db.query_row("SELECT refs FROM staged_ops WHERE id=?1", [id], |r| r.get(0))?;
            if refs == "[]" {
                return Err(MediaError::InvalidManifest("staged media has no commit witness".into()));
            }
        }
        let marker = folder::stamp(&fs::metadata(self.media_dir())?);
        meguri_model::faultpoint!("media.stage.before_publish")?;
        for file in &records {
            validate(file)?;
            let source = self.staging_dir().join(&file.path);
            let target = self.media_dir().join(&file.name);
            let already_present = folder::regular(&target)?.is_some() && folder::hash_file(&target)? == file.sha1;
            if !already_present {
                let Some(_) = folder::regular(&source)? else {
                    return Err(MediaError::InvalidManifest("staged media bytes are missing".into()));
                };
                if folder::hash_file(&source)? != file.sha1 {
                    return Err(MediaError::InvalidManifest("staged media digest mismatch".into()));
                }
                let mut replacements = if file.replace_existing {
                    self.candidates(&mut db, &file.name)?
                        .into_iter()
                        .filter(|(_, h)| h != &file.sha1)
                        .collect::<Vec<_>>()
                } else {
                    Vec::new()
                };
                if file.replace_existing
                    && folder::regular(&target)?.is_some()
                    && !replacements.iter().any(|(name, _)| name == &file.name)
                {
                    replacements.push((file.name.clone(), folder::hash_file(&target)?));
                }
                self.install_existing_locked(&mut db, &file.name, &source, &file.sha1, &replacements)?;
                meguri_model::faultpoint!("media.stage.after_publish")?;
            } else if folder::regular(&source)?.is_some() {
                fs::remove_file(&source)?;
            }
            folder::live(
                &db,
                &file.name,
                file.sha1.clone(),
                &fs::symlink_metadata(&target)?,
                !already_present,
            )?;
            db.execute(
                "DELETE FROM staged_files WHERE op_id=?1 AND idx=?2",
                params![id, file.idx],
            )?;
        }
        self.advance_marker(&db, &marker)?;
        delete_manifest(&db, id)?;
        Ok(records.len())
    }
    /// The caller checks each witness against rows in the open collection.
    pub fn recover(&self, matches: impl FnMut(&NoteReference) -> Result<bool>) -> Result<RecoveryReport> {
        self.recover_checked(matches, &|| false)
    }
    pub fn recover_checked(
        &self,
        mut matches: impl FnMut(&NoteReference) -> Result<bool>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<RecoveryReport> {
        meguri_model::faultpoint!("media.recover.before_candidates")?;
        let operations = {
            let db = self.db()?;
            let mut active = self
                .inner
                .active_stages
                .lock()
                .map_err(|_| MediaError::Database("media stage mutex poisoned".into()))?;
            active.retain(|_, stage| stage.strong_count() != 0);
            db.prepare("SELECT id,refs FROM staged_ops ORDER BY id")?
                .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
                .collect::<std::result::Result<Vec<_>, _>>()?
                .into_iter()
                .filter(|(id, _)| !active.contains_key(id))
                .collect::<Vec<_>>()
        };
        let mut report = RecoveryReport::default();
        for (id, refs) in operations {
            if cancel() {
                return Err(MediaError::Cancelled);
            }
            let refs: Vec<NoteReference> =
                serde_json::from_str(&refs).map_err(|e| MediaError::InvalidManifest(e.to_string()))?;
            let mut committed = !refs.is_empty();
            for reference in &refs {
                if !matches(reference)? {
                    committed = false;
                }
            }
            if committed {
                report.published += self.publish_stage(id)?;
            } else {
                let mut db = self.db()?;
                for file in files(&db, id)? {
                    validate(&file)?;
                    let source = self.staging_dir().join(&file.path);
                    if let Some(m) = folder::regular(&source)? {
                        self.move_to_trash_locked(
                            &mut db,
                            &file.name,
                            &folder::hash_file_cancellable(&source, || !cancel())?,
                            m.len(),
                            &source,
                            false,
                        )?;
                        report.trashed += 1;
                    }
                }
                meguri_model::faultpoint!("replace.media.initial_during_recovery")?;
                delete_manifest(&db, id)?;
            }
        }
        let mut db = self.db()?;
        let known: BTreeSet<String> = db
            .prepare("SELECT path FROM staged_files")?
            .query_map([], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        for entry in fs::read_dir(self.staging_dir())? {
            if cancel() {
                return Err(MediaError::Cancelled);
            }
            let entry = entry?;
            let Some(path) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if known.contains(&path) {
                continue;
            }
            let Some(m) = folder::regular(&entry.path())? else {
                continue;
            };
            let name = path.split_once("--").map_or(path.as_str(), |(_, name)| name);
            if !safe_component(name) {
                return Err(MediaError::InvalidManifest("invalid orphan staging name".into()));
            }
            self.move_to_trash_locked(
                &mut db,
                name,
                &folder::hash_file_cancellable(&entry.path(), || !cancel())?,
                m.len(),
                &entry.path(),
                false,
            )?;
            report.trashed += 1;
            meguri_model::faultpoint!("replace.media.initial_during_recovery")?;
        }
        Ok(report)
    }
}
