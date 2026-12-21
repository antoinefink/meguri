// SPDX-License-Identifier: MIT
//! M8 acquisition and ephemeral machine staging. Never diagnose input metadata.
mod download;
mod format;
use super::*;
use crate::{accounts, mcp_transport::inputs::{FileInput, UploadInput}, media};
use std::{collections::{BTreeMap, BTreeSet}, sync::{Mutex, Weak, atomic::{AtomicBool, Ordering}}};
use tokio::sync::{Notify, Semaphore, OwnedSemaphorePermit};

pub(crate) const FILE_BYTES: usize = 8 * 1024 * 1024;
const TOTAL_BYTES: usize = 16 * 1024 * 1024;
pub(super) const STAGED_BYTES: usize = 256 * 1024 * 1024;
pub(super) const ACCOUNT_SLOTS: usize = 2048;
pub(super) const GLOBAL_SLOTS: usize = 4096;
const BATCH_FILES: usize = 100;
const UPLOAD_WORKERS: usize = 4;
fn unavailable() -> Error { Error::new("attachment_unavailable") }
fn invalid() -> Error { Error::new("attachment_invalid") }

#[derive(Clone)]
pub(crate) struct Validated {
    pub bytes: axum::body::Bytes,
    pub name: String,
    pub sha1: String,
    pub sha256: Vec<u8>,
    extension: &'static str,
}
impl Validated {
    pub(super) fn preview_mime(&self) -> Option<&'static str> {
        Some(match self.extension {
            "png" => "image/png", "jpg" => "image/jpeg", "gif" => "image/gif", "webp" => "image/webp",
            "mp3" => "audio/mpeg", "wav" => "audio/wav", "ogg" => "audio/ogg", "m4a" => "audio/mp4", "flac" => "audio/flac",
            _ => return None,
        })
    }
    pub(super) fn new(bytes: impl Into<axum::body::Bytes>) -> Result<Self> {
        use sha2::Digest;
        let bytes: axum::body::Bytes = bytes.into();
        if bytes.is_empty() || bytes.len() > FILE_BYTES { return Err(invalid()); }
        let extension = format::detect(&bytes).ok_or_else(invalid)?;
        let digest = sha2::Sha256::digest(&bytes);
        Ok(Self { name:format!("meguri-{}.{}", media::blobs::hex(&digest), extension),
            sha1:media::blobs::hex(&sha1::Sha1::digest(&bytes)), sha256:digest.to_vec(),
            extension, bytes })
    }
    fn reference(&self) -> String {
        match self.extension {
            "pdf" => format!("<a href=\"{0}\">Open PDF</a><object data=\"{0}\" hidden></object>", self.name),
            "ogg" => format!("<audio controls src=\"{}\"></audio>", self.name),
            "mp3" | "wav" | "flac" | "aac" | "m4a" | "aiff" | "aifc" | "caf" => format!("[sound:{}]", self.name),
            _ => format!("<img src=\"{}\">", self.name),
        }
    }
}
#[derive(Clone)]
struct Record {
    authority: oauth::Authority,
    path: PathBuf,
    expires: i64,
    content: Option<Arc<Validated>>,
}
pub(crate) struct Uploads {
    records: Mutex<BTreeMap<[u8;32], Record>>,
    capacity: Arc<Semaphore>,
    cleanup_running: AtomicBool,
    cleanup_wake: Arc<Notify>,
    #[cfg(test)]
    pub(super) staged_byte_limit: std::sync::atomic::AtomicUsize,
}
impl Default for Uploads {
    fn default() -> Self { Self { records:Mutex::new(BTreeMap::new()), capacity:Arc::new(Semaphore::new(UPLOAD_WORKERS)),
        cleanup_running:AtomicBool::new(false), cleanup_wake:Arc::new(Notify::new()),
        #[cfg(test)]
        staged_byte_limit:std::sync::atomic::AtomicUsize::new(STAGED_BYTES),
    } }
}
impl Uploads {
    fn slot(&self) -> Result<OwnedSemaphorePermit> {
        self.capacity.clone().try_acquire_owned().map_err(|_| mcp::busy())
    }
    fn byte_limit(&self) -> usize {
        #[cfg(test)]
        { self.staged_byte_limit.load(Ordering::Relaxed) }
        #[cfg(not(test))]
        { STAGED_BYTES }
    }
    // Called with records locked. One timer per registry, including when many
    // batches are issued and consumed before their original expiry.
    fn start_cleanup(self: &Arc<Self>) {
        if self.cleanup_running.swap(true,Ordering::Relaxed) { self.cleanup_wake.notify_one(); return; }
        let weak: Weak<Self> = Arc::downgrade(self);
        let wake = self.cleanup_wake.clone();
        tokio::spawn(async move {
            loop {
                let delay = {
                    let Some(store) = weak.upgrade() else { return; };
                    let Ok(mut records) = store.records.lock() else { return; };
                    let now = accounts::now();
                    records.retain(|_,r|r.expires > now);
                    match records.values().map(|r|r.expires).min() {
                        Some(expires) => Duration::from_secs((expires-now) as u64),
                        None => { store.cleanup_running.store(false,Ordering::Relaxed); return; }
                    }
                };
                tokio::select! {
                    _ = tokio::time::sleep(delay) => {},
                    _ = wake.notified() => {},
                }
            }
        });
    }
    fn acquire(&self, original: &oauth::Authority, path: &Path, id: &str) -> Result<(Arc<Validated>, ([u8;32],Record))> {
        let key = upload_key(id)?;
        let record = self.read(&key)?;
        if !record.authority.same_upload_binding(original) || record.path != path { return Err(unavailable()); }
        let content = record.content.clone().ok_or_else(unavailable)?;
        Ok((content,(key,record)))
    }
    fn consume(&self, redeemed: &[([u8;32],Record)]) {
        // Publication already committed. Release cannot turn success into an
        // error, and runs in the same uncancellable serialized worker.
        let mut records = self.records.lock().unwrap_or_else(|e|e.into_inner());
        for (key,_) in redeemed { records.remove(key); }
        self.cleanup_wake.notify_one();
    }
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn expire_fixture(&self, id: &str) {
        self.records.lock().unwrap().get_mut(&upload_key(id).unwrap()).unwrap().expires = accounts::now() - 1;
    }
    fn read(&self, key: &[u8;32]) -> Result<Record> {
        let mut records = self.records.lock().map_err(|_| unavailable())?;
        // A batch rechecks only its own keys under publication coordination.
        // Registry-wide expiry belongs to issuance, staging and the timer.
        if records.get(key).is_some_and(|r|r.expires <= accounts::now()) { records.remove(key); }
        records.get(key).cloned().ok_or_else(unavailable)
    }
    fn check(&self, key: &[u8;32], expected: &Record) -> Result<()> {
        let current = self.read(key)?;
        if current.expires != expected.expires || current.path != expected.path
            || !current.authority.same_upload_binding(&expected.authority)
            || !match (&current.content, &expected.content) {
                (Some(a), Some(b)) => Arc::ptr_eq(a,b), (None,None) => true, _ => false,
            } { return Err(unavailable()); }
        Ok(())
    }
}
fn upload_key(id: &str) -> Result<[u8;32]> {
    crypto::bearer(id).map_err(|_| unavailable())?;
    Ok(crypto::digest(id.as_bytes()))
}
pub(super) struct Pinned {
    pub(super) path: PathBuf,
    // Captured with the original authority's data epoch and publication under
    // the target barrier. Never resolve an account media path after acquisition.
    media: std::fs::File,
    _pin: ReadPin,
    _media_work: Arc<accounts::MediaWork>,
}
impl McpService {
    async fn fetch_direct(&self, url: &str, maximum: usize) -> Result<Vec<u8>> {
        if maximum == 0 { return Err(invalid()); }
        #[cfg(test)]
        if let Some(fixture) = &self.direct_fixture {
            download::target(url)?;
            return fixture(url);
        }
        download::fetch(url,maximum).await
    }
    async fn pin(&self, original: oauth::Authority) -> Result<Pinned> {
        let barrier = self.service.mcp_publication_barrier(&original).await?;
        let work = barrier.media_work().await;
        let guard = barrier.try_enter().ok_or_else(mcp::busy)?;
        self.service.metadata.files(move |root| {
            let _held = (barrier, guard);
            check_oauth(root, &original, true)?;
            let path = root.collection_path(original.account_id())?;
            let pin = root.pin_collection(&path)?;
            let media = root.media_directory(original.account_id())?;
            Ok(Pinned { path, media, _pin:pin, _media_work:work })
        }).await
    }
    pub(crate) async fn prepare_media_upload(&self, original: oauth::Authority) -> Result<(String,String,i64)> {
        let (mut ids,url,expires) = self.prepare_media_uploads(original,1).await?;
        Ok((ids.remove(0),url,expires))
    }
    pub(crate) async fn prepare_media_uploads(&self, original: oauth::Authority, count: usize) -> Result<(Vec<String>,String,i64)> {
        if !(1..=BATCH_FILES).contains(&count) { return Err(invalid()); }
        let mut ids = Vec::with_capacity(count);
        let mut keys = BTreeSet::new();
        for _ in 0..count {
            let id = crypto::random_token()?;
            if !keys.insert(upload_key(&id)?) { return Err(Error::new("storage_unavailable")); }
            ids.push(id);
        }
        // Issuance needs neither a media lease nor a collection pin/write. One
        // bounded wait, followed by live authority/path resolution and insertion.
        let barrier = self.service.mcp_publication_barrier(&original).await?;
        let guard = tokio::time::timeout(Duration::from_secs(2),barrier.enter()).await.map_err(|_|mcp::busy())?;
        let store = self.service.mcp_uploads.clone();
        let expires = self.service.metadata.files(move |root| {
            let _held = (barrier,guard);
            check_oauth(root,&original,true)?;
            let path = root.collection_path(original.account_id())?;
            let mut records = store.records.lock().map_err(|_|unavailable())?;
            let now = accounts::now();
            records.retain(|_,r|r.expires > now);
            if records.len()+count > GLOBAL_SLOTS || records.values().filter(|r|r.authority.account_id() == original.account_id()).count()+count > ACCOUNT_SLOTS {
                return Err(Error::new("upload_capacity"));
            }
            if keys.iter().any(|key|records.contains_key(key)) { return Err(Error::new("storage_unavailable")); }
            let expires = now + 600;
            for key in keys { records.insert(key,Record { authority:original.clone(),path:path.clone(),expires,content:None }); }
            store.start_cleanup();
            Ok(expires)
        }).await?;
        Ok((ids,format!("{}/api/mcp/media-upload",self.service.config.origin()),expires))
    }
    pub(crate) async fn store_media(&self, original: oauth::Authority, upload_ids: Vec<String>, name_stems: Option<Vec<String>>) -> Result<Vec<String>> {
        let original = original.require(crate::mcp_transport::Access::Manage)?;
        if !(1..=BATCH_FILES).contains(&upload_ids.len()) || upload_ids.iter().collect::<BTreeSet<_>>().len() != upload_ids.len()
            || name_stems.as_ref().is_some_and(|stems|stems.len() != upload_ids.len() || stems.iter().any(|stem|!valid_stem(stem))) {
            return Err(invalid());
        }
        let permit = self.service.mcp_uploads.slot()?;
        let pinned = self.pin(original.clone()).await?;
        let mut acquired = Vec::with_capacity(upload_ids.len());
        let mut redeemed = Vec::with_capacity(upload_ids.len());
        let mut total = 0usize;
        for (index,id) in upload_ids.iter().enumerate() {
            let (mut content,record) = self.service.mcp_uploads.acquire(&original,&pinned.path,id)?;
            total = total.checked_add(content.bytes.len()).filter(|n|*n <= STAGED_BYTES).ok_or_else(invalid)?;
            if let Some(stems) = &name_stems {
                // Bytes::clone shares the staged allocation, including when the
                // same payload is published with several different suffixes.
                let mut named = (*content).clone();
                named.name = format!("meguri-{}-{}.{}",media::blobs::hex(&named.sha256),stems[index],named.extension);
                content = Arc::new(named);
            }
            acquired.push(content); redeemed.push(record);
        }
        let root = self.service.metadata.owner();
        let id = original.account_id().to_owned();
        let directory = pinned.media.try_clone()?;
        let budget = self.service.temp.clone();
        let preparing = pinned._media_work.clone();
        let (names,mut prepared,permit,_preparing) = self.service.metadata.files(move |_| {
            let names = acquired.iter().map(|v|v.name.clone()).collect::<Vec<_>>();
            let prepared = media::prepare_insert_in(&root,&id,directory,unique_media(acquired)?,budget)?;
            Ok((names,prepared,permit,preparing))
        }).await?;
        self.service.pause("mcp_media_prepared").await;
        let store = self.service.mcp_uploads.clone();
        self.execute_pinned(original,true,Some(pinned),move |_,_,a| {
            let _permit = permit;
            // Honor the same retained native writer and completion fences as
            // note writes, without opening or mutating the collection database.
            let held = mcp::Authority::admit(a,true)?;
            mcp::Authority::recheck(a,&held)?;
            for (key,record) in &redeemed { store.check(key,record)?; }
            media::install_insert(&a.held.root,&a.original,&mut prepared)?;
            store.consume(&redeemed);
            Ok(names)
        }).await
    }
    pub(super) async fn write_with_media(&self, original: oauth::Authority,
        files: Option<Vec<FileInput>>, fields: Option<Vec<String>>, uploads: Option<Vec<UploadInput>>,
        operation: impl FnOnce(&Backend, &Path, &CollectionAuthority, &[(String,String)], &mut dyn FnMut() -> Result<()>) -> Result<WriteResult> + Send + 'static,
    ) -> Result<WriteResult> {
        // Bounded before DNS, allocations or filesystem work, even if called outside transport.
        crate::mcp_transport::inputs::validate_attachments(&files,&fields,&uploads).map_err(|_| invalid())?;
        if files.is_some() && !oauth::direct_file_client(&original) {
            return Err(unavailable().with_mcp_detail(Detail::AttachmentClient));
        }
        let mut permit = self.service.mcp_uploads.slot()?;
        let pinned = self.pin(original.clone()).await?;
        let mut acquired = Vec::new();
        // One deadline for all DNS and downloads in this call, including partial failures.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        let mut total = 0usize;
        for (file,field) in files.unwrap_or_default().into_iter().zip(fields.unwrap_or_default()) {
            let bytes = tokio::time::timeout_at(deadline,self.fetch_direct(&file.download_url,FILE_BYTES.min(TOTAL_BYTES-total)))
                .await.map_err(|_| unavailable().with_mcp_detail(Detail::AttachmentTimeout))??;
            total = total.checked_add(bytes.len()).filter(|n|*n <= TOTAL_BYTES).ok_or_else(invalid)?;
            let validated = self.service.metadata.files(move |_| Ok((Arc::new(Validated::new(bytes)?),permit))).await?;
            permit = validated.1;
            acquired.push((field,validated.0));
        }
        let mut redeemed = Vec::new();
        for upload in uploads.unwrap_or_default() {
            let (content,record) = self.service.mcp_uploads.acquire(&original,&pinned.path,&upload.upload_id)?;
            total = total.checked_add(content.bytes.len()).filter(|n|*n <= TOTAL_BYTES).ok_or_else(invalid)?;
            acquired.push((upload.field,content)); redeemed.push(record);
        }
        let root = self.service.metadata.owner();
        let id = original.account_id().to_owned();
        let budget = self.service.temp.clone();
        let directory = pinned.media.try_clone()?;
        let preparing=pinned._media_work.clone();
        let (references, mut prepared, permit, _preparing) = self.service.metadata.files(move |_| {
            let references = acquired.iter().map(|(field,v)|(field.clone(),v.reference())).collect::<Vec<_>>();
            let unique = unique_media(acquired.into_iter().map(|(_,content)|content))?;
            let prepared = media::prepare_insert_in(&root,&id,directory,unique,budget)?;
            Ok((references,prepared,permit,preparing))
        }).await?;
        self.service.pause("mcp_media_prepared").await;
        let store = self.service.mcp_uploads.clone();
        self.execute_pinned(original, true, Some(pinned), move |backend,path,a| {
            let _permit = permit;
            let mut install = || {
                // Already holding the sole account barrier and collection transaction.
                a.check()?;
                for (key,record) in &redeemed { store.check(key,record)?; }
                media::install_insert(&a.held.root,&a.original,&mut prepared)
            };
            operation(backend,path,a,&references,&mut install)
        }).await
    }
}
impl Service {
    pub(crate) fn media_upload_slot(&self) -> Result<OwnedSemaphorePermit> { self.mcp_uploads.slot() }
    pub(crate) fn pending_media_upload(&self, id: &str) -> bool {
        let Ok(key) = upload_key(id) else { return false; };
        self.mcp_uploads.records.lock().ok().is_some_and(|records| {
            records.get(&key).is_some_and(|record| record.expires > accounts::now() && record.content.is_none())
        })
    }
    pub(crate) async fn check_media_upload(&self, id: &str) -> Result<()> {
        let key = upload_key(id).map_err(|_| Error::new("capability_invalid"))?;
        let record = self.mcp_uploads.read(&key).map_err(|_| Error::new("capability_invalid"))?;
        if record.content.is_some() { return Err(Error::new("capability_invalid")); }
        let store = self.mcp_uploads.clone();
        self.metadata.files(move |root| {
            let checked = check_upload(root,&record);
            if checked.as_ref().is_err_and(|e|e.code == "capability_invalid") {
                let mut records = store.records.lock().map_err(|_| unavailable())?;
                // A concurrent POST may have staged this ID after our read.
                // Never remove that content or evict on a transient failure.
                if records.get(&key).is_some_and(|r|r.content.is_none()) { records.remove(&key); }
            }
            checked
        }).await
    }
    pub(crate) async fn accept_media_upload(&self, id: String, bytes: Vec<u8>, permit: OwnedSemaphorePermit) -> Result<()> {
        let key = upload_key(&id).map_err(|_| Error::new("capability_invalid"))?;
        let record = self.mcp_uploads.read(&key).map_err(|_| Error::new("capability_invalid"))?;
        let (content,permit) = self.metadata.files(move |_| Ok((Arc::new(Validated::new(bytes)?),permit))).await?;
        self.pause("mcp_upload_before_commit").await;
        let barrier = self.barriers.get(record.authority.account_id())?;
        let guard = tokio::time::timeout(Duration::from_secs(2),barrier.enter()).await.map_err(|_|mcp::busy())?;
        let store = self.mcp_uploads.clone();
        self.metadata.files(move |root| {
            let _held = (permit,barrier,guard);
            check_upload(root,&record)?;
            store.check(&key,&record).map_err(|_| Error::new("capability_invalid"))?;
            let mut records = store.records.lock().map_err(|_| unavailable())?;
            records.retain(|_,r|r.expires > accounts::now());
            let used = records.values().filter_map(|r|r.content.as_ref()).map(|v|v.bytes.len()).sum::<usize>();
            if !fits_staged_bytes(used,content.bytes.len(),store.byte_limit()) { return Err(Error::new("upload_capacity")); }
            let r = records.get_mut(&key).ok_or(Error::new("capability_invalid"))?;
            if r.content.is_some() || r.expires <= accounts::now() { return Err(Error::new("capability_invalid")); }
            r.content = Some(content);
            Ok(())
        }).await
    }
}
pub(super) fn fits_staged_bytes(used: usize, added: usize, limit: usize) -> bool {
    used.checked_add(added).is_some_and(|total|total <= limit)
}
fn valid_stem(stem: &str) -> bool {
    (1..=48).contains(&stem.len()) && stem.as_bytes()[0].is_ascii_alphanumeric() && stem.bytes().all(|b|b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b,b'_'|b'-'))
}
fn unique_media(values: impl IntoIterator<Item=Arc<Validated>>) -> Result<Vec<Arc<Validated>>> {
    let mut unique = BTreeMap::<String,Arc<Validated>>::new();
    for content in values {
        match unique.entry(content.name.clone()) {
            std::collections::btree_map::Entry::Occupied(prior) => {
                if prior.get().bytes != content.bytes { return Err(Error::new("attachment_conflict")); }
            }
            std::collections::btree_map::Entry::Vacant(slot) => { slot.insert(content); }
        }
    }
    Ok(unique.into_values().collect())
}
fn check_upload(root: &DataRoot, record: &Record) -> Result<()> {
    let mut c = storage::inspect(root.database())?;
    let tx = c.transaction()?;
    oauth::check_upload_binding(&tx,&record.authority)?;
    if record.expires <= accounts::now() || record.content.is_some()
        || root.collection_path(record.authority.account_id())? != record.path { return Err(Error::new("capability_invalid")); }
    Ok(())
}

#[cfg(test)]
mod reference_tests {
    use super::super::attachment_formats as fixtures;
    #[test]
    fn references_use_detected_type() {
        use crate::mcp_service::attachments::Validated;
        for (bytes, extension, template) in [
            (fixtures::gif(), "gif", "<img src=\"NAME\">"),
            (fixtures::wav(), "wav", "[sound:NAME]"),
            (
                fixtures::ogg(true),
                "ogg",
                "<audio controls src=\"NAME\"></audio>",
            ),
            (
                fixtures::pdf(),
                "pdf",
                "<a href=\"NAME\">Open PDF</a><object data=\"NAME\" hidden></object>",
            ),
        ] {
            let value = Validated::new(bytes.clone()).unwrap();
            assert_eq!(value.bytes, bytes);
            assert!(value.name.ends_with(&format!(".{extension}")));
            assert_eq!(value.reference(), template.replace("NAME", &value.name));
            assert_eq!(value.name, Validated::new(bytes).unwrap().name);
        }
    }
    #[test]
    fn preview_mime_is_a_narrow_subset_of_attachment_types() {
        use super::Validated;
        for (bytes,mime) in [(fixtures::gif(),Some("image/gif")),(fixtures::webp(),Some("image/webp")),
            (fixtures::wav(),Some("audio/wav")),(fixtures::ogg(true),Some("audio/ogg")),
            (fixtures::flac(),Some("audio/flac")),(fixtures::m4a(false),Some("audio/mp4")),
            (fixtures::pdf(),None),(fixtures::adts(),None),(fixtures::aiff(false),None),
            (fixtures::caf(),None),(fixtures::heif(b"avif"),None)] {
            assert_eq!(Validated::new(bytes).unwrap().preview_mime(),mime);
        }
    }
}
