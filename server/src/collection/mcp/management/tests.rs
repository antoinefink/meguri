// SPDX-License-Identifier: MIT
//! Generated databases and deterministic runtimes. These exercise the real
//! transaction/journal engine through a private test executor, never a fake
//! advertised domain action. Dispatcher/domain acceptance is a separate suite.
use super::*;
use std::{cell::Cell,os::unix::fs::OpenOptionsExt,path::PathBuf};
use rusqlite::params;
mod empty_cards;
mod presets;
struct AuthorityFixture {context:Context,deny:Cell<bool>,deny_at:Cell<usize>,checks:Cell<usize>}
impl Authority for AuthorityFixture {
    type Guard=();fn context(&self)->&Context {&self.context}
    fn admit(&self,_write:bool)->Result<()> {Ok(())}
    fn recheck(&self,_:&())->Result<()> {self.checks.set(self.checks.get()+1);if self.deny.get() || self.deny_at.get()==self.checks.get() {Err(Error::new("invalid_token"))} else {Ok(())}}
}
struct Fixed;
impl WriteRuntime for Fixed {
    fn now_millis(&self)->Result<i64> {Ok(1700000000000)}
    fn guid_random_u64(&self)->Result<u64> {Ok(u64::MAX-4)}
    fn random_position(&self,c:u32)->Result<u32> {assert_eq!(c,1);Ok(825)}
}
struct Fixture {_dir:tempfile::TempDir,path:PathBuf,journal_path:PathBuf,c:Connection,backend:Backend,a:AuthorityFixture}
impl Fixture {
    fn new()->Self {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("generated.anki2");
        std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();
        super::super::super::schema::create_blank(&path,123,456).unwrap();
        let c=super::super::super::schema::open(&path,true).unwrap();
        c.execute_batch("INSERT INTO notes VALUES(1,'generated-note',10,0,0,'','generated',0,0,0,'opaque'); INSERT INTO cards VALUES(1,1,1,0,0,0,0,0,1,0,0,0,0,0,0,0,0,'opaque-card'); ALTER TABLE cards ADD COLUMN future BLOB NOT NULL DEFAULT X'00FF01';").unwrap();
        let journal_path=dir.path().join("private-journal.sqlite");
        Self {_dir:dir,path,journal_path,c,backend:Backend::new([7;32]),a:AuthorityFixture {context:Context {account:"generated-account".into(),publication:"9:3:generated-publication".into()},deny:Cell::new(false),deny_at:Cell::new(0),checks:Cell::new(0)}}
    }
    fn binding(&self)->journal::Binding {journal::Binding {context:self.a.context.clone(),grant:"generated-grant".into()}}
    fn plan(&self,flag:i64)->journal::Plan {prepare_using(&self.backend,&self.c,self.binding(),"generated-fixture-action".into(),json!({"flag":flag}),None,&Fixed,|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).unwrap()}
    fn state(&self)->String {tokens::shape(&images::capture(&self.c).unwrap()).unwrap()}
    fn journal(&self)->journal::Journal {journal::Journal::open(&self.journal_path).unwrap()}
}
fn change_flag(_: &Backend,c:&Connection,_:&Context,_:&str,args:&Value,r:&impl WriteRuntime)->Result<Value> {
    let flag=args["flag"].as_i64().ok_or_else(invalid)?;
    let old:i64=c.query_row("SELECT flags FROM cards WHERE id=1",[],|r|r.get(0)).map_err(sql_error)?;
    if old==flag {return Ok(json!({"changed":0,"unchanged":1,"affected":["1"],"counts":{"cards":1},"losses":[],"readback":{"flags":old}}));}
    let stamps=super::super::write::Stamps::read(c,r.now_millis()?)?;
    c.execute("UPDATE cards SET flags=?1,mod=?2,usn=?3 WHERE id=1",params![flag,r.now_millis()?/1000,stamps.usn]).map_err(sql_error)?;
    stamps.save(c)?;
    Ok(json!({"changed":1,"unchanged":0,"affected":["1"],"counts":{"cards":1},"losses":[],"readback":{"flags":flag},"generated_random":r.guid_random_u64()?.to_string(),"position":r.random_position(1)?}))
}
#[test]
fn outgoing_guard_refuses_every_unsendable_changed_card_and_rolls_back_the_batch() {
    for sql in [
        "UPDATE cards SET data='{\"generated_future\":1e400}' WHERE id=2",
        "UPDATE cards SET ord=65536 WHERE id=2",
        "UPDATE cards SET usn=2147483648 WHERE id=2",
        "UPDATE cards SET ivl=-1 WHERE id=2",
        "UPDATE cards SET factor=65536 WHERE id=2",
        "UPDATE cards SET flags=256 WHERE id=2",
    ] {
        let f=Fixture::new();
        f.c.execute_batch("INSERT INTO cards SELECT 2,nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data,future FROM cards WHERE id=1").unwrap();
        let before=f.state();
        let result=prepare_using(&f.backend,&f.c,f.binding(),"generated-batch".into(),json!({"flag":3}),None,&Fixed,|b,c,ctx,n,args,r| {
            let result=change_flag(b,c,ctx,n,args,r)?;
            c.execute(sql,[]).map_err(sql_error)?;
            Ok(result)
        });
        assert_eq!(result.err().unwrap().code,"unsupported_collection","{sql}");
        assert_eq!(f.state(),before,"the first card, opaque columns and collection stamps must roll back");
    }
}

#[test]
fn outgoing_guard_refuses_unsendable_changed_notes_and_reviews_and_rolls_back() {
    for sql in [
        "UPDATE notes SET guid=X'67656E657261746564' WHERE id=1",
        "UPDATE notes SET usn=2147483648 WHERE id=1",
        "INSERT INTO revlog VALUES(1,1,0,256,1,1,2500,100,1)",
        "INSERT INTO revlog VALUES(1,1,0,3,2147483648,1,2500,100,1)",
    ] {
        let f=Fixture::new();let before=f.state();
        let result=prepare_using(&f.backend,&f.c,f.binding(),"generated-batch".into(),json!({"flag":3}),None,&Fixed,|b,c,ctx,n,args,r| {
            let result=change_flag(b,c,ctx,n,args,r)?;
            c.execute(sql,[]).map_err(sql_error)?;
            Ok(result)
        });
        assert_eq!(result.err().unwrap().code,"unsupported_collection","{sql}");
        assert_eq!(f.state(),before,"the whole batch and collection stamps must roll back: {sql}");
    }
}

#[test]
fn outgoing_guard_uses_native_review_coercions_and_ignores_untouched_bad_notes() {
    let f=Fixture::new();
    f.c.execute("UPDATE notes SET guid=X'67656E657261746564' WHERE id=1",[]).unwrap();
    let before=f.state();
    let plan=prepare_using(&f.backend,&f.c,f.binding(),"generated-batch".into(),json!({"flag":3}),None,&Fixed,|b,c,ctx,n,args,r| {
        let result=change_flag(b,c,ctx,n,args,r)?;
        // Native review chunks cast interval columns and default invalid time.
        c.execute("INSERT INTO revlog VALUES(1,1,0,3,1.5,-1.5,2500,-1,1)",[]).map_err(sql_error)?;
        Ok(result)
    }).unwrap();
    assert!(plan.changes.iter().any(|ch|ch.layout.table=="revlog"));
    assert_eq!(f.state(),before,"a successful preview still leaves the collection untouched");
}

#[test]
fn replay_rechecks_native_outgoing_before_creating_an_intent() {
    let f=Fixture::new();let mut plan=f.plan(3);
    let future=r#"{"generated_future":{"retain":[1, 2]}}"#;
    // Model an old persisted plan made before outgoing compatibility admission.
    let card=plan.changes.iter_mut().find(|ch|ch.layout.table=="cards").unwrap();
    let data=card.layout.columns.iter().position(|name|name=="data").unwrap();
    card.after.as_mut().unwrap()[data]=images::Atom::Text(future.as_bytes().to_vec());
    let j=f.journal();let id=j.insert_plan(&plan).unwrap();let before=f.state();
    let result=f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"generated-unsendable-replay",|b,c,ctx,n,args,r| {
        let result=change_flag(b,c,ctx,n,args,r)?;
        c.execute("UPDATE cards SET data=?1 WHERE id=1",[future]).map_err(sql_error)?;
        Ok(result)
    });
    assert_eq!(result.err().unwrap().code,"unsupported_collection");assert_eq!(f.state(),before);
    assert!(j.replay(&f.binding(),"generated-unsendable-replay").unwrap().is_none());
    assert!(j.unresolved(&f.binding().context.account).unwrap().is_empty());
    assert!(j.plan(&f.binding(),&id).is_ok(),"refusal must not consume the plan");
}

#[test]
fn destructive_apply_bounds_resulting_writer_pages_including_exact_recovery_boundary() {
    struct Verified<'a>(&'a AuthorityFixture);
    impl Authority for Verified<'_> {
        type Guard=();fn context(&self)->&Context {self.0.context()}
        fn admit(&self,write:bool)->Result<()> {self.0.admit(write)}
        fn recheck(&self,g:&())->Result<()> {self.0.recheck(g)}
        fn verify_safety(&self,point:&str)->Result<()> {assert_eq!(point,"generated-verified-point");Ok(())}
        fn retain_safety(&self,point:&str)->Result<i64> {
            assert_eq!(point,"generated-verified-point");
            Ok(crate::accounts::now()+super::super::safety::RETENTION_SECONDS)
        }
    }
    for spare in [2,1,0] {
        let f=Fixture::new();let j=f.journal();let mut plan=f.plan(3);
        plan.action="forget_cards".into();
        plan.safety=Some(journal::SafetyPoint {point_id:"generated-verified-point".into(),expires:crate::accounts::now()+600});
        let id=j.insert_plan(&plan).unwrap();
        // A foreign table is deliberately outside managed row images. Its
        // pages still count, including growth after the preview's snapshot.
        f.c.execute_batch("CREATE TABLE generated_padding(payload BLOB)").unwrap();
        let page_size:i64=f.c.pragma_query_value(None,"page_size",|r|r.get(0)).unwrap();
        let pages:i64=f.c.pragma_query_value(None,"page_count",|r|r.get(0)).unwrap();
        let limit=super::super::safety::MAX_COLLECTION_BYTES as i64/page_size;
        let target=limit-spare;
        // One overflow page carries page_size-4 bytes; the short record header
        // and local payload fit in the table's existing root page.
        f.c.execute("INSERT INTO generated_padding VALUES(zeroblob(?1))",[(target-pages)*(page_size-4)]).unwrap();
        assert_eq!(f.c.pragma_query_value(None,"page_count",|r|r.get::<_,i64>(0)).unwrap(),target);
        let before=f.state();let main_bytes=std::fs::metadata(&f.path).unwrap().len();
        let result=f.backend.apply_management_using(&f.path,&Verified(&f.a),&j,&f.binding(),&id,"generated-size-boundary",|b,c,ctx,n,args,r| {
            let result=change_flag(b,c,ctx,n,args,r)?;
            c.execute_batch("CREATE TABLE generated_writer_growth(value INTEGER)").map_err(sql_error)?;
            assert_eq!(c.pragma_query_value(None,"page_count",|r|r.get::<_,i64>(0)).unwrap(),target+1);
            assert_eq!(std::fs::metadata(&f.path).unwrap().len(),main_bytes,"uncommitted WAL growth must not be measured by the main file");
            Ok(result)
        });
        if spare==0 {
            assert_eq!(result.err().unwrap().code,"result_too_large");assert_eq!(f.state(),before);
            assert_eq!(f.c.pragma_query_value(None,"page_count",|r|r.get::<_,i64>(0)).unwrap(),target);
            assert_eq!(f.c.query_row("SELECT count(*) FROM sqlite_schema WHERE name='generated_writer_growth'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
            assert!(j.replay(&f.binding(),"generated-size-boundary").unwrap().is_none());
            assert!(j.unresolved(&f.binding().context.account).unwrap().is_empty());
        } else {
            assert_eq!(result.unwrap()["status"],"committed");
            assert_eq!(f.c.pragma_query_value(None,"page_count",|r|r.get::<_,i64>(0)).unwrap(),target+1);
        }
    }
}
#[test]
fn preview_rolls_back_and_apply_replays_exact_runtime_and_receipt_across_key_rotation() {
    let f=Fixture::new();let before=f.state();let plan=f.plan(4);assert_eq!(f.state(),before);
    assert_eq!(plan.tape.random,vec![u64::MAX-4]);assert_eq!(plan.tape.positions,vec![(1,825)]);
    let j=f.journal();let id=j.insert_plan(&plan).unwrap();
    let result=f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"generated-request",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).unwrap();
    assert_eq!(result["status"],"committed");assert_eq!(result["effects"],plan.result);assert_ne!(f.state(),before);
    let after=f.state();drop(j);
    let restarted=f.journal();let backend=Backend::new([19;32]);
    let retry=backend.apply_management_using(&f.path,&f.a,&restarted,&f.binding(),&id,"generated-request",|_,_,_,_,_,_|panic!("a replay must not execute a second write")).unwrap();
    assert_eq!(result,retry);assert_eq!(f.state(),after);
    let opaque:Vec<u8>=f.c.query_row("SELECT future FROM cards WHERE id=1",[],|r|r.get(0)).unwrap();assert_eq!(opaque,[0,255,1]);
    let mut other=f.binding();other.grant="other-grant".into();
    assert_eq!(restarted.operation(&other,result["operation_id"].as_str().unwrap()).err().unwrap().code,"not_found");
    assert!(restarted.plan(&other,&id).is_err());
}
#[test]
fn authority_loss_rolls_back_before_intent_and_allows_authorized_retry() {
    let f=Fixture::new();let plan=f.plan(3);let before=f.state();let j=f.journal();let id=j.insert_plan(&plan).unwrap();
    f.a.deny.set(true);
    assert_eq!(f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"lost-authority",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).err().unwrap().code,"invalid_token");
    assert_eq!(f.state(),before);f.a.deny.set(false);drop(j);
    let j=f.journal();assert!(j.replay(&f.binding(),"lost-authority").unwrap().is_none());
    assert!(j.unresolved(&f.a.context.account).unwrap().is_empty());
    let result=f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"lost-authority",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).unwrap();
    assert_eq!(result["status"],"committed");assert_ne!(f.state(),before);
    assert!(f.a.checks.get()>=2);
}
#[test]
fn crash_after_commit_before_receipt_publication_recovers_exact_post_state() {
    let f=Fixture::new();let plan=f.plan(5);let j=f.journal();let id=j.insert_plan(&plan).unwrap();
    let mut op=j.prepare(&f.binding(),&id,"crash-window",plan.clone()).unwrap();
    f.backend.transaction(&f.path,&f.a,true,|c| {let replay=Replay::new(&plan.tape);assert_eq!(change_flag(&f.backend,c,&f.a.context,"",&plan.arguments,&replay)?,plan.result);replay.complete()}).unwrap();
    drop(j);let j=f.journal();reconcile(&Backend::new([90;32]),&f.c,&j,&mut op).unwrap();assert_eq!(op.status,"committed");
    assert_eq!(j.replay(&f.binding(),"crash-window").unwrap().unwrap().operation_id,op.operation_id);
}
#[test]
fn stale_baseline_expiry_and_request_rebinding_fail_without_writes() {
    let f=Fixture::new();let j=f.journal();let plan=f.plan(2);let id=j.insert_plan(&plan).unwrap();
    f.c.execute("UPDATE cards SET flags=7 WHERE id=1",[]).unwrap();
    // Equal row counts and even unchanged collection stamps cannot hide an
    // exact target swap from the per-row guard.
    let before=f.state();assert!(f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"stale-target",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).is_err());assert_eq!(f.state(),before);
    let mut expired=f.plan(2);expired.expires=0;let id=j.insert_plan(&expired).unwrap();
    assert!(f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"expired",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).is_err());assert_eq!(f.state(),before);
    let current=f.plan(2);let id=j.insert_plan(&current).unwrap();let receipt=f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"once",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).unwrap();
    let next=f.plan(1);let next_id=j.insert_plan(&next).unwrap();let after=f.state();
    assert!(f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&next_id,"once",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).is_err());assert_eq!(f.state(),after);
    assert_eq!(j.operation(&f.binding(),receipt["operation_id"].as_str().unwrap()).unwrap().status,"committed");
}
#[test]
fn ambiguous_crash_intent_is_fenced_after_a_later_unrelated_stamp() {
    let f=Fixture::new();let j=f.journal();let plan=f.plan(1);let id=j.insert_plan(&plan).unwrap();let mut op=j.prepare(&f.binding(),&id,"ambiguous",plan).unwrap();
    f.c.execute("UPDATE col SET mod=mod+1,usn=usn+1",[]).unwrap();let state=f.state();
    reconcile(&f.backend,&f.c,&j,&mut op).unwrap();assert_eq!(op.status,"indeterminate");
    let receipt=f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"ambiguous",|_,_,_,_,_,_|panic!("ambiguous writes must never execute")).unwrap();assert_eq!(receipt["status"],"indeterminate");assert_eq!(f.state(),state);
}
#[test]
fn safe_compensation_preserves_unrelated_rows_and_refuses_target_changes() {
    let f=Fixture::new();let j=f.journal();let plan=f.plan(6);assert!(images::undoable(&plan.changes));let id=j.insert_plan(&plan).unwrap();
    f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"flags",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).unwrap();
    f.c.execute("INSERT INTO notes VALUES(2,'other-generated',10,0,0,'','later unrelated note',0,0,0,'')",[]).unwrap();
    let mut staged=super::super::super::schema::open_mcp(&f.path,true).unwrap();
    let undo=prepare(&f.backend,&mut staged,f.binding(),"undo_operation".into(),json!({}),Some(plan.changes.clone()),&Fixed).unwrap();
    let id=j.insert_plan(&undo).unwrap();f.backend.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"undo-flags").unwrap();
    assert_eq!(f.c.query_row("SELECT flags FROM cards WHERE id=1",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(f.c.query_row("SELECT flds FROM notes WHERE id=2",[],|r|r.get::<_,String>(0)).unwrap(),"later unrelated note");
    assert!(prepare(&f.backend,&mut staged,f.binding(),"undo_operation".into(),json!({}),Some(plan.changes),&Fixed).is_err());
}
#[test]
fn no_op_leaves_stamps_alone_and_oversize_or_structural_effects_cannot_commit() {
    let f=Fixture::new();let before=f.state();let plan=f.plan(0);assert!(plan.changes.is_empty());let j=f.journal();let id=j.insert_plan(&plan).unwrap();
    f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"no-op",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).unwrap();assert_eq!(f.state(),before);
    let structural=prepare_using(&f.backend,&f.c,f.binding(),"generated-structural".into(),json!({}),None,&Fixed,|_,c,_,_,_,r| {
        c.execute("UPDATE col SET scm=?1,mod=?1,usn=usn+1",[r.now_millis()?]).map_err(sql_error)?;
        Ok(json!({"changed":1,"unchanged":0,"affected":[],"counts":{},"losses":[],"readback":{}}))
    }).unwrap();assert!(images::structural(&structural.changes));
    let id=j.insert_plan(&structural).unwrap();assert_eq!(structural.preview(&id).unwrap()["apply_allowed"],false);
    assert!(f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"unsafe",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).is_err());assert_eq!(f.state(),before);
    let oversized=prepare_using(&f.backend,&f.c,f.binding(),"generated-oversize".into(),json!({}),None,&Fixed,|_,c,_,_,_,_| {
        c.execute("UPDATE cards SET flags=3 WHERE id=1",[]).map_err(sql_error)?;
        Ok(json!({"changed":1,"unchanged":0,"readback":"x".repeat(MAX_RESULT_BYTES)}))
    });
    assert_eq!(oversized.err().unwrap().code,"result_too_large");assert_eq!(f.state(),before);
}
#[test]
fn runtime_tape_rejects_extra_missing_and_different_seeded_calls() {
    let tape=Tape {now:1,random:vec![2],positions:vec![(1,825)]};let r=Replay::new(&tape);
    assert!(r.complete().is_err());assert_eq!(r.guid_random_u64().unwrap(),2);assert!(r.guid_random_u64().is_err());
    assert!(r.random_position(2).is_err());assert_eq!(r.random_position(1).unwrap(),825);r.complete().unwrap();
}

#[test]
fn no_op_plan_is_claimed_once_and_replay_survives_plan_pruning_and_writer_contention() {
    let f=Fixture::new();let j=f.journal();let plan=f.plan(0);let id=j.insert_plan(&plan).unwrap();
    let receipt=f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"once-only",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).unwrap();
    assert_eq!(f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"different-request",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).err().unwrap().code,"conflict");
    j.test_connection().execute("DELETE FROM mcp_plans",[]).unwrap();
    f.c.execute_batch("BEGIN IMMEDIATE").unwrap();
    let replay=f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"once-only",|_,_,_,_,_,_|panic!("replay must precede plan lookup and writer admission")).unwrap();
    assert_eq!(receipt,replay);f.c.execute_batch("ROLLBACK").unwrap();
    drop(j);let restarted=f.journal();
    assert_eq!(f.backend.apply_management_using(&f.path,&f.a,&restarted,&f.binding(),&id,"once-only",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).unwrap(),receipt);
}

#[test]
fn unresolved_intent_outlives_plan_and_retry_expiry_and_fences_only_its_account() {
    let f=Fixture::new();let j=f.journal();let plan=f.plan(2);let id=j.insert_plan(&plan).unwrap();
    let mut op=j.prepare(&f.binding(),&id,"interrupted",plan).unwrap();
    j.test_connection().execute("UPDATE mcp_operations SET created=0",[]).unwrap();
    j.test_connection().execute("UPDATE mcp_plans SET expires=0",[]).unwrap();drop(j);
    let restarted=f.journal();assert!(restarted.plan(&f.binding(),&id).is_err());
    assert_eq!(restarted.unresolved(&f.a.context.account).unwrap().len(),1);
    assert!(journal::check_account(&f.journal_path,&f.a.context.account).is_err());
    journal::check_account(&f.journal_path,"unrelated-account").unwrap();
    assert_eq!(restarted.replay(&f.binding(),"interrupted").unwrap().unwrap().operation_id,op.operation_id);
    reconcile(&f.backend,&f.c,&restarted,&mut op).unwrap();assert_eq!(op.status,"not_committed");
    journal::check_account(&f.journal_path,&f.a.context.account).unwrap();
}

#[test]
fn committed_write_returns_receipt_when_journal_status_fails_and_keeps_durable_fence() {
    let f=Fixture::new();let j=f.journal();let plan=f.plan(6);let id=j.insert_plan(&plan).unwrap();
    j.test_connection().execute_batch("CREATE TRIGGER generated_status_failure BEFORE UPDATE OF body ON mcp_operations BEGIN SELECT RAISE(FAIL,'generated status failure'); END;").unwrap();
    let receipt=f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"receipt-failure",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).unwrap();
    assert_eq!(receipt["committed"],true);assert_eq!(receipt["status"],"committed");
    assert_eq!(f.c.query_row("SELECT flags FROM cards WHERE id=1",[],|r|r.get::<_,i64>(0)).unwrap(),6);
    assert_eq!(j.replay(&f.binding(),"receipt-failure").unwrap().unwrap().status,"prepared");
    assert!(journal::check_account(&f.journal_path,&f.a.context.account).is_err());
    j.test_connection().execute_batch("DROP TRIGGER generated_status_failure").unwrap();drop(j);
    let restarted=f.journal();
    let replay=f.backend.apply_management_using(&f.path,&f.a,&restarted,&f.binding(),&id,"receipt-failure",|_,_,_,_,_,_|panic!("a committed write cannot execute again")).unwrap();
    assert_eq!(receipt,replay);journal::check_account(&f.journal_path,&f.a.context.account).unwrap();
}

#[test]
fn indeterminate_intent_prevents_a_new_operation_in_process_and_after_restart() {
    let f=Fixture::new();let j=f.journal();let first=f.plan(1);let id=j.insert_plan(&first).unwrap();
    j.prepare(&f.binding(),&id,"uncertain",first).unwrap();
    f.c.execute("UPDATE col SET mod=mod+1,usn=usn+1",[]).unwrap();
    let next=f.plan(2);let next_id=j.insert_plan(&next).unwrap();let before=f.state();
    assert!(f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&next_id,"next",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).is_err());
    assert_eq!(f.state(),before);drop(j);let restarted=f.journal();
    assert!(journal::check_account(&f.journal_path,&f.a.context.account).is_err());
    assert!(f.backend.apply_management_using(&f.path,&f.a,&restarted,&f.binding(),&next_id,"after-restart",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).is_err());assert_eq!(f.state(),before);
}

#[test]
fn discovery_and_execution_withhold_unqualified_or_structural_actions() {
    for name in ["delete_notes","delete_decks","merge_notes","forget_cards"] {
        assert!(gated_name_for(name,false));
        assert!(!gated_name_for(name,true));
        assert_eq!(known(name),DESTRUCTIVE_RECOVERY_QUALIFIED);
    }
    for name in ["delete_note_type","delete_template","merge_note_types"] {
        assert!(gated_name_for(name,false));assert!(gated_name_for(name,true));
        let f=Fixture::new();let before=f.state();
        assert!(execute_domain(&f.backend,&f.c,&f.a.context,name,&json!({}),&Fixed).is_err());assert_eq!(f.state(),before);
    }
    let schema=object(json!({"mode":{"type":"string","enum":["scan","delete","merge","forget","remove"]}}),&["mode"]);
    let safe=safe_schema_for(&schema,false).unwrap();
    assert!(matches_schema(&safe,&json!({"mode":"scan"}),0));
    for mode in ["delete","merge","forget","remove"] {assert!(!matches_schema(&safe,&json!({"mode":mode}),0));}
    let qualified=safe_schema_for(&schema,true).unwrap();
    assert!(matches_schema(&qualified,&json!({"mode":"remove"}),0));
    let f=Fixture::new();let preview=f.plan(1).preview(&"p".repeat(43)).unwrap();assert_eq!(preview["backup_retained"],false);
    assert_eq!(descriptors().iter().filter(|d|d.0=="get_capabilities").count(),0);
}

#[test]
fn publication_generation_epoch_and_collection_stamps_all_change_expected_revision() {
    let f=Fixture::new();let before=expected_revision(&f.backend,&f.c,&f.a.context).unwrap();
    for publication in ["10:3:generated-publication","9:4:generated-publication","9:3:replacement"] {
        let mut ctx=f.a.context.clone();ctx.publication=publication.into();assert_ne!(expected_revision(&f.backend,&f.c,&ctx).unwrap(),before);
    }
    for column in ["mod","usn","scm"] {
        f.c.execute_batch("SAVEPOINT generated_stale").unwrap();f.c.execute(&format!("UPDATE col SET {column}={column}+1"),[]).unwrap();
        assert_ne!(expected_revision(&f.backend,&f.c,&f.a.context).unwrap(),before);f.c.execute_batch("ROLLBACK TO generated_stale; RELEASE generated_stale").unwrap();
    }
}

#[test]
fn typed_schema_preserves_strict_union_branches_when_revision_is_added() {
    let mut schema=object(json!({"mode":{"type":"string"},"limit":{"type":"integer"},"ids":{"type":"array"}}),&["mode"]);
    schema["oneOf"]=json!([
        object(json!({"mode":{"const":"scan"},"limit":{"type":"integer","minimum":1,"maximum":50}}),&["mode","limit"]),
        object(json!({"mode":{"const":"delete"},"ids":{"type":"array","uniqueItems":true,"maxItems":2,"items":{"type":"string"}}}),&["mode","ids"])
    ]);
    let mut schema=safe_schema_for(&schema,false).unwrap();add_revision(&mut schema);
    let revision="r".repeat(43);
    assert!(matches_schema(&schema,&json!({"mode":"scan","limit":1}),0));
    assert!(matches_schema(&schema,&json!({"mode":"scan","limit":1,"expected_revision":revision}),0));
    for value in [json!({"mode":"scan","limit":1,"expected_revision":null}),json!({"mode":"scan","limit":1,"expected_revision":1}),json!({"mode":"scan","limit":51,"expected_revision":revision}),json!({"mode":"scan","limit":1,"extra":true,"expected_revision":revision}),json!({"mode":"delete","ids":["1"],"expected_revision":revision})] {
        assert!(!matches_schema(&schema,&value,0));
    }
    for (name,_,schema) in descriptors() {
        if domains().iter().any(|d|d.0==name) {
            assert!(schema["required"].as_array().is_none_or(|r|!r.contains(&json!("expected_revision"))));
            assert_eq!(schema["properties"]["expected_revision"],revision_schema());
        }
    }
}

#[test]
fn denied_noop_has_no_receipt_or_claim_and_authorized_retry_is_terminal() {
    let f=Fixture::new();let plan=f.plan(0);let j=f.journal();let id=j.insert_plan(&plan).unwrap();let before=f.state();
    let denied=f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"denied-noop",|b,c,ctx,n,args,r| {
        let result=change_flag(b,c,ctx,n,args,r)?;f.a.deny.set(true);Ok(result)
    });
    assert_eq!(denied.err().unwrap().code,"invalid_token");
    assert!(j.replay(&f.binding(),"denied-noop").unwrap().is_none());
    assert!(j.unresolved(&f.a.context.account).unwrap().is_empty());
    assert_eq!(j.test_connection().query_row("SELECT count(*) FROM mcp_plan_claims",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(f.state(),before);f.a.deny.set(false);
    let receipt=f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"denied-noop",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).unwrap();
    assert_eq!(receipt["status"],"committed");assert_eq!(f.state(),before);
    assert!(j.unresolved(&f.a.context.account).unwrap().is_empty());
    drop(j);let restarted=f.journal();
    assert_eq!(f.backend.apply_management_using(&f.path,&f.a,&restarted,&f.binding(),&id,"denied-noop",|_,_,_,_,_,_|panic!("terminal no-op receipt must replay")).unwrap(),receipt);
}

#[test]
fn legacy_prepared_noop_is_never_certified_from_identical_images() {
    let f=Fixture::new();let plan=f.plan(0);let j=f.journal();let id=j.insert_plan(&plan).unwrap();
    let mut op=j.prepare(&f.binding(),&id,"legacy-noop",plan).unwrap();
    reconcile(&f.backend,&f.c,&j,&mut op).unwrap();assert_eq!(op.status,"indeterminate");
}

#[test]
fn structural_classification_uses_named_columns_in_permuted_layouts() {
    use images::{Atom::Integer as I,Change,Layout};
    for (table,columns,stamped,structural) in [
        ("col",vec!["scm","mod","id","opaque"],vec![I(7),I(2),I(1),I(99)],vec![I(8),I(1),I(1),I(99)]),
        ("notes",vec!["mid","id","mod","opaque"],vec![I(7),I(1),I(2),I(99)],vec![I(8),I(1),I(1),I(99)]),
    ] {
        let mut ch=Change {layout:Layout {table:table.into(),columns:columns.into_iter().map(str::to_owned).collect(),keys:vec![if table=="col" {2} else {1}]},
            key:vec![I(1)],before:Some(vec![I(7),I(1),I(1),I(99)]),after:Some(stamped)};
        assert!(!images::structural(&[ch.clone()]));
        ch.after=Some(structural);assert!(images::structural(&[ch]));
    }
}

#[test]
fn registry_only_tag_write_has_an_effective_count_and_replays() {
    let f=Fixture::new();
    f.c.execute_batch("BEGIN IMMEDIATE").unwrap();
    let created=super::super::authoring::execute(&f.backend,&f.c,&f.a.context,"create_note_type",&json!({
        "name":"Generated registry fixture","kind":"standard","css":"",
        "fields":[{"name":"Front"}],"templates":[{"name":"Generated card","front":"{{Front}}","back":"{{Front}}"}]
    }),&Fixed).unwrap();
    f.c.execute_batch("COMMIT").unwrap();
    let mid=input::id(created["readback"]["note_type_id"].as_str().unwrap()).unwrap();
    f.c.execute("UPDATE notes SET mid=?1,tags=' GeneratedTag ' WHERE id=1",[mid]).unwrap();
    let note=read::stored_note(&f.c,1).unwrap().unwrap();let nt=read::notetype(&f.c,mid).unwrap();
    let revision=f.backend.revision(&f.a.context,&read::revision_state(note.state.clone(),&nt)).unwrap();
    let args=json!({"mode":"apply","notes":[{"note_id":"1","revision":revision}],"tags":["GeneratedTag"]});
    let before=f.state();let mut staged=super::super::super::schema::open_mcp(&f.path,true).unwrap();
    let plan=prepare(&f.backend,&mut staged,f.binding(),"manage_tags".into(),args,None,&Fixed).unwrap();
    assert_eq!(plan.result["changed"],1);assert_eq!(plan.result["counts"]["notes_changed"],0);
    assert_eq!(plan.result["counts"]["tags_registered"],1);assert_eq!(f.state(),before);
    let j=f.journal();let id=j.insert_plan(&plan).unwrap();
    let receipt=f.backend.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"register-only").unwrap();
    assert_eq!(receipt["status"],"committed");assert_eq!(receipt["effects"],plan.result);
    assert_eq!(f.c.query_row("SELECT count(*) FROM tags WHERE tag='GeneratedTag'",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    let after=read::stored_note(&f.c,1).unwrap().unwrap();
    assert_eq!(read::revision_state(after.state,&nt),read::revision_state(note.state,&nt));
    assert_eq!(f.backend.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"register-only").unwrap(),receipt);
}

#[test]
fn sqlite_work_budget_interrupts_unbounded_work_and_is_removed_on_drop() {
    let mut c=Connection::open_in_memory().unwrap();
    {
        let work=WorkBudget::install(&mut c).unwrap();
        let error=work.0.query_row("WITH RECURSIVE generated(n) AS (VALUES(0) UNION ALL SELECT n+1 FROM generated WHERE n<5000000) SELECT sum(n) FROM generated",[],|r|r.get::<_,i64>(0)).unwrap_err();
        assert_eq!(error.sqlite_error_code(),Some(rusqlite::ErrorCode::OperationInterrupted));
    }
    assert_eq!(c.query_row("SELECT 42",[],|r|r.get::<_,i64>(0)).unwrap(),42);
}

#[test]
fn manual_scheduling_tools_are_discoverable_and_strictly_validated() {
    for (name,args) in [
        ("reposition_cards",json!({"card_ids":["1"],"start":1})),
        ("set_due_date",json!({"card_ids":["1"],"days":"2-4!"})),
    ] {
        assert!(domains().iter().any(|d|d.0==name));
        validate("preview_changes",&json!({"action":name,"arguments":args})).unwrap();
        validate(name,&args).unwrap();
        let mut direct=args.clone();direct["expected_revision"]=json!("r".repeat(43));validate(name,&direct).unwrap();
        direct["card_ids"]=json!([1]);assert_eq!(validate(name,&direct).unwrap_err().code,"invalid_input");
    }
}

#[test]
fn optional_preview_revision_keeps_strict_domain_admission() {
    let schema=descriptors().into_iter().find(|d|d.0=="preview_changes").unwrap().2;
    assert_eq!(schema["type"],"object");assert!(schema.get("oneOf").is_none());
    let args=json!({"card_ids":["1"],"flag":3});
    for revision in [None,Some(json!("r".repeat(43)))] {
        let mut direct=args.clone();let mut wrapper=json!({"action":"set_card_flags","arguments":args});
        if let Some(revision)=revision {direct["expected_revision"]=revision.clone();wrapper["expected_revision"]=revision;}
        validate("set_card_flags",&direct).unwrap();validate("preview_changes",&wrapper).unwrap();
        for bad in [json!({"card_ids":["1","1"],"flag":3}),json!({"card_ids":[1],"flag":3}),
            json!({"card_ids":["1"],"flag":3.0}),json!({"card_ids":["1"],"flag":8}),
            json!({"card_ids":["1"],"flag":null}),json!({"card_ids":["1"],"flag":3,"extra":true}),
            json!({"card_ids":["1"],"flag":3,"expected_revision":"r".repeat(43)})] {
            wrapper["arguments"]=bad;
            assert_eq!(validate("preview_changes",&wrapper).unwrap_err().code,"invalid_input");
        }
    }
    for revision in [json!(null),json!(1),json!("short"),json!("!".repeat(43))] {
        let mut direct=args.clone();direct["expected_revision"]=revision.clone();
        assert_eq!(validate("set_card_flags",&direct).unwrap_err().code,"invalid_input");
        assert_eq!(validate("preview_changes",&json!({"action":"set_card_flags","arguments":args,"expected_revision":revision})).unwrap_err().code,"invalid_input");
    }
    assert!(validate("set_card_flags",&json!({"card_ids":["1"],"flag":3,"plan_id":"p".repeat(43)})).is_err());
    assert!(validate("apply_changes",&json!({"plan_id":"p".repeat(43),"request_id":"r","expected_revision":"r".repeat(43)})).is_err());
}

#[test]
fn journal_lookup_contention_never_promises_a_safe_retry() {
    let f=Fixture::new();let plan=f.plan(4);let j=f.journal();let id=j.insert_plan(&plan).unwrap();
    let receipt=f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"lost-lookup",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).unwrap();
    let before=f.state();
    // DELETE journal mode with an exclusive lock makes SELECT itself busy.
    j.test_connection().execute_batch("PRAGMA journal_mode=DELETE").unwrap();
    let lock=Connection::open(&f.journal_path).unwrap();
    lock.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let error=f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"lost-lookup",|_,_,_,_,_,_|panic!("replay must precede effects")).unwrap_err();
    assert_eq!(error.code,"storage_unavailable");assert_eq!(f.state(),before);
    lock.execute_batch("ROLLBACK").unwrap();
    assert_eq!(f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"lost-lookup",|_,_,_,_,_,_|panic!("replay must not execute")).unwrap(),receipt);
}

#[test]
fn intent_and_noop_receipt_contention_never_trigger_blind_retries() {
    for flag in [0,4] {
        let f=Fixture::new();let plan=f.plan(flag);let j=f.journal();let id=j.insert_plan(&plan).unwrap();
        let before=f.state();let calls=Cell::new(0);let lock=Connection::open(&f.journal_path).unwrap();
        // Take the journal writer only after the backend's replay lookup.
        let error=f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"journal-busy",|b,c,ctx,n,args,r| {
            calls.set(calls.get()+1);lock.execute_batch("BEGIN IMMEDIATE").unwrap();change_flag(b,c,ctx,n,args,r)
        }).unwrap_err();
        assert_eq!(error.code,"storage_unavailable");assert_eq!(calls.get(),1);assert_eq!(f.state(),before);
        lock.execute_batch("ROLLBACK").unwrap();
        assert!(j.replay(&f.binding(),"journal-busy").unwrap().is_none());
        assert!(j.plan(&f.binding(),&id).is_ok());
        let receipt=f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"journal-busy",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).unwrap();
        assert_eq!(receipt["status"],"committed");
    }
}

#[test]
fn invalid_effects_roll_back_without_creating_or_consuming_an_intent() {
    let f=Fixture::new();let plan=f.plan(4);let j=f.journal();let id=j.insert_plan(&plan).unwrap();let before=f.state();
    let result=f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"invalid-effects",|b,c,ctx,n,args,r| {
        let mut result=change_flag(b,c,ctx,n,args,r)?;result["changed"]=json!(2);Ok(result)
    });
    assert_eq!(result.unwrap_err().code,"conflict");assert_eq!(f.state(),before);
    assert!(j.replay(&f.binding(),"invalid-effects").unwrap().is_none());
    assert!(j.unresolved(&f.a.context.account).unwrap().is_empty());
    assert_eq!(j.test_connection().query_row("SELECT count(*) FROM mcp_plan_claims",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"invalid-effects",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).unwrap()["status"],"committed");
}

#[test]
fn commit_refusal_rolls_back_and_publishes_definite_outcome_before_restart() {
    let f=Fixture::new();let plan=f.plan(5);let j=f.journal();let id=j.insert_plan(&plan).unwrap();let before=f.state();
    use std::sync::{Arc,atomic::{AtomicUsize,Ordering}};
    let commits=Arc::new(AtomicUsize::new(0));let rollbacks=Arc::new(AtomicUsize::new(0));
    let (commit_hook,rollback_hook)=(commits.clone(),rollbacks.clone());
    let result=f.backend.apply_management_with_setup(&f.path,&f.a,&j,&f.binding(),&id,"commit-refused",move |c| {
        // Install on the mutable owner before BEGIN. Deny only COMMIT, so the
        // real executor, intent preparation and explicit ROLLBACK all run.
        c.authorizer(Some(move |ctx:rusqlite::hooks::AuthContext<'_>| {
            match ctx.action {
                rusqlite::hooks::AuthAction::Transaction {operation}
                    if !matches!(operation,rusqlite::hooks::TransactionOperation::Begin|rusqlite::hooks::TransactionOperation::Rollback)=>{
                    commit_hook.fetch_add(1,Ordering::Relaxed);rusqlite::hooks::Authorization::Deny
                },
                rusqlite::hooks::AuthAction::Transaction {operation:rusqlite::hooks::TransactionOperation::Rollback}=>{
                    rollback_hook.fetch_add(1,Ordering::Relaxed);rusqlite::hooks::Authorization::Allow
                },
                _=>rusqlite::hooks::Authorization::Allow,
            }
        })).map_err(sql_error)?;
        Ok(())
    },|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r));
    assert_eq!(result.unwrap_err().code,"unsupported_collection");assert_eq!(f.state(),before);
    assert_eq!(commits.load(Ordering::Relaxed),1);assert_eq!(rollbacks.load(Ordering::Relaxed),1);
    assert_eq!(j.replay(&f.binding(),"commit-refused").unwrap().unwrap().status,"not_committed");
    journal::check_account(&f.journal_path,&f.a.context.account).unwrap();drop(j);
    let restarted=f.journal();
    let receipt=f.backend.apply_management_using(&f.path,&f.a,&restarted,&f.binding(),&id,"commit-refused",|_,_,_,_,_,_|panic!("definite rollback must replay")).unwrap();
    assert_eq!(receipt["status"],"not_committed");assert_eq!(f.state(),before);
}

#[test]
fn reboot_and_password_rotation_reconcile_original_revision_without_grant_disclosure() {
    for committed in [false,true] {
        let f=Fixture::new();let plan=f.plan(5);let j=f.journal();let id=j.insert_plan(&plan).unwrap();
        let op=j.prepare(&f.binding(),&id,"rotated",plan.clone()).unwrap();
        if committed {
            f.backend.transaction(&f.path,&f.a,true,|c| {
                let replay=Replay::new(&plan.tape);change_flag(&f.backend,c,&f.a.context,"",&plan.arguments,&replay)?;replay.complete()
            }).unwrap();
        }
        drop(j);let restarted=f.journal();let backend=Backend::new([83;32]);
        let mut current=f.binding();current.context.publication="10:3:generated-publication".into();current.grant="new-generation-grant".into();
        assert_ne!(expected_revision(&backend,&f.c,&current.context).unwrap(),if committed {plan.post_revision.clone()} else {plan.expected_revision.clone()});
        reconcile_account(&backend,&f.c,&restarted,&current.context).unwrap();
        journal::check_account(&f.journal_path,&current.context.account).unwrap();
        assert!(restarted.replay(&current,"rotated").unwrap().is_none());
        assert_eq!(restarted.operation(&current,&op.operation_id).err().unwrap().code,"not_found");
        assert!(restarted.list(&current,0,50).unwrap().is_empty());
        assert!(restarted.plan(&current,&id).is_err());
        assert_eq!(restarted.operation(&f.binding(),&op.operation_id).unwrap().status,if committed {"committed"} else {"not_committed"});
    }
}

#[test]
fn obsolete_epoch_retires_ambiguous_intent_but_other_publications_and_accounts_stay_fenced() {
    let f=Fixture::new();let plan=f.plan(5);let j=f.journal();let id=j.insert_plan(&plan).unwrap();
    let mut op=j.prepare(&f.binding(),&id,"old-epoch",plan).unwrap();
    f.c.execute("UPDATE col SET mod=mod+1",[]).unwrap();reconcile(&f.backend,&f.c,&j,&mut op).unwrap();
    assert_eq!(op.status,"indeterminate");drop(j);let restarted=f.journal();
    for (account,publication) in [("other-account","10:4:replacement"),("generated-account","10:3:replacement"),("generated-account","10:2:replacement")] {
        let ctx=Context {account:account.into(),publication:publication.into()};
        retire_superseded(&restarted,&f.journal_path,&ctx).unwrap();
        if account=="generated-account" {assert!(reconcile_account(&f.backend,&f.c,&restarted,&ctx).is_err());}
        assert!(journal::check_account(&f.journal_path,&f.a.context.account).is_err());
    }
    let before=f.state();let current=Context {account:f.a.context.account.clone(),publication:"10:4:replacement".into()};
    retire_superseded(&restarted,&f.journal_path,&current).unwrap();
    journal::check_account(&f.journal_path,&current.account).unwrap();
    assert_eq!(f.state(),before);assert!(restarted.replay(&f.binding(),"old-epoch").unwrap().is_none());
    assert!(restarted.plan(&f.binding(),&id).is_err());drop(restarted);
    let reboot=f.journal();assert!(reboot.unresolved(&current.account).unwrap().is_empty());
    assert_eq!(reboot.test_connection().query_row("SELECT count(*) FROM mcp_plan_claims",[],|r|r.get::<_,i64>(0)).unwrap(),0);
}

#[test]
fn retirement_erases_obsolete_journal_payload_without_touching_live_receipts() {
    let f=Fixture::new();let j=f.journal();
    // DELETE mode exposes the committed database bytes without old WAL frames.
    j.test_connection().execute_batch("PRAGMA journal_mode=DELETE; PRAGMA secure_delete=ON").unwrap();
    let marker="generated-private-retired-payload-".repeat(128);
    let mut obsolete=f.plan(4);obsolete.arguments["private_fixture"]=json!(marker);
    let id=j.insert_plan(&obsolete).unwrap();
    j.prepare(&f.binding(),&id,"retired-private-fixture",obsolete).unwrap();
    // Keep an unrelated receipt live, exercising selective retirement as well
    // as erasure of payloads that spill onto SQLite overflow pages.
    let mut live=f.plan(5);live.binding.context.publication="10:4:replacement".into();
    let live_binding=live.binding.clone();let live_id=j.insert_plan(&live).unwrap();
    let live_op=j.prepare(&live_binding,&live_id,"live-fixture",live).unwrap();
    j.test_connection().execute_batch("PRAGMA secure_delete=OFF").unwrap();
    let contains_marker=||std::fs::read(&f.journal_path).unwrap().windows(64).any(|w|w==&marker.as_bytes()[..64]);
    assert!(contains_marker());let before=f.state();
    retire_superseded(&j,&f.journal_path,&live_binding.context).unwrap();
    assert!(!contains_marker());assert_eq!(f.state(),before);
    assert!(j.replay(&f.binding(),"retired-private-fixture").unwrap().is_none());
    assert_eq!(j.operation(&live_binding,&live_op.operation_id).unwrap().status,"prepared");
    assert_eq!(j.unresolved(&live_binding.context.account).unwrap().len(),1);
}

#[test]
fn destructive_plans_without_real_recovery_never_apply_or_claim_a_request() {
    for action in ["delete_notes","merge_notes","delete_decks","forget_cards","manage_empty_cards","manage_tags","generated-row-removal"] {
        let f=Fixture::new();let mut plan=f.plan(3);
        // Forget and tag removal need recovery even without deleting a row.
        // Any actual row removal needs recovery regardless of action name.
        plan.action=action.into();
        if action=="manage_tags" {plan.arguments["mode"]=json!("remove");}
        if action=="generated-row-removal" {
            plan.changes.iter_mut().find(|c|c.layout.table=="cards").unwrap().after=None;
        }
        assert!(plan.destructive());
        assert_eq!(plan.preview(&"p".repeat(43)).unwrap()["apply_allowed"],false);
        let j=f.journal();let id=j.insert_plan(&plan).unwrap();let before=f.state();
        assert!(f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"missing-point",|_,_,_,_,_,_|panic!("missing recovery must refuse before effects")).is_err());
        assert!(j.replay(&f.binding(),"missing-point").unwrap().is_none());
        plan.safety=Some(journal::SafetyPoint {point_id:"p".repeat(43),expires:crate::accounts::now()+600});
        let id=j.insert_plan(&plan).unwrap();
        assert!(f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"invented-point",|_,_,_,_,_,_|panic!("unverified recovery must refuse before effects")).is_err());
        assert!(j.replay(&f.binding(),"invented-point").unwrap().is_none());assert_eq!(f.state(),before);
    }
}

#[test]
fn schema_mode_filtering_preserves_action_text_in_user_data() {
    let schema=object(json!({
        "mode":{"enum":["scan","remove"]},
        "replacement":{"const":"delete"},
        "fields":{"type":"object","propertyNames":{"enum":["action","mode","delete"]},
            "additionalProperties":{"type":"string","enum":["delete","merge","forget","remove"]}},
        "values":{"type":"array","items":{"type":"string","enum":["delete","merge","forget","remove"]}}
    }),&["mode","replacement","fields","values"]);
    for qualified in [false,true] {
        let safe=safe_schema_for(&schema,qualified).unwrap();
        let args=json!({"mode":"scan","replacement":"delete",
            "fields":{"action":"delete","mode":"remove","delete":"merge"},
            "values":["delete","merge","forget","remove"]});
        assert!(matches_schema(&safe,&args,0));
        assert!(!unsafe_mode(&args));
        let mut removal=args;removal["mode"]=json!("remove");
        assert_eq!(matches_schema(&safe,&removal,0),qualified);
    }
    let nested=json!({"action":"create_notes","arguments":{"notes":[{
        "fields":{"action":"delete","mode":"remove","operation":"merge","kind":"forget","op":"delete"}
    }]}});
    assert!(!unsafe_mode(&nested));
}

#[test]
fn authority_expiry_after_intent_rolls_back_and_replays_definite_failure() {
    let f=Fixture::new();let plan=f.plan(4);let before=f.state();let j=f.journal();let id=j.insert_plan(&plan).unwrap();
    // First recheck authorizes the intent; the check immediately before COMMIT
    // models token expiry while journal.prepare makes that intent durable.
    f.a.deny_at.set(2);
    let error=f.backend.apply_management_using(&f.path,&f.a,&j,&f.binding(),&id,"expires-at-commit",|b,c,ctx,n,args,r|change_flag(b,c,ctx,n,args,r)).unwrap_err();
    assert_eq!(error.code,"invalid_token");assert_eq!(f.a.checks.get(),2);assert_eq!(f.state(),before);
    assert_eq!(j.replay(&f.binding(),"expires-at-commit").unwrap().unwrap().status,"not_committed");
    journal::check_account(&f.journal_path,&f.a.context.account).unwrap();drop(j);
    f.a.deny_at.set(0);let restarted=f.journal();
    let receipt=f.backend.apply_management_using(&f.path,&f.a,&restarted,&f.binding(),&id,"expires-at-commit",|_,_,_,_,_,_|panic!("rolled back expiry must replay")).unwrap();
    assert_eq!(receipt["status"],"not_committed");assert_eq!(f.state(),before);
}

fn generated_undo_preview(f:&Fixture,before:&images::Image)->Result<journal::Plan> {
    let changes=images::diff(before,&images::capture(&f.c)?)?;
    prepare_using(&f.backend,&f.c,f.binding(),"undo_operation".into(),json!({}),Some(changes),&Fixed,
        |_,_,_,_,_,_|panic!("undo must use the checked row images"))
}

#[test]
fn undo_preview_exposes_values_and_matches_committed_note_and_card_readback() {
    let f=Fixture::new();
    f.c.execute_batch("ALTER TABLE notes ADD COLUMN future BLOB DEFAULT X'FE00'; UPDATE cards SET id=9007199254740993,flags=131,did=9007199254740995,odid=1;").unwrap();
    let old_fields="<b>generated</b>\u{1f}\u{1f}café\n🦀";
    f.c.execute("UPDATE notes SET flds=?1,tags=' Alpha Alpha Parent::Child ' WHERE id=1",[old_fields]).unwrap();
    let before=images::capture(&f.c).unwrap();
    f.c.execute("UPDATE notes SET flds=?1,tags=' Beta ' WHERE id=1",["changed\u{1f}middle\u{1f}end"]).unwrap();
    f.c.execute_batch("UPDATE cards SET flags=133,did=2,odid=0; UPDATE col SET mod=mod+1,usn=usn+1;").unwrap();
    let current=f.state();let plan=generated_undo_preview(&f,&before).unwrap();assert_eq!(f.state(),current);
    let preview=plan.preview(&"p".repeat(43)).unwrap();let effects=&preview["effects"];
    let entries=effects["readback"].as_array().unwrap();
    let note=entries.iter().find(|r|r["kind"]=="notes").unwrap();
    assert_eq!(note["id"],"1");
    assert_eq!(note["current"],json!({"fields":["changed","middle","end"],"tags":["Beta"]}));
    assert_eq!(note["restored"],json!({"fields":["<b>generated</b>","","café\n🦀"],"tags":["Alpha","Alpha","Parent::Child"]}));
    let card=entries.iter().find(|r|r["kind"]=="cards").unwrap();
    assert_eq!(card["id"],"9007199254740993");
    assert_eq!(card["current"],json!({"flags":133,"deck_id":"2","original_deck_id":null}));
    assert_eq!(card["restored"],json!({"flags":131,"deck_id":"9007199254740995","original_deck_id":"1"}));
    assert!(entries.iter().all(|r|r.get("future").is_none() && r["restored"].get("future").is_none()));
    assert_eq!(effects["changed"],2);assert_eq!(effects["unchanged"],0);assert_eq!(effects["counts"],json!({"rows":2}));assert_eq!(effects["losses"],json!([]));
    assert_eq!(effects["affected"],json!([{"kind":"notes","id":"1"},{"kind":"cards","id":"9007199254740993"}]));
    let j=f.journal();let id=j.insert_plan(&plan).unwrap();
    let receipt=f.backend.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"generated-undo-values").unwrap();
    assert_eq!(receipt["status"],"committed");assert_eq!(&receipt["effects"],effects);
    let (fields,tags,opaque):(String,String,Vec<u8>)=f.c.query_row("SELECT flds,tags,future FROM notes WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(fields,old_fields);assert_eq!(note["restored"]["fields"],json!(fields.split('\u{1f}').collect::<Vec<_>>()));
    assert_eq!(note["restored"]["tags"],json!(tags.split(' ').filter(|s|!s.is_empty()).collect::<Vec<_>>()));assert_eq!(opaque,[254,0]);
    let (flags,did,odid,opaque):(i64,i64,i64,Vec<u8>)=f.c.query_row("SELECT flags,did,odid,future FROM cards WHERE id=9007199254740993",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap();
    assert_eq!(card["restored"],json!({"flags":flags,"deck_id":did.to_string(),"original_deck_id":odid.to_string()}));assert_eq!(opaque,[0,255,1]);
}

#[test]
fn undo_preview_projects_only_changed_values_and_keeps_unknown_storage_classes() {
    let f=Fixture::new();
    // Unchanged domain values and future columns need not be decodable for a
    // flag-only compensation. They still participate in the exact row guard.
    f.c.execute_batch("UPDATE cards SET data=X'FF',future=3.25;").unwrap();
    let before=images::capture(&f.c).unwrap();f.c.execute("UPDATE cards SET flags=4",[]).unwrap();
    let plan=generated_undo_preview(&f,&before).unwrap();
    assert_eq!(plan.result["readback"],json!([{"kind":"cards","id":"1","current":{"flags":4},"restored":{"flags":0}}]));
    let j=f.journal();let id=j.insert_plan(&plan).unwrap();f.backend.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"opaque-undo").unwrap();
    let actual=images::capture(&f.c).unwrap();
    let card=actual.tables.iter().find(|t|t.layout.table=="cards").unwrap();
    let row=card.rows.values().next().unwrap();
    assert_eq!(row[card.layout.columns.iter().position(|c|c=="future").unwrap()],images::Atom::Real(3.25f64.to_bits()));
    assert_eq!(row[card.layout.columns.iter().position(|c|c=="data").unwrap()],images::Atom::Blob(vec![255]));
    let after=images::capture(&f.c).unwrap();f.c.execute("UPDATE cards SET future=X'FF'",[]).unwrap();
    let changes=images::diff(&after,&images::capture(&f.c).unwrap()).unwrap();assert!(!images::undoable(&changes));
}

#[test]
fn undo_preview_rejects_unrepresentable_and_oversize_values_without_writes() {
    for (table,column,bad,good,code) in [
        ("notes","flds",json!("x".repeat(MAX_RECORD_BYTES+1)),json!("ok"),"result_too_large"),
        ("notes","flds",json!(vec!["";MAX_FIELDS+1].join("\u{1f}")),json!("ok"),"result_too_large"),
        ("notes","tags",json!(vec!["tag";MAX_TAGS+1].join(" ")),json!(""),"result_too_large"),
        ("cards","flags",json!(256),json!(4),"unsupported_collection"),
        ("cards","did",json!(0),json!(1),"unsupported_collection"),
        ("cards","odid",json!(-1),json!(0),"unsupported_collection"),
    ] {
        let f=Fixture::new();let sql=format!("UPDATE {table} SET {column}=?1");
        let value=|v:&Value|if let Some(n)=v.as_i64() {rusqlite::types::Value::Integer(n)} else {rusqlite::types::Value::Text(v.as_str().unwrap().into())};
        f.c.execute(&sql,[value(&bad)]).unwrap();let before=images::capture(&f.c).unwrap();f.c.execute(&sql,[value(&good)]).unwrap();
        let current=f.state();assert_eq!(generated_undo_preview(&f,&before).err().unwrap().code,code);assert_eq!(f.state(),current);
    }
    for sql in ["UPDATE notes SET flds=CAST(X'FF' AS TEXT)","UPDATE notes SET tags=X'FF'"] {
        let f=Fixture::new();f.c.execute(sql,[]).unwrap();let before=images::capture(&f.c).unwrap();
        f.c.execute("UPDATE notes SET flds='ok',tags=''",[]).unwrap();let current=f.state();
        assert_eq!(generated_undo_preview(&f,&before).err().unwrap().code,"unsupported_collection");assert_eq!(f.state(),current);
    }
}

#[test]
fn undo_preview_bounds_escaped_output_and_checks_live_post_state_first() {
    let f=Fixture::new();let text="\n".repeat(120_000);
    f.c.execute("UPDATE notes SET flds=?1,tags=?1",[&text]).unwrap();let before=images::capture(&f.c).unwrap();
    f.c.execute("UPDATE notes SET flds=?1,tags=?1",[format!("{text}x")]).unwrap();
    let current=f.state();assert_eq!(generated_undo_preview(&f,&before).err().unwrap().code,"result_too_large");assert_eq!(f.state(),current);
    let changes=images::diff(&before,&images::capture(&f.c).unwrap()).unwrap();
    f.c.execute("UPDATE notes SET flds='intervening value'",[]).unwrap();let current=f.state();
    assert_eq!(images::compensate(&f.c,&changes,1700000000000).err().unwrap().code,"conflict");assert_eq!(f.state(),current);
}

#[test]
fn fixed_catalog_patterns_are_reused_for_direct_and_wrapped_admission() {
    let patterns=&REGISTRY.patterns;
    let count=patterns.len();
    assert!(count>0);
    for (_,_,schema) in descriptors() {
        let mut expected=Patterns::new();collect_patterns(&schema,&mut expected);
        assert!(expected.keys().all(|pattern|patterns.get(pattern).is_some_and(Option::is_some)));
    }
    let args=json!({"card_ids":["9007199254740993","9223372036854775807"],"days":"2-4!"});
    for _ in 0..8 {
        validate("set_due_date",&args).unwrap();
        validate("preview_changes",&json!({"action":"set_due_date","arguments":args})).unwrap();
        for days in ["2--4!","-2","2-4!!","2x"] {
            let mut bad=args.clone();bad["days"]=json!(days);
            assert_eq!(validate("set_due_date",&bad).unwrap_err().code,"invalid_input");
            assert_eq!(validate("preview_changes",&json!({"action":"set_due_date","arguments":bad})).unwrap_err().code,"invalid_input");
        }
    }
    assert!(std::ptr::eq(patterns,&REGISTRY.patterns));assert_eq!(patterns.len(),count);
}

#[test]
fn generated_schema_patterns_cover_nested_positions_without_a_global_cache() {
    let schema=object(json!({
        "values":{"type":"array","items":{"type":"string","pattern":"^generated-[0-9]+$"}},
        "fields":{"type":"object","propertyNames":{"pattern":"^field_[a-z]+$"},
            "additionalProperties":{"oneOf":[{"pattern":"^first$"},{"pattern":"^second$"}]}}
    }),&["values","fields"]);
    let args=json!({"values":["generated-1","generated-99"],"fields":{"field_a":"first","field_b":"second"}});
    let count=REGISTRY.patterns.len();
    assert!(matches_schema(&schema,&args,0));
    // Unknown patterns fail closed in production; only the test wrapper
    // compiles a supplied schema, and it retains nothing in REGISTRY.
    assert!(!matches_schema_with_patterns(&schema,&args,0,&REGISTRY.patterns));
    for bad in [json!({"values":["generated-x"],"fields":{"field_a":"first"}}),
        json!({"values":[],"fields":{"wrong":"first"}}),
        json!({"values":[],"fields":{"field_a":"third"}})] {
        assert!(!matches_schema(&schema,&bad,0));
    }
    assert!(!matches_schema(&json!({"type":"string","pattern":"["}),&json!("generated"),0));
    assert_eq!(REGISTRY.patterns.len(),count);
}

#[test]
fn generated_long_string_arrays_keep_exact_duplicate_and_type_rules() {
    let schema=json!({"type":"array","uniqueItems":true,"maxItems":2048,"items":{"type":"string"}});
    let prefix="generated-common-prefix-".repeat(3);
    let mut values=(0..2048).map(|i|json!(format!("{prefix}{i}"))).collect::<Vec<_>>();
    assert!(matches_schema(&schema,&json!(values),0));
    values[2047]=values[0].clone();
    assert!(!matches_schema(&schema,&json!(values),0));
    values[2047]=json!(2047);
    assert!(!matches_schema(&schema,&json!(values),0));
    let untyped=json!({"type":"array","uniqueItems":true});
    for values in [json!([{"a":1},{"a":1}]),json!([["x"],["x"]]),json!([1,1]),json!([true,true]),json!(["x",1,"x"])] {
        assert!(!matches_schema(&untyped,&values,0));
    }
    assert!(matches_schema(&untyped,&json!(["1",1,true,{"a":1},[1]]),0));
    assert!(matches_schema(&json!({"type":"array","items":{"type":"string"}}),&json!(["same","same"]),0));
    assert!(!matches_schema(&untyped,&json!([null]),0));
}

#[test]
fn registry_rejects_collisions_with_every_non_domain_management_tool() {
    let wrappers=build_descriptors(&[]);
    for (name,_,_) in &wrappers {
        assert!(std::panic::catch_unwind(|| {
            let mut names=BTreeSet::new();reserve_names(&mut names,&wrappers);
            reserve_names(&mut names,&[(*name,"Generated collision",object(json!({}),&[]))]);
        }).is_err(),"{name}");
    }
    let mut names=BTreeSet::from(["download_notes","list_decks_and_note_types","create_note","edit_note","download_collection","prepare_media_upload","store_media"]);
    reserve_names(&mut names,&Backend::read_descriptors());
    reserve_names(&mut names,&descriptors());
    let entries=vec![("generated_duplicate","Generated",object(json!({}),&[]));2];
    assert!(std::panic::catch_unwind(||reserve_names(&mut BTreeSet::new(),&entries)).is_err());
}

#[test]
fn final_expiry_decision_precedes_promotion_and_is_not_repeated_after_it() {
    struct Promotion<'a> {a:&'a AuthorityFixture,clock:Cell<i64>,calls:Cell<usize>}
    impl Authority for Promotion<'_> {
        type Guard=();fn context(&self)->&Context {self.a.context()}
        fn admit(&self,write:bool)->Result<()> {self.a.admit(write)}
        fn recheck(&self,g:&())->Result<()> {self.a.recheck(g)}
        fn retain_safety(&self,_:&str)->Result<i64> {
            self.calls.set(self.calls.get()+1);
            let expiry=self.clock.get()+super::super::safety::RETENTION_SECONDS;
            self.clock.set(1000); // Retention crosses the preview deadline.
            Ok(expiry)
        }
    }
    let f=Fixture::new();
    for destructive in [false,true] {
        let mut plan=f.plan(3);plan.expires=100;
        if destructive {
            plan.action="forget_cards".into();
            plan.safety=Some(journal::SafetyPoint {point_id:"generated-point".into(),expires:200});
        }
        let a=Promotion {a:&f.a,clock:Cell::new(100),calls:Cell::new(0)};
        assert_eq!(promote_safety(&mut plan,&a,||a.clock.get()).unwrap_err().code,"conflict");
        assert_eq!(a.calls.get(),0);
        plan.expires=101;
        promote_safety(&mut plan,&a,||a.clock.get()).unwrap();
        assert_eq!(a.calls.get(),usize::from(destructive));
        if destructive {assert!(a.clock.get()>plan.expires);assert_eq!(plan.safety.unwrap().expires,100+super::super::safety::RETENTION_SECONDS);}
    }
}
