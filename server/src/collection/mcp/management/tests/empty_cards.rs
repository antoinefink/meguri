// SPDX-License-Identifier: MIT
//! Generated empty-card plans through the real native domain and journal.
use super::*;
use meguri_model::proto::{ProtoBlob,notetype::{NotetypeConfig,FieldConfig,TemplateConfig}};

fn fixture() -> Fixture {
    let f=Fixture::new();
    f.c.execute("INSERT INTO notetypes VALUES(10,'Generated empty cards',0,0,?1)",[ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned()]).unwrap();
    for (ord,name) in [(0,"Front"),(1,"Back")] {
        f.c.execute("INSERT INTO fields VALUES(10,?1,?2,?3)",params![ord,name,ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();
        let mut template=TemplateConfig::default(); template.q_format=format!("{{{{{name}}}}}");
        f.c.execute("INSERT INTO templates VALUES(10,?1,?2,0,0,?3)",params![ord,name,ProtoBlob::new(template).to_bytes().into_owned()]).unwrap();
    }
    f.c.execute("UPDATE notes SET flds=?1 WHERE id=1",["generated\u{1f}"]).unwrap();
    f.c.execute_batch("INSERT INTO cards SELECT 2,nid,did,1,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data,future FROM cards WHERE id=1; INSERT INTO revlog VALUES(5000,2,0,3,1,1,2500,100,1);").unwrap();
    f
}
fn plan(f:&Fixture,keep:bool) -> journal::Plan {
    prepare_using(&f.backend,&f.c,f.binding(),"manage_empty_cards".into(),json!({"note_ids":["1"],"keep_notes":keep}),None,&Fixed,
        |b,c,ctx,n,args,r|execute_domain(b,c,ctx,n,args,r)).unwrap()
}
struct Safety<'a> { f:&'a Fixture,verified:Cell<usize>,promoted:Cell<usize>,deny_verify:bool,deny_promote:bool }
impl<'a> Safety<'a> {
    fn new(f:&'a Fixture) -> Self {Self {f,verified:Cell::new(0),promoted:Cell::new(0),deny_verify:false,deny_promote:false}}
}
impl Authority for Safety<'_> {
    type Guard=();
    fn context(&self)->&Context {self.f.a.context()}
    fn admit(&self,write:bool)->Result<()> {self.f.a.admit(write)}
    fn recheck(&self,g:&())->Result<()> {self.f.a.recheck(g)}
    fn verify_safety(&self,point:&str)->Result<()> {
        assert_eq!(point,"generated-empty-cards-point"); self.verified.set(self.verified.get()+1);
        if self.deny_verify {Err(conflict())} else {Ok(())}
    }
    fn retain_safety(&self,point:&str)->Result<i64> {
        assert_eq!(point,"generated-empty-cards-point"); self.promoted.set(self.promoted.get()+1);
        if self.deny_promote {Err(conflict())} else {Ok(crate::accounts::now()+super::super::super::safety::RETENTION_SECONDS)}
    }
}
fn with_safety(mut p:journal::Plan) -> journal::Plan {
    p.safety=Some(journal::SafetyPoint {point_id:"generated-empty-cards-point".into(),expires:crate::accounts::now()+600}); p
}

#[test]
fn frozen_empty_card_preview_reports_exact_siblings_and_requires_recovery() {
    let f=fixture(); let before=f.state(); let p=plan(&f,true);
    assert_eq!(f.state(),before); assert!(p.destructive());
    let preview=p.preview(&"p".repeat(43)).unwrap();
    assert_eq!(preview["status"],"preview"); assert_eq!(preview["backup_required"],true); assert_eq!(preview["apply_allowed"],false);
    assert_eq!(preview["full_sync_required"],false);
    assert_eq!(preview["effects"]["empty_card_ids"],json!(["2"]));
    assert_eq!(preview["effects"]["kept_card_ids"],json!(["1"]));
    assert_eq!(preview["effects"]["deleted_card_ids"],json!(["2"]));
    assert_eq!(preview["effects"]["deleted_note_ids"],json!([]));
    assert_eq!(preview["effects"]["rows"][0]["card_ids"],json!(["1","2"]));
    assert_eq!(preview["effects"]["readback"][0]["card_ids"],json!(["1"]));
    let j=f.journal(); let id=j.insert_plan(&p).unwrap();
    assert!(f.backend.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"empty-no-recovery").is_err());
    assert_eq!(f.state(),before); assert!(j.replay(&f.binding(),"empty-no-recovery").unwrap().is_none());
}

#[test]
fn empty_card_apply_promotes_recovery_retains_history_and_replays_after_restart() {
    let f=fixture(); let p=with_safety(plan(&f,true)); let expected=p.result.clone();
    let j=f.journal(); let id=j.insert_plan(&p).unwrap(); let a=Safety::new(&f);
    let receipt=f.backend.apply_management(&f.path,&a,&j,&f.binding(),&id,"empty-commit").unwrap();
    assert_eq!(receipt["status"],"committed"); assert_eq!(receipt["effects"],expected);
    assert_eq!(a.verified.get(),1); assert_eq!(a.promoted.get(),1);
    assert_eq!(f.c.query_row("SELECT count(*) FROM cards",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    assert_eq!(f.c.query_row("SELECT count(*) FROM revlog WHERE cid=2",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    assert_eq!(f.c.query_row("SELECT oid FROM graves WHERE type=0",[],|r|r.get::<_,i64>(0)).unwrap(),2);
    let state=f.state(); drop(j); let restarted=f.journal();
    let replay=f.backend.apply_management(&f.path,&a,&restarted,&f.binding(),&id,"empty-commit").unwrap();
    assert_eq!(replay["operation_id"],receipt["operation_id"]); assert_eq!(replay["effects"],receipt["effects"]);
    assert_eq!(f.state(),state); assert_eq!(a.verified.get(),1); assert_eq!(a.promoted.get(),1);
    assert!(f.backend.apply_management(&f.path,&a,&restarted,&f.binding(),&id,"empty-consumed").is_err());
    f.a.deny.set(true);
    assert_eq!(f.backend.apply_management(&f.path,&a,&restarted,&f.binding(),&id,"empty-commit").unwrap_err().code,"invalid_token");
}

#[test]
fn empty_card_safety_or_promotion_failure_never_commits_or_claims_request() {
    for promote in [false,true] {
        let f=fixture(); let p=with_safety(plan(&f,true)); let before=f.state(); let j=f.journal(); let id=j.insert_plan(&p).unwrap();
        let mut a=Safety::new(&f); a.deny_verify = !promote; a.deny_promote=promote;
        assert!(f.backend.apply_management(&f.path,&a,&j,&f.binding(),&id,"empty-refused").is_err());
        assert_eq!(f.state(),before); assert_eq!(a.verified.get(),1); assert_eq!(a.promoted.get(),usize::from(promote));
        assert!(j.replay(&f.binding(),"empty-refused").unwrap().is_none()); assert!(j.plan(&f.binding(),&id).is_ok());
    }
}

#[test]
fn empty_card_replay_refuses_became_valid_equal_count_swap_and_new_sibling() {
    for change in ["valid","swap","added","kept_ordinal","kept_still_first","note"] {
        let f=fixture();
        if matches!(change,"kept_ordinal"|"kept_still_first") {f.c.execute("UPDATE notes SET flds=?1",["\u{1f}"]).unwrap();}
        let p=with_safety(plan(&f,true)); let j=f.journal(); let id=j.insert_plan(&p).unwrap();
        match change {
            "valid"=>{f.c.execute("UPDATE notes SET flds=?1",["generated\u{1f}restored"]).unwrap();},
            "swap"=>{f.c.execute("UPDATE cards SET id=3 WHERE id=2",[]).unwrap();},
            "added"=>{f.c.execute_batch("INSERT INTO cards SELECT 3,nid,did,0,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data,future FROM cards WHERE id=1;").unwrap();},
            "kept_ordinal"=>{f.c.execute("UPDATE cards SET ord=9 WHERE id=1",[]).unwrap();},
            "kept_still_first"=>{f.c.execute("UPDATE cards SET ord=1 WHERE id=1",[]).unwrap();},
            "note"=>{f.c.execute("UPDATE notes SET data='changed opaque note'",[]).unwrap();},
            _=>unreachable!(),
        }
        let before=f.state(); let a=Safety::new(&f);
        assert_eq!(f.backend.apply_management(&f.path,&a,&j,&f.binding(),&id,"empty-stale").unwrap_err().code,"conflict","{change}");
        assert_eq!(f.state(),before); assert_eq!(a.promoted.get(),0); assert!(j.replay(&f.binding(),"empty-stale").unwrap().is_none());
    }
}

#[test]
fn empty_card_frozen_plan_binds_templates_without_stamp_or_emptiness_changes() {
    for ord in [0,1] {
        for change in ["answer","name","mtime","usn","opaque"] {
            let f=fixture(); let p=with_safety(plan(&f,true));
            assert_eq!(plan(&f,true).result,p.result,"template binding must be stable");
            let j=f.journal(); let id=j.insert_plan(&p).unwrap();
            match change {
                "answer"=>{
                    let mut template=TemplateConfig::default();
                    template.q_format=if ord==0 {"{{Front}}"} else {"{{Back}}"}.into();
                    template.a_format="Changed answer only".into();
                    f.c.execute("UPDATE templates SET config=?1 WHERE ntid=10 AND ord=?2",
                        params![ProtoBlob::new(template).to_bytes().into_owned(),ord]).unwrap();
                },
                "name"=>{f.c.execute("UPDATE templates SET name='Renamed template' WHERE ntid=10 AND ord=?1",[ord]).unwrap();},
                "mtime"=>{f.c.execute("UPDATE templates SET mtime_secs=1 WHERE ntid=10 AND ord=?1",[ord]).unwrap();},
                "usn"=>{f.c.execute("UPDATE templates SET usn=1 WHERE ntid=10 AND ord=?1",[ord]).unwrap();},
                "opaque"=>{
                    let mut bytes:Vec<u8>=f.c.query_row("SELECT config FROM templates WHERE ntid=10 AND ord=?1",[ord],|r|r.get(0)).unwrap();
                    bytes.extend_from_slice(&[0xf8,0x07,0x01]); // unknown protobuf field 127
                    f.c.execute("UPDATE templates SET config=?1 WHERE ntid=10 AND ord=?2",params![bytes,ord]).unwrap();
                },
                _=>unreachable!(),
            }
            let before=f.state(); let current=plan(&f,true);
            assert_eq!(current.expected_revision,p.expected_revision,"{ord}: {change}");
            assert_eq!(current.result["rows"][0]["revision"],p.result["rows"][0]["revision"],"{ord}: {change}");
            assert_eq!(current.result["empty_card_ids"],p.result["empty_card_ids"],"{ord}: {change}");
            assert_eq!(current.result["kept_card_ids"],p.result["kept_card_ids"],"{ord}: {change}");
            assert_ne!(current.result["rows"][0]["template_revision"],p.result["rows"][0]["template_revision"],"{ord}: {change}");
            let a=Safety::new(&f);
            assert_eq!(f.backend.apply_management(&f.path,&a,&j,&f.binding(),&id,"empty-template-stale").unwrap_err().code,"conflict","{ord}: {change}");
            assert_eq!(f.state(),before); assert_eq!(a.promoted.get(),0);
            assert!(j.replay(&f.binding(),"empty-template-stale").unwrap().is_none());
            assert!(j.plan(&f.binding(),&id).is_ok());
        }
    }
}

#[test]
fn empty_card_cleanup_without_keep_notes_preserves_nbsp_tag_required_card() {
    let f=fixture();
    f.c.execute("UPDATE notes SET tags=?1 WHERE id=1",[" \u{a0} "]).unwrap();
    let mut template=TemplateConfig::default(); template.q_format="{{#Tags}}{{Front}}{{/Tags}}".into();
    f.c.execute("UPDATE templates SET config=?1 WHERE ntid=10 AND ord=0",
        [ProtoBlob::new(template).to_bytes().into_owned()]).unwrap();
    let before=f.state(); let p=with_safety(plan(&f,false));
    assert_eq!(f.state(),before);
    assert_eq!(p.result["empty_card_ids"],json!(["2"]));
    assert_eq!(p.result["kept_card_ids"],json!(["1"]));
    assert_eq!(p.result["kept_empty_card_ids"],json!([]));
    assert_eq!(p.result["deleted_note_ids"],json!([]));
    assert_eq!(p.result["rows"][0]["all_empty"],false);
    let expected=p.result.clone(); let j=f.journal(); let id=j.insert_plan(&p).unwrap(); let a=Safety::new(&f);
    let receipt=f.backend.apply_management(&f.path,&a,&j,&f.binding(),&id,"empty-nbsp-tag").unwrap();
    assert_eq!(receipt["status"],"committed"); assert_eq!(receipt["effects"],expected);
    assert_eq!(f.c.query_row("SELECT tags FROM notes WHERE id=1",[],|r|r.get::<_,String>(0)).unwrap()," \u{a0} ");
    assert_eq!(f.c.query_row("SELECT id FROM cards WHERE nid=1",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE id=2",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(f.c.query_row("SELECT count(*) FROM graves WHERE oid=2 AND type=0",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    assert_eq!(f.c.query_row("SELECT count(*) FROM graves WHERE type=1",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(a.verified.get(),1); assert_eq!(a.promoted.get(),1);
}

#[test]
fn empty_card_noop_receipt_preserves_stamps_and_still_rechecks_sibling_set() {
    let f=fixture(); f.c.execute("DELETE FROM cards WHERE id=2",[]).unwrap();
    f.c.execute("UPDATE notes SET flds=?1",["\u{1f}"]).unwrap();
    let p=plan(&f,true); assert!(p.changes.is_empty()); assert!(!p.destructive());
    assert_eq!(p.result["kept_empty_card_ids"],json!(["1"]));
    let j=f.journal(); let id=j.insert_plan(&p).unwrap(); let before=f.state();
    let receipt=f.backend.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"empty-noop").unwrap();
    assert_eq!(receipt["effects"]["changed"],0); assert_eq!(f.state(),before);
    let p=plan(&f,true); let id=j.insert_plan(&p).unwrap();
    f.c.execute_batch("INSERT INTO cards SELECT 3,nid,did,1,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data,future FROM cards WHERE id=1;").unwrap();
    let before=f.state();
    assert_eq!(f.backend.apply_management(&f.path,&f.a,&j,&f.binding(),&id,"empty-noop-stale").unwrap_err().code,"conflict");
    assert_eq!(f.state(),before); assert!(j.replay(&f.binding(),"empty-noop-stale").unwrap().is_none());
}

#[test]
fn empty_card_catalog_is_native_typed_and_uses_manage_preview_admission() {
    assert!(known("manage_empty_cards")); assert!(!writes("manage_empty_cards"));
    assert!(gated_name_for("manage_empty_cards",false)); assert!(!gated_name_for("manage_empty_cards",true));
    for args in [json!({"note_ids":["1","9007199254740993"]}),json!({"note_ids":["1"],"keep_notes":false})] {
        validate("manage_empty_cards",&args).unwrap();
        validate("preview_changes",&json!({"action":"manage_empty_cards","arguments":args})).unwrap();
    }
    for args in [json!({"note_ids":[]}),json!({"note_ids":["1","1"]}),json!({"note_ids":[1]}),
        json!({"note_ids":["1"],"keep_notes":null}),json!({"note_ids":["1"],"keep_notes":1}),
        json!({"note_ids":["1"],"card_ids":["2"]})] {
        assert_eq!(validate("manage_empty_cards",&args).unwrap_err().code,"invalid_input");
        assert_eq!(validate("preview_changes",&json!({"action":"manage_empty_cards","arguments":args})).unwrap_err().code,"invalid_input");
    }
}
