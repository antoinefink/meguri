// SPDX-License-Identifier: MIT
//! Idle M12 expiry, driven by the existing service maintenance loop. No MCP
//! tools or authority are added. Never enumerate the root or account directories.
use super::{management::journal, safety};
use crate::{accounts, storage::{self, owned}, DataRoot, Error, Result, Service};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use std::{path::PathBuf, time::{Duration, Instant}};

/// Kept by the single background loop, never an account registry or task queue.
#[derive(Default)]
pub(crate) struct Cursor { after: String }

fn unavailable() -> Error { Error::new("storage_unavailable") }

fn budget(c: &mut Connection) -> Result<()> {
    c.busy_timeout(Duration::ZERO)?;
    let start = Instant::now();
    let mut calls = 0u32;
    c.progress_handler(1000, Some(move || {
        calls += 1;
        calls >= 100 || start.elapsed() >= Duration::from_millis(100)
    }))?;
    Ok(())
}

fn open_metadata(root: &DataRoot) -> Result<Connection> {
    let mut c = storage::inspect(root.database())?;
    budget(&mut c)?;
    c.pragma_update(None, "trusted_schema", false)?;
    Ok(c)
}

fn admitted(c: &Connection) -> Result<()> {
    accounts::admission(c)?;
    // Presence alone fences expiry. Do not parse a possibly damaged pending
    // restore intent, or guess which of its selected/rollback points is safe.
    if c.prepare("SELECT 1 FROM sqlite_schema WHERE type='table' AND name='mcp_safety_recovery'")?.exists([])?
        && c.prepare("SELECT 1 FROM mcp_safety_recovery LIMIT 1")?.exists([])? {
        return Err(unavailable());
    }
    Ok(())
}

fn eligible(c: &Connection, account: &str, epoch: i64) -> Result<()> {
    admitted(c)?;
    if !c.prepare("SELECT 1 FROM accounts WHERE id=?1 AND provisioning_state='ready'")?.exists([account])?
        || c.prepare("SELECT 1 FROM account_deletions WHERE id=?1")?.exists([account])?
        || storage::reset::admitted_epoch(c, account)? != epoch {
        return Err(unavailable());
    }
    Ok(())
}

fn expire_journal(root: &DataRoot) -> Result<()> {
    admitted(&open_metadata(root)?)?;
    // This existing path owns secure deletion, retention, claim cleanup and
    // preservation of prepared/indeterminate intents. Its admission caps bound
    // retained previews/receipts (64/1024, 64 MiB each). Run outside publication:
    // Journal::open has no externally installable progress handler. Its short
    // SQLite writes serialize with account purge; neither can resurrect rows.
    let operations=journal::Journal::open(&root.state().join("mcp-operations.sqlite")).map(drop);
    let study=super::study::recovery::maintain(&root.state().join("study.sqlite"));
    operations.and(study)
}

impl Cursor {
    pub(crate) async fn sweep(&mut self, service: &Service) -> Result<()> {
        self.sweep_at(service, accounts::now()).await
    }

    async fn sweep_at(&mut self, service: &Service, stamp: i64) -> Result<()> {
        if stamp < 0 { return Err(unavailable()); }
        let journal = service.metadata.files_try(expire_journal).await;
        // Make progress over other accounts even when this global journal is
        // busy. No metadata slot is retained while acquiring an account gate.
        let safety = self.expire_next(service, stamp).await;
        journal.and(safety)
    }

    async fn expire_next(&mut self, service: &Service, stamp: i64) -> Result<()> {
        let after = self.after.clone();
        let selected = service.metadata.files_try(move |root| {
            let mut c = open_metadata(root)?;
            let tx = c.transaction()?;
            admitted(&tx)?;
            let id = tx.query_row("SELECT id FROM accounts WHERE provisioning_state='ready' AND id>?1 ORDER BY id LIMIT 1",
                [after], |r|r.get::<_, String>(0)).optional()?;
            id.map(|id| Ok((id.clone(), storage::reset::epoch(&tx, &id)?))).transpose()
        }).await?;
        let Some((id, epoch)) = selected else { self.after.clear(); return Ok(()); };
        // Advance before trying admission so a busy/broken account cannot starve
        // its successors. It is reconsidered on the next keyset cycle.
        self.after = id.clone();
        service.pause("mcp_maintenance_selected").await;
        let gate = service.barriers.get(&id)?;
        // Preview byte work owns a shared media lease outside publication.
        // Never wait for publication while retaining exclusive cleanup.
        let Some(media) = gate.try_media_cleanup() else { return Ok(()); };
        let Some(publication) = gate.try_enter() else { return Ok(()); };
        service.metadata.files_try(move |root| {
            // All guards survive cancellation until the blocking work ends.
            let _ownership = (gate, publication, media);
            let mut c = open_metadata(root)?;
            let tx = c.transaction()?;
            eligible(&tx, &id, epoch)?;
            // Study leaves no intent behind while its request runs under this
            // same barrier. Settle one that outlived its request, or keep it.
            super::study::recovery::settle(root, &id, epoch)?;
            // An unresolved collection intent can still need its safety point,
            // regardless of the advertised expiry. Never expire that evidence.
            journal::check_account(&root.state().join("mcp-operations.sqlite"), &id)?;
            expire_point(root, &id, stamp)?;
            Ok(())
        }).await
    }
}

/// A maintenance-only open of an EXISTING safety store. Keep the same private
/// nofollow and account-directory owner binding as safety storage. No schema
/// creation/migration, collection opening, payload decoding, hashing or copying.
fn expire_point(root: &DataRoot, account: &str, stamp: i64) -> Result<()> {
    let stores = root.stores(account)?;
    let relative = PathBuf::from("state/accounts").join(account);
    let account_dir = root.bound_dir(&relative, false)?;
    let identity = owned::identity(&account_dir)?;
    let path = stores.directory.join("mcp-safety/safety.sqlite");
    match std::fs::symlink_metadata(stores.directory.join("mcp-safety")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
        Ok(_) => {},
    }
    let directory = root.bound_dir(&relative.join("mcp-safety"), false)?;
    let Some(file) = owned::optional_file(&directory, "safety.sqlite")? else { return Ok(()); };
    if file.metadata()?.len() > safety::MAX_DATABASE_BYTES as u64 { return Err(unavailable()); }
    storage::private_collection_file(&path)?;
    let mut db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
    budget(&mut db)?;
    db.pragma_update(None, "trusted_schema", false)?;
    db.pragma_update(None, "foreign_keys", true)?;
    db.pragma_update(None, "synchronous", "FULL")?;
    db.pragma_update(None, "secure_delete", true)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let owner: (String, String, String) = tx.query_row("SELECT account,device,inode FROM owner", [],
        |r|Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    if owner != (account.to_owned(), identity.0.to_string(), identity.1.to_string())
        || !matches!(tx.pragma_query_value::<i64, _>(None, "user_version", |r|r.get(0))?, 1|2)
        || tx.pragma_query_value::<String, _>(None, "journal_mode", |r|r.get(0))? != "delete"
        || owned::identity(&file)? != owned::identity(&owned::open(&directory, "safety.sqlite", false, false)?)? {
        return Err(unavailable());
    }
    if tx.pragma_query_value::<i64, _>(None, "user_version", |r|r.get(0))? == 2 {
        tx.prepare("SELECT point FROM referenced_points LIMIT 1")?;
    }
    // At most one bounded point (collection + media + manifest) per account
    // visit. FK cascade retires its media atomically. Cooperative interruption
    // rolls the entire deletion back; no VACUUM or checkpoint under publication.
    tx.execute("DELETE FROM points WHERE id IN (SELECT id FROM points WHERE expires<=?1 ORDER BY expires,id LIMIT 1)", [stamp])?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;
    use std::{fs, sync::Arc};

    struct Fixture { _dir: tempfile::TempDir, service: Arc<Service>, account: String }
    impl Fixture {
        async fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let mut root = DataRoot::acquire(&dir.path().join("owner"), true).unwrap();
            root.init().unwrap();
            let setup = root.setup_code().unwrap();
            let service = Service::open(root, crate::Config::new("https://generated-maintenance.example.test",
                "127.0.0.1:0".parse().unwrap()).unwrap()).await.unwrap();
            let account = service.claim("127.0.0.1".parse().unwrap(), "setup", setup,
                "generated.maintenance", "generated maintenance password".into()).await.unwrap().id;
            Self { _dir: dir, service, account }
        }
        fn root(&self) -> Arc<DataRoot> { self.service.metadata.owner() }
        fn safety_path(&self) -> PathBuf { self.root().stores(&self.account).unwrap().directory.join("mcp-safety/safety.sqlite") }
        fn capture(&self) -> String {
            let root = self.root();
            let path = root.collection_path(&self.account).unwrap();
            // Newly provisioned generated collection, with no pending writes.
            let c = crate::collection::schema::open(&path, true).unwrap();
            crate::collection::schema::checkpoint(&c).unwrap();
            drop(c);
            let generation = path.parent().unwrap().file_name().unwrap().to_str().unwrap();
            let metadata = storage::inspect(root.database()).unwrap();
            let credential: i64 = metadata.query_row("SELECT generation FROM accounts WHERE id=?1", [&self.account], |r|r.get(0)).unwrap();
            let epoch = storage::reset::epoch(&metadata, &self.account).unwrap();
            safety::capture(&root, &self.account, &format!("{credential}:{epoch}:{generation}"), &fs::read(path).unwrap()).unwrap()
        }
        fn safety(&self) -> Connection { Connection::open(self.safety_path()).unwrap() }
        fn journal(&self) -> Connection { Connection::open(self.root().state().join("mcp-operations.sqlite")).unwrap() }
        fn expire_all(&self) { self.safety().execute("UPDATE points SET expires=0", []).unwrap(); }
        fn points(&self) -> i64 { self.safety().query_row("SELECT count(*) FROM points", [], |r|r.get(0)).unwrap() }
    }

    #[tokio::test]
    async fn idle_expiry_is_one_point_per_visit_cascades_media_and_keeps_live_points() {
        let f = Fixture::new().await;
        let live = f.capture();
        let db = f.safety();
        for id in ["generated-first-expired", "generated-second-expired"] {
            db.execute("INSERT INTO points SELECT ?1,created,0,publication,epoch,credential,media_usn,generation,size,digest,manifest,collection FROM points WHERE id=?2",
                params![id, live]).unwrap();
            db.execute("INSERT INTO media VALUES(?1,'generated.bin',?2)", params![id, b"generated expired bytes".as_slice()]).unwrap();
        }
        drop(db);
        let mut cursor = Cursor::default();
        cursor.sweep(&f.service).await.unwrap();
        assert_eq!(f.points(), 2);
        let db = f.safety();
        assert_eq!(db.query_row("SELECT count(*) FROM media", [], |r|r.get::<_, i64>(0)).unwrap(), 1);
        assert!(db.prepare("SELECT 1 FROM points WHERE id=?1").unwrap().exists([&live]).unwrap());
        drop(db);
        cursor.sweep(&f.service).await.unwrap(); // Keyset wrap.
        cursor.sweep(&f.service).await.unwrap();
        assert_eq!(f.points(), 1);
        assert_eq!(f.safety().query_row("SELECT count(*) FROM media", [], |r|r.get::<_, i64>(0)).unwrap(), 0);
    }

    #[tokio::test]
    async fn idle_v2_expiry_releases_reference_pin_by_foreign_key_cascade() {
        let f = Fixture::new().await;
        let inline = f.capture();
        assert_eq!(f.safety().pragma_query_value::<i64,_>(None,"user_version",|r|r.get(0)).unwrap(),1);
        let root = f.root();
        let mut metadata = storage::open(root.database(),false).unwrap();
        let tx = metadata.transaction().unwrap();
        for n in 1..=1025 {
            tx.execute("INSERT INTO media_names VALUES(?1,?2,?3,NULL)",params![f.account,format!("generated-expired-{n:04}.bin"),n]).unwrap();
        }
        tx.execute("UPDATE accounts SET media_usn=1025 WHERE id=?1",[&f.account]).unwrap();
        tx.commit().unwrap();drop(metadata);
        let referenced = f.capture();
        let db = f.safety();
        assert_eq!(db.pragma_query_value::<i64,_>(None,"user_version",|r|r.get(0)).unwrap(),2);
        assert!(safety::media_pinned(&root,&f.account).unwrap());
        assert_eq!(db.query_row("SELECT point FROM referenced_points",[],|r|r.get::<_,String>(0)).unwrap(),referenced);
        assert_eq!(db.query_row("SELECT count(*) FROM media",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        db.execute("UPDATE points SET expires=0 WHERE id=?1",[&referenced]).unwrap();drop(db);
        assert!(safety::media_pinned(&root,&f.account).unwrap(),"expiry alone cannot release a pin");
        Cursor::default().sweep(&f.service).await.unwrap();
        let db = f.safety();
        assert_eq!(f.points(),1);
        assert_eq!(db.query_row("SELECT id FROM points",[],|r|r.get::<_,String>(0)).unwrap(),inline);
        assert_eq!(db.query_row("SELECT count(*) FROM referenced_points",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        assert!(!safety::media_pinned(&root,&f.account).unwrap());
        assert_eq!(db.pragma_query_value::<i64,_>(None,"user_version",|r|r.get(0)).unwrap(),2);
    }

    fn seed_journal(f: &Fixture) {
        let c = f.journal();
        c.execute("INSERT INTO mcp_plans VALUES('expired-preview',?1,'generated-grant','generated-publication',0,?2,?2)",
            params![f.account, "generated expired preview".repeat(1024)]).unwrap();
        c.execute("INSERT INTO mcp_plans VALUES('live-preview',?1,'generated-grant','generated-publication',?2,'generated live preview',NULL)",
            params![f.account, accounts::now()+600]).unwrap();
        for status in ["committed", "not_committed", "prepared", "indeterminate"] {
            c.execute("INSERT INTO mcp_operations(id,account,grant_id,publication,request_id,created,body,summary,status) VALUES(?1,?2,'generated-grant','generated-publication',?1,0,?3,?3,?1)",
                params![status, f.account, "generated operation evidence".repeat(1024)]).unwrap();
            c.execute("INSERT INTO mcp_plan_claims VALUES(?1,?1)", [status]).unwrap();
        }
    }

    #[tokio::test]
    async fn idle_journal_expiry_preserves_unresolved_intents_claims_and_their_safety() {
        let f = Fixture::new().await;
        f.capture(); f.expire_all(); seed_journal(&f);
        assert!(Cursor::default().sweep(&f.service).await.is_err());
        let c = f.journal();
        let statuses = c.prepare("SELECT status FROM mcp_operations ORDER BY status").unwrap()
            .query_map([], |r|r.get::<_, String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
        assert_eq!(statuses, ["indeterminate", "prepared"]);
        assert_eq!(c.query_row("SELECT count(*) FROM mcp_plan_claims", [], |r|r.get::<_, i64>(0)).unwrap(), 2);
        assert_eq!(c.query_row("SELECT id FROM mcp_plans", [], |r|r.get::<_, String>(0)).unwrap(), "live-preview");
        assert_eq!(f.points(), 1);
    }

    #[tokio::test]
    async fn idle_study_checkpoint_runs_outside_publication_and_keeps_writer_fence() {
        let f=Fixture::new().await;
        let path=f.root().state().join("study.sqlite");
        let journal=super::super::study::recovery::Journal::open(&path).unwrap();
        journal.prepare(&f.account,"generated-generation","pending",b"digest",1_800_000_000_000,vec![],serde_json::Value::Null).unwrap();
        let wal=path.with_file_name("study.sqlite-wal");
        assert!(fs::metadata(&wal).unwrap().len()>0);
        let gate=f.service.barriers.get(&f.account).unwrap();
        let publication=gate.enter().await;
        Cursor::default().sweep(&f.service).await.unwrap();
        assert_eq!(fs::metadata(&wal).unwrap().len(),0);
        assert!(super::super::study::recovery::check(&path,&f.account).is_err());
        assert_eq!(journal.replay(&f.account,"generated-generation","pending",b"digest").unwrap_err().code,"storage_unavailable");
        drop(publication);
    }

    #[tokio::test]
    async fn sweep_settles_an_abandoned_study_intent_that_would_block_native_sync() {
        let f=Fixture::new().await;
        let root=f.root();
        let path=root.state().join("study.sqlite");
        let metadata=storage::inspect(root.database()).unwrap();
        let epoch=storage::reset::epoch(&metadata,&f.account).unwrap();
        let generation=super::super::study::recovery::generation(&root,&f.account,epoch).unwrap();
        let journal=super::super::study::recovery::Journal::open(&path).unwrap();
        journal.prepare(&f.account,&generation,"abandoned",b"digest",1_800_000_000_000,vec![],serde_json::Value::Null).unwrap();
        drop(journal);
        let fence=||journal::check_account(&root.state().join("mcp-operations.sqlite"),&f.account);
        assert!(fence().is_err());
        Cursor::default().sweep(&f.service).await.unwrap();
        fence().unwrap();
    }

    #[tokio::test]
    async fn preview_media_work_and_cleanup_contention_defer_safety_expiry() {
        let f = Fixture::new().await;
        f.capture(); f.expire_all();
        let gate = f.service.barriers.get(&f.account).unwrap();
        let preview = gate.media_work().await;
        Cursor::default().sweep(&f.service).await.unwrap();
        assert_eq!(f.points(), 1);
        assert!(gate.try_enter().is_some(), "media contention must leave publication available");
        drop(preview);
        let cleanup = gate.try_media_cleanup().unwrap();
        Cursor::default().sweep(&f.service).await.unwrap();
        assert_eq!(f.points(), 1);
        assert!(gate.try_enter().is_some());
        drop(cleanup);
        Cursor::default().sweep(&f.service).await.unwrap();
        assert_eq!(f.points(), 0);
        assert!(gate.try_media_cleanup().is_some());
        assert!(gate.try_enter().is_some());
    }

    #[tokio::test]
    async fn contention_pending_restore_and_stale_epoch_leave_safety_evidence_intact() {
        let f = Fixture::new().await;
        f.capture(); f.expire_all();
        let gate = f.service.barriers.get(&f.account).unwrap();
        let publication = gate.enter().await;
        Cursor::default().sweep(&f.service).await.unwrap();
        assert_eq!(f.points(), 1);
        assert!(gate.try_media_cleanup().is_some(), "publication contention must release cleanup");
        drop(publication);
        let root = f.root();
        let c = storage::open(root.database(), false).unwrap();
        c.execute_batch("CREATE TABLE mcp_safety_recovery(singleton INTEGER PRIMARY KEY,intent BLOB NOT NULL); INSERT INTO mcp_safety_recovery VALUES(1,x'FF');").unwrap();
        assert!(Cursor::default().sweep(&f.service).await.is_err());
        assert_eq!(f.points(), 1); // Even malformed intent must preserve rollback.
        c.execute("DELETE FROM mcp_safety_recovery", []).unwrap();
        c.execute("UPDATE service_state SET admission_open=0", []).unwrap();
        assert!(Cursor::default().sweep(&f.service).await.is_err());
        assert_eq!(f.points(), 1);
        c.execute("UPDATE service_state SET admission_open=1", []).unwrap();
        c.execute("INSERT INTO account_data_epochs VALUES(?1,1)", [&f.account]).unwrap();
        assert!(eligible(&c, &f.account, 0).is_err());
        assert_eq!(f.points(), 1);
    }

    #[tokio::test]
    async fn absent_stores_are_not_created_and_foreign_owner_is_refused() {
        let f = Fixture::new().await;
        Cursor::default().sweep(&f.service).await.unwrap();
        assert!(!f.safety_path().parent().unwrap().exists());
        f.capture(); f.expire_all();
        f.safety().execute("UPDATE owner SET account='generated-foreign-account'", []).unwrap();
        assert!(Cursor::default().sweep(&f.service).await.is_err());
        assert_eq!(f.points(), 1);
    }

    #[tokio::test]
    async fn sqlite_and_worker_contention_defer_without_retaining_publication() {
        let f = Fixture::new().await;
        f.capture(); f.expire_all();
        let locked = f.safety();
        locked.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(Cursor::default().sweep(&f.service).await.is_err());
        assert_eq!(f.points(), 1);
        let gate = f.service.barriers.get(&f.account).unwrap();
        assert!(gate.try_enter().is_some());
        assert!(gate.try_media_cleanup().is_some());
        locked.execute_batch("ROLLBACK").unwrap();
        let capacity = f.service.metadata.test_hold_capacity();
        assert!(Cursor::default().sweep(&f.service).await.is_err());
        assert!(gate.try_enter().is_some());
        assert!(gate.try_media_cleanup().is_some());
        assert_eq!(f.points(), 1);
        drop(capacity);
        Cursor::default().sweep(&f.service).await.unwrap();
        assert_eq!(f.points(), 0);
    }

    #[cfg(feature = "test-hooks")]
    #[tokio::test]
    async fn reset_between_selection_and_admission_cannot_expire_recreated_safety() {
        let f = Fixture::new().await;
        f.capture(); f.expire_all();
        let selected = f.service.hooks.arm("mcp_maintenance_selected");
        let service = f.service.clone();
        let sweep = tokio::spawn(async move { Cursor::default().sweep(&service).await });
        tokio::time::timeout(Duration::from_secs(30), selected.arrived()).await.unwrap();
        let (_, session) = f.service.browser_login("127.0.0.1".parse().unwrap(), "generated.maintenance",
            "generated maintenance password".into()).await.unwrap();
        let actor = f.service.browser_authority(&session).await.unwrap();
        f.service.reset_data(actor, f.account.clone()).await.unwrap();
        let replacement = f.capture(); f.expire_all();
        selected.resume();
        assert!(tokio::time::timeout(Duration::from_secs(30), sweep).await.unwrap().unwrap().is_err());
        assert_eq!(f.points(), 1);
        assert_eq!(f.safety().query_row("SELECT id FROM points", [], |r|r.get::<_, String>(0)).unwrap(), replacement);
    }
}
