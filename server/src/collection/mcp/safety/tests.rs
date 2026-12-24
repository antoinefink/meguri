// SPDX-License-Identifier: MIT
//! Generated disposable collections only; never reads any operator inputs.
use super::*;
use crate::{Config, Service, collection::schema, media::{blobs::Content, index}};

const PASSWORD: &str = "synthetic safety password 2026";
struct Fixture {
    scratch: tempfile::TempDir, account: String, sibling: String, session: String,
}
impl Fixture {
    fn new() -> Self {
        let scratch = tempfile::tempdir().unwrap();
        let mut root = DataRoot::acquire(&scratch.path().join("owner"),true).unwrap();
        root.init().unwrap();
        let setup = root.setup_code().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (account,sibling,session) = runtime.block_on(async {
            let service = Service::open(root,config()).await.unwrap();
            let ip = "127.0.0.1".parse().unwrap();
            let admin = service.claim(ip,"setup",setup,"safety.admin",PASSWORD.into()).await.unwrap();
            let (_,session) = service.browser_login(ip,"safety.admin",PASSWORD.into()).await.unwrap();
            let authority = service.browser_authority(&session).await.unwrap();
            let invite = service.invitation(authority).await.unwrap();
            let token = invite.url.split("#token=").nth(1).unwrap().to_owned();
            let sibling = service.claim(ip,"invite",token,"safety.sibling",PASSWORD.into()).await.unwrap();
            (admin.id,sibling.id,session)
        });
        Self {scratch,account,sibling,session}
    }
    fn root(&self) -> DataRoot { DataRoot::acquire(&self.scratch.path().join("owner"),false).unwrap() }
    fn request(&self, point: &str, generation: &str) -> OperatorRequest {
        OperatorRequest::Restore {account:self.account.clone(),point:point.into(),current_generation:generation.into()}
    }
}
fn config() -> Config { Config::new("https://example.test","127.0.0.1:0".parse().unwrap()).unwrap() }
fn mark(root: &DataRoot, account: &str, value: i64) {
    let c = schema::open(&root.collection_path(account).unwrap(),true).unwrap();
    c.execute("UPDATE col SET crt=?1 WHERE id=1",[value]).unwrap();
    schema::checkpoint(&c).unwrap();
}
fn marker(root: &DataRoot, account: &str) -> i64 {
    schema::open(&root.collection_path(account).unwrap(),false).unwrap()
        .query_row("SELECT crt FROM col WHERE id=1",[],|r|r.get(0)).unwrap()
}
fn add_media(root: &DataRoot, account: &str, name: &str, bytes: &[u8]) {
    let blob = format!("blob-{}",crypto::random_token().unwrap());
    let mut file = at::open(&root.media_directory(account).unwrap(),&blob,false,true).unwrap();
    file.write_all(bytes).unwrap(); file.sync_all().unwrap();
    root.media_directory(account).unwrap().sync_all().unwrap();
    let mut c = crate::storage::open(root.database(),false).unwrap();
    let tx = c.transaction().unwrap();
    let content = Content {blob,size:u64::try_from(bytes.len()).unwrap(),sha1:crate::media::blobs::hex(&sha1::Sha1::digest(bytes)),sha256:hash(bytes)};
    index::apply(&tx,account,&[(name.into(),Some(content))],&[true]).unwrap();
    tx.commit().unwrap();
}
fn publication(root: &DataRoot, account: &str) -> String {
    let live = state(&crate::storage::inspect(root.database()).unwrap(),account,true).unwrap();
    format!("{}:{}:{}",live.credential,live.epoch,generation(root,account).unwrap())
}
fn capture_current(root: &DataRoot, account: &str) -> String {
    capture(root,account,&publication(root,account),&recovery::snapshot_current(root,account).unwrap()).unwrap()
}
// Existing fixtures capture immediately; stale-baseline tests pass their pinned
// cursor explicitly to the production entry point.
fn capture_for_preview(root: &DataRoot, account: &str, publication: &str, bytes: &[u8]) -> Result<String> {
    let c = crate::storage::inspect(root.database())?;
    c.busy_timeout(Duration::ZERO)?;
    super::capture_for_preview(root,account,publication,bytes,index::cursor(&c,account)?)
}
fn admission(root: &DataRoot) -> bool {
    crate::storage::inspect(root.database()).unwrap().query_row("SELECT admission_open FROM service_state",[],|r|r.get(0)).unwrap()
}

#[test]
fn disposable_restore_preserves_sibling_and_rollback_invalidates_credentials_and_forces_full_sync() {
    let f = Fixture::new(); let root = f.root();
    mark(&root,&f.account,123);
    add_media(&root,&f.account,"retained.bin",b"generated original media");
    let point = capture_current(&root,&f.account);
    verify(&root,&f.account,&publication(&root,&f.account),&point).unwrap();
    let sibling_bytes = recovery::snapshot_current(&root,&f.sibling).unwrap();
    let sibling_state = state(&crate::storage::inspect(root.database()).unwrap(),&f.sibling,false).unwrap();
    mark(&root,&f.account,456);
    add_media(&root,&f.account,"retained.bin",b"generated replacement media");
    add_media(&root,&f.account,"later.bin",b"generated later media");
    let old_generation = generation(&root,&f.account).unwrap();
    let old_stamps: (i64,i64) = schema::open(&root.collection_path(&f.account).unwrap(),false).unwrap()
        .query_row("SELECT scm,mod FROM col",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    let output = operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,&old_generation)).unwrap();
    let listed: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(listed["admission_open"],true);
    let root = f.root();
    assert_eq!(marker(&root,&f.account),123);
    assert_ne!(generation(&root,&f.account).unwrap(),old_generation);
    let stamps: (i64,i64) = schema::open(&root.collection_path(&f.account).unwrap(),false).unwrap()
        .query_row("SELECT scm,mod FROM col",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert!(stamps.0 > old_stamps.0 && stamps.1 > old_stamps.1);
    assert_eq!(recovery::snapshot_current(&root,&f.sibling).unwrap(),sibling_bytes);
    let c = crate::storage::inspect(root.database()).unwrap();
    assert_eq!(state(&c,&f.sibling,false).unwrap(),sibling_state);
    let recovered = state(&c,&f.account,false).unwrap();
    assert_eq!((recovered.epoch,recovered.credential),(1,2));
    let old_session_revoked: bool = c.query_row("SELECT revoked FROM credentials WHERE hash=?1",[crypto::bearer(&f.session).unwrap().as_slice()],|r|r.get(0)).unwrap();
    assert!(old_session_revoked);
    let media = crate::storage::backups::media(&c,&f.account,None).unwrap();
    assert_eq!(media.len(),1);
    assert_eq!(read_bounded(root.media_blob(&f.account,&media["retained.bin"].blob).unwrap(),1024).unwrap(),b"generated original media");
    assert!(index::state(&c,&f.account,"later.bin").unwrap().unwrap().content.is_none());
    assert!(verify(&root,&f.account,&publication(&root,&f.account),&point).is_err());
    let db = database(&root,&f.account,false).unwrap();
    let rollback: String = db.query_row("SELECT id FROM points WHERE id<>?1",[&point],|r|r.get(0)).unwrap();
    let payload = load(&db,&f.account,&rollback,false).unwrap();
    assert_eq!(payload.manifest.media.len(),2);
    drop(db); drop(c);
    let current = generation(&root,&f.account).unwrap();
    operator(root,f.account.clone(),PASSWORD.into(),f.request(&rollback,&current)).unwrap();
    let root = f.root();
    assert_eq!(marker(&root,&f.account),456);
    root.check_initialized().unwrap();
}

#[test]
fn foreign_point_wrong_confirmation_and_unauthenticated_operator_have_no_effects() {
    let f = Fixture::new(); let root = f.root();
    let foreign = capture_current(&root,&f.sibling);
    let before = generation(&root,&f.account).unwrap();
    let snapshot = recovery::snapshot_current(&root,&f.account).unwrap();
    assert!(operator(root,f.account.clone(),PASSWORD.into(),f.request(&foreign,&before)).is_err());
    let root = f.root();
    assert!(admission(&root));
    assert_eq!(recovery::snapshot_current(&root,&f.account).unwrap(),snapshot);
    let point = capture_current(&root,&f.account);
    assert!(operator(root,f.account.clone(),"incorrect synthetic password".into(),OperatorRequest::List {account:f.account.clone()}).is_err());
    let root = f.root();
    assert!(operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,"wrong-generation")).is_err());
    let root = f.root();
    assert!(admission(&root));
    assert_eq!(generation(&root,&f.account).unwrap(),before);
    assert_eq!(database(&root,&f.account,false).unwrap().query_row("SELECT count(*) FROM points",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    // The stored hash of an account without a password authenticates nobody.
    let c = crate::storage::open(root.database(),false).unwrap();
    c.execute("INSERT INTO passkeys VALUES('id',?1,'sync.example.test',zeroblob(16),zeroblob(65),0,1,'','Synthetic',0,NULL)",[&f.account]).unwrap();
    c.execute("INSERT INTO passwordless VALUES(?1)",[&f.account]).unwrap();
    drop(c);
    assert_eq!(operator(root,f.account.clone(),PASSWORD.into(),OperatorRequest::List {account:f.account.clone()}).unwrap_err().code,"permission_denied");
}

#[test]
fn final_check_refuses_publication_epoch_media_expiry_and_generation_changes() {
    let f = Fixture::new(); let root = f.root();
    let point = capture_current(&root,&f.account);
    assert!(verify(&root,&f.account,"other-publication",&point).is_err());
    assert!(verify(&root,&f.sibling,&publication(&root,&f.sibling),&point).is_err());
    add_media(&root,&f.account,"change.bin",b"generated media change");
    assert!(verify(&root,&f.account,&publication(&root,&f.account),&point).is_err());
    let fresh = capture_current(&root,&f.account);
    let c = crate::storage::open(root.database(),false).unwrap();
    c.execute("INSERT INTO account_data_epochs VALUES(?1,1)",[&f.account]).unwrap();
    assert!(verify(&root,&f.account,&publication(&root,&f.account),&fresh).is_err());
    let fresh = capture_current(&root,&f.account);
    database(&root,&f.account,false).unwrap().execute("UPDATE points SET expires=?2 WHERE id=?1",params![fresh,now()]).unwrap();
    assert!(verify(&root,&f.account,&publication(&root,&f.account),&fresh).is_err());
    let fresh = capture_current(&root,&f.account);
    let original_publication = publication(&root,&f.account);
    let bytes = recovery::snapshot_current(&root,&f.account).unwrap();
    let mut stage = root.stage_collection(&f.account).unwrap();
    stage.writer().unwrap().write_all(&bytes).unwrap();
    stage.durable().unwrap();
    stage.activate_notifying(||{}).unwrap();
    assert!(verify(&root,&f.account,&original_publication,&fresh).is_err());
    assert!(verify(&root,&f.account,&publication(&root,&f.account),&fresh).is_err());
}

#[test]
fn capture_refuses_stale_credential_epoch_and_generation_before_creating_storage() {
    for changed in ["credential","epoch","generation"] {
        let f = Fixture::new(); let root = f.root();
        mark(&root,&f.account,123);
        let original_publication = publication(&root,&f.account);
        let bytes = recovery::snapshot_current(&root,&f.account).unwrap();
        match changed {
            "credential" => {
                crate::storage::open(root.database(),false).unwrap()
                    .execute("UPDATE accounts SET generation=generation+1 WHERE id=?1",[&f.account]).unwrap();
            },
            "epoch" => {
                crate::storage::open(root.database(),false).unwrap()
                    .execute("INSERT INTO account_data_epochs VALUES(?1,1)",[&f.account]).unwrap();
            },
            "generation" => {
                let mut stage = root.stage_collection(&f.account).unwrap();
                stage.writer().unwrap().write_all(&bytes).unwrap();
                stage.durable().unwrap();
                stage.activate_notifying(||{}).unwrap();
            },
            _ => unreachable!(),
        }
        mark(&root,&f.account,456);
        assert_ne!(publication(&root,&f.account),original_publication);
        assert_eq!(capture(&root,&f.account,&original_publication,&bytes).unwrap_err().code,"safety_unavailable","{changed}");
        let path = root.stores(&f.account).unwrap().directory.join("mcp-safety");
        assert!(!path.exists(),"stale {changed} must fail before safety storage opens");
        assert_eq!(marker(&root,&f.account),456);
        assert!(admission(&root));
        // The current baseline remains usable after the stale attempt.
        let point = capture_current(&root,&f.account);
        verify(&root,&f.account,&publication(&root,&f.account),&point).unwrap();
    }
}

#[test]
fn preview_refuses_torn_collection_and_media_baseline_before_creating_storage() {
    let f = Fixture::new(); let root = f.root();
    mark(&root,&f.account,123);
    add_media(&root,&f.account,"baseline.bin",b"generated baseline media");
    let original_publication = publication(&root,&f.account);
    let bytes = recovery::snapshot_current(&root,&f.account).unwrap();
    let cursor = index::cursor(&crate::storage::inspect(root.database()).unwrap(),&f.account).unwrap();
    // Ordinary collection and media writes retain the same publication.
    mark(&root,&f.account,456);
    schema::open(&root.collection_path(&f.account).unwrap(),true).unwrap()
        .execute("UPDATE col SET mod=mod+1,usn=usn+1 WHERE id=1",[]).unwrap();
    add_media(&root,&f.account,"baseline.bin",b"generated advanced media");
    assert_eq!(publication(&root,&f.account),original_publication);
    assert!(index::cursor(&crate::storage::inspect(root.database()).unwrap(),&f.account).unwrap()>cursor);
    assert_ne!(recovery::snapshot_current(&root,&f.account).unwrap(),bytes);
    assert_eq!(super::capture_for_preview(&root,&f.account,&original_publication,&bytes,cursor).unwrap_err().code,"safety_unavailable");
    assert!(!root.stores(&f.account).unwrap().directory.join("mcp-safety").exists(),"torn baseline must fail before safety storage opens");
    assert_eq!(marker(&root,&f.account),456);
    assert!(admission(&root));
    let current = recovery::snapshot_current(&root,&f.account).unwrap();
    let point = capture_for_preview(&root,&f.account,&original_publication,&current).unwrap();
    verify(&root,&f.account,&original_publication,&point).unwrap();
    assert_eq!(load(&database(&root,&f.account,false).unwrap(),&f.account,&point,false).unwrap().collection,current);
}

#[test]
fn reserved_preview_reports_stale_cursor_and_publication_as_conflict_without_effects() {
    for changed in ["media","credential","epoch","generation"] {
        let f = Fixture::new(); let root = f.root();
        mark(&root,&f.account,123);
        let original_publication = publication(&root,&f.account);
        let bytes = recovery::snapshot_current(&root,&f.account).unwrap();
        let cursor = index::cursor(&crate::storage::inspect(root.database()).unwrap(),&f.account).unwrap();
        let budget = crate::limits::TempBudget::new(config().temp_bytes);
        let reservation = reserve_preview(&budget,bytes.len() as u64).unwrap();
        match changed {
            "media" => add_media(&root,&f.account,"advanced.bin",b"generated advanced media"),
            "credential" => {
                crate::storage::open(root.database(),false).unwrap()
                    .execute("UPDATE accounts SET generation=generation+1 WHERE id=?1",[&f.account]).unwrap();
            },
            "epoch" => {
                crate::storage::open(root.database(),false).unwrap()
                    .execute("INSERT INTO account_data_epochs VALUES(?1,1)",[&f.account]).unwrap();
            },
            "generation" => {
                let mut stage = root.stage_collection(&f.account).unwrap();
                stage.writer().unwrap().write_all(&bytes).unwrap();
                stage.durable().unwrap();
                stage.activate_notifying(||{}).unwrap();
            },
            _ => unreachable!(),
        }
        if changed == "media" {
            assert_eq!(publication(&root,&f.account),original_publication);
            assert!(index::cursor(&crate::storage::inspect(root.database()).unwrap(),&f.account).unwrap()>cursor);
        } else {
            assert_ne!(publication(&root,&f.account),original_publication);
        }
        mark(&root,&f.account,456);
        let current = recovery::snapshot_current(&root,&f.account).unwrap();
        let current_state = state(&crate::storage::inspect(root.database()).unwrap(),&f.account,true).unwrap();
        let current_generation = generation(&root,&f.account).unwrap();
        assert_eq!(capture_reserved_preview(&root,&f.account,&original_publication,&bytes,cursor,&reservation).unwrap_err().code,"conflict","{changed}");
        assert!(!root.stores(&f.account).unwrap().directory.join("mcp-safety").exists(),"stale {changed} must not create a backup");
        assert_eq!(recovery::snapshot_current(&root,&f.account).unwrap(),current);
        assert_eq!(state(&crate::storage::inspect(root.database()).unwrap(),&f.account,true).unwrap(),current_state);
        assert_eq!(generation(&root,&f.account).unwrap(),current_generation);
        assert!(admission(&root));
    }
}

#[test]
fn reserved_preview_scrubs_storage_failure_as_unavailable() {
    let f = Fixture::new(); let root = f.root();
    let bytes = recovery::snapshot_current(&root,&f.account).unwrap();
    let publication = publication(&root,&f.account);
    let baseline = state(&crate::storage::inspect(root.database()).unwrap(),&f.account,true).unwrap();
    let budget = crate::limits::TempBudget::new(config().temp_bytes);
    let reservation = reserve_preview(&budget,bytes.len() as u64).unwrap();
    let mut db = database(&root,&f.account,true).unwrap();
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).unwrap();
    assert_eq!(capture_reserved_preview(&root,&f.account,&publication,&bytes,baseline.media_usn,&reservation).unwrap_err().code,"safety_unavailable");
    assert_eq!(tx.query_row("SELECT count(*) FROM points",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(recovery::snapshot_current(&root,&f.account).unwrap(),bytes);
    assert_eq!(state(&crate::storage::inspect(root.database()).unwrap(),&f.account,true).unwrap(),baseline);
    assert!(admission(&root));
}

#[test]
fn safety_database_writes_enable_secure_delete_on_create_and_reopen() {
    let f = Fixture::new(); let root = f.root();
    for create in [true,false] {
        let db = database(&root,&f.account,create).unwrap();
        assert_eq!(db.pragma_query_value::<i64,_>(None,"secure_delete",|r|r.get(0)).unwrap(),1);
    }
}

#[test]
fn corrupt_media_and_collection_fail_before_admission_closes() {
    for collection in [false,true] {
        let f = Fixture::new(); let root = f.root();
        add_media(&root,&f.account,"private.bin",b"generated safety bytes");
        let point = capture_current(&root,&f.account);
        let db = database(&root,&f.account,false).unwrap();
        if collection { db.execute("UPDATE points SET collection=x'00' WHERE id=?1",[&point]).unwrap(); }
        else { db.execute("UPDATE media SET bytes=zeroblob(length(bytes)) WHERE point=?1",[&point]).unwrap(); }
        drop(db);
        let current = generation(&root,&f.account).unwrap();
        assert!(operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,&current)).is_err());
        let root = f.root(); assert!(admission(&root));
        assert_eq!(generation(&root,&f.account).unwrap(),current);
    }
}

#[test]
fn duplicate_previews_reuse_verified_point_without_spending_slots_or_extending_retention() {
    let f = Fixture::new(); let root = f.root();
    mark(&root,&f.account,123);
    add_media(&root,&f.account,"preview.bin",b"generated preview media");
    add_media(&root,&f.account,"alias.bin",b"generated alias media");
    let bytes = recovery::snapshot_current(&root,&f.account).unwrap();
    let publication = publication(&root,&f.account);
    let point = capture_for_preview(&root,&f.account,&publication,&bytes).unwrap();
    let db = database(&root,&f.account,false).unwrap();
    // Give the retained point an older timestamp so an accidental retention
    // refresh cannot hide behind captures finishing within the same second.
    let stamp = now()-3600;
    let expiry = stamp+RETENTION_SECONDS;
    db.execute("UPDATE points SET created=?2,expires=?3 WHERE id=?1",params![point,stamp,expiry]).unwrap();
    for _ in 0..MAX_POINTS+2 {
        assert_eq!(capture_for_preview(&root,&f.account,&publication,&bytes).unwrap(),point);
    }
    assert_eq!(db.query_row("SELECT count(*) FROM points",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    assert_eq!(db.query_row("SELECT count(*) FROM media",[],|r|r.get::<_,i64>(0)).unwrap(),2);
    assert_eq!(db.query_row("SELECT created,expires FROM points WHERE id=?1",[&point],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).unwrap(),(stamp,expiry));
    verify(&root,&f.account,&publication,&point).unwrap();
    assert_eq!(load(&db,&f.account,&point,false).unwrap().collection,bytes);
    assert_eq!(marker(&root,&f.account),123);
}

#[test]
fn preview_reuse_requires_exact_collection_bytes_even_when_slots_are_full() {
    let f = Fixture::new(); let root = f.root();
    mark(&root,&f.account,123);
    let publication = publication(&root,&f.account);
    let original = recovery::snapshot_current(&root,&f.account).unwrap();
    let first = capture_for_preview(&root,&f.account,&publication,&original).unwrap();
    mark(&root,&f.account,456);
    let changed = recovery::snapshot_current(&root,&f.account).unwrap();
    assert_ne!(changed,original);
    let second = capture_for_preview(&root,&f.account,&publication,&changed).unwrap();
    assert_ne!(first,second);
    for _ in 2..MAX_POINTS-2 { capture(&root,&f.account,&publication,&changed).unwrap(); }
    // Reuse works at capacity; neither a fresh point nor an eviction is needed.
    let reused = capture_for_preview(&root,&f.account,&publication,&changed).unwrap();
    let db = database(&root,&f.account,false).unwrap();
    assert_eq!(load(&db,&f.account,&reused,false).unwrap().collection,changed);
    mark(&root,&f.account,789);
    let newest = recovery::snapshot_current(&root,&f.account).unwrap();
    assert_ne!(newest,changed);
    assert_eq!(capture_for_preview(&root,&f.account,&publication,&newest).unwrap_err().code,"safety_unavailable");
    assert_eq!(db.query_row("SELECT count(*) FROM points",[],|r|r.get::<_,i64>(0)).unwrap(),sql_integer(MAX_POINTS-2).unwrap());
    assert_eq!(load(&db,&f.account,&first,false).unwrap().collection,original);
    assert_eq!(load(&db,&f.account,&second,false).unwrap().collection,changed);
    assert_eq!(marker(&root,&f.account),789);
}

#[test]
fn preview_skips_near_expiry_without_refreshing_or_evicting_it() {
    let f = Fixture::new(); let root = f.root();
    let publication = publication(&root,&f.account);
    let bytes = recovery::snapshot_current(&root,&f.account).unwrap();
    let first = capture_for_preview(&root,&f.account,&publication,&bytes).unwrap();
    let db = database(&root,&f.account,false).unwrap();
    let expiry = now()+PREVIEW_REUSE_SECONDS-60;
    db.execute("UPDATE points SET created=?2,expires=?3 WHERE id=?1",params![first,expiry-RETENTION_SECONDS,expiry]).unwrap();
    let second = capture_for_preview(&root,&f.account,&publication,&bytes).unwrap();
    assert_ne!(first,second);
    assert_eq!(expires(&root,&f.account,&first).unwrap(),expiry);
    assert_eq!(capture_for_preview(&root,&f.account,&publication,&bytes).unwrap(),second);
    assert_eq!(db.query_row("SELECT count(*) FROM points",[],|r|r.get::<_,i64>(0)).unwrap(),2);
}

#[test]
fn preview_reuse_requires_current_authority_generation_and_complete_media_state() {
    for changed in ["credential","epoch","generation","media","media_same_cursor"] {
        let f = Fixture::new(); let root = f.root();
        add_media(&root,&f.account,"original.bin",b"generated original preview bytes");
        let bytes = recovery::snapshot_current(&root,&f.account).unwrap();
        let old_publication = publication(&root,&f.account);
        let first = capture_for_preview(&root,&f.account,&old_publication,&bytes).unwrap();
        let c = crate::storage::open(root.database(),false).unwrap();
        match changed {
            "credential" => { c.execute("UPDATE accounts SET generation=generation+1 WHERE id=?1",[&f.account]).unwrap(); },
            "epoch" => { c.execute("INSERT INTO account_data_epochs VALUES(?1,1)",[&f.account]).unwrap(); },
            "generation" => {
                let mut stage = root.stage_collection(&f.account).unwrap();
                stage.writer().unwrap().write_all(&bytes).unwrap();
                stage.durable().unwrap();
                stage.activate_notifying(||{}).unwrap();
            },
            "media" => add_media(&root,&f.account,"original.bin",b"generated replaced preview bytes"),
            "media_same_cursor" => { c.execute("UPDATE media_names SET name='renamed.bin' WHERE account_id=?1",[&f.account]).unwrap(); },
            _ => unreachable!(),
        }
        let current_publication = publication(&root,&f.account);
        if current_publication != old_publication {
            assert_eq!(capture_for_preview(&root,&f.account,&old_publication,&bytes).unwrap_err().code,"safety_unavailable","{changed}");
        }
        let second = capture_for_preview(&root,&f.account,&current_publication,&bytes).unwrap();
        assert_ne!(first,second,"{changed}");
        assert_eq!(capture_for_preview(&root,&f.account,&current_publication,&bytes).unwrap(),second,"{changed}");
        let db = database(&root,&f.account,false).unwrap();
        assert_eq!(db.query_row("SELECT count(*) FROM points",[],|r|r.get::<_,i64>(0)).unwrap(),2,"{changed}");
        assert_eq!(load(&db,&f.account,&first,false).unwrap().collection,bytes);
        assert_eq!(capture_for_preview(&root,&f.account,"wrong-publication",&bytes).unwrap_err().code,"safety_unavailable");
    }
}

#[test]
fn preview_never_reuses_corrupt_retained_payload_or_damaged_live_media() {
    for damaged in ["manifest","media","live_media"] {
        let f = Fixture::new(); let root = f.root();
        add_media(&root,&f.account,"preview.bin",b"generated integrity preview media");
        let bytes = recovery::snapshot_current(&root,&f.account).unwrap();
        let publication = publication(&root,&f.account);
        let point = capture_for_preview(&root,&f.account,&publication,&bytes).unwrap();
        let db = database(&root,&f.account,false).unwrap();
        match damaged {
            "manifest" => { db.execute("UPDATE points SET digest=zeroblob(32) WHERE id=?1",[&point]).unwrap(); },
            "media" => { db.execute("UPDATE media SET bytes=zeroblob(length(bytes)) WHERE point=?1",[&point]).unwrap(); },
            "live_media" => {
                let c = crate::storage::inspect(root.database()).unwrap();
                let blob: String = c.query_row("SELECT blob FROM media_names WHERE account_id=?1 AND name='preview.bin'",[&f.account],|r|r.get(0)).unwrap();
                let file = at::open(&root.media_directory(&f.account).unwrap(),&blob,false,false).unwrap();
                file.set_len(0).unwrap(); file.sync_all().unwrap();
            },
            _ => unreachable!(),
        }
        assert_eq!(capture_for_preview(&root,&f.account,&publication,&bytes).unwrap_err().code,"safety_unavailable","{damaged}");
        assert_eq!(db.query_row("SELECT count(*) FROM points",[],|r|r.get::<_,i64>(0)).unwrap(),1);
        assert!(admission(&root));
    }
}

#[test]
fn capacity_keeps_unexpired_points_and_reserves_two_offline_rollback_slots() {
    let f = Fixture::new(); let root = f.root();
    mark(&root,&f.account,123);
    let bytes = recovery::snapshot_current(&root,&f.account).unwrap();
    let first = capture(&root,&f.account,&publication(&root,&f.account),&bytes).unwrap();
    for _ in 1..MAX_POINTS-2 { capture(&root,&f.account,&publication(&root,&f.account),&bytes).unwrap(); }
    assert!(capture(&root,&f.account,&publication(&root,&f.account),&bytes).is_err());
    // Fill the advertised byte allowance too, without allocating dummy blobs.
    let db = database(&root,&f.account,false).unwrap();
    let total = sql_size(db.query_row("SELECT sum(size) FROM points",[],|r|r.get::<_,i64>(0)).unwrap()).unwrap();
    db.execute("UPDATE points SET size=size+?2 WHERE id=?1",params![first,sql_integer(MAX_STORED_BYTES-2*MAX_POINT_BYTES-total).unwrap()]).unwrap();
    drop(db);
    verify(&root,&f.account,&publication(&root,&f.account),&first).unwrap();
    mark(&root,&f.account,456);
    let current = generation(&root,&f.account).unwrap();
    operator(root,f.account.clone(),PASSWORD.into(),f.request(&first,&current)).unwrap();
    let root = f.root(); let db = database(&root,&f.account,false).unwrap();
    assert_eq!(marker(&root,&f.account),123);
    assert_eq!(db.query_row("SELECT count(*) FROM points",[],|r|r.get::<_,i64>(0)).unwrap(),sql_integer(MAX_POINTS-1).unwrap());
    let rollback: String = db.query_row("SELECT id FROM points WHERE publication=?1",[format!("operator:{current}")],|r|r.get(0)).unwrap();
    drop(db);
    let current = generation(&root,&f.account).unwrap();
    operator(root,f.account.clone(),PASSWORD.into(),f.request(&rollback,&current)).unwrap();
    let root = f.root(); let db = database(&root,&f.account,false).unwrap();
    assert_eq!(marker(&root,&f.account),456);
    assert_eq!(db.query_row("SELECT count(*) FROM points",[],|r|r.get::<_,i64>(0)).unwrap(),sql_integer(MAX_POINTS).unwrap());
    assert!(db.query_row("SELECT sum(size) FROM points",[],|r|r.get::<_,i64>(0)).unwrap()<=sql_integer(MAX_STORED_BYTES).unwrap());
    assert_eq!(crate::storage::inspect(root.database()).unwrap().query_row("SELECT count(*) FROM backup_points",[],|r|r.get::<_,i64>(0)).unwrap(),0);
}

#[test]
fn oversized_collection_media_manifest_and_full_storage_refuse_closed() {
    let f = Fixture::new(); let root = f.root();
    assert!(capture(&root,&f.account,&publication(&root,&f.account),&vec![0;MAX_COLLECTION_BYTES+1]).is_err());
    let point = capture_current(&root,&f.account);
    let db = database(&root,&f.account,false).unwrap();
    db.execute("UPDATE points SET size=?1",[sql_integer(MAX_STORED_BYTES-2*MAX_POINT_BYTES).unwrap()]).unwrap();
    assert!(capture(&root,&f.account,&publication(&root,&f.account),&recovery::snapshot_current(&root,&f.account).unwrap()).is_err());
    verify(&root,&f.account,&publication(&root,&f.account),&point).unwrap();
    db.execute("UPDATE points SET size=1",[]).unwrap();
    let mut c = crate::storage::open(root.database(),false).unwrap();
    let tx = c.transaction().unwrap();
    let blob = format!("blob-{}",crypto::random_token().unwrap());
    tx.execute("INSERT INTO media_blobs(account_id,blob,size,sha1,sha256) VALUES(?1,?2,?3,?4,?5)",params![f.account,blob,sql_integer(MAX_FILE_BYTES).unwrap(),"0".repeat(40),vec![0u8;32]]).unwrap();
    let aliases = MAX_MEDIA_BYTES/MAX_FILE_BYTES+1;
    for n in 1..=aliases {
        tx.execute("INSERT INTO media_names VALUES(?1,?2,?3,?4)",params![f.account,format!("oversized-{n}.bin"),sql_integer(n).unwrap(),blob]).unwrap();
    }
    tx.execute("UPDATE accounts SET media_usn=?2 WHERE id=?1",params![f.account,sql_integer(aliases).unwrap()]).unwrap();
    tx.commit().unwrap();
    assert!(capture(&root,&f.account,&publication(&root,&f.account),&recovery::snapshot_current(&root,&f.account).unwrap()).is_err());
    c.execute("DELETE FROM media_names WHERE account_id=?1",[&f.account]).unwrap();
    let tx = c.transaction().unwrap();
    for n in 1..=MAX_MEDIA_NAMES+1 {
        tx.execute("INSERT INTO media_names VALUES(?1,?2,?3,NULL)",params![f.account,format!("generated-{n}"),sql_integer(n).unwrap()]).unwrap();
    }
    tx.execute("UPDATE accounts SET media_usn=?2 WHERE id=?1",params![f.account,sql_integer(MAX_MEDIA_NAMES+1).unwrap()]).unwrap();
    tx.commit().unwrap();
    assert!(capture(&root,&f.account,&publication(&root,&f.account),&recovery::snapshot_current(&root,&f.account).unwrap()).is_err());
    assert!(admission(&root));
}

#[test]
fn symlinks_and_cross_account_storage_copies_are_refused() {
    let f = Fixture::new(); let root = f.root();
    let point = capture_current(&root,&f.account);
    let source = root.stores(&f.account).unwrap().directory.join("mcp-safety/safety.sqlite");
    let sibling = root.bound_dir(&relative(&f.sibling).join("mcp-safety"),true).unwrap();
    at::open(&sibling,"safety.sqlite",false,true).unwrap().write_all(&std::fs::read(&source).unwrap()).unwrap();
    assert!(database(&root,&f.sibling,false).is_err());
    assert!(database(&root,&f.sibling,true).is_err());
    let moved = source.with_file_name("original.sqlite");
    std::fs::rename(&source,&moved).unwrap();
    std::os::unix::fs::symlink(&moved,&source).unwrap();
    assert!(verify(&root,&f.account,&publication(&root,&f.account),&point).is_err());
    assert!(capture(&root,&f.account,&publication(&root,&f.account),&recovery::snapshot_current(&root,&f.account).unwrap()).is_err());
}

#[cfg(feature="test-hooks")]
#[test]
fn interrupted_empty_database_initialization_retries_atomically() {
    let f = Fixture::new(); let root = f.root();
    assert!(crate::test_hooks::storage_failure("mcp_safety_before_initialize_commit",||
        database(&root,&f.account,true)).is_err());
    let path = root.stores(&f.account).unwrap().directory.join("mcp-safety/safety.sqlite");
    let db = Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.pragma_query_value::<i64,_>(None,"user_version",|r|r.get(0)).unwrap(),0);
    assert_eq!(db.query_row("SELECT count(*) FROM sqlite_schema",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    drop(db);
    assert!(database(&root,&f.account,false).is_err());
    assert!(database_mode(&root,&f.account,true,true).is_err());
    let point = capture_current(&root,&f.account);
    verify(&root,&f.account,&publication(&root,&f.account),&point).unwrap();
    let db = database(&root,&f.account,false).unwrap();
    assert_eq!(db.pragma_query_value::<i64,_>(None,"user_version",|r|r.get(0)).unwrap(),1);
    assert_eq!(db.query_row("SELECT count(*) FROM owner",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    let deadline: i64 = db.query_row("SELECT expires FROM points WHERE id=?1",[&point],|r|r.get(0)).unwrap();
    assert_eq!(expires(&root,&f.account,&point).unwrap(),deadline);
    assert!(expires(&root,&f.account,"missing-point").is_err());
}

#[test]
fn initialization_refuses_nonempty_unknown_schema_and_malformed_files() {
    for malformed in [false,true] {
        let f = Fixture::new(); let root = f.root();
        let directory = root.bound_dir(&relative(&f.account).join("mcp-safety"),true).unwrap();
        let mut file = at::open(&directory,"safety.sqlite",false,true).unwrap();
        if malformed {
            file.write_all(b"synthetic malformed safety database").unwrap();
            file.sync_all().unwrap();
        } else {
            let path = root.stores(&f.account).unwrap().directory.join("mcp-safety/safety.sqlite");
            Connection::open(&path).unwrap().execute_batch("CREATE TABLE unknown(value INTEGER)").unwrap();
        }
        assert!(database(&root,&f.account,true).is_err());
    }
}

#[cfg(feature="test-hooks")]
#[test]
fn twice_interrupted_published_recovery_keeps_generation_and_original_request() {
    let f = Fixture::new(); let root = f.root();
    mark(&root,&f.account,321);
    add_media(&root,&f.account,"recover.bin",b"generated recoverable bytes");
    let point = capture_current(&root,&f.account);
    mark(&root,&f.account,654);
    let current = generation(&root,&f.account).unwrap();
    let before = state(&crate::storage::inspect(root.database()).unwrap(),&f.account,false).unwrap();
    assert!(crate::test_hooks::storage_failure("mcp_safety_after_collection",||
        operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,&current))).is_err());
    let root = f.root(); assert!(!admission(&root));
    let published = generation(&root,&f.account).unwrap();
    assert_ne!(published,current);
    let c = crate::storage::inspect(root.database()).unwrap();
    let pending: Vec<u8> = c.query_row("SELECT intent FROM mcp_safety_recovery WHERE singleton=1",[],|r|r.get(0)).unwrap();
    assert_eq!(state(&c,&f.account,false).unwrap(),before);
    drop(c);
    assert!(crate::test_hooks::storage_failure("mcp_safety_before_metadata_commit",||
        operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,&current))).is_err());
    let root = f.root(); assert!(!admission(&root));
    assert_eq!(generation(&root,&f.account).unwrap(),published);
    let c = crate::storage::inspect(root.database()).unwrap();
    assert_eq!(state(&c,&f.account,false).unwrap(),before);
    assert_eq!(c.query_row("SELECT intent FROM mcp_safety_recovery WHERE singleton=1",[],|r|r.get::<_,Vec<u8>>(0)).unwrap(),pending);
    drop(c);
    operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,&current)).unwrap();
    let root = f.root(); assert!(admission(&root));
    assert_eq!(generation(&root,&f.account).unwrap(),published);
    assert_eq!(marker(&root,&f.account),321);
    assert_eq!(crate::storage::inspect(root.database()).unwrap().query_row("SELECT count(*) FROM mcp_safety_recovery",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    root.check_initialized().unwrap();
}

#[cfg(feature="test-hooks")]
#[test]
fn interrupted_recovery_stays_closed_on_restart_and_authenticated_resumption_succeeds() {
    for phase in ["mcp_safety_after_intent","mcp_safety_after_collection","mcp_safety_before_metadata_commit","mcp_safety_after_metadata","mcp_safety_before_reopen","mcp_safety_before_reopen_commit"] {
        let f = Fixture::new(); let root = f.root();
        mark(&root,&f.account,321);
        add_media(&root,&f.account,"recover.bin",b"generated recoverable bytes");
        let point = capture_current(&root,&f.account);
        let sibling_point = capture_current(&root,&f.sibling);
        mark(&root,&f.account,654);
        let current = generation(&root,&f.account).unwrap();
        assert!(crate::test_hooks::storage_failure(phase,||operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,&current))).is_err(),"{phase}");
        let root = f.root(); assert!(!admission(&root));
        let c = crate::storage::inspect(root.database()).unwrap();
        let pending: Vec<u8> = c.query_row("SELECT intent FROM mcp_safety_recovery WHERE singleton=1",[],|r|r.get(0)).unwrap();
        let intent: serde_json::Value = serde_json::from_slice(&pending).unwrap();
        assert_eq!(intent["account"],f.account);
        assert!(intent.get("done").is_none());
        drop(c);
        let sibling_generation = generation(&root,&f.sibling).unwrap();
        assert!(operator(root,f.account.clone(),PASSWORD.into(),OperatorRequest::Restore {
            account:f.sibling.clone(),point:sibling_point,current_generation:sibling_generation.clone(),
        }).is_err());
        let root = f.root(); assert!(!admission(&root));
        assert_eq!(generation(&root,&f.sibling).unwrap(),sibling_generation);
        assert_eq!(crate::storage::inspect(root.database()).unwrap().query_row("SELECT intent FROM mcp_safety_recovery WHERE singleton=1",[],|r|r.get::<_,Vec<u8>>(0)).unwrap(),pending);
        drop(root);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let service = Service::open(f.root(),config()).await.unwrap();
            assert!(!service.admission_open().await.unwrap());
            assert!(service.browser_login("127.0.0.1".parse().unwrap(),"safety.admin",PASSWORD.into()).await.is_err());
        });
        let root = f.root();
        // Retry the original confirmed request even if its pointer published.
        assert!(operator(root,f.account.clone(),"wrong generated password".into(),f.request(&point,&current)).is_err());
        let root = f.root(); assert!(!admission(&root));
        operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,&current)).unwrap();
        let root = f.root(); assert!(admission(&root));
        assert_eq!(crate::storage::inspect(root.database()).unwrap().query_row("SELECT count(*) FROM mcp_safety_recovery",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        assert_eq!(marker(&root,&f.account),321);
        root.check_initialized().unwrap();
    }
}

#[cfg(feature="test-hooks")]
#[test]
fn interrupted_close_transaction_leaves_admission_open_without_an_intent() {
    let f = Fixture::new(); let root = f.root();
    mark(&root,&f.account,123);
    let point = capture_current(&root,&f.account);
    mark(&root,&f.account,456);
    let current = generation(&root,&f.account).unwrap();
    assert!(crate::test_hooks::storage_failure("mcp_safety_before_close_commit",||
        operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,&current))).is_err());
    let root = f.root(); assert!(admission(&root));
    assert_eq!(generation(&root,&f.account).unwrap(),current);
    assert_eq!(marker(&root,&f.account),456);
    let c = crate::storage::inspect(root.database()).unwrap();
    let table: bool = c.prepare("SELECT 1 FROM sqlite_schema WHERE name='mcp_safety_recovery'").unwrap().exists([]).unwrap();
    if table { assert_eq!(c.query_row("SELECT count(*) FROM mcp_safety_recovery",[],|r|r.get::<_,i64>(0)).unwrap(),0); }
    drop(c);
    operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,&current)).unwrap();
    let root = f.root(); assert!(admission(&root));
    assert_eq!(marker(&root,&f.account),123);
}

#[cfg(feature="test-hooks")]
#[test]
fn repeated_preclose_failures_reuse_one_aged_intact_rollback_at_reserved_capacity() {
    let f = Fixture::new(); let root = f.root();
    mark(&root,&f.account,123);
    let point = capture_current(&root,&f.account);
    for _ in 1..MAX_POINTS-2 { capture_current(&root,&f.account); }
    mark(&root,&f.account,456);
    add_media(&root,&f.account,"rollback.bin",b"generated retry rollback media");
    let current = generation(&root,&f.account).unwrap();
    let original = recovery::snapshot_current(&root,&f.account).unwrap();
    drop(root);
    let mut retained = None;
    for attempt in 0..MAX_POINTS+2 {
        let retry_stamp = now();
        if let Some(previous) = &retained {
            let root = f.root();
            let db = database(&root,&f.account,false).unwrap();
            // Model retries after more than a day, through nearly expired.
            let remaining = match attempt % 3 { 0 => 5*86400, 1 => 86400, _ => 60 };
            let expiry = retry_stamp+remaining;
            db.execute("UPDATE points SET created=?2,expires=?3 WHERE id=?1",params![previous,expiry-RETENTION_SECONDS,expiry]).unwrap();
        }
        assert_eq!(crate::test_hooks::storage_failure("mcp_safety_before_close_commit",||
            operator(f.root(),f.account.clone(),PASSWORD.into(),f.request(&point,&current))).unwrap_err().code,"provision_unavailable");
        let root = f.root();
        assert!(admission(&root));
        assert_eq!(generation(&root,&f.account).unwrap(),current);
        assert_eq!(marker(&root,&f.account),456);
        let db = database(&root,&f.account,false).unwrap();
        assert_eq!(db.query_row("SELECT count(*) FROM points",[],|r|r.get::<_,i64>(0)).unwrap(),sql_integer(MAX_POINTS-1).unwrap());
        let rollback: String = db.query_row("SELECT id FROM points WHERE publication=?1",[format!("operator:{current}")],|r|r.get(0)).unwrap();
        if let Some(previous) = &retained { assert_eq!(&rollback,previous); }
        assert!(expires(&root,&f.account,&rollback).unwrap() >= retry_stamp+RETENTION_SECONDS);
        let payload = load(&db,&f.account,&rollback,false).unwrap();
        assert_eq!(payload.collection,original);
        assert_eq!(payload.media,vec![b"generated retry rollback media".to_vec()]);
        retained = Some(rollback);
    }
    operator(f.root(),f.account.clone(),PASSWORD.into(),f.request(&point,&current)).unwrap();
    let root = f.root(); assert!(admission(&root));
    assert_eq!(marker(&root,&f.account),123);
    // The second reserved slot is still usable to reverse the restore.
    let restored = generation(&root,&f.account).unwrap(); drop(root);
    operator(f.root(),f.account.clone(),PASSWORD.into(),f.request(&retained.unwrap(),&restored)).unwrap();
    let root = f.root(); assert!(admission(&root));
    assert_eq!(marker(&root,&f.account),456);
    assert_eq!(database(&root,&f.account,false).unwrap().query_row("SELECT count(*) FROM points",[],|r|r.get::<_,i64>(0)).unwrap(),sql_integer(MAX_POINTS).unwrap());
}

#[cfg(feature="test-hooks")]
#[test]
fn rollback_retry_requires_identical_collection_and_media_even_with_unchanged_cursors() {
    for changed in ["collection","media"] {
        let f = Fixture::new(); let root = f.root();
        let point = capture_current(&root,&f.account);
        mark(&root,&f.account,456);
        add_media(&root,&f.account,"before.bin",b"generated baseline rollback media");
        let current = generation(&root,&f.account).unwrap();
        assert!(crate::test_hooks::storage_failure("mcp_safety_before_close_commit",||
            operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,&current))).is_err());
        let root = f.root();
        let c = crate::storage::open(root.database(),false).unwrap();
        let before = state(&c,&f.account,false).unwrap();
        if changed=="collection" { mark(&root,&f.account,789); }
        else { c.execute("UPDATE media_names SET name='after.bin' WHERE account_id=?1",[&f.account]).unwrap(); }
        assert_eq!(state(&c,&f.account,false).unwrap(),before);
        let expected = recovery::snapshot_current(&root,&f.account).unwrap();
        drop(c);
        assert_eq!(crate::test_hooks::storage_failure("mcp_safety_before_close_commit",||
            operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,&current))).unwrap_err().code,"provision_unavailable");
        let root = f.root(); assert!(admission(&root));
        let db = database(&root,&f.account,false).unwrap();
        let mut q = db.prepare("SELECT id FROM points WHERE publication=?1").unwrap();
        let rollbacks = q.query_map([format!("operator:{current}")],|r|r.get::<_,String>(0)).unwrap()
            .map(|r|load(&db,&f.account,&r.unwrap(),false).unwrap()).collect::<Vec<_>>();
        assert_eq!(rollbacks.len(),2,"{changed}");
        assert_eq!(rollbacks.iter().filter(|p|p.collection==expected && p.manifest.media[0].name==if changed=="media" {"after.bin"} else {"before.bin"}).count(),1,"{changed}");
        drop(q); drop(db); drop(root);
        operator(f.root(),f.account.clone(),PASSWORD.into(),f.request(&point,&current)).unwrap();
        assert!(admission(&f.root()));
    }
}

#[cfg(feature="test-hooks")]
#[test]
fn damaged_orphan_rollback_is_never_reused() {
    let f = Fixture::new(); let root = f.root();
    let point = capture_current(&root,&f.account);
    mark(&root,&f.account,456);
    add_media(&root,&f.account,"rollback.bin",b"generated verified rollback");
    let current = generation(&root,&f.account).unwrap();
    assert!(crate::test_hooks::storage_failure("mcp_safety_before_close_commit",||
        operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,&current))).is_err());
    let root = f.root();
    let db = database(&root,&f.account,false).unwrap();
    db.execute("UPDATE media SET bytes=zeroblob(length(bytes)) WHERE point IN (SELECT id FROM points WHERE publication=?1)",[format!("operator:{current}")]).unwrap();
    drop(db); drop(root);
    assert!(operator(f.root(),f.account.clone(),PASSWORD.into(),f.request(&point,&current)).is_err());
    let root = f.root(); assert!(admission(&root));
    assert_eq!(marker(&root,&f.account),456);
    assert_eq!(generation(&root,&f.account).unwrap(),current);
    assert_eq!(database(&root,&f.account,false).unwrap().query_row("SELECT count(*) FROM points",[],|r|r.get::<_,i64>(0)).unwrap(),2);
}

// Bodies are deliberately opaque generated strings: superseded receipts must
// be retired without trying to reconcile/parse them against restored data.
fn recovery_journal_fixture(root: &DataRoot, account: &str, sibling: &str) -> PathBuf {
    let path = root.state().join("mcp-operations.sqlite");
    crate::collection::mcp::management::journal::Journal::initialize(&path).unwrap();
    let c = Connection::open(&path).unwrap();
    for owner in [account,sibling] {
        for (i,status) in ["prepared","indeterminate","committed","not_committed"].into_iter().enumerate() {
            let id = format!("generated-{owner}-{i}");
            c.execute("INSERT INTO mcp_plans VALUES(?1,?2,?3,'generated-old-publication',?4,'generated old plan',x'0102')",
                params![id,owner,format!("generated-old-grant-{i}"),now()+600]).unwrap();
            c.execute("INSERT INTO mcp_operations(id,account,grant_id,publication,request_id,created,body,summary,status) VALUES(?1,?2,?3,'generated-old-publication',?1,?4,'generated old receipt','generated summary',?5)",
                params![id,owner,format!("generated-old-grant-{i}"),now(),status]).unwrap();
            c.execute("INSERT INTO mcp_plan_claims VALUES(?1,?1)",[id]).unwrap();
        }
    }
    path
}
fn recovery_journal_rows(path: &std::path::Path, account: &str) -> (i64,i64,i64) {
    let c = Connection::open(path).unwrap();
    (
        c.query_row("SELECT count(*) FROM mcp_operations WHERE account=?1",[account],|r|r.get(0)).unwrap(),
        c.query_row("SELECT count(*) FROM mcp_plans WHERE account=?1",[account],|r|r.get(0)).unwrap(),
        c.query_row("SELECT count(*) FROM mcp_plan_claims WHERE operation_id IN (SELECT id FROM mcp_operations WHERE account=?1)",[account],|r|r.get(0)).unwrap(),
    )
}

#[cfg(feature="test-hooks")]
#[test]
fn restore_retires_all_old_grants_journal_rows_before_reopen_including_resumption() {
    for phase in [None,Some("mcp_safety_after_collection"),Some("mcp_safety_after_metadata"),Some("mcp_purge_before_commit"),Some("mcp_purge_after_commit")] {
        let f = Fixture::new(); let root = f.root();
        mark(&root,&f.account,123);
        let point = capture_current(&root,&f.account);
        mark(&root,&f.account,456);
        let current = generation(&root,&f.account).unwrap();
        let path = recovery_journal_fixture(&root,&f.account,&f.sibling);
        assert!(crate::collection::mcp::management::journal::check_account(&path,&f.account).is_err());
        drop(root);
        if let Some(phase) = phase {
            assert_eq!(crate::test_hooks::storage_failure(phase,||
                operator(f.root(),f.account.clone(),PASSWORD.into(),f.request(&point,&current))).unwrap_err().code,"provision_unavailable","{phase}");
            let root = f.root(); assert!(!admission(&root));
            let c = crate::storage::inspect(root.database()).unwrap();
            assert_eq!(state(&c,&f.account,false).unwrap().epoch,if phase=="mcp_safety_after_collection" {0} else {1});
            assert_eq!(c.query_row("SELECT count(*) FROM mcp_safety_recovery",[],|r|r.get::<_,i64>(0)).unwrap(),1);
            assert_eq!(recovery_journal_rows(&path,&f.account),if phase=="mcp_purge_after_commit" {(0,0,0)} else {(4,4,4)});
        }
        operator(f.root(),f.account.clone(),PASSWORD.into(),f.request(&point,&current)).unwrap();
        let root = f.root(); assert!(admission(&root));
        assert_eq!(marker(&root,&f.account),123);
        assert_eq!(state(&crate::storage::inspect(root.database()).unwrap(),&f.account,false).unwrap().epoch,1);
        assert_eq!(recovery_journal_rows(&path,&f.account),(0,0,0));
        assert_eq!(recovery_journal_rows(&path,&f.sibling),(4,4,4));
        assert_eq!(Connection::open(&path).unwrap().query_row("SELECT count(*) FROM mcp_plan_claims",[],|r|r.get::<_,i64>(0)).unwrap(),4);
        crate::collection::mcp::management::journal::check_account(&path,&f.account).unwrap();
        assert!(crate::collection::mcp::management::journal::check_account(&path,&f.sibling).is_err());
    }
}

#[test]
fn restore_keeps_admission_closed_until_pinned_journal_wal_can_be_retired() {
    let f = Fixture::new(); let root = f.root();
    let point = capture_current(&root,&f.account);
    mark(&root,&f.account,456);
    let current = generation(&root,&f.account).unwrap();
    let path = recovery_journal_fixture(&root,&f.account,&f.sibling);
    let reader = Connection::open(&path).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    assert_eq!(reader.query_row("SELECT count(*) FROM mcp_operations WHERE account=?1",[&f.account],|r|r.get::<_,i64>(0)).unwrap(),4);
    assert_eq!(operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,&current)).unwrap_err().code,"storage_unavailable");
    let root = f.root(); assert!(!admission(&root));
    assert_eq!(state(&crate::storage::inspect(root.database()).unwrap(),&f.account,false).unwrap().epoch,1);
    assert_eq!(recovery_journal_rows(&path,&f.account),(0,0,0));
    assert_eq!(reader.query_row("SELECT count(*) FROM mcp_operations WHERE account=?1",[&f.account],|r|r.get::<_,i64>(0)).unwrap(),4);
    reader.execute_batch("ROLLBACK").unwrap(); drop(reader); drop(root);
    operator(f.root(),f.account.clone(),PASSWORD.into(),f.request(&point,&current)).unwrap();
    let root = f.root(); assert!(admission(&root));
    assert_eq!(recovery_journal_rows(&path,&f.sibling),(4,4,4));
}

#[cfg(feature="test-hooks")]
#[test]
fn resumed_restore_requires_generation_directory_sync_before_publishing_or_reopening() {
    for phase in ["collection_after_manifest_rename","mcp_safety_after_metadata"] {
        let f = Fixture::new(); let root = f.root();
        mark(&root,&f.account,123);
        let point = capture_current(&root,&f.account);
        mark(&root,&f.account,456);
        let current = generation(&root,&f.account).unwrap();
        assert!(crate::test_hooks::storage_failure(phase,||
            operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,&current))).is_err());
        let root = f.root(); assert!(!admission(&root));
        let published = generation(&root,&f.account).unwrap();
        assert_ne!(published,current);
        let before = state(&crate::storage::inspect(root.database()).unwrap(),&f.account,false).unwrap();
        drop(root);
        assert_eq!(crate::test_hooks::storage_failure("mcp_safety_before_generation_sync",||
            operator(f.root(),f.account.clone(),PASSWORD.into(),f.request(&point,&current))).unwrap_err().code,"provision_unavailable");
        let root = f.root(); assert!(!admission(&root));
        assert_eq!(generation(&root,&f.account).unwrap(),published);
        assert_eq!(state(&crate::storage::inspect(root.database()).unwrap(),&f.account,false).unwrap(),before);
        drop(root);
        operator(f.root(),f.account.clone(),PASSWORD.into(),f.request(&point,&current)).unwrap();
        let root = f.root(); assert!(admission(&root));
        assert_eq!(generation(&root,&f.account).unwrap(),published);
        assert_eq!(marker(&root,&f.account),123);
    }
}

#[test]
fn expired_restore_deadline_cannot_close_admission_or_replace_publication() {
    let f = Fixture::new(); let root = f.root();
    let point = capture_current(&root,&f.account);
    mark(&root,&f.account,456);
    let current = generation(&root,&f.account).unwrap();
    let before = state(&crate::storage::inspect(root.database()).unwrap(),&f.account,false).unwrap();
    let expired = Instant::now()-Duration::from_secs(MAX_RECOVERY_SECONDS+1);
    assert_eq!(recovery::restore_started(&root,&f.account,&point,&current,expired).unwrap_err().code,"safety_unavailable");
    assert!(admission(&root));
    assert_eq!(generation(&root,&f.account).unwrap(),current);
    assert_eq!(marker(&root,&f.account),456);
    assert_eq!(state(&crate::storage::inspect(root.database()).unwrap(),&f.account,false).unwrap(),before);
    drop(root);
    operator(f.root(),f.account.clone(),PASSWORD.into(),f.request(&point,&current)).unwrap();
    assert!(admission(&f.root()));
}

#[cfg(feature="test-hooks")]
#[test]
fn expired_resumption_cannot_commit_a_replacement_recovery_intent() {
    let f = Fixture::new(); let root = f.root();
    let point = capture_current(&root,&f.account);
    mark(&root,&f.account,456);
    let current = generation(&root,&f.account).unwrap();
    assert!(crate::test_hooks::storage_failure("mcp_safety_after_intent",||
        operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,&current))).is_err());
    let root = f.root();
    let pending: Vec<u8> = crate::storage::inspect(root.database()).unwrap()
        .query_row("SELECT intent FROM mcp_safety_recovery",[],|r|r.get(0)).unwrap();
    let expired = Instant::now()-Duration::from_secs(MAX_RECOVERY_SECONDS+1);
    assert_eq!(recovery::restore_started(&root,&f.account,&point,&current,expired).unwrap_err().code,"safety_unavailable");
    assert!(!admission(&root));
    assert_eq!(generation(&root,&f.account).unwrap(),current);
    assert_eq!(marker(&root,&f.account),456);
    assert_eq!(crate::storage::inspect(root.database()).unwrap()
        .query_row("SELECT intent FROM mcp_safety_recovery",[],|r|r.get::<_,Vec<u8>>(0)).unwrap(),pending);
    drop(root);
    operator(f.root(),f.account.clone(),PASSWORD.into(),f.request(&point,&current)).unwrap();
    assert!(admission(&f.root()));
}

#[cfg(feature="test-hooks")]
#[test]
fn restore_revokes_provisioning_capabilities_and_old_grants_even_after_metadata_was_published() {
    for completed in [false,true] {
        let f = Fixture::new(); let root = f.root();
        let point = capture_current(&root,&f.account);
        let current = generation(&root,&f.account).unwrap();
        let c = crate::storage::open(root.database(),false).unwrap();
        // A second disposable admin can issue resets targeting this account
        // and unrelated invitations; both issuer and target must be checked.
        // Model ready/restored admin metadata at insertion, retaining its
        // original member invitation proof without mutating either identity.
        let admin = crypto::random_token().unwrap();
        let phc: String = c.query_row("SELECT password_phc FROM accounts WHERE id=?1",[&f.account],|r|r.get(0)).unwrap();
        c.execute("INSERT INTO accounts(id,username,role,provisioning_state,enabled,password_phc,password_revision,generation) VALUES(?1,'safety.second.admin','admin','ready',1,?2,1,1)",
            params![admin,phc]).unwrap();
        c.execute("INSERT INTO capabilities(hash,kind,issuer,issuer_generation,expires_at,state,reserved_id) VALUES(?1,'invite',?2,1,?3,'consumed',?4)",
            params![vec![199u8;32],f.account,now()+3600,admin]).unwrap();
        c.execute("INSERT INTO provisioning_reservations(capability,account_id,username,role,credential_proof) VALUES(?1,?2,'safety.second.admin','member',?3)",
            params![vec![199u8;32],admin,crypto::digest(phc.as_bytes()).as_slice()]).unwrap();
        root.provision(&admin,&crate::limits::TempBudget::new(config().temp_bytes)).unwrap();
        for (index,status) in [(0u8,"available"),(1,"provisioning")] {
            c.execute("INSERT INTO capabilities(hash,kind,issuer,issuer_generation,expires_at,state) VALUES(?1,'invite',?2,1,?3,?4)",
                params![vec![200+index;32],f.account,now()+3600,status]).unwrap();
            // Reset redemption is atomic; resets never enter provisioning.
            c.execute("INSERT INTO capabilities(hash,kind,issuer,issuer_generation,target,target_generation,expires_at,state) VALUES(?1,'reset',?2,1,?3,1,?4,'available')",
                params![vec![210+index;32],admin,f.account,now()+3600]).unwrap();
            c.execute("INSERT INTO capabilities(hash,kind,issuer,issuer_generation,expires_at,state) VALUES(?1,'invite',?2,1,?3,?4)",
                params![vec![220+index;32],admin,now()+3600,status]).unwrap();
            if status == "provisioning" {
                // In-progress invitations retain a matching account and
                // immutable reservation, including after revocation.
                for hash in [201u8,221] {
                    let reserved = crypto::random_token().unwrap();
                    let username = format!("safety.pending.{hash}");
                    c.execute("INSERT INTO accounts(id,username,role,provisioning_state,enabled,password_phc,password_revision,generation) VALUES(?1,?2,'member','provisioning',1,?3,1,1)",
                        params![reserved,username,phc]).unwrap();
                    c.execute("UPDATE capabilities SET reserved_id=?2 WHERE hash=?1",
                        params![vec![hash;32],reserved]).unwrap();
                    c.execute("INSERT INTO provisioning_reservations(capability,account_id,username,role,credential_proof) VALUES(?1,?2,?3,'member',?4)",
                        params![vec![hash;32],reserved,username,crypto::digest(phc.as_bytes()).as_slice()]).unwrap();
                }
            }
        }
        let grants = [crypto::random_token().unwrap(),crypto::random_token().unwrap()];
        for (i,(account,grant)) in [&f.account,&f.sibling].into_iter().zip(&grants).enumerate() {
            c.execute("INSERT INTO oauth_grants(id,account_id,generation,client,resource,write_scope,created_at,expires_at) VALUES(?1,?2,1,'https://chatgpt.com/oauth/client.json','https://example.test/mcp',1,?3,?4)",
                params![grant,account,now(),now()+3600]).unwrap();
            c.execute("INSERT INTO oauth_tokens(hash,grant_id,kind,expires_at) VALUES(?1,?2,'access',?3)",
                params![vec![230+i as u8;32],grant,now()+3600]).unwrap();
        }
        drop(c); drop(root);
        if completed {
            assert!(crate::test_hooks::storage_failure("mcp_safety_after_metadata",||
                operator(f.root(),f.account.clone(),PASSWORD.into(),f.request(&point,&current))).is_err());
            let root = f.root(); assert!(!admission(&root));
            // Model a metadata commit by the older recovery implementation,
            // whose available-only revocation missed in-progress provisioning.
            let c = crate::storage::open(root.database(),false).unwrap();
            c.execute("UPDATE capabilities SET state='provisioning' WHERE hash=?1",[vec![201u8;32]]).unwrap();
        }
        operator(f.root(),f.account.clone(),PASSWORD.into(),f.request(&point,&current)).unwrap();
        let root = f.root(); assert!(admission(&root));
        let c = crate::storage::inspect(root.database()).unwrap();
        for hash in [200u8,201,210,211] {
            assert_eq!(c.query_row("SELECT state FROM capabilities WHERE hash=?1",[vec![hash;32]],|r|r.get::<_,String>(0)).unwrap(),"revoked");
        }
        for (hash,status) in [(220u8,"available"),(221,"provisioning")] {
            assert_eq!(c.query_row("SELECT state FROM capabilities WHERE hash=?1",[vec![hash;32]],|r|r.get::<_,String>(0)).unwrap(),status);
        }
        assert!(c.query_row("SELECT revoked FROM oauth_grants WHERE id=?1",[&grants[0]],|r|r.get::<_,bool>(0)).unwrap());
        assert!(!c.query_row("SELECT revoked FROM oauth_grants WHERE id=?1",[&grants[1]],|r|r.get::<_,bool>(0)).unwrap());
        assert!(c.query_row("SELECT revoked FROM credentials WHERE hash=?1",[crypto::bearer(&f.session).unwrap().as_slice()],|r|r.get::<_,bool>(0)).unwrap());
        root.check_initialized().unwrap();
    }
}

#[test]
fn preview_reservation_falls_back_to_an_enforced_database_cap_on_one_gib() {
    let budget=crate::limits::TempBudget::new(std::num::NonZeroU64::new(1024*1024*1024).unwrap());
    let f=Fixture::new();let root=f.root();
    let bytes=recovery::snapshot_current(&root,&f.account).unwrap();
    let reservation=reserve_preview(&budget,bytes.len() as u64).unwrap();
    assert_eq!(reservation.database_bytes,SMALL_PREVIEW_DATABASE_BYTES);
    let metadata=crate::storage::inspect(root.database()).unwrap();
    let cursor=index::cursor(&metadata,&f.account).unwrap();drop(metadata);
    let point=capture_reserved_preview(&root,&f.account,&publication(&root,&f.account),&bytes,cursor,&reservation).unwrap();
    verify(&root,&f.account,&publication(&root,&f.account),&point).unwrap();
    let db=database_limited(&root,&f.account,false,false,reservation.database_bytes).unwrap();
    let page_size:i64=db.pragma_query_value(None,"page_size",|r|r.get(0)).unwrap();
    assert_eq!(db.pragma_query_value(None,"max_page_count",|r|r.get::<_,i64>(0)).unwrap(),(SMALL_PREVIEW_DATABASE_BYTES as i64)/page_size);
    let pages:i64=db.pragma_query_value(None,"page_count",|r|r.get(0)).unwrap();drop(db);
    // Use the same limiting open with a tiny cap to exercise SQLITE_FULL
    // without creating a 128 MiB fixture. An existing larger store is refused.
    let db=database_limited(&root,&f.account,false,false,(pages*page_size) as usize).unwrap();
    let error=db.execute("INSERT INTO media VALUES(?1,'generated-too-large',zeroblob(?2))",params![point,2*page_size]).unwrap_err();
    assert!(matches!(error,rusqlite::Error::SqliteFailure(detail,_) if detail.extended_code & 0xff == rusqlite::ffi::SQLITE_FULL));
    drop(db);
    assert!(database_limited(&root,&f.account,false,false,((pages-1)*page_size) as usize).is_err());
    drop(reservation);assert_eq!(budget.used(),0);
}

#[test]
fn capture_limits_preserve_ordinary_capacity_and_bounded_work() {
    assert_eq!(MAX_POINT_BYTES,129*1024*1024);
    assert!(MAX_STORED_BYTES-2*MAX_POINT_BYTES>=254*1024*1024);
    assert_eq!(PREVIEW_MEMORY_BYTES,320*1024*1024);
    assert_eq!(MAX_WORK_SECONDS,180);
    assert_eq!(MAX_RECOVERY_SECONDS,30*60);
    let start=Instant::now()-Duration::from_secs(31);
    assert!(check_deadline(Deadline {start,seconds:MAX_WORK_SECONDS}).is_ok());
    let start=Instant::now()-Duration::from_secs(MAX_WORK_SECONDS+1);
    assert!(check_deadline(Deadline {start,seconds:MAX_WORK_SECONDS}).is_err());
}

#[test]
fn full_preview_reservation_preserves_the_large_database_bound() {
    let budget=crate::limits::TempBudget::new(std::num::NonZeroU64::new(2*1024*1024*1024).unwrap());
    let reservation=reserve_preview(&budget,MAX_COLLECTION_BYTES as u64).unwrap();
    assert_eq!(reservation.database_bytes,MAX_DATABASE_BYTES);
    assert!(budget.used()>=2*MAX_DATABASE_BYTES as u64+MAX_COLLECTION_BYTES as u64+2*MAX_POINT_BYTES as u64);
    drop(reservation);assert_eq!(budget.used(),0);
    let occupied=budget.reserve(2*1024*1024*1024-1024).unwrap();
    assert!(reserve_preview(&budget,4096).is_err());
    assert_eq!(budget.used(),2*1024*1024*1024-1024);drop(occupied);
}

#[test]
fn native_large_preview_fits_default_budget_with_retained_stage() {
    let f=Fixture::new();let root=f.root();
    let c=schema::open(&root.collection_path(&f.account).unwrap(),true).unwrap();
    c.execute_batch("CREATE TABLE generated_safety_padding(bytes BLOB)").unwrap();
    c.execute("INSERT INTO generated_safety_padding VALUES(zeroblob(?1))",[32*1024*1024]).unwrap();
    schema::checkpoint(&c).unwrap();
    let pages:i64=c.pragma_query_value(None,"page_count",|r|r.get(0)).unwrap();
    let page_size:i64=c.pragma_query_value(None,"page_size",|r|r.get(0)).unwrap();drop(c);
    add_media(&root,&f.account,"original.bin",b"generated large-preview immutable media");
    let mut c=crate::storage::open(root.database(),false).unwrap();
    let content=index::state(&c,&f.account,"original.bin").unwrap().unwrap().content.unwrap();
    let changes=(0..36_499).map(|n|(format!("{n:05}-{}.bin","x".repeat(128)),Some(content.clone()))).collect::<Vec<_>>();
    let tx=c.transaction().unwrap();
    index::apply(&tx,&f.account,&changes,&vec![true;changes.len()]).unwrap();
    tx.commit().unwrap();
    let cursor=index::cursor(&c,&f.account).unwrap();drop(c);
    let bytes=recovery::snapshot_current(&root,&f.account).unwrap();
    assert!(bytes.len()>=32*1024*1024 && bytes.len()<33*1024*1024);
    let budget=crate::limits::TempBudget::new(config().temp_bytes);
    assert_eq!(config().temp_bytes.get(),2*1024*1024*1024);
    // Match the caller's live full-snapshot disk and image-memory reservations.
    let stage_disk=budget.reserve(schema::snapshot_reservation_bytes(pages,page_size).unwrap()).unwrap();
    let stage_memory=budget.reserve(bytes.len() as u64*4+super::super::management::MAX_IMAGE_BYTES as u64*4).unwrap();
    let reservation=reserve_preview(&budget,bytes.len() as u64).unwrap();
    assert_eq!(reservation.database_bytes,MAX_DATABASE_BYTES);
    let live=publication(&root,&f.account);
    let point=capture_reserved_preview(&root,&f.account,&live,&bytes,cursor,&reservation).unwrap();
    let db=database(&root,&f.account,false).unwrap();
    let manifest_bytes:i64=db.query_row("SELECT length(manifest) FROM points WHERE id=?1",[&point],|r|r.get(0)).unwrap();
    assert!(manifest_bytes>=13*1024*1024);
    assert!(PREVIEW_MEMORY_BYTES as u64>=2*(bytes.len() as u64+manifest_bytes as u64));
    assert_eq!(db.query_row("SELECT count(*) FROM media WHERE point=?1",[&point],|r|r.get::<_,i64>(0)).unwrap(),0);
    // Reuse still checks the full collection, manifest and every live reference.
    assert_eq!(capture_reserved_preview(&root,&f.account,&live,&bytes,cursor,&reservation).unwrap(),point);
    verify(&root,&f.account,&live,&point).unwrap();
    drop(reservation);drop(stage_memory);drop(stage_disk);
    assert_eq!(budget.used(),0);
}

#[test]
fn inline_capture_and_load_refuse_manifests_above_the_legacy_limit() {
    let f=Fixture::new();let root=f.root();
    let point=capture_current(&root,&f.account);
    let db=database(&root,&f.account,false).unwrap();
    let mut payload=load(&db,&f.account,&point,false).unwrap();
    payload.manifest.publication="x".repeat(INLINE_MANIFEST_BYTES);
    let encoded=serde_json::to_vec(&payload.manifest).unwrap();
    assert!(encoded.len()>INLINE_MANIFEST_BYTES && encoded.len()<MAX_MANIFEST_BYTES);
    db.execute("UPDATE points SET manifest=?2,digest=?3 WHERE id=?1",params![point,encoded,hash(&encoded)]).unwrap();
    assert!(load(&db,&f.account,&point,false).is_err());drop(db);
    // Valid control characters expand during JSON encoding, crossing 1 MiB
    // while staying within the inline name count and per-name byte limit.
    let changes=(0..INLINE_MEDIA_NAMES).map(|n|(format!("{n:04}-{}","\u{1}".repeat(240)),None)).collect::<Vec<_>>();
    let mut c=crate::storage::open(root.database(),false).unwrap();
    let tx=c.transaction().unwrap();
    index::apply(&tx,&f.account,&changes,&vec![true;changes.len()]).unwrap();
    tx.commit().unwrap();drop(c);
    assert_eq!(capture(&root,&f.account,&publication(&root,&f.account),&recovery::snapshot_current(&root,&f.account).unwrap()).unwrap_err().code,"safety_unavailable");
}

// A generated alias set crosses the original name cap without allocating a
// large fixture or depending on any real account contents.
fn referenced_fixture(root: &DataRoot, account: &str) -> String {
    add_media(root,account,"original.bin",b"generated reference-backed immutable bytes");
    let mut c = crate::storage::open(root.database(),false).unwrap();
    let content = index::state(&c,account,"original.bin").unwrap().unwrap().content.unwrap();
    let changes = (0..INLINE_MEDIA_NAMES).map(|n|(format!("alias-{n:04}.bin"),Some(content.clone()))).collect::<Vec<_>>();
    let tx = c.transaction().unwrap();
    index::apply(&tx,account,&changes,&vec![true;changes.len()]).unwrap();
    index::apply(&tx,account,&[("saved-tombstone.bin".into(),None)],&[true]).unwrap();
    tx.commit().unwrap();
    content.blob
}

#[test]
fn large_points_pin_original_blobs_reuse_exact_previews_and_restore_after_replacement() {
    let f = Fixture::new(); let root = f.root();
    let original = referenced_fixture(&root,&f.account);
    mark(&root,&f.account,123);
    let bytes = recovery::snapshot_current(&root,&f.account).unwrap();
    let live = publication(&root,&f.account);
    let point = capture_for_preview(&root,&f.account,&live,&bytes).unwrap();
    assert_eq!(capture_for_preview(&root,&f.account,&live,&bytes).unwrap(),point);
    verify(&root,&f.account,&live,&point).unwrap();
    retain_for_apply(&root,&f.account,&live,&point).unwrap();
    let db = database(&root,&f.account,false).unwrap();
    let retained = load(&db,&f.account,&point,false).unwrap();
    assert!(retained.manifest.referenced && retained.media.is_empty());
    assert_eq!(retained.manifest.media.len(),INLINE_MEDIA_NAMES+2);
    assert!(media_pinned(&root,&f.account).unwrap());
    assert!(!media_pinned(&root,&f.sibling).unwrap());
    assert_eq!(db.query_row("SELECT count(*) FROM media",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(db.query_row("SELECT size FROM points WHERE id=?1",[&point],|r|r.get::<_,i64>(0)).unwrap() as usize,
        bytes.len()+serde_json::to_vec(&retained.manifest).unwrap().len());
    drop(db);
    mark(&root,&f.account,456);
    add_media(&root,&f.account,"original.bin",b"generated replacement reference bytes");
    let current = generation(&root,&f.account).unwrap();
    operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,&current)).unwrap();
    let root = f.root();
    assert_eq!(marker(&root,&f.account),123);
    let c = crate::storage::inspect(root.database()).unwrap();
    assert_eq!(index::state(&c,&f.account,"original.bin").unwrap().unwrap().content.unwrap().blob,original);
    assert!(index::state(&c,&f.account,"saved-tombstone.bin").unwrap().unwrap().content.is_none());
    assert_eq!(c.query_row("SELECT count(*) FROM backup_points",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    let db = database(&root,&f.account,false).unwrap();
    let rollback: String = db.query_row("SELECT id FROM points WHERE id<>?1",[&point],|r|r.get(0)).unwrap();
    assert!(load(&db,&f.account,&rollback,false).unwrap().manifest.referenced);
    drop(c); drop(db);
    let current = generation(&root,&f.account).unwrap();
    operator(root,f.account.clone(),PASSWORD.into(),f.request(&rollback,&current)).unwrap();
    assert_eq!(marker(&f.root(),&f.account),456);
}

#[test]
fn reference_points_reject_owned_byte_corruption_and_missing_or_changed_index_metadata() {
    for damage in ["bytes","index","pin"] {
        let f = Fixture::new(); let root = f.root();
        let blob = referenced_fixture(&root,&f.account);
        let point = capture_current(&root,&f.account);
        match damage {
            "bytes" => {
                let mut file = at::open(&root.media_directory(&f.account).unwrap(),&blob,false,false).unwrap();
                file.write_all(b"damaged").unwrap(); file.sync_all().unwrap();
            },
            "index" => { crate::storage::open(root.database(),false).unwrap()
                .execute("UPDATE media_blobs SET sha256=zeroblob(32) WHERE account_id=?1 AND blob=?2",params![f.account,blob]).unwrap(); },
            "pin" => { database(&root,&f.account,false).unwrap()
                .execute("DELETE FROM referenced_points WHERE point=?1",[&point]).unwrap(); },
            _ => unreachable!(),
        }
        if damage == "pin" {
            let live = publication(&root,&f.account);
            let db = database(&root,&f.account,false).unwrap();
            let expiry = expires(&root,&f.account,&point).unwrap();
            assert!(verify(&root,&f.account,&live,&point).is_err());
            assert!(retain_for_apply(&root,&f.account,&live,&point).is_err());
            assert_eq!(expires(&root,&f.account,&point).unwrap(),expiry);
            assert_eq!(db.query_row("SELECT count(*) FROM referenced_points",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        }
        let current = generation(&root,&f.account).unwrap();
        assert!(operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,&current)).is_err(),"{damage}");
        let root = f.root();
        assert!(admission(&root));
        assert_eq!(generation(&root,&f.account).unwrap(),current);
    }
}

#[test]
fn reference_pin_migration_is_additive_and_cascades_only_with_its_point() {
    let f = Fixture::new(); let root = f.root();
    let inline = capture_current(&root,&f.account);
    let db = database(&root,&f.account,false).unwrap();
    assert_eq!(db.pragma_query_value::<i64,_>(None,"user_version",|r|r.get(0)).unwrap(),1);
    assert!(!has_reference_points(&db).unwrap());
    // An actual legacy manifest lacks the mode member entirely.
    let encoded: Vec<u8> = db.query_row("SELECT manifest FROM points WHERE id=?1",[&inline],|r|r.get(0)).unwrap();
    let mut legacy: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
    legacy.as_object_mut().unwrap().remove("referenced");
    let encoded = serde_json::to_vec(&legacy).unwrap();
    db.execute("UPDATE points SET manifest=?2,digest=?3 WHERE id=?1",params![inline,encoded,hash(&encoded)]).unwrap();
    drop(db);
    verify(&root,&f.account,&publication(&root,&f.account),&inline).unwrap();
    retain_for_apply(&root,&f.account,&publication(&root,&f.account),&inline).unwrap();
    assert!(!media_pinned(&root,&f.account).unwrap());
    assert!(!load(&database_mode(&root,&f.account,false,true).unwrap(),&f.account,&inline,false).unwrap().manifest.referenced);
    referenced_fixture(&root,&f.account);
    let referenced = capture_current(&root,&f.account);
    let db = database(&root,&f.account,false).unwrap();
    assert_eq!(db.pragma_query_value::<i64,_>(None,"user_version",|r|r.get(0)).unwrap(),2);
    assert!(!load(&db,&f.account,&inline,false).unwrap().manifest.referenced);
    assert!(media_pinned(&root,&f.account).unwrap());
    db.execute("DELETE FROM points WHERE id=?1",[&inline]).unwrap();
    assert!(media_pinned(&root,&f.account).unwrap());
    db.execute("DELETE FROM points WHERE id=?1",[&referenced]).unwrap();
    assert!(!media_pinned(&root,&f.account).unwrap());
    db.execute_batch("DROP TABLE referenced_points").unwrap();
    assert!(media_pinned(&root,&f.account).is_err());
}

#[test]
fn referenced_points_preserve_indexed_retired_media_in_startup_and_online_gc_but_not_stages() {
    let f = Fixture::new(); let root = f.root();
    let blob = referenced_fixture(&root,&f.account);
    let point = capture_current(&root,&f.account);
    add_media(&root,&f.sibling,"retired.bin",b"generated unrelated reclaimable bytes");
    let mut c = crate::storage::open(root.database(),false).unwrap();
    let sibling_blob = index::state(&c,&f.sibling,"retired.bin").unwrap().unwrap().content.unwrap().blob;
    let tx = c.transaction().unwrap();
    let names = {
        let mut q = tx.prepare("SELECT name FROM media_names WHERE account_id=?1").unwrap();
        let names = q.query_map([&f.account],|r|r.get::<_,String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
        names
    };
    let changes = names.into_iter().map(|name|(name,None)).collect::<Vec<_>>();
    index::apply(&tx,&f.account,&changes,&vec![true;changes.len()]).unwrap();
    index::apply(&tx,&f.sibling,&[("retired.bin".into(),None)],&[true]).unwrap();
    tx.execute("UPDATE media_blobs SET retired_at=0",[]).unwrap();
    tx.commit().unwrap(); drop(c);
    let stage = format!("stage-{}",crypto::random_token().unwrap());
    at::open(&root.media_directory(&f.account).unwrap(),&stage,false,true).unwrap();
    crate::media::recovery::startup(&root).unwrap();
    assert!(root.media_blob(&f.account,&blob).is_ok());
    assert!(at::optional_file(&root.media_directory(&f.account).unwrap(),&stage).unwrap().is_none());
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let service = Service::open(root,config()).await.unwrap();
        for _ in 0..8 { service.sweep_media(now()+31*86400).await.unwrap(); }
    });
    let root = f.root();
    assert!(root.media_blob(&f.account,&blob).is_ok());
    assert!(root.media_blob(&f.sibling,&sibling_blob).is_err());
    let db = database(&root,&f.account,false).unwrap();
    db.execute("DELETE FROM points WHERE id=?1",[&point]).unwrap(); drop(db);
    runtime.block_on(async {
        let service = Service::open(root,config()).await.unwrap();
        for _ in 0..8 { service.sweep_media(now()+31*86400).await.unwrap(); }
    });
    assert!(f.root().media_blob(&f.account,&blob).is_err());
}

#[test]
fn unreadable_pin_state_defers_indexed_gc_without_blocking_startup_or_stage_cleanup() {
    for damaged in ["uninitialized","locked","hot_journal"] {
        let f = Fixture::new(); let root = f.root();
        add_media(&root,&f.account,"retired.bin",b"generated conservatively retained media");
        add_media(&root,&f.sibling,"retired.bin",b"generated unrelated reclaimable media");
        let mut metadata = crate::storage::open(root.database(),false).unwrap();
        let blob = index::state(&metadata,&f.account,"retired.bin").unwrap().unwrap().content.unwrap().blob;
        let sibling_blob = index::state(&metadata,&f.sibling,"retired.bin").unwrap().unwrap().content.unwrap().blob;
        let tx = metadata.transaction().unwrap();
        for account in [&f.account,&f.sibling] {
            index::apply(&tx,account,&[("retired.bin".into(),None)],&[true]).unwrap();
        }
        tx.execute("UPDATE media_blobs SET retired_at=0",[]).unwrap();tx.commit().unwrap();drop(metadata);
        let directory = root.bound_dir(&relative(&f.account).join("mcp-safety"),true).unwrap();
        let path = root.stores(&f.account).unwrap().directory.join("mcp-safety/safety.sqlite");
        let locked = match damaged {
            "uninitialized" => { at::open(&directory,"safety.sqlite",false,true).unwrap().sync_all().unwrap(); None },
            "locked" => {
                let db = database(&root,&f.account,true).unwrap();
                db.execute_batch("BEGIN EXCLUSIVE").unwrap();Some(db)
            },
            "hot_journal" => {
                let db = database(&root,&f.account,true).unwrap();
                // Force real DELETE-journal spill, then preserve the interrupted
                // main file and journal without using a process crash or fixture
                // bytes from outside this generated account.
                db.execute_batch("PRAGMA cache_size=1; BEGIN IMMEDIATE;
                    INSERT INTO points VALUES('generated-interrupted',0,0,'generated',0,1,0,'generated',0,zeroblob(32),x'00',zeroblob(262144));").unwrap();
                let main = std::fs::read(&path).unwrap();
                let journal = std::fs::read(path.with_file_name("safety.sqlite-journal")).unwrap();
                assert_eq!(&journal[..8],&[0xd9,0xd5,0x05,0xf9,0x20,0xa1,0x63,0xd7]);
                db.execute_batch("ROLLBACK").unwrap();drop(db);
                std::fs::write(&path,main).unwrap();
                let mut file = at::open(&directory,"safety.sqlite-journal",false,true).unwrap();
                file.write_all(&journal).unwrap();file.sync_all().unwrap();directory.sync_all().unwrap();None
            },
            _ => unreachable!(),
        };
        assert!(media_pinned(&root,&f.account).is_err(),"{damaged}");
        let stage = format!("stage-{}",crypto::random_token().unwrap());
        at::open(&root.media_directory(&f.account).unwrap(),&stage,false,true).unwrap();
        crate::media::recovery::startup(&root).unwrap();
        assert!(root.media_blob(&f.account,&blob).is_ok(),"{damaged}");
        assert!(at::optional_file(&root.media_directory(&f.account).unwrap(),&stage).unwrap().is_none());
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let service = Service::open(root,config()).await.unwrap();
            let root = service.metadata.owner();
            let stage = format!("stage-{}",crypto::random_token().unwrap());
            at::open(&root.media_directory(&f.account).unwrap(),&stage,false,true).unwrap();
            for _ in 0..8 { service.sweep_media(now()+31*86400).await.unwrap(); }
            assert!(root.media_blob(&f.account,&blob).is_ok(),"{damaged}");
            assert!(root.media_blob(&f.sibling,&sibling_blob).is_err());
            assert!(at::optional_file(&root.media_directory(&f.account).unwrap(),&stage).unwrap().is_none());
        });
        if let Some(db) = locked { db.execute_batch("ROLLBACK").unwrap(); }
    }
}

#[cfg(feature="test-hooks")]
#[test]
fn reference_restore_crash_retains_selected_and_rollback_pins_until_verified_resumption() {
    let f = Fixture::new(); let root = f.root();
    let original = referenced_fixture(&root,&f.account);
    mark(&root,&f.account,123);
    let point = capture_current(&root,&f.account);
    mark(&root,&f.account,456);
    add_media(&root,&f.account,"original.bin",b"generated rollback reference bytes");
    let current = generation(&root,&f.account).unwrap();
    assert!(crate::test_hooks::storage_failure("mcp_safety_after_collection",||
        operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,&current))).is_err());
    let root = f.root();
    assert!(!admission(&root));
    assert!(media_pinned(&root,&f.account).unwrap());
    let db = database(&root,&f.account,false).unwrap();
    let rollback: String = db.query_row("SELECT id FROM points WHERE id<>?1",[&point],|r|r.get(0)).unwrap();
    // Expiration during a stopped-service recovery must never release pins.
    db.execute("UPDATE points SET expires=0",[]).unwrap(); drop(db);
    crate::media::recovery::startup(&root).unwrap();
    assert!(root.media_blob(&f.account,&original).is_ok());
    operator(root,f.account.clone(),PASSWORD.into(),f.request(&point,&current)).unwrap();
    let root = f.root();
    assert!(admission(&root)); assert_eq!(marker(&root,&f.account),123);
    database(&root,&f.account,false).unwrap().execute("UPDATE points SET expires=?1 WHERE id=?2",params![now()+RETENTION_SECONDS,rollback]).unwrap();
    let current = generation(&root,&f.account).unwrap();
    operator(root,f.account.clone(),PASSWORD.into(),f.request(&rollback,&current)).unwrap();
    assert_eq!(marker(&f.root(),&f.account),456);
}


#[test]
fn logical_bytes_above_inline_cap_use_references_even_below_the_name_cap() {
    let f = Fixture::new(); let root = f.root();
    let bytes = vec![37;INLINE_MEDIA_BYTES/INLINE_MEDIA_NAMES+1];
    add_media(&root,&f.account,"original.bin",&bytes);
    let mut c = crate::storage::open(root.database(),false).unwrap();
    let content = index::state(&c,&f.account,"original.bin").unwrap().unwrap().content.unwrap();
    let changes = (1..INLINE_MEDIA_NAMES).map(|n|(format!("alias-{n:04}.bin"),Some(content.clone()))).collect::<Vec<_>>();
    let tx = c.transaction().unwrap();
    index::apply(&tx,&f.account,&changes,&vec![true;changes.len()]).unwrap();
    tx.commit().unwrap(); drop(c);
    let point = capture_current(&root,&f.account);
    let payload = load(&database(&root,&f.account,false).unwrap(),&f.account,&point,false).unwrap();
    assert!(payload.manifest.referenced && payload.media.is_empty());
    assert_eq!(payload.manifest.media.len(),INLINE_MEDIA_NAMES);
    verify(&root,&f.account,&publication(&root,&f.account),&point).unwrap();
}
