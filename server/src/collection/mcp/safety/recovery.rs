// SPDX-License-Identifier: MIT
//! Offline only. Own the DataRoot directly, never construct a Service here.
use super::*;
use crate::{collection::schema, media::{blobs::Content, index}};
use std::collections::{BTreeMap, BTreeSet};

/// All identifiers are explicit operator confirmations, never MCP arguments.
pub enum OperatorRequest {
    List { account: String },
    Restore { account: String, point: String, current_generation: String },
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Intent {
    account: String, point: String, rollback: String,
    before: State, from: String, to: String, collection_digest: Vec<u8>,
}

fn authenticate(root: &DataRoot, admin: &str, password: &str) -> Result<()> {
    if password.len() > 1024 { return Err(Error::new("permission_denied")); }
    let c = crate::storage::inspect(root.database())?;
    let phc: Option<String> = c.query_row("SELECT password_phc FROM accounts WHERE id=?1 AND role='admin' AND enabled=1 AND provisioning_state='ready'",
        [admin],|r|r.get(0)).optional()?;
    if !phc.is_some_and(|phc|crypto::verify(password,&phc)) || crate::accounts::passwordless(&c,admin)? { return Err(Error::new("permission_denied")); }
    Ok(())
}
fn intent(db: &Connection) -> Result<Option<Intent>> {
    // Existing metadata needs no migration until the exclusive operator writes.
    if !db.prepare("SELECT 1 FROM sqlite_schema WHERE type='table' AND name='mcp_safety_recovery'")?.exists([])? {
        return Ok(None);
    }
    let size: Option<i64> = db.query_row("SELECT length(intent) FROM mcp_safety_recovery WHERE singleton=1",[],|r|r.get(0)).optional()?;
    if size.map(sql_size).transpose()?.is_some_and(|n|n>4096) { return Err(unavailable()); }
    let bytes: Option<Vec<u8>> = db.query_row("SELECT intent FROM mcp_safety_recovery WHERE singleton=1",[],|r|r.get(0)).optional()?;
    bytes.map(|b|serde_json::from_slice(&b).map_err(|_|unavailable())).transpose()
}
fn save_intent(db: &Connection, job: &Intent) -> Result<()> {
    let bytes = serde_json::to_vec(job).map_err(|_| unavailable())?;
    if bytes.len() > 4096 { return Err(unavailable()); }
    db.execute_batch("CREATE TABLE IF NOT EXISTS mcp_safety_recovery(singleton INTEGER PRIMARY KEY CHECK(singleton=1),intent BLOB NOT NULL)")?;
    db.execute("INSERT INTO mcp_safety_recovery VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET intent=excluded.intent",[bytes])?;
    Ok(())
}
fn is_open(c: &Connection) -> Result<bool> {
    Ok(c.query_row("SELECT admission_open FROM service_state WHERE singleton=1",[],|r|r.get(0))?)
}

/// CLI-only entry. Consuming exclusive root ownership prevents coexistence with
/// serve. Password must come from protected stdin (the existing CLI helper).
/// Returns bounded JSON only to that authenticated local operator.
pub fn operator(root: DataRoot, admin: String, password: String, request: OperatorRequest) -> Result<String> {
    root.validate()?;
    authenticate(&root,&admin,&password)?;
    match request {
        OperatorRequest::List { account } => list(&root,&account),
        OperatorRequest::Restore { account,point,current_generation } => {
            restore(&root,&account,&point,&current_generation)?;
            list(&root,&account)
        }
    }
}
fn list(root: &DataRoot, account: &str) -> Result<String> {
    let c = crate::storage::inspect(root.database())?;
    state(&c,account,false)?;
    let current = generation(root,account)?;
    // Listing a never-captured account is useful and creates no storage.
    let dir = root.bound_dir(&relative(account),false)?;
    let safety_path = root.stores(account)?.directory.join("mcp-safety");
    let mut points = Vec::new();
    let pending = intent(&c)?.filter(|i|i.account==account)
        .map(|i|serde_json::json!({"point":i.point,"rollback":i.rollback,"complete":false}));
    match std::fs::symlink_metadata(&safety_path) {
        Err(e) if e.kind()==std::io::ErrorKind::NotFound => {},
        Err(e) => return Err(e.into()),
        Ok(_) => {
            let db = database_mode(root,account,false,true)?;
            let mut q = db.prepare("SELECT id,created,expires,size FROM points ORDER BY created DESC,id LIMIT ?1")?;
            for row in q.query_map([sql_integer(MAX_POINTS+1)?],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?)))? {
                let (id,created,expires,size) = row?;
                let size = u64::try_from(size).map_err(|_| unavailable())?;
                points.push(serde_json::json!({"point":id,"created":created,"expires":expires,"bytes":size}));
            }
            if points.len()>MAX_POINTS { return Err(unavailable()); }
        },
    }
    drop(dir);
    serde_json::to_string(&serde_json::json!({"account":account,"current_generation":current,
        "admission_open":is_open(&c)?,"points":points,"recovery":pending})).map_err(|_|unavailable())
}

pub(super) fn snapshot_current(root: &DataRoot, account: &str) -> Result<Vec<u8>> {
    let mut source = schema::open(&root.collection_path(account)?,false)?;
    let tx = source.transaction()?;
    // Establish the read snapshot before size PRAGMAs (monotone values alone
    // do not establish or refresh a SQLite read snapshot).
    tx.query_row("SELECT id FROM col WHERE id=1",[],|r|r.get::<_,i64>(0))?;
    let pages: i64 = tx.pragma_query_value(None,"page_count",|r|r.get(0))?;
    let page_size: i64 = tx.pragma_query_value(None,"page_size",|r|r.get(0))?;
    let bytes = crate::storage::backups::collection_bytes(pages,page_size)?;
    if bytes > MAX_COLLECTION_BYTES as u64 { return Err(unavailable()); }
    let stage = root.stage_collection(account)?;
    schema::snapshot(&tx,&stage.path)?;
    read_bounded(stage.writer()?,MAX_COLLECTION_BYTES)
}
fn next(value: i64) -> Result<i64> { value.checked_add(1).ok_or_else(unavailable) }
fn stamps(root: &DataRoot, account: &str, candidate: &std::path::Path) -> Result<()> {
    validate_collection(candidate)?;
    let old = schema::open(&root.collection_path(account)?,false)?;
    let old_stamps: (i64,i64) = old.query_row("SELECT scm,mod FROM col WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let c = schema::open(candidate,true)?;
    let target: (i64,i64) = c.query_row("SELECT scm,mod FROM col WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let tick = time::OffsetDateTime::now_utc().unix_timestamp_nanos()/1_000_000;
    let tick = i64::try_from(tick).map_err(|_|unavailable())?;
    let stamp = next(old_stamps.0.max(old_stamps.1).max(target.0).max(target.1).max(tick))?;
    c.execute("UPDATE col SET scm=?1,mod=?1 WHERE id=1",[stamp])?;
    schema::checkpoint(&c)?;
    c.pragma_update(None,"journal_mode","DELETE")?;
    drop(c);
    validate_collection(candidate)
}
fn completed(s: &State, job: &Intent) -> Result<bool> {
    Ok(s.epoch==next(job.before.epoch)? && s.credential==next(job.before.credential)?)
}

// Exclusive stopped-service ownership and open admission prove there is no
// active recovery intent. Reuse only a fully verified, identical operator
// rollback; a pre-close interruption must not spend another reserved slot.
fn rollback(root: &DataRoot, account: &str, current: &str, before: &State,
    bytes: &[u8], started: Deadline) -> Result<String> {
    let publication = format!("operator:{current}");
    let mut metadata = crate::storage::inspect(root.database())?;
    let snapshot = metadata.transaction()?;
    if !is_open(&snapshot)? || intent(&snapshot)?.is_some()
        || state(&snapshot,account,false)? != *before || generation(root,account)? != current { return Err(conflict()); }
    let mut db = database(root,account,false)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(point) = reusable_preview(&tx,&snapshot,root,account,&publication,current,before,bytes,started)? {
        // This is a new operator attempt, so retain its rollback for the full
        // recovery window. Ordinary preview retention remains unchanged.
        tx.execute("UPDATE points SET expires=max(expires,?2) WHERE id=?1",params![point,now().checked_add(RETENTION_SECONDS).ok_or_else(unavailable)?])?;
        check_deadline(started)?;
        tx.commit()?;
        return Ok(point);
    }
    drop(tx); drop(db); drop(snapshot); drop(metadata);
    check_deadline(started)?;
    capture_inner(root,account,&publication,bytes,true)
}

fn restore(root: &DataRoot, account: &str, point: &str, confirmation: &str) -> Result<()> {
    restore_started(root,account,point,confirmation,Instant::now())
}
pub(super) fn restore_started(root: &DataRoot, account: &str, point: &str, confirmation: &str, started: Instant) -> Result<()> {
    let started = Deadline {start:started,seconds:MAX_RECOVERY_SECONDS};
    let actual = generation(root,account)?;
    let c = crate::storage::inspect(root.database())?;
    let existing = intent(&c)?;
    if existing.as_ref().is_some_and(|i|i.account!=account || i.point!=point)
        || (actual != confirmation && !existing.as_ref().is_some_and(|i|i.from==confirmation)) { return Err(conflict()); }
    let db = database(root,account,false)?;
    check_deadline(started)?;
    let payload = load_inner(&db,account,point,existing.as_ref().is_some_and(|i|i.point==point),Some(started))?;
    verify_references(root,account,&payload,started)?;
    let before = state(&c,account,false)?;
    let mut job = match existing.clone() {
        Some(job) => {
            if job.account != account || job.point != point || (actual != job.from && actual != job.to)
                || job.collection_digest.len()!=32 || is_open(&c)? { return Err(conflict()); }
            // Corrupt/missing rollback evidence can never resume publication.
            let retained = load_inner(&db,account,&job.rollback,true,Some(started))?;
            verify_references(root,account,&retained,started)?;
            job
        },
        None => {
            if !is_open(&c)? { return Err(Error::new("admission_closed")); }
            next(before.epoch)?; next(before.credential)?;
            // Validate selected content BEFORE retaining current state or closing
            // admission. Foreign points must cause no writes or rollback capture.
            let validation = root.stage_collection(account)?;
            validation.writer()?.write_all(&payload.collection)?;
            validation.durable()?;
            validate_collection(&validation.path)?;
            // The chosen point stays retained even if its original deadline
            // passes while rollback capture or operator reconciliation runs.
            db.execute("UPDATE points SET expires=max(expires,?2) WHERE id=?1",params![point,now().checked_add(RETENTION_SECONDS).ok_or_else(unavailable)?])?;
            let bytes = snapshot_current(root,account)?;
            drop(db);
            let rollback = rollback(root,account,&actual,&before,&bytes,started)?;
            Intent {account:account.into(),point:point.into(),rollback,before:before.clone(),from:actual.clone(),to:actual.clone(),collection_digest:Vec::new()}
        },
    };
    if !completed(&before,&job)? && before != job.before { return Err(conflict()); }
    if completed(&before,&job)? {
        if actual != job.to { return Err(conflict()); }
        validate_collection(&root.collection_path(account)?)?;
        verify_published_collection(root,account,&job)?;
        verify_published_media(root,account,&payload,started)?;
    } else if existing.is_some() && actual == job.to {
        // The pointer already published. Keep its durable intent unchanged so
        // another interruption can still reconcile the original request.
        verify_published_collection(root,account,&job)?;
        validate_collection(&root.collection_path(account)?)?;
        publish_media(root,account,&payload,&job,started)?;
        crate::accounts::phase("mcp_safety_after_metadata")?;
        verify_published_collection(root,account,&job)?;
        verify_published_media(root,account,&payload,started)?;
    } else {
        // Check cursor capacity before closing admission or publishing a pointer.
        let current_media = crate::storage::backups::media(&c,account,None)?;
        let names = current_media.keys().map(String::as_str)
            .chain(payload.manifest.media.iter().map(|m|m.name.as_str())).collect::<BTreeSet<_>>();
        job.before.media_usn.checked_add(i32::try_from(names.len()).map_err(|_|unavailable())?)
            .ok_or_else(unavailable)?;
        // Exclusive stopped-service ownership permits reclaiming abandoned
        // candidates before allocating another. Current publication survives;
        // the complete rollback and selected payloads live in the private DB.
        // Refuse cleanup failure so repeated interrupted attempts stay bounded.
        root.cleanup_collection_generations(account)?;
        let mut stage = root.stage_collection(account)?;
        stage.writer()?.write_all(&payload.collection)?;
        stamps(root,account,&stage.path)?;
        stage.durable()?;
        let prepared_digest = hash(&read_bounded(stage.writer()?,MAX_COLLECTION_BYTES)?);
        job.to = stage.name().into();
        job.collection_digest = prepared_digest;
        // Retain before an uncertain commit; closure and its single global
        // recovery intent must have exactly the same durable outcome.
        stage.retain();
        let mut metadata = crate::storage::open(root.database(),false)?;
        let tx = metadata.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if state(&tx,account,false)? != job.before || intent(&tx)? != existing
            || is_open(&tx)? != existing.is_none() { return Err(conflict()); }
        save_intent(&tx,&job)?;
        tx.execute("UPDATE service_state SET admission_open=0 WHERE singleton=1",[])?;
        crate::accounts::phase("mcp_safety_before_close_commit")?;
        check_deadline(started)?;
        tx.commit()?;
        crate::accounts::phase("mcp_safety_after_intent")?;
        stage.activate_notifying(||{})?;
        crate::accounts::phase("mcp_safety_after_collection")?;
        publish_media(root,account,&payload,&job,started)?;
        crate::accounts::phase("mcp_safety_after_metadata")?;
        verify_published_collection(root,account,&job)?;
        verify_published_media(root,account,&payload,started)?;
    }
    // The verified new epoch supersedes every old grant/publication's plans
    // and unresolved receipts. Purge outside the metadata writer, including
    // completed/resumed restores. Any failure retains the closed recovery
    // intent, so restart cannot admit work against a stale journal fence.
    crate::collection::mcp::management::journal::purge_account(&root.state().join("mcp-operations.sqlite"),account)?;
    // Verification precedes the atomic removal/reopen transaction. There is
    // no durable done marker that a different recovery can accidentally reuse.
    crate::accounts::phase("mcp_safety_before_reopen")?;
    let mut c = crate::storage::open(root.database(),false)?;
    let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if is_open(&tx)? || intent(&tx)?.as_ref()!=Some(&job)
        || !completed(&state(&tx,account,false)?,&job)? || generation(root,account)? != job.to { return Err(conflict()); }
    // Also covers resuming metadata published by an older recovery version.
    crate::accounts::revoke(&tx,account)?;
    crate::accounts::oauth::keys::end_keys(&tx,account)?;
    tx.execute("DELETE FROM mcp_safety_recovery WHERE singleton=1",[])?;
    tx.execute("UPDATE service_state SET admission_open=1 WHERE singleton=1",[])?;
    crate::accounts::phase("mcp_safety_before_reopen_commit")?;
    tx.commit()?;
    // Rollback has independent collection storage and durable media pins.
    // Cleanup may reclaim prior collection generations.
    if root.cleanup_collection_generations(account).is_err() {
        eprintln!("safety phase=cleanup outcome=deferred");
    }
    Ok(())
}

fn verify_published_collection(root: &DataRoot, account: &str, job: &Intent) -> Result<()> {
    if generation(root,account)? != job.to { return Err(conflict()); }
    let dir = root.bound_dir(&relative(account).join("generations").join(&job.to),false)?;
    let file = at::open(&dir,"collection.anki2",false,false)?;
    if hash(&read_bounded(file.try_clone()?,MAX_COLLECTION_BYTES)?) != job.collection_digest {
        return Err(unavailable());
    }
    // A resumed pointer may have renamed successfully before its directory
    // fsync failed. Reestablish the entire verified publication's durability.
    file.sync_all()?;
    crate::accounts::phase("mcp_safety_before_generation_sync")?;
    dir.sync_all()?;
    root.bound_dir(&relative(account).join("generations"),false)?.sync_all()?;
    let account_dir = root.bound_dir(&relative(account),false)?;
    at::open(&account_dir,"current-collection",false,false)?.sync_all()?;
    account_dir.sync_all()?;
    Ok(())
}

fn publish_media(root: &DataRoot, account: &str, payload: &Payload, job: &Intent, started: Deadline) -> Result<()> {
    let mut desired = BTreeMap::new();
    let mut installs = Vec::new();
    let directory = root.media_directory(account)?;
    let metadata = crate::storage::inspect(root.database())?;
    for (i,m) in payload.manifest.media.iter().enumerate() {
        check_deadline(started)?;
        let content = if payload.manifest.referenced {
            reference_index(&metadata,account,m)?;
            verify_reference(&directory,m)?;
            m.blob.as_ref().map(|blob|Content {blob:blob.clone(),size:m.size as u64,sha1:m.sha1.clone(),sha256:m.sha256.clone()})
        } else if m.blob.is_some() {
            let bytes = &payload.media[i];
            use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
            // Same intent + manifest always selects the same immutable name.
            // Uncertain commits/resumed operators cannot accumulate another
            // 64 MiB of unindexed copies per attempt. Verify before any reuse.
            let identity = serde_json::to_vec(&("meguri-mcp-safety-media-v1",account,&job.rollback,&m.name,&m.sha256))
                .map_err(|_|unavailable())?;
            let blob = format!("blob-{}",URL_SAFE_NO_PAD.encode(hash(&identity)));
            if let Some(file) = at::optional_file(&root.media_directory(account)?,&blob)? {
                if read_bounded(file.try_clone()?,m.size)? != *bytes { return Err(unavailable()); }
                file.sync_all()?;
            } else {
                let stage = root.stage_remote_media(account)?;
                stage.file()?.write_all(bytes)?;
                stage.file()?.sync_all()?;
                if let Some(guard) = root.remote_media_install(account,&stage,&blob)? { installs.push(guard); }
                root.install_remote_media(account,&stage,&blob)?;
            }
            Some(Content {blob,size:m.size as u64,sha1:m.sha1.clone(),sha256:m.sha256.clone()})
        } else { None };
        desired.insert(m.name.clone(),content);
    }
    // A resumed install may have crashed after linking but before directory
    // fsync. Make verified existing names durable before metadata names them.
    root.media_directory(account)?.sync_all()?;
    drop(metadata);
    check_deadline(started)?;
    let mut c = crate::storage::open(root.database(),false)?;
    let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if is_open(&tx)? || state(&tx,account,false)? != job.before || generation(root,account)? != job.to { return Err(conflict()); }
    let current = crate::storage::backups::media(&tx,account,None)?;
    let names = current.keys().chain(desired.keys()).cloned().collect::<BTreeSet<_>>();
    // Current tombstones stay intact; every live name absent in the restored
    // manifest becomes a fresh tombstone, so offline clients observe deletion.
    let changes = names.into_iter().map(|name| { let value = desired.get(&name).cloned().flatten(); (name,value) }).collect::<Vec<_>>();
    if payload.manifest.referenced {
        for m in &payload.manifest.media { reference_index(&tx,account,m)?; }
    }
    index::apply(&tx,account,&changes,&vec![true;changes.len()])?;
    tx.execute("INSERT INTO account_data_epochs VALUES(?1,?2) ON CONFLICT(account_id) DO UPDATE SET epoch=excluded.epoch",params![account,next(job.before.epoch)?])?;
    tx.execute("UPDATE accounts SET generation=?2 WHERE id=?1",params![account,next(job.before.credential)?])?;
    crate::accounts::revoke(&tx,account)?;
    crate::accounts::oauth::keys::end_keys(&tx,account)?;
    // COMMIT can report an uncertain outcome. Preserve every installed blob
    // before entering it; authenticated reconciliation checks both outcomes.
    for guard in &mut installs { guard.retain(); }
    crate::accounts::phase("mcp_safety_before_metadata_commit")?;
    check_deadline(started)?;
    tx.commit()?;
    Ok(())
}
fn verify_published_media(root: &DataRoot, account: &str, payload: &Payload, started: Deadline) -> Result<()> {
    let c = crate::storage::inspect(root.database())?;
    let desired = payload.manifest.media.iter().filter(|m|m.blob.is_some()).map(|m|(m.name.as_str(),m)).collect::<BTreeMap<_,_>>();
    let current = crate::storage::backups::media(&c,account,None)?;
    if desired.len() != current.len() { return Err(unavailable()); }
    for m in payload.manifest.media.iter().filter(|m|m.blob.is_none()) {
        check_deadline(started)?;
        if !index::state(&c,account,&m.name)?.is_some_and(|s|s.content.is_none()) { return Err(unavailable()); }
    }
    let directory = root.media_directory(account)?;
    for (name,content) in current {
        check_deadline(started)?;
        let m = desired.get(name.as_str()).ok_or_else(unavailable)?;
        if content.sha256 != m.sha256 || content.sha1 != m.sha1 || content.size != m.size as u64 { return Err(unavailable()); }
        if payload.manifest.referenced && m.blob.as_ref() != Some(&content.blob) { return Err(unavailable()); }
        let mut file = at::open(&directory,&content.blob,false,false)?;
        crate::media::blobs::verify(&mut file,&content)?;
    }
    root.media_directory(account)?;
    check_deadline(started)?;
    Ok(())
}
