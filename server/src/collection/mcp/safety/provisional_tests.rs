// SPDX-License-Identifier: MIT
//! Generated private accounts and collections; no operator or reference data.
use super::*;
use crate::{Config, Service, collection::{schema, mcp::{self, management as mg}}};
use serde_json::json;
use std::cell::Cell;

const PASSWORD: &str = "generated provisional safety password";
struct Fixture { scratch: tempfile::TempDir, account: String }
impl Fixture {
    fn new() -> Self {
        let scratch = tempfile::tempdir().unwrap();
        let mut root = DataRoot::acquire(&scratch.path().join("owner"),true).unwrap();
        root.init().unwrap();
        let setup = root.setup_code().unwrap();
        let account = tokio::runtime::Runtime::new().unwrap().block_on(async {
            let config = Config::new("https://example.test","127.0.0.1:0".parse().unwrap()).unwrap();
            let service = Service::open(root,config).await.unwrap();
            service.claim("127.0.0.1".parse().unwrap(),"setup",setup,"provisional.admin",PASSWORD.into()).await.unwrap().id
        });
        Self {scratch,account}
    }
    fn root(&self) -> DataRoot { DataRoot::acquire(&self.scratch.path().join("owner"),false).unwrap() }
    fn publication(&self, root: &DataRoot) -> String {
        let s = state(&crate::storage::inspect(root.database()).unwrap(),&self.account,true).unwrap();
        format!("{}:{}:{}",s.credential,s.epoch,generation(root,&self.account).unwrap())
    }
    fn mark(&self, root: &DataRoot, value: i64) {
        let c = schema::open(&root.collection_path(&self.account).unwrap(),true).unwrap();
        c.execute("UPDATE col SET crt=?1 WHERE id=1",[value]).unwrap();
        schema::checkpoint(&c).unwrap();
    }
    fn preview(&self, root: &DataRoot) -> String {
        let s = state(&crate::storage::inspect(root.database()).unwrap(),&self.account,true).unwrap();
        capture_for_preview(root,&self.account,&self.publication(root),
            &recovery::snapshot_current(root,&self.account).unwrap(),s.media_usn).unwrap()
    }
    fn db(&self, root: &DataRoot) -> Connection { database(root,&self.account,false).unwrap() }
    fn restore(&self, root: DataRoot, point: &str, current: &str) -> Result<String> {
        operator(root,self.account.clone(),PASSWORD.into(),OperatorRequest::Restore {
            account:self.account.clone(),point:point.into(),current_generation:current.into(),
        })
    }
}
fn count(db: &Connection, table: &str) -> i64 {
    // Test-owned fixed identifiers only.
    db.query_row(&format!("SELECT count(*) FROM {table}"),[],|r|r.get(0)).unwrap()
}
fn provisional(db: &Connection, point: &str) -> Option<i64> {
    db.query_row("SELECT too_old FROM preview_points WHERE point=?1",[point],|r|r.get(0)).optional().unwrap()
}
fn generated_media(root: &DataRoot, account: &str) {
    let bytes = b"generated provisional recovery media";
    let blob = format!("blob-{}",crypto::random_token().unwrap());
    let mut file = at::open(&root.media_directory(account).unwrap(),&blob,false,true).unwrap();
    file.write_all(bytes).unwrap(); file.sync_all().unwrap();
    root.media_directory(account).unwrap().sync_all().unwrap();
    let mut c = crate::storage::open(root.database(),false).unwrap();
    let tx = c.transaction().unwrap();
    let content = crate::media::blobs::Content {blob,size:bytes.len() as u64,
        sha1:crate::media::blobs::hex(&sha1::Sha1::digest(bytes)),sha256:hash(bytes)};
    crate::media::index::apply(&tx,account,&[("generated.bin".into(),Some(content))],&[true]).unwrap();
    tx.commit().unwrap();
}

#[test]
fn expired_varying_previews_reclaim_capacity_but_keep_durable_and_rollback_points() {
    let f = Fixture::new(); let root = f.root();
    generated_media(&root,&f.account);
    let bytes = recovery::snapshot_current(&root,&f.account).unwrap();
    let durable = capture(&root,&f.account,&f.publication(&root),&bytes).unwrap();
    let rollback = capture_inner(&root,&f.account,"operator:generated",&bytes,true).unwrap();
    let mut abandoned = Vec::new();
    for i in 0..MAX_POINTS-4 {
        f.mark(&root,100+i as i64);
        abandoned.push(f.preview(&root));
    }
    let db = f.db(&root);
    assert_eq!(count(&db,"points"),(MAX_POINTS-2) as i64);
    f.mark(&root,999);
    let s = state(&crate::storage::inspect(root.database()).unwrap(),&f.account,true).unwrap();
    assert_eq!(capture_for_preview(&root,&f.account,&f.publication(&root),
        &recovery::snapshot_current(&root,&f.account).unwrap(),s.media_usn).unwrap_err().code,"safety_unavailable");
    // Plan expiry alone frees preview-only slots. No seven-day expiry is changed.
    db.execute("UPDATE preview_points SET too_old=?1",[now()-1]).unwrap();
    let fresh = f.preview(&root);
    assert_eq!(count(&db,"points"),3);
    assert_eq!(count(&db,"media"),3,"reclamation cascades to bounded retained media");
    assert_eq!(count(&db,"preview_points"),1);
    for old in abandoned { assert!(load(&db,&f.account,&old,false).is_err()); }
    for point in [&durable,&rollback] {
        assert_eq!(load(&db,&f.account,point,false).unwrap().collection,bytes);
        assert_eq!(provisional(&db,point),None);
    }
    assert!(load(&db,&f.account,&fresh,false).is_ok());
    // Repeated native baseline changes no longer consume slots for days.
    for i in 0..MAX_POINTS+2 {
        db.execute("UPDATE preview_points SET too_old=?1",[now()-1]).unwrap();
        f.mark(&root,2000+i as i64);
        f.preview(&root);
        assert_eq!(count(&db,"points"),3);
    }
}

#[test]
fn all_sharing_previews_refresh_deadline_and_durable_reuse_never_demotes() {
    let f = Fixture::new(); let root = f.root(); let point = f.preview(&root);
    let db = f.db(&root);
    let expiry = expires(&root,&f.account,&point).unwrap();
    db.execute("UPDATE preview_points SET too_old=?2 WHERE point=?1",params![point,now()+30]).unwrap();
    let stamp = now();
    // Safety sharing is account/baseline-wide, independent of the calling grant.
    assert_eq!(f.preview(&root),point);
    assert!(provisional(&db,&point).unwrap()>=stamp+mg::PLAN_SECONDS);
    assert_eq!(expires(&root,&f.account,&point).unwrap(),expiry);
    let retained = retain_for_apply(&root,&f.account,&f.publication(&root),&point).unwrap();
    assert!(retained>=stamp+RETENTION_SECONDS);
    assert_eq!(provisional(&db,&point),None);
    assert_eq!(f.preview(&root),point);
    assert_eq!(provisional(&db,&point),None);
    assert_eq!(expires(&root,&f.account,&point).unwrap(),retained);
    drop(db); drop(root);
    let root = f.root(); let db = f.db(&root);
    assert_eq!(provisional(&db,&point),None);
    verify(&root,&f.account,&f.publication(&root),&point).unwrap();
    assert_eq!(load(&db,&f.account,&point,false).unwrap().collection,
        recovery::snapshot_current(&root,&f.account).unwrap());
}

#[test]
fn reclamation_and_promotion_serialize_and_expired_or_missing_points_fail_closed() {
    let f = Fixture::new(); let root = f.root(); let point = f.preview(&root);
    let mut db = f.db(&root);
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).unwrap();
    tx.execute("UPDATE preview_points SET too_old=0 WHERE point=?1",[&point]).unwrap();
    // A competing claimant cannot pass a check and then race reclamation.
    assert_eq!(retain_for_apply(&root,&f.account,&f.publication(&root),&point).unwrap_err().code,"safety_conflict");
    tx.rollback().unwrap();
    retain_for_apply(&root,&f.account,&f.publication(&root),&point).unwrap();
    f.mark(&root,123);
    let abandoned = f.preview(&root);
    db.execute("UPDATE preview_points SET too_old=0 WHERE point=?1",[&abandoned]).unwrap();
    assert_eq!(verify(&root,&f.account,&f.publication(&root),&abandoned).unwrap_err().code,"safety_conflict");
    assert_eq!(retain_for_apply(&root,&f.account,&f.publication(&root),&abandoned).unwrap_err().code,"safety_conflict");
    f.mark(&root,456);
    f.preview(&root);
    assert!(load(&db,&f.account,&point,false).is_ok(),"promotion wins: cleanup cannot reclaim it");
    assert!(load(&db,&f.account,&abandoned,false).is_err(),"cleanup wins: no later promotion can resurrect it");
    assert_eq!(retain_for_apply(&root,&f.account,&f.publication(&root),&abandoned).unwrap_err().code,"safety_conflict");
}

#[test]
fn legacy_store_points_are_durable_and_capture_migrates_without_demotion() {
    let f = Fixture::new(); let root = f.root();
    let bytes = recovery::snapshot_current(&root,&f.account).unwrap();
    let point = capture(&root,&f.account,&f.publication(&root),&bytes).unwrap();
    let db = f.db(&root);
    db.execute_batch("DROP TRIGGER retain_preview_point; DROP TABLE preview_points;").unwrap();
    // Final apply supports a pre-migration store without running a migration.
    retain_for_apply(&root,&f.account,&f.publication(&root),&point).unwrap();
    assert!(!has_preview_points(&db).unwrap());
    assert_eq!(f.preview(&root),point);
    assert!(has_preview_points(&db).unwrap());
    assert_eq!(provisional(&db,&point),None);
}

#[test]
fn failed_exact_binding_checks_do_not_claim_preview_retention() {
    let f = Fixture::new(); let root = f.root(); let point = f.preview(&root);
    let db = f.db(&root);
    let deadline = provisional(&db,&point).unwrap();
    assert_eq!(retain_for_apply(&root,&f.account,"generated-wrong-publication",&point).unwrap_err().code,"safety_conflict");
    assert_eq!(retain_for_apply(&root,&f.account,&f.publication(&root),&crypto::random_token().unwrap()).unwrap_err().code,"safety_conflict");
    // Same generation/collection bytes with a different committed media cursor
    // is a different baseline and must never acquire this point's retention.
    generated_media(&root,&f.account);
    assert_eq!(retain_for_apply(&root,&f.account,&f.publication(&root),&point).unwrap_err().code,"safety_conflict");
    assert_eq!(provisional(&db,&point),Some(deadline));
}

#[test]
fn operator_claims_even_an_expired_preview_before_rollback_capture_and_can_reverse_restore() {
    let f = Fixture::new(); let root = f.root(); f.mark(&root,123);
    let point = f.preview(&root); let db = f.db(&root);
    db.execute("UPDATE preview_points SET too_old=0 WHERE point=?1",[&point]).unwrap();
    f.mark(&root,456);
    let current = generation(&root,&f.account).unwrap(); drop(db);
    f.restore(root,&point,&current).unwrap();
    let root = f.root(); let db = f.db(&root);
    assert_eq!(count(&db,"points"),2);
    assert_eq!(count(&db,"preview_points"),0,"selected point and rollback are durable");
    let c = schema::open(&root.collection_path(&f.account).unwrap(),false).unwrap();
    assert_eq!(c.query_row("SELECT crt FROM col",[],|r|r.get::<_,i64>(0)).unwrap(),123);
    drop(c);
    let rollback: String = db.query_row("SELECT id FROM points WHERE id<>?1",[&point],|r|r.get(0)).unwrap();
    let restored = generation(&root,&f.account).unwrap(); drop(db);
    f.restore(root,&rollback,&restored).unwrap();
    let root = f.root();
    let c = schema::open(&root.collection_path(&f.account).unwrap(),false).unwrap();
    assert_eq!(c.query_row("SELECT crt FROM col",[],|r|r.get::<_,i64>(0)).unwrap(),456);
}

#[cfg(feature="test-hooks")]
#[test]
fn interrupted_offline_recovery_keeps_selected_preview_and_rollback_durable_on_restart() {
    let f = Fixture::new(); let root = f.root(); f.mark(&root,123);
    let point = f.preview(&root); f.mark(&root,456);
    let current = generation(&root,&f.account).unwrap();
    assert!(crate::test_hooks::storage_failure("mcp_safety_after_intent",||f.restore(root,&point,&current)).is_err());
    let root = f.root(); let db = f.db(&root);
    assert_eq!(count(&db,"points"),2);
    assert_eq!(count(&db,"preview_points"),0);
    assert!(load(&db,&f.account,&point,false).is_ok());
    drop(db); drop(root);
    f.restore(f.root(),&point,&current).unwrap();
    let root = f.root();
    let c = schema::open(&root.collection_path(&f.account).unwrap(),false).unwrap();
    assert_eq!(c.query_row("SELECT crt FROM col",[],|r|r.get::<_,i64>(0)).unwrap(),123);
}

struct Runtime;
impl mcp::WriteRuntime for Runtime {
    fn now_millis(&self) -> Result<i64> { Ok(1_800_000_000_000) }
    fn guid_random_u64(&self) -> Result<u64> { Ok(23) }
    fn random_position(&self, _: u32) -> Result<u32> { panic!("deletion needs no position") }
}
struct Authority<'a> {root: &'a DataRoot, context: mcp::Context, promoted: Cell<bool>}
impl mcp::Authority for Authority<'_> {
    type Guard = ();
    fn context(&self) -> &mcp::Context { &self.context }
    fn admit(&self, _: bool) -> Result<()> { Ok(()) }
    fn recheck(&self, _: &()) -> Result<()> { Ok(()) }
    fn verify_safety(&self, point: &str) -> Result<()> {
        verify(self.root,&self.context.account,&self.context.publication,point)
    }
    fn retain_safety(&self, point: &str) -> Result<i64> {
        // The journal MUST still contain no intent when retention is committed.
        let journal = Connection::open(self.root.state().join("mcp-operations.sqlite"))?;
        assert_eq!(count(&journal,"mcp_operations"),0);
        let stamp = now();
        let expiry = retain_for_apply(self.root,&self.context.account,&self.context.publication,point)?;
        assert!(expiry>=stamp+RETENTION_SECONDS);
        let db = database(self.root,&self.context.account,false)?;
        assert_eq!(provisional(&db,point),None);
        self.promoted.set(true);
        Ok(expiry)
    }
}

fn deletion_plan(f: &Fixture, root: &DataRoot, backend: &mcp::Backend, binding: mg::journal::Binding) -> mg::journal::Plan {
    use meguri_model::proto::{ProtoBlob, notetype::{NotetypeConfig, FieldConfig, TemplateConfig}};
    let mut c = schema::open(&root.collection_path(&f.account).unwrap(),true).unwrap();
    c.execute("INSERT INTO notetypes VALUES(10,'Generated',0,0,?1)",[ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned()]).unwrap();
    c.execute("INSERT INTO fields VALUES(10,0,'Generated',?1)",[ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();
    c.execute("INSERT INTO templates VALUES(10,0,'Generated',0,0,?1)",[ProtoBlob::new(TemplateConfig::default()).to_bytes().into_owned()]).unwrap();
    c.execute_batch("INSERT INTO notes VALUES(1,'generated-note',10,0,0,'','generated',0,0,0,''); INSERT INTO cards VALUES(1,1,1,0,0,0,0,0,1,0,0,0,0,0,0,0,0,'');").unwrap();
    schema::checkpoint(&c).unwrap();
    let note = mcp::read::stored_note(&c,1).unwrap().unwrap();
    let nt = mcp::read::notetype(&c,10).unwrap();
    let revision = backend.note_result(&binding.context,&note,&nt).unwrap().revision;
    let mut plan = mg::prepare(backend,&mut c,binding,"delete_notes".into(),
        json!({"notes":[{"note_id":"1","revision":revision,"card_ids":["1"]}]}),None,&Runtime).unwrap();
    assert!(plan.destructive());
    let point_id = f.preview(root);
    plan.safety = Some(mg::journal::SafetyPoint {expires:expires(root,&f.account,&point_id).unwrap(),point_id});
    plan
}

#[test]
fn destructive_apply_promotes_before_intent_and_restart_replays_without_recapturing() {
    let f = Fixture::new(); let root = f.root(); let backend = mcp::Backend::new([7;32]);
    let binding = mg::journal::Binding {context:mcp::Context {account:f.account.clone(),publication:f.publication(&root)},grant:"generated-grant".into()};
    let plan = deletion_plan(&f,&root,&backend,binding.clone());
    let point = plan.safety.as_ref().unwrap().point_id.clone();
    let journal = mg::journal::Journal::open(&root.state().join("mcp-operations.sqlite")).unwrap();
    let id = journal.insert_plan(&plan).unwrap();
    let a = Authority {root:&root,context:binding.context.clone(),promoted:Cell::new(false)};
    let receipt = backend.apply_management(&root.collection_path(&f.account).unwrap(),&a,&journal,&binding,&id,"generated-request").unwrap();
    assert!(a.promoted.get()); assert_eq!(receipt["status"],"committed");
    assert_eq!(provisional(&f.db(&root),&point),None);
    let c = schema::open(&root.collection_path(&f.account).unwrap(),false).unwrap();
    assert_eq!(count(&c,"notes"),0); assert_eq!(count(&c,"cards"),0); assert_eq!(count(&c,"graves"),2);
    drop(c); drop(journal); drop(root);
    let root = f.root(); let backend = mcp::Backend::new([19;32]);
    mg::startup::reconcile(&root,[19;32]).unwrap();
    let a = Authority {root:&root,context:binding.context.clone(),promoted:Cell::new(false)};
    let journal = mg::journal::Journal::open(&root.state().join("mcp-operations.sqlite")).unwrap();
    assert_eq!(backend.apply_management(&root.collection_path(&f.account).unwrap(),&a,&journal,&binding,&id,"generated-request").unwrap(),receipt);
    assert!(!a.promoted.get(),"receipt replay neither recaptures nor extends retention");
    assert_eq!(provisional(&f.db(&root),&point),None);
}

#[cfg(feature="test-hooks")]
#[test]
fn failed_retention_commit_leaves_no_intent_or_collection_effects_and_can_retry() {
    let f = Fixture::new(); let root = f.root(); let backend = mcp::Backend::new([7;32]);
    let binding = mg::journal::Binding {context:mcp::Context {account:f.account.clone(),publication:f.publication(&root)},grant:"generated-grant".into()};
    let plan = deletion_plan(&f,&root,&backend,binding.clone());
    let point = plan.safety.as_ref().unwrap().point_id.clone();
    let journal = mg::journal::Journal::open(&root.state().join("mcp-operations.sqlite")).unwrap();
    let id = journal.insert_plan(&plan).unwrap();
    let a = Authority {root:&root,context:binding.context.clone(),promoted:Cell::new(false)};
    let result = crate::test_hooks::storage_failure("mcp_safety_before_retain_commit",||
        backend.apply_management(&root.collection_path(&f.account).unwrap(),&a,&journal,&binding,&id,"generated-retry"));
    assert_eq!(result.unwrap_err().code,"safety_conflict");
    assert!(!a.promoted.get());
    assert!(provisional(&f.db(&root),&point).is_some());
    let c = schema::open(&root.collection_path(&f.account).unwrap(),false).unwrap();
    assert_eq!(count(&c,"notes"),1); assert_eq!(count(&c,"cards"),1); assert_eq!(count(&c,"graves"),0);
    assert!(journal.replay(&binding,"generated-retry").unwrap().is_none());
    assert!(journal.unresolved(&f.account).unwrap().is_empty());
    drop(c); drop(journal); drop(root);
    let root = f.root();
    let a = Authority {root:&root,context:binding.context.clone(),promoted:Cell::new(false)};
    let journal = mg::journal::Journal::open(&root.state().join("mcp-operations.sqlite")).unwrap();
    assert_eq!(backend.apply_management(&root.collection_path(&f.account).unwrap(),&a,&journal,&binding,&id,"generated-retry").unwrap()["status"],"committed");
}
