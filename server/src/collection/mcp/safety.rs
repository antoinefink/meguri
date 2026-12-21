// SPDX-License-Identifier: MIT
//! Native M12 safety storage. The integration adapter must gate destructive
//! modes on executed recovery qualification; this module alone enables none.
//!
//! Capture is heavy work outside publication/MCP admission. The adapter retains
//! its media-work lease and bounded worker through capture, then checks its own
//! collection baseline plus `verify` under final publication admission. Never
//! reuse an already-open metadata read transaction for final revalidation.
//! Account deletion/reset removes this database with the validated account dir.
#![cfg(meguri_native_server)]

use crate::{DataRoot, Error, Result, crypto, storage::owned as at};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs::File, io::{Read, Write}, path::PathBuf, time::{Duration, Instant}};

mod recovery;
pub use recovery::{OperatorRequest, operator};
#[cfg(test)]
mod tests;
#[cfg(test)]
mod provisional_tests;

pub const RETENTION_SECONDS: i64 = 7 * 86400;
const PREVIEW_REUSE_SECONDS: i64 = 6 * 86400;
pub const MAX_COLLECTION_BYTES: usize = 64 * 1024 * 1024;
const INLINE_MEDIA_BYTES: usize = 64 * 1024 * 1024;
const INLINE_MEDIA_NAMES: usize = 1024;
const INLINE_MANIFEST_BYTES: usize = 1024 * 1024;
pub const MAX_MEDIA_BYTES: usize = 8 * 1024 * 1024 * 1024;
const MAX_FILE_BYTES: usize = 100 * 1024 * 1024;
pub const MAX_MANIFEST_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_MEDIA_NAMES: usize = 100_000; // Includes tombstones and aliases.
pub const MAX_POINTS: usize = 16;
// Inline payloads and reference manifests are mutually exclusive. Keep the
// original point/rollback allowance while bounding each representation below.
pub const MAX_POINT_BYTES: usize = MAX_COLLECTION_BYTES + INLINE_MEDIA_BYTES + INLINE_MANIFEST_BYTES;
// Preserve the larger capture/manifest memory bound independently of disk
// retention capacity, including complete payload verification during reuse.
const PREVIEW_MEMORY_BYTES: usize = 2 * (MAX_COLLECTION_BYTES + INLINE_MEDIA_BYTES + MAX_MANIFEST_BYTES);
pub const MAX_STORED_BYTES: usize = 512 * 1024 * 1024;
// DELETE journaling bounds the main file and rollback journal independently.
// One writer per account; no WAL, monotone-read PRAGMA or checkpoint in verify.
pub const MAX_DATABASE_BYTES: usize = 576 * 1024 * 1024;
pub const MAX_WORK_SECONDS: u64 = 180;
// Only the authenticated, stopped-service operator receives the longer budget.
const MAX_RECOVERY_SECONDS: u64 = 30 * 60;
// A smaller reservation must constrain SQLite itself, including initialization,
// migration and expired-preview reclamation; it is never just an accounting hint.
const SMALL_PREVIEW_DATABASE_BYTES: usize = 128 * 1024 * 1024;
pub(crate) struct PreviewReservation {
    database_bytes: usize,
    _disk: crate::limits::TempReservation,
    _memory: crate::limits::TempReservation,
}
pub(crate) fn reserve_preview(budget: &crate::limits::TempBudget, collection_bytes: u64) -> Result<PreviewReservation> {
    if collection_bytes == 0 || collection_bytes > MAX_COLLECTION_BYTES as u64 { return Err(unavailable()); }
    let memory = budget.reserve(PREVIEW_MEMORY_BYTES as u64)?;
    for database_bytes in [MAX_DATABASE_BYTES, SMALL_PREVIEW_DATABASE_BYTES] {
        // Bound both main DB and rollback journal, with per-page framing and
        // header/mapping margin using the smallest supported SQLite page size.
        // The extra snapshot is the exact, immutable collection input size.
        let disk = crate::collection::schema::snapshot_reservation_bytes((database_bytes/512) as i64,512)
            .and_then(|n|n.checked_add(collection_bytes)).ok_or_else(unavailable)?;
        if let Ok(disk) = budget.reserve(disk) {
            return Ok(PreviewReservation {database_bytes,_disk:disk,_memory:memory});
        }
    }
    Err(unavailable())
}

const SCHEMA: &str = "
CREATE TABLE owner(account TEXT PRIMARY KEY,device TEXT NOT NULL,inode TEXT NOT NULL);
CREATE TABLE points(id TEXT PRIMARY KEY,created INTEGER NOT NULL,expires INTEGER NOT NULL,
 publication TEXT NOT NULL,epoch INTEGER NOT NULL,credential INTEGER NOT NULL,
 media_usn INTEGER NOT NULL,generation TEXT NOT NULL,size INTEGER NOT NULL,
 digest BLOB NOT NULL,manifest BLOB NOT NULL,collection BLOB NOT NULL);
CREATE TABLE media(point TEXT NOT NULL REFERENCES points(id) ON DELETE CASCADE,
 name TEXT NOT NULL,bytes BLOB NOT NULL,PRIMARY KEY(point,name)) WITHOUT ROWID;
PRAGMA user_version=1;
";
// Absence is durable, including every point predating this table. Only new
// preview captures acquire a marker. Retention updates by offline recovery also
// claim a point, even when max(expires, deadline) leaves its value unchanged.
const PREVIEW_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS preview_points(
 point TEXT PRIMARY KEY REFERENCES points(id) ON DELETE CASCADE,
 too_old INTEGER NOT NULL);
CREATE TRIGGER IF NOT EXISTS retain_preview_point AFTER UPDATE OF expires ON points
 BEGIN DELETE FROM preview_points WHERE point=NEW.id; END;
";

// Version 2 prevents older operators from mistaking reference points for inline
// payloads. A point and its account-wide GC pin are committed atomically. Keep
// pins until the point row is reclaimed, including expired recovery evidence.
const REFERENCE_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS referenced_points(
 point TEXT PRIMARY KEY REFERENCES points(id) ON DELETE CASCADE) WITHOUT ROWID;
PRAGMA user_version=2;
";

fn unavailable() -> Error { Error::new("safety_unavailable") }
fn conflict() -> Error { Error::new("safety_conflict") }
fn now() -> i64 { time::OffsetDateTime::now_utc().unix_timestamp() }
fn hash(bytes: &[u8]) -> Vec<u8> { Sha256::digest(bytes).to_vec() }
fn sql_size(value: i64) -> Result<usize> { usize::try_from(value).map_err(|_| unavailable()) }
fn sql_integer(value: usize) -> Result<i64> { i64::try_from(value).map_err(|_| unavailable()) }
#[derive(Clone, Copy)]
struct Deadline { start: Instant, seconds: u64 }
fn check_deadline(deadline: Deadline) -> Result<()> {
    if deadline.start.elapsed() > Duration::from_secs(deadline.seconds) { Err(unavailable()) } else { Ok(()) }
}
fn relative(account: &str) -> PathBuf { PathBuf::from("state/accounts").join(account) }
fn generation(root: &DataRoot, account: &str) -> Result<String> {
    root.collection_path(account)?.parent().and_then(|p| p.file_name())
        .and_then(|s| s.to_str()).map(str::to_owned).ok_or_else(unavailable)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct State { epoch: i64, credential: i64, media_usn: i32 }
fn state(c: &Connection, account: &str, admission: bool) -> Result<State> {
    crypto::bearer(account).map_err(|_| unavailable())?;
    if admission { crate::accounts::admission(c)?; }
    let credential: i64 = c.query_row("SELECT generation FROM accounts WHERE id=?1 AND enabled=1 AND provisioning_state='ready'",
        [account], |r| r.get(0)).optional()?.ok_or_else(unavailable)?;
    let epoch = crate::storage::reset::admitted_epoch(c, account)?;
    if c.prepare("SELECT 1 FROM account_deletions WHERE id=?1")?.exists([account])? { return Err(unavailable()); }
    let media_usn = crate::media::index::cursor(c, account)?;
    if credential <= 0 || media_usn < 0 { return Err(unavailable()); }
    Ok(State { epoch, credential, media_usn })
}

// `create` is used only after metadata resolved a live account. Directory and
// database owner binding survive process restart and reject cross-account copies.
fn database(root: &DataRoot, account: &str, create: bool) -> Result<Connection> {
    database_mode(root,account,create,false)
}
fn database_mode(root: &DataRoot, account: &str, create: bool, readonly: bool) -> Result<Connection> {
    database_limited(root,account,create,readonly,MAX_DATABASE_BYTES)
}
fn database_limited(root: &DataRoot, account: &str, create: bool, readonly: bool, database_bytes: usize) -> Result<Connection> {
    if database_bytes == 0 || database_bytes > MAX_DATABASE_BYTES { return Err(unavailable()); }
    root.validate()?;
    root.stores(account)?;
    let account_dir = root.bound_dir(&relative(account), false)?;
    let identity = at::identity(&account_dir)?;
    let directory = root.bound_dir(&relative(account).join("mcp-safety"), create)?;
    let existing = at::optional_file(&directory, "safety.sqlite")?;
    let fresh = existing.is_none();
    if fresh && (!create || readonly) { return Err(unavailable()); }
    let file = match existing { Some(f) => f, None => at::open(&directory,"safety.sqlite",false,true)? };
    if file.metadata()?.len() > database_bytes as u64 { return Err(unavailable()); }
    if fresh { file.sync_all()?; directory.sync_all()?; }
    let path = root.stores(account)?.directory.join("mcp-safety/safety.sqlite");
    crate::storage::private_collection_file(&path)?;
    let mut c = Connection::open_with_flags(&path, (if readonly { OpenFlags::SQLITE_OPEN_READ_ONLY } else { OpenFlags::SQLITE_OPEN_READ_WRITE })
        | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
    c.busy_timeout(Duration::ZERO)?;
    c.pragma_update(None,"trusted_schema",false)?;
    c.pragma_update(None,"foreign_keys",true)?;
    if !readonly {
        c.pragma_update(None,"secure_delete",true)?;
        c.pragma_update(None,"journal_mode","DELETE")?;
        c.pragma_update(None,"synchronous","FULL")?;
    }
    c.pragma_update(None,"temp_store",2)?;
    // Query schema first: page_count/max_page_count are not snapshot witnesses.
    let _: i64 = c.query_row("SELECT count(*) FROM sqlite_schema",[],|r|r.get(0))?;
    let page_size = sql_size(c.pragma_query_value(None,"page_size",|r|r.get::<_,i64>(0))?)?;
    if !(512..=65536).contains(&page_size) { return Err(unavailable()); }
    if !readonly {
        let limit = sql_integer(database_bytes / page_size)?;
        let pages: i64 = c.pragma_query_value(None,"page_count",|r|r.get(0))?;
        if pages > limit { return Err(unavailable()); }
        c.pragma_update(None,"max_page_count",limit)?;
        if c.pragma_query_value::<i64,_>(None,"max_page_count",|r|r.get(0))? != limit { return Err(unavailable()); }
    }
    if create && !readonly {
        let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.pragma_query_value(None,"user_version",|r|r.get(0))?;
        let entries: i64 = tx.query_row("SELECT count(*) FROM sqlite_schema",[],|r|r.get(0))?;
        if version == 0 && entries == 0 {
            tx.execute_batch(SCHEMA)?;
            tx.execute("INSERT INTO owner VALUES(?1,?2,?3)",params![account,identity.0.to_string(),identity.1.to_string()])?;
            crate::accounts::phase("mcp_safety_before_initialize_commit")?;
        }
        tx.commit()?;
    }
    let owner: (String,String,String) = c.query_row("SELECT account,device,inode FROM owner",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    if owner != (account.to_owned(),identity.0.to_string(),identity.1.to_string())
        || !matches!(c.pragma_query_value::<i64,_>(None,"user_version",|r|r.get(0))?,1|2)
        || c.pragma_query_value::<String,_>(None,"journal_mode",|r|r.get(0))? != "delete"
        || (!readonly && c.pragma_query_value::<i64,_>(None,"synchronous",|r|r.get(0))? != 2)
        || at::identity(&file)? != at::identity(&at::open(&directory,"safety.sqlite",false,false)?)? {
        return Err(unavailable());
    }
    if c.pragma_query_value::<i64,_>(None,"user_version",|r|r.get(0))? == 2 {
        c.prepare("SELECT point FROM referenced_points LIMIT 1")?;
    }
    // Capture-only migration, outside publication admission. Final checks and
    // operator opens never migrate; legacy points remain conservatively durable.
    if create && !readonly {
        let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(PREVIEW_SCHEMA)?;
        tx.commit()?;
    }
    Ok(c)
}

/// Called only with media cleanup/backup ownership or exclusive startup ownership.
/// Callers conservatively defer indexed GC on inspection failure, while still
/// cleaning abandoned stages. A never-created store has no pins.
pub(crate) fn media_pinned(root: &DataRoot, account: &str) -> Result<bool> {
    root.validate()?;
    let path = root.stores(account)?.directory.join("mcp-safety");
    match std::fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
        Ok(_) => {},
    }
    let directory = root.bound_dir(&relative(account).join("mcp-safety"),false)?;
    if at::optional_file(&directory,"safety.sqlite")?.is_none() { return Ok(false); }
    let db = database_mode(root,account,false,true)?;
    if !has_reference_points(&db)? { return Ok(false); }
    Ok(db.prepare("SELECT 1 FROM referenced_points LIMIT 1")?.exists([])?)
}
fn has_reference_points(db: &Connection) -> Result<bool> {
    Ok(db.prepare("SELECT 1 FROM sqlite_schema WHERE type='table' AND name='referenced_points'")?.exists([])?)
}
fn referenced_point(db: &Connection, point: &str) -> Result<bool> {
    Ok(has_reference_points(db)? && db.prepare("SELECT 1 FROM referenced_points WHERE point=?1")?.exists([point])?)
}

// New manifests serialize the mode first. Read only this fixed-size prefix
// under publication; never parse or hash a full manifest on admission. Legacy
// v1 manifests start with account and contain only inline payloads.
fn reference_evidence(db: &Connection, point: &str) -> Result<()> {
    let rowid: i64 = db.query_row("SELECT rowid FROM points WHERE id=?1",[point],|r|r.get(0))?;
    // SQL substr can materialize the complete BLOB inside SQLite. Incremental
    // access keeps both SQLite and Rust reads bounded to the mode prefix.
    let blob = db.blob_open(rusqlite::MAIN_DB,"points","manifest",rowid,true)?;
    let mut prefix = [0u8;20];
    blob.read_at_exact(&mut prefix,0)?;
    let referenced = if prefix.starts_with(b"{\"referenced\":true,") { true }
        else if prefix.starts_with(b"{\"referenced\":false,") || prefix.starts_with(b"{\"account\":") { false }
        else { return Err(unavailable()); };
    if referenced_point(db,point)? != referenced { return Err(unavailable()); }
    if referenced && db.prepare("SELECT 1 FROM media WHERE point=?1 LIMIT 1")?.exists([point])? { return Err(unavailable()); }
    Ok(())
}

fn has_preview_points(db: &Connection) -> Result<bool> {
    Ok(db.prepare("SELECT 1 FROM sqlite_schema WHERE type='table' AND name='preview_points'")?.exists([])?)
}
fn preview_live(db: &Connection, point: &str, stamp: i64) -> Result<bool> {
    Ok(!has_preview_points(db)? || !db.prepare("SELECT 1 FROM preview_points WHERE point=?1 AND too_old<=?2")?
        .exists(params![point,stamp])?)
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Media {
    name: String, usn: i32, blob: Option<String>, size: usize,
    sha1: String, sha256: Vec<u8>,
}
#[derive(Serialize, Deserialize)]
struct Manifest {
    #[serde(default)]
    referenced: bool,
    account: String, publication: String, generation: String,
    state: State, collection_digest: Vec<u8>, media: Vec<Media>,
}
struct Payload { manifest: Manifest, collection: Vec<u8>, media: Vec<Vec<u8>> }

fn read_bounded(file: File, cap: usize) -> Result<Vec<u8>> {
    if file.metadata()?.len() > cap as u64 { return Err(unavailable()); }
    let mut bytes = Vec::new();
    file.take(cap as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > cap { return Err(unavailable()); }
    Ok(bytes)
}
fn validate_collection(path: &std::path::Path) -> Result<()> {
    let mut c = crate::collection::schema::open_upload(path)?;
    let start = Instant::now();
    let mut calls = 0u32;
    c.progress_handler(1000, Some(move || {
        calls += 1;
        calls > 200_000 || start.elapsed() > Duration::from_secs(MAX_WORK_SECONDS)
    })).map_err(|_| unavailable())?;
    crate::collection::schema::validate(&c)
}
fn media_metadata(m: &Media) -> Result<()> {
    crate::media::name(&m.name).map_err(|_| unavailable())?;
    if m.usn <= 0 { return Err(unavailable()); }
    if let Some(blob) = &m.blob {
        if !crate::media::blobs::generated(blob,"blob-") || m.size == 0 || m.size > MAX_FILE_BYTES
            || m.sha256.len() != 32 || m.sha1.len() != 40
            || !m.sha1.bytes().all(|b|b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) { return Err(unavailable()); }
    } else if m.size != 0 || !m.sha1.is_empty() || !m.sha256.is_empty() { return Err(unavailable()); }
    Ok(())
}
fn verify_reference(directory: &File, m: &Media) -> Result<()> {
    media_metadata(m)?;
    if let Some(blob) = &m.blob {
        let mut file = at::open(directory,blob,false,false)?;
        crate::media::blobs::verify(&mut file,&crate::media::blobs::Content {
            blob:blob.clone(),size:m.size as u64,sha1:m.sha1.clone(),sha256:m.sha256.clone()})?;
    }
    Ok(())
}
fn reference_index(c: &Connection, account: &str, m: &Media) -> Result<()> {
    if let Some(blob) = &m.blob {
        if !c.prepare("SELECT 1 FROM media_blobs WHERE account_id=?1 AND blob=?2 AND size=?3 AND sha1=?4 AND sha256=?5")?
            .exists(params![account,blob,sql_integer(m.size)?,m.sha1,m.sha256])? { return Err(unavailable()); }
    }
    Ok(())
}
fn verify_references(root: &DataRoot, account: &str, payload: &Payload, started: Deadline) -> Result<()> {
    if !payload.manifest.referenced { return Ok(()); }
    let directory = root.media_directory(account)?;
    let c = crate::storage::inspect(root.database())?;
    for m in &payload.manifest.media {
        check_deadline(started)?;
        reference_index(&c,account,m)?;
        verify_reference(&directory,m)?;
    }
    root.media_directory(account)?; // Revalidate the shared directory binding.
    check_deadline(started)
}
fn media_integrity(m: &Media, bytes: &[u8]) -> Result<()> {
    media_metadata(m)?;
    if m.blob.is_some() {
        if m.size != bytes.len()
            || m.sha256 != hash(bytes)
            || m.sha1 != crate::media::blobs::hex(&sha1::Sha1::digest(bytes)) { return Err(unavailable()); }
    } else if m.size != 0 || !bytes.is_empty() || !m.sha1.is_empty() || !m.sha256.is_empty() {
        return Err(unavailable());
    }
    Ok(())
}

/// Input must already be a verified private SQLite snapshot of the caller's
/// exact baseline. We validate again before advertising recovery availability.
pub(crate) fn capture(root: &DataRoot, account: &str, publication: &str, bytes: &[u8]) -> Result<String> {
    capture_inner(root,account,publication,bytes,false).map_err(|_| unavailable())
}
/// Preview retries may share an intact point for the exact same baseline. Its
/// original expiry is preserved, but all sharing plans refresh the provisional
/// deadline. Apply must claim full retention. Ordinary captures never deduplicate.
/// The media cursor must be read with the collection snapshot under
/// initial publication admission. The caller still performs final checks.
#[cfg(test)]
pub(crate) fn capture_for_preview(root: &DataRoot, account: &str, publication: &str, bytes: &[u8], media_usn: i32) -> Result<String> {
    capture_mode(root,account,publication,bytes,false,Some(media_usn),MAX_DATABASE_BYTES).map_err(|_| unavailable())
}
fn capture_inner(root: &DataRoot, account: &str, publication: &str, bytes: &[u8], rollback: bool) -> Result<String> {
    capture_mode(root,account,publication,bytes,rollback,None,MAX_DATABASE_BYTES)
}
pub(crate) fn capture_reserved_preview(root: &DataRoot, account: &str, publication: &str, bytes: &[u8], media_usn: i32, reservation: &PreviewReservation) -> Result<String> {
    capture_mode(root,account,publication,bytes,false,Some(media_usn),reservation.database_bytes)
        .map_err(|error| if error.code == "safety_conflict" { Error::new("conflict") } else { unavailable() })
}
fn capture_mode(root: &DataRoot, account: &str, publication: &str, bytes: &[u8], rollback: bool, preview_media_usn: Option<i32>, database_bytes: usize) -> Result<String> {
    let start = Deadline {start:Instant::now(),seconds:if rollback {MAX_RECOVERY_SECONDS} else {MAX_WORK_SECONDS}};
    if bytes.is_empty() || bytes.len() > MAX_COLLECTION_BYTES || publication.is_empty() || publication.len() > 256 { return Err(unavailable()); }
    let mut metadata = crate::storage::open(root.database(),false)?;
    metadata.progress_handler(1000,Some(move || check_deadline(start).is_err())).map_err(|_|unavailable())?;
    let snapshot = metadata.transaction()?;
    let baseline = state(&snapshot,account,true)?; // Establish snapshot first.
    let original_generation = generation(root,account)?;
    if !rollback && (publication != format!("{}:{}:{}",baseline.credential,baseline.epoch,original_generation)
        || preview_media_usn.is_some_and(|usn|usn != baseline.media_usn)) {
        return Err(conflict());
    }
    baseline.epoch.checked_add(1).ok_or_else(unavailable)?;
    baseline.credential.checked_add(1).ok_or_else(unavailable)?;
    baseline.media_usn.checked_add(i32::try_from(2 * MAX_MEDIA_NAMES).map_err(|_| unavailable())?).ok_or_else(unavailable)?;
    let mut db = database_limited(root,account,true,false,database_bytes)?;
    db.progress_handler(1000,Some(move || check_deadline(start).is_err())).map_err(|_|unavailable())?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let stamp = now();
    // The same write lock serializes reclamation, refresh and apply promotion.
    // Durable captures and operator rollback points have no provisional marker.
    tx.execute("DELETE FROM points WHERE expires<=?1 OR id IN (SELECT point FROM preview_points WHERE too_old<=?1)",[stamp])?;
    if preview_media_usn.is_some() {
        if let Some(point) = reusable_preview(&tx,&snapshot,root,account,publication,&original_generation,&baseline,bytes,start)? {
            drop(snapshot); drop(metadata);
            let mut metadata = crate::storage::open(root.database(),false)?;
            let fresh = metadata.transaction()?;
            if state(&fresh,account,true)? != baseline || generation(root,account)? != original_generation { return Err(conflict()); }
            let expiry: i64 = tx.query_row("SELECT expires FROM points WHERE id=?1",[&point],|r|r.get(0))?;
            if expiry < now().checked_add(PREVIEW_REUSE_SECONDS).ok_or_else(unavailable)? { return Err(unavailable()); }
            // UPDATE only: reusing a durable point must never demote it.
            tx.execute("UPDATE preview_points SET too_old=max(too_old,?2) WHERE point=?1",
                params![point,now().checked_add(super::management::PLAN_SECONDS).ok_or_else(unavailable)?])?;
            check_deadline(start)?;
            tx.commit()?;
            return Ok(point);
        }
    }
    // Never evict an unexpired durable point. Reserve two rollback slots so
    // the offline operator can restore and immediately restore its rollback.
    let (count,total): (i64,i64) = tx.query_row("SELECT count(*),coalesce(sum(size),0) FROM points",[],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let (count,total) = (sql_size(count)?,sql_size(total)?);
    let (limit,capacity) = if rollback { (MAX_POINTS,MAX_STORED_BYTES) }
        else { (MAX_POINTS-2,MAX_STORED_BYTES-2*MAX_POINT_BYTES) };
    if count >= limit { return Err(unavailable()); }
    let candidate = root.stage_collection(account)?;
    candidate.writer()?.write_all(bytes)?;
    candidate.durable()?;
    validate_collection(&candidate.path)?;
    let stamps = crate::collection::schema::open_upload(&candidate.path)?;
    let (scm,modification): (i64,i64) = stamps.query_row("SELECT scm,mod FROM col WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?)))?;
    scm.checked_add(1).ok_or_else(unavailable)?;
    modification.checked_add(1).ok_or_else(unavailable)?;
    drop(stamps);
    let (names,logical): (i64,i64) = snapshot.query_row("SELECT count(*),coalesce(sum(coalesce(b.size,0)),0) FROM (SELECT blob FROM media_names WHERE account_id=?1 LIMIT ?2) n LEFT JOIN media_blobs b ON b.account_id=?1 AND b.blob=n.blob",params![account,sql_integer(MAX_MEDIA_NAMES+1)?],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let (names,logical) = (sql_size(names)?,sql_size(logical)?);
    if names > MAX_MEDIA_NAMES || logical > MAX_MEDIA_BYTES { return Err(unavailable()); }
    let referenced = names > INLINE_MEDIA_NAMES || logical > INLINE_MEDIA_BYTES;
    let manifest_limit = if referenced { MAX_MANIFEST_BYTES } else { INLINE_MANIFEST_BYTES };
    let directory = root.media_directory(account)?;
    let mut manifest = Manifest { referenced, account:account.into(), publication:publication.into(),
        generation:original_generation.clone(),state:baseline.clone(),collection_digest:hash(bytes),media:Vec::new() };
    let mut q = snapshot.prepare("SELECT n.name,n.usn,n.blob,coalesce(b.size,0),coalesce(b.sha1,''),coalesce(b.sha256,x'') FROM media_names n LEFT JOIN media_blobs b ON b.account_id=n.account_id AND b.blob=n.blob WHERE n.account_id=?1 ORDER BY n.name LIMIT ?2")?;
    let mut rows = q.query(params![account,sql_integer(MAX_MEDIA_NAMES+1)?])?;
    let point = crypto::random_token()?;
    // FK is deferred explicitly so media may be streamed before the point row.
    tx.pragma_update(None,"defer_foreign_keys",true)?;
    let mut media_bytes = 0usize;
    let mut manifest_bytes = serde_json::to_vec(&manifest).map_err(|_| unavailable())?.len();
    while let Some(row) = rows.next()? {
        check_deadline(start)?;
        if manifest.media.len() >= MAX_MEDIA_NAMES { return Err(unavailable()); }
        let m = Media { name:row.get(0)?,usn:row.get(1)?,blob:row.get(2)?,size:sql_size(row.get::<_,i64>(3)?)?,sha1:row.get(4)?,sha256:row.get(5)? };
        if m.usn > baseline.media_usn { return Err(unavailable()); }
        media_bytes = media_bytes.checked_add(m.size).filter(|n|*n<=MAX_MEDIA_BYTES).ok_or_else(unavailable)?;
        manifest_bytes = manifest_bytes.checked_add(serde_json::to_vec(&m).map_err(|_| unavailable())?.len()+1)
            .filter(|n|*n<=manifest_limit).ok_or_else(unavailable)?;
        media_metadata(&m)?;
        if referenced {
            verify_reference(&directory,&m)?;
        } else {
            let content = match &m.blob { Some(blob) => read_bounded(at::open(&directory,blob,false,false)?,m.size)?, None => Vec::new() };
            media_integrity(&m,&content)?;
            tx.execute("INSERT INTO media VALUES(?1,?2,?3)",params![point,m.name,content])?;
        }
        manifest.media.push(m);
    }
    root.media_directory(account)?;
    drop(rows); drop(q); drop(snapshot); drop(metadata);
    // Fresh transaction, never a repeated monotone read on the old snapshot.
    let mut metadata = crate::storage::open(root.database(),false)?;
    let fresh = metadata.transaction()?;
    if state(&fresh,account,true)? != baseline || generation(root,account)? != original_generation { return Err(conflict()); }
    let encoded = serde_json::to_vec(&manifest).map_err(|_| unavailable())?;
    if encoded.len() > manifest_limit { return Err(unavailable()); }
    let stored_media = if referenced { 0 } else { media_bytes };
    let size = bytes.len().checked_add(stored_media).and_then(|n|n.checked_add(encoded.len())).ok_or_else(unavailable)?;
    if size > MAX_POINT_BYTES || total.checked_add(size).filter(|n|*n<=capacity).is_none() { return Err(unavailable()); }
    tx.execute("INSERT INTO points VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![point,stamp,stamp.checked_add(RETENTION_SECONDS).ok_or_else(unavailable)?,publication,
            baseline.epoch,baseline.credential,baseline.media_usn,original_generation,sql_integer(size)?,hash(&encoded),encoded,bytes])?;
    if referenced {
        // First reference insertion alone upgrades the store. A failed capture
        // rolls back its marker, schema and version together with the point.
        tx.execute_batch(REFERENCE_SCHEMA)?;
        tx.execute("INSERT INTO referenced_points VALUES(?1)",[&point])?;
    }
    if preview_media_usn.is_some() {
        tx.execute("INSERT INTO preview_points VALUES(?1,?2)",params![point,
            now().checked_add(super::management::PLAN_SECONDS).ok_or_else(unavailable)?])?;
    }
    check_deadline(start)?;
    tx.commit()?;
    Ok(point)
}

// At most MAX_POINTS bounded payloads are inspected under the capture deadline.
// SQL metadata is only a candidate filter: verify the complete retained payload,
// exact collection bytes, manifest binding and current media before reuse.
fn reusable_preview(db: &Connection, snapshot: &Connection, root: &DataRoot, account: &str,
    publication: &str, generation: &str, baseline: &State, bytes: &[u8], start: Deadline) -> Result<Option<String>> {
    let stamp = now();
    // Only the stopped-service operator uses this exact publication namespace
    // and refreshes verified rollbacks. Preview reuse keeps its six-day floor.
    let remaining = if publication == format!("operator:{generation}") { 1 } else { PREVIEW_REUSE_SECONDS };
    let earliest = stamp.checked_add(remaining).ok_or_else(unavailable)?;
    let mut q = db.prepare("SELECT id FROM points WHERE publication=?1 AND epoch=?2 AND credential=?3 AND media_usn=?4 AND generation=?5 AND created<=?6 AND expires>=?7 AND collection=?8 ORDER BY created DESC,id LIMIT ?9")?;
    let mut rows = q.query(params![publication,baseline.epoch,baseline.credential,baseline.media_usn,generation,stamp,earliest,bytes,sql_integer(MAX_POINTS)?])?;
    while let Some(row) = rows.next()? {
        check_deadline(start)?;
        let point: String = row.get(0)?;
        let payload = load_inner(db,account,&point,false,Some(start))?;
        let manifest = &payload.manifest;
        if payload.collection != bytes || manifest.publication != publication
            || manifest.generation != generation || manifest.state != *baseline { continue; }
        let mut media = snapshot.prepare("SELECT n.name,n.usn,n.blob,coalesce(b.size,0),coalesce(b.sha1,''),coalesce(b.sha256,x'') FROM media_names n LEFT JOIN media_blobs b ON b.account_id=n.account_id AND b.blob=n.blob WHERE n.account_id=?1 ORDER BY n.name LIMIT ?2")?;
        let mut current = media.query(params![account,sql_integer(MAX_MEDIA_NAMES+1)?])?;
        let directory = root.media_directory(account)?;
        let mut matched = true;
        for (i,m) in manifest.media.iter().enumerate() {
            check_deadline(start)?;
            let Some(row) = current.next()? else { matched=false; break; };
            let live = Media { name:row.get(0)?,usn:row.get(1)?,blob:row.get(2)?,size:sql_size(row.get::<_,i64>(3)?)?,sha1:row.get(4)?,sha256:row.get(5)? };
            if live != *m { matched=false; break; }
            if manifest.referenced {
                verify_reference(&directory,&live)?;
            } else {
                let content = match &live.blob { Some(blob) => read_bounded(at::open(&directory,blob,false,false)?,live.size)?, None => Vec::new() };
                media_integrity(&live,&content)?;
                if content != payload.media[i] { return Err(unavailable()); }
            }
        }
        root.media_directory(account)?;
        if matched && current.next()?.is_none() {
            check_deadline(start)?;
            return Ok(Some(point));
        }
    }
    check_deadline(start)?;
    Ok(None)
}

pub(crate) fn expires(root: &DataRoot, account: &str, point: &str) -> Result<i64> {
    (|| {
        let db = database_mode(root,account,false,true)?;
        Ok(db.query_row("SELECT expires FROM points WHERE id=?1",[point],|r|r.get(0))?)
    })().map_err(|_: Error| unavailable())
}

/// Cheap final-barrier check. Collection revision/state/scope remain the caller's
/// responsibility. No digest scans, copies, media reads or checkpoints here.
pub(crate) fn verify(root: &DataRoot, account: &str, publication: &str, point: &str) -> Result<()> {
    (|| {
        crypto::bearer(point).map_err(|_| conflict())?;
        let mut metadata = crate::storage::inspect(root.database())?;
        metadata.busy_timeout(Duration::ZERO)?;
        let current = metadata.transaction()?;
        let s = state(&current,account,true)?;
        let mut db = database_mode(root,account,false,true)?;
        let tx = db.transaction()?;
        let stamp = now();
        let retained = tx.prepare("SELECT 1 FROM points WHERE id=?1 AND publication=?2 AND epoch=?3 AND credential=?4 AND media_usn=?5 AND generation=?6 AND created<=?7 AND expires>?7")?
            .exists(params![point,publication,s.epoch,s.credential,s.media_usn,generation(root,account)?,stamp])?;
        if !retained || !preview_live(&tx,point,stamp)? { return Err(conflict()); }
        reference_evidence(&tx,point)?;
        Ok(())
    })().map_err(|_| conflict())
}

/// Final-writer promotion, before journal intent. Capture already verified the
/// complete immutable payload off-barrier; the caller checks the exact live
/// collection image. Only bounded metadata is touched here. FULL + DELETE commit
/// makes retention durable before returning, including across service restart.
pub(crate) fn retain_for_apply(root: &DataRoot, account: &str, publication: &str, point: &str) -> Result<i64> {
    (|| {
        crypto::bearer(point).map_err(|_| conflict())?;
        let mut metadata = crate::storage::inspect(root.database())?;
        metadata.busy_timeout(Duration::ZERO)?;
        let current = metadata.transaction()?;
        let s = state(&current,account,true)?;
        let mut db = database(root,account,false)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let stamp = now();
        if !preview_live(&tx,point,stamp)? { return Err(conflict()); }
        reference_evidence(&tx,point)?;
        let changed = tx.execute("UPDATE points SET expires=max(expires,?8) WHERE id=?1 AND publication=?2 AND epoch=?3 AND credential=?4 AND media_usn=?5 AND generation=?6 AND created<=?7 AND expires>?7",
            params![point,publication,s.epoch,s.credential,s.media_usn,generation(root,account)?,stamp,
                stamp.checked_add(RETENTION_SECONDS).ok_or_else(unavailable)?])?;
        if changed != 1 { return Err(conflict()); }
        // Explicit deletion also covers a legacy store without the trigger.
        if has_preview_points(&tx)? { tx.execute("DELETE FROM preview_points WHERE point=?1",[point])?; }
        let expiry = tx.query_row("SELECT expires FROM points WHERE id=?1",[point],|r|r.get(0))?;
        crate::accounts::phase("mcp_safety_before_retain_commit")?;
        tx.commit()?;
        Ok(expiry)
    })().map_err(|_: Error| conflict())
}

#[cfg(test)]
fn load(db: &Connection, account: &str, point: &str, allow_expired: bool) -> Result<Payload> {
    load_inner(db,account,point,allow_expired,None)
}
fn load_inner(db: &Connection, account: &str, point: &str, allow_expired: bool, deadline: Option<Deadline>) -> Result<Payload> {
    if let Some(start) = deadline { check_deadline(start)?; }
    crypto::bearer(point).map_err(|_| unavailable())?;
    if deadline.is_some() {
        let digest_size: i64 = db.query_row("SELECT length(digest) FROM points WHERE id=?1",[point],|r|r.get(0))?;
        if digest_size != 32 { return Err(unavailable()); }
    }
    // Read sizes before allocating BLOBs, even for operator-tampered storage.
    let (ml,cl,expires): (i64,i64,i64) = db.query_row("SELECT length(manifest),length(collection),expires FROM points WHERE id=?1",[point],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    let (ml,cl) = (sql_size(ml)?,sql_size(cl)?);
    if ml > MAX_MANIFEST_BYTES || cl == 0 || cl > MAX_COLLECTION_BYTES || (!allow_expired && expires <= now()) { return Err(unavailable()); }
    let (encoded,collection,digest): (Vec<u8>,Vec<u8>,Vec<u8>) = db.query_row("SELECT manifest,collection,digest FROM points WHERE id=?1",[point],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    if hash(&encoded) != digest { return Err(unavailable()); }
    let manifest: Manifest = serde_json::from_slice(&encoded).map_err(|_| unavailable())?;
    if manifest.account != account || manifest.collection_digest != hash(&collection) || manifest.media.len() > MAX_MEDIA_NAMES
        || (!manifest.referenced && ml > INLINE_MANIFEST_BYTES) { return Err(unavailable()); }
    let count: i64 = db.query_row("SELECT count(*) FROM media WHERE point=?1",[point],|r|r.get(0))?;
    if referenced_point(db,point)? != manifest.referenced
        || sql_size(count)? != (if manifest.referenced { 0 } else { manifest.media.len() })
        || (!manifest.referenced && manifest.media.len() > INLINE_MEDIA_NAMES) { return Err(unavailable()); }
    let mut media = Vec::new(); let mut total = 0usize; let mut previous: Option<&str> = None;
    for m in &manifest.media {
        if let Some(start) = deadline { check_deadline(start)?; }
        if previous.is_some_and(|p| p>=m.name.as_str()) || m.usn > manifest.state.media_usn { return Err(unavailable()); }
        previous = Some(&m.name);
        media_metadata(m)?;
        if manifest.referenced {
            total = total.checked_add(m.size).filter(|n|*n<=MAX_MEDIA_BYTES).ok_or_else(unavailable)?;
            continue;
        }
        let size: i64 = db.query_row("SELECT length(bytes) FROM media WHERE point=?1 AND name=?2",params![point,m.name],|r|r.get(0))?;
        let size = sql_size(size)?;
        total = total.checked_add(size).filter(|n|*n<=INLINE_MEDIA_BYTES).ok_or_else(unavailable)?;
        if size != m.size { return Err(unavailable()); }
        let bytes: Vec<u8> = db.query_row("SELECT bytes FROM media WHERE point=?1 AND name=?2",params![point,m.name],|r|r.get(0))?;
        media_integrity(m,&bytes)?;
        media.push(bytes);
    }
    if let Some(start) = deadline { check_deadline(start)?; }
    Ok(Payload { manifest,collection,media })
}
