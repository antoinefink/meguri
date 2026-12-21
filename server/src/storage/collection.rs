// SPDX-License-Identifier: MIT
use super::{AccountStores, DataRoot, owned as at, root::unavailable};
use crate::{Result, Error, crypto, collection::schema};
use std::{collections::BTreeMap, fs::{self, File}, io::Read, path::{Path,PathBuf}, sync::{Arc,Mutex}};

// Reserved before any bootstrap filesystem changes, including bounded SQLite
// pages and its transient WAL. This is not a physical disk-space guarantee.
pub(crate) const INITIAL_TEMP_BYTES: u64 = 2 * 1024 * 1024;

const SCHEMA_FLOOR: &str = "normal-schema-floor";
fn schema_floor_bytes(generation: &str, minimum_usn: i32) -> String {
    format!("meguri-normal-schema-floor-v1\ngeneration={generation}\nminimum_usn={minimum_usn}\n")
}
fn schema_floor(directory: &File, generation: &str) -> Result<Option<i32>> {
    let Some(file)=at::optional_file(directory,SCHEMA_FLOOR)? else {return Ok(None);};
    let mut bytes=Vec::new();file.take(4097).read_to_end(&mut bytes)?;
    let text=std::str::from_utf8(&bytes).map_err(|_|unavailable())?;
    let prefix=format!("meguri-normal-schema-floor-v1\ngeneration={generation}\nminimum_usn=");
    let minimum=text.strip_prefix(prefix.as_str())
        .and_then(|s|s.strip_suffix('\n')).and_then(|s|s.parse::<i32>().ok())
        .filter(|n|*n>=0).ok_or_else(unavailable)?;
    if bytes!=schema_floor_bytes(generation,minimum).as_bytes() {return Err(unavailable());}
    Ok(Some(minimum))
}

pub(super) fn manifest(bytes: &[u8]) -> Result<String> {
    let text = std::str::from_utf8(bytes).map_err(|_| unavailable())?;
    let generation = text.strip_prefix("meguri-collection-v1\ngeneration=")
        .and_then(|s|s.strip_suffix('\n')).ok_or_else(unavailable)?;
    if generation != "initial" { crypto::bearer(generation).map_err(|_| unavailable())?; }
    Ok(generation.into())
}
pub(super) fn initial(s: &AccountStores, generation: &File, staging: &File) -> Result<()> {
    let path = s.generations.join("initial/collection.anki2");
    if path.try_exists()? {
        let c = schema::open(&path,false)?;
        return schema::validate(&c);
    }
    let pending = s.generations.join("initial/collection.pending");
    let existed=pending.try_exists()?;
    let file=at::open(generation,"collection.pending",false,!existed)?;
    let binding = format!("{:?}\n",at::identity(&file)?);
    file.sync_all()?;
    let binding_path=s.directory.join(".collection-staging/initial-binding");
    if binding_path.try_exists()? {
        if at::read(staging,"initial-binding")?!=binding.as_bytes() {return Err(unavailable());}
    } else {
        // A crash between exclusive creation and binding can leave only an
        // empty file: SQLite has not been called. Never adopt unknown bytes.
        if file.metadata()?.len()!=0 {return Err(unavailable());}
        at::write_new(staging,"initial-binding",binding.as_bytes())?;
    }
    let valid=existed && schema::open(&pending,false).and_then(|c|schema::validate(&c)).is_ok();
    if !valid {
        for name in ["collection.pending-wal","collection.pending-shm","collection.pending-journal"] {
            if s.generations.join("initial").join(name).try_exists()? { at::open(generation,name,false,false)?; at::unlink(generation,name)?; }
        }
        // The durable binding authorizes only this inode; keep that inode even
        // through a second interruption instead of guessing a new binding.
        file.set_len(0)?;file.sync_all()?;
        let now = time::OffsetDateTime::now_utc();
        schema::create_blank(&pending,now.unix_timestamp(),(now.unix_timestamp_nanos()/1_000_000) as i64)?;
    }
    drop(file);
    // Renaming requires all SQLite handles/sidecars closed first.
    at::publish(generation,"collection.pending","collection.anki2")?;
    schema::validate(&schema::open(&path,false)?)
}

/// A privately owned same-filesystem file. Unpublished drop removes only its
/// known children; unknown content is preserved. Activated generations survive.
pub(crate) struct Generation {
    pub path: PathBuf,
    name: String,
    directory: File,
    generations: File,
    account: File,
    keep: bool,
    file_identity: (u64,u64),
    _pin:Option<ReadPin>,
}
pub(crate) struct ReadPin {path:PathBuf,pins:Arc<Mutex<BTreeMap<PathBuf,usize>>>}
impl Drop for ReadPin {
    fn drop(&mut self) {
        if let Ok(mut pins)=self.pins.lock() {
            if let Some(count)=pins.get_mut(&self.path) {
                *count-=1;if *count==0 {pins.remove(&self.path);}
            }
        }
    }
}
impl Generation {
    pub(crate) fn name(&self) -> &str { &self.name }
    pub(crate) fn retain(&mut self) { self.keep=true; }
    pub fn writer(&self) -> Result<File> { at::open(&self.directory,"collection.anki2",false,false) }
    /// Set once on an unpublished candidate, using its new post-schema USN.
    /// This server-only marker never enters the transferable collection file.
    /// A failed/partial write cannot be published by durable()/activate().
    pub(crate) fn set_schema_floor(&self, minimum_usn:i32) -> Result<()> {
        if minimum_usn<0 || at::identity(&self.writer()?)?!=self.file_identity {return Err(unavailable());}
        at::write_new(&self.directory,SCHEMA_FLOOR,schema_floor_bytes(&self.name,minimum_usn).as_bytes())
    }
    pub fn durable(&self) -> Result<()> {
        schema_floor(&self.directory,&self.name)?;
        self.writer()?.sync_all()?;
        self.directory.sync_all()?;
        self.generations.sync_all()?;
        Ok(())
    }
    #[cfg(test)]
    pub fn activate(self) -> Result<()> { self.activate_notifying(||{}) }
    pub fn activate_notifying(mut self, boundary:impl FnOnce()) -> Result<()> {
        self.durable()?;
        crate::accounts::phase("collection_before_manifest")?;
        let pending = format!("pointer-{}",self.name);
        let bytes = format!("meguri-collection-v1\ngeneration={}\n",self.name);
        at::write_new(&self.account,&pending,bytes.as_bytes())?;
        // Any failure from rename through directory sync is uncertain. Keep
        // both generations, close collection admission, and require reopen.
        self.keep = true;
        boundary();
        at::replace(&self.account,&pending,"current-collection")?;
        crate::accounts::phase("collection_after_manifest_sync")?;
        Ok(())
    }
}
impl Drop for Generation {
    fn drop(&mut self) {
        if self.keep { return; }
        let Ok(file) = at::open(&self.directory,"collection.anki2",false,false) else { return; };
        if at::identity(&file).ok() != Some(self.file_identity) { return; }
        drop(file);
        match at::optional_file(&self.directory,SCHEMA_FLOOR) {
            Ok(Some(_))=>if at::unlink(&self.directory,SCHEMA_FLOOR).is_err() {return;},
            Ok(None)=>(),
            Err(_)=>return,
        }
        for name in ["collection.anki2-wal","collection.anki2-shm","collection.anki2-journal","collection.anki2","owner"] {
            if self.path.parent().is_some_and(|p|p.join(name).exists()) {
                if at::open(&self.directory,name,false,false).is_err() || at::unlink(&self.directory,name).is_err() { return; }
            }
        }
        // Directory removal fails harmlessly if unrelated bytes are present.
        if let Some(path) = self.path.parent() { let _ = fs::remove_dir(path); }
        let _ = self.generations.sync_all();
    }
}
impl DataRoot {
    pub(crate) fn pin_collection(&self,path:&Path)->Result<ReadPin> {
        let mut pins=self.collection_pins.lock().map_err(|_|unavailable())?;
        *pins.entry(path.to_owned()).or_default()+=1;
        Ok(ReadPin {path:path.to_owned(),pins:self.collection_pins.clone()})
    }
    pub(crate) fn recover_collection_stages(&self,id:&str)->Result<()> {
        self.validate_stores(id)?;
        self.cleanup_collection_generations(id)
    }
    /// Called with exclusive startup ownership or the account barrier. Live
    /// streaming candidates and pinned snapshot sources are never reclaimed.
    pub(crate) fn cleanup_collection_generations(&self,id:&str)->Result<()> {
        self.validate()?;
        let relative=PathBuf::from("state/accounts").join(id);
        let account=self.bound_dir(&relative,false)?;
        let current=manifest(&at::read(&account,"current-collection")?)?;
        let generations=self.bound_dir(&relative.join("generations"),false)?;
        schema_floor(&self.bound_dir(&relative.join("generations").join(&current),false)?,&current)?;
        let stores=self.stores(id)?;
        for entry in fs::read_dir(&stores.generations)? {
            let entry=entry?;
            let Some(name)=entry.file_name().to_str().map(str::to_owned) else { continue; };
            if name==current || crypto::bearer(&name).is_err() { continue; }
            let path=entry.path().join("collection.anki2");
            // Keep the short pin lock through ownership inspection/removal, so
            // a streaming candidate cannot acquire a pin between these steps.
            let pins=self.collection_pins.lock().map_err(|_|unavailable())?;
            if pins.contains_key(&path) {continue;}
            let Ok(directory)=at::dir(&generations,&name,false) else { continue; };
            let Ok(file)=at::open(&directory,"collection.anki2",false,false) else { continue; };
            let file_identity=at::identity(&file)?;
            let expected=format!("meguri-collection-stage-v1\naccount={id}\nfile={file_identity:?}\n");
            if at::read(&directory,"owner").ok().as_deref()!=Some(expected.as_bytes()) { continue; }
            drop(file);
            // The same exact owned cleanup as a cancelled request. Unknown
            // names are retained, and no wildcard or remote filename is deleted.
            let retired=relative.join("generations").join(&name);
            let directory_identity=at::identity(&directory)?;
            let generation_parent=generations.try_clone()?;let generation_account=account.try_clone()?;
            self.retire_collection_directory(&retired,directory_identity,move || {
                drop(Generation {path,name,directory,generations:generation_parent,account:generation_account,keep:false,file_identity,_pin:None});
            })?;
            drop(pins);
        }
        Ok(())
    }
    pub(crate) fn collection_path(&self, id: &str) -> Result<PathBuf> {
        self.validate()?;
        let relative = PathBuf::from("state/accounts").join(id);
        let account = self.bound_dir(&relative,false)?;
        let name = manifest(&at::read(&account,"current-collection")?)?;
        let directory=self.bound_dir(&relative.join("generations").join(&name),false)?;
        schema_floor(&directory,&name)?;
        Ok(self.stores(id)?.generations.join(name).join("collection.anki2"))
    }
    /// Caller holds the account publication barrier through start admission.
    pub(crate) fn collection_schema_floor(&self,id:&str)->Result<Option<i32>> {
        self.validate()?;
        self.stores(id)?;
        let relative=PathBuf::from("state/accounts").join(id);
        let account=self.bound_dir(&relative,false)?;
        let name=manifest(&at::read(&account,"current-collection")?)?;
        let directory=self.bound_dir(&relative.join("generations").join(&name),false)?;
        schema_floor(&directory,&name)
    }
    pub(crate) fn stage_collection(&self,id: &str) -> Result<Generation> {
        self.validate()?;
        let stores = self.stores(id)?;
        let relative = PathBuf::from("state/accounts").join(id);
        let account = self.bound_dir(&relative,false)?;
        let generations = self.bound_dir(&relative.join("generations"),false)?;
        let name = crypto::random_token()?;
        let directory = at::dir(&generations,&name,true)?;
        let file = at::open(&directory,"collection.anki2",false,true)?;
        let file_identity = at::identity(&file)?;
        let owner = format!("meguri-collection-stage-v1\naccount={id}\nfile={file_identity:?}\n");
        let path=stores.generations.join(&name).join("collection.anki2");
        let pin=self.pin_collection(&path)?;
        let generation=Generation {path, name,directory,generations,account,keep:false,file_identity,_pin:Some(pin)};
        at::write_new(&generation.directory,"owner",owner.as_bytes())?;
        Ok(generation)
    }
}

/// Exact SQLite logical size from a read snapshot; caller holds target barrier.
pub(crate) fn storage(root: &DataRoot, id: &str, media_bytes: u64) -> Result<crate::accounts::AccountStorage> {
    let path = root.collection_path(id)?;
    let mut c = crate::collection::schema::open(&path, false)?;
    let tx = c.transaction()?;
    // Establish one read snapshot before reading both PRAGMAs.
    tx.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get::<_, i64>(0))?;
    let pages: i64 = tx.pragma_query_value(None, "page_count", |r| r.get(0))?;
    let page_size: i64 = tx.pragma_query_value(None, "page_size", |r| r.get(0))?;
    let pages = u64::try_from(pages).map_err(|_| Error::new("storage_unavailable"))?;
    let page_size = u64::try_from(page_size).map_err(|_| Error::new("storage_unavailable"))?;
    let collection_bytes = pages.checked_mul(page_size)
        .filter(|n| *n > 0).ok_or(Error::new("storage_unavailable"))?;
    let total_bytes = collection_bytes.checked_add(media_bytes)
        .ok_or(Error::new("storage_unavailable"))?;
    Ok(crate::accounts::AccountStorage { collection_bytes, media_bytes, total_bytes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt,symlink};

    fn account() -> (tempfile::TempDir,DataRoot,String) {
        let temp=tempfile::tempdir().unwrap();
        let mut root=DataRoot::acquire(&temp.path().join("owner"),true).unwrap();root.init().unwrap();
        let id=crypto::random_token().unwrap();
        let budget=crate::limits::TempBudget::new(std::num::NonZeroU64::new(INITIAL_TEMP_BYTES+4096).unwrap());
        root.provision(&id,&budget).unwrap();
        (temp,root,id)
    }
    fn candidate(root:&DataRoot,id:&str)->Generation {
        let generation=root.stage_collection(id).unwrap();
        schema::create_blank(&generation.path,123,456).unwrap();
        generation
    }

    #[test]
    fn schema_floor_is_durable_private_and_specific_to_one_generation() {
        let (temp,root,id)=account();
        assert_eq!(root.collection_schema_floor(&id).unwrap(),None);
        let generation=candidate(&root,&id);
        let path=generation.path.clone();
        assert!(generation.set_schema_floor(-1).is_err());
        generation.set_schema_floor(7).unwrap();
        let marker=path.parent().unwrap().join(SCHEMA_FLOOR);
        assert_eq!(fs::metadata(&marker).unwrap().permissions().mode() & 0o777,0o600);
        assert!(generation.set_schema_floor(0).is_err());
        generation.activate().unwrap();
        assert_eq!(root.collection_schema_floor(&id).unwrap(),Some(7));
        root.validate_stores(&id).unwrap();
        drop(root);
        let root=DataRoot::acquire(&temp.path().join("owner"),false).unwrap();
        root.recover_collection_stages(&id).unwrap();
        assert_eq!(root.collection_path(&id).unwrap(),path);
        assert_eq!(root.collection_schema_floor(&id).unwrap(),Some(7));

        let replacement=candidate(&root,&id);
        replacement.activate().unwrap();
        assert_eq!(root.collection_schema_floor(&id).unwrap(),None);
        root.cleanup_collection_generations(&id).unwrap();
        assert!(!marker.exists());
        assert!(!path.parent().unwrap().exists());
    }

    #[test]
    fn schema_floor_stage_drop_and_recovery_remove_only_known_private_children() {
        let (_temp,root,id)=account();
        let generation=candidate(&root,&id);
        generation.set_schema_floor(3).unwrap();
        let directory=generation.path.parent().unwrap().to_owned();
        drop(generation);
        assert!(!directory.exists());

        let mut generation=candidate(&root,&id);
        generation.set_schema_floor(4).unwrap();
        let directory=generation.path.parent().unwrap().to_owned();
        at::write_new(&generation.directory,"unrelated",b"preserve these synthetic bytes").unwrap();
        generation.retain();drop(generation);
        root.cleanup_collection_generations(&id).unwrap();
        assert_eq!(fs::read(directory.join("unrelated")).unwrap(),b"preserve these synthetic bytes");
        assert!(!directory.join(SCHEMA_FLOOR).exists());
        assert!(!directory.join("collection.anki2").exists());
    }

    #[test]
    fn malformed_or_foreign_schema_floor_cannot_be_published() {
        let (_temp,root,id)=account();
        let source=candidate(&root,&id);source.set_schema_floor(8).unwrap();
        let foreign=at::read(&source.directory,SCHEMA_FLOOR).unwrap();
        for bytes in [Vec::new(),b"broken".to_vec(),foreign,vec![b'x';4097]] {
            let generation=candidate(&root,&id);
            at::write_new(&generation.directory,SCHEMA_FLOOR,&bytes).unwrap();
            assert_eq!(generation.durable().unwrap_err().code,"storage_unavailable");
            assert!(generation.activate().is_err());
            assert_eq!(root.collection_schema_floor(&id).unwrap(),None);
        }
    }

    #[test]
    fn invalid_current_marker_fails_closed_in_reads_and_startup_cleanup() {
        let (_temp,root,id)=account();
        let generation=candidate(&root,&id);generation.set_schema_floor(5).unwrap();
        let marker=generation.path.parent().unwrap().join(SCHEMA_FLOOR);
        generation.activate().unwrap();
        fs::write(&marker,b"truncated").unwrap();
        assert_eq!(root.collection_schema_floor(&id).unwrap_err().code,"storage_unavailable");
        assert!(root.collection_path(&id).is_err());
        assert!(root.recover_collection_stages(&id).is_err());
    }

    #[test]
    fn unsafe_marker_entries_are_neither_absent_nor_cleanup_authority() {
        let (temp,root,id)=account();
        let target=temp.path().join("preserve");
        fs::write(&target,b"unrelated synthetic bytes").unwrap();
        fs::set_permissions(&target,fs::Permissions::from_mode(0o600)).unwrap();
        for kind in ["symlink","hardlink","directory","permissions"] {
            let generation=candidate(&root,&id);
            let directory=generation.path.parent().unwrap().to_owned();
            let marker=directory.join(SCHEMA_FLOOR);
            match kind {
                "symlink"=>symlink(&target,&marker).unwrap(),
                "hardlink"=>fs::hard_link(&target,&marker).unwrap(),
                "directory"=>fs::create_dir(&marker).unwrap(),
                _=>{at::write_new(&generation.directory,SCHEMA_FLOOR,b"private").unwrap();fs::set_permissions(&marker,fs::Permissions::from_mode(0o644)).unwrap();},
            }
            assert!(schema_floor(&generation.directory,generation.name()).is_err());
            assert!(generation.set_schema_floor(6).is_err());
            assert!(generation.durable().is_err());
            drop(generation);
            assert!(fs::symlink_metadata(&marker).is_ok());
            assert!(directory.join("collection.anki2").exists());
            assert_eq!(fs::read(&target).unwrap(),b"unrelated synthetic bytes");
        }
    }
}
