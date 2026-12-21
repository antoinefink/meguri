// SPDX-License-Identifier: MIT
//! Generated collections through real preview, durable journal and apply paths.
use super::*;
use super::super::{journal::{Binding,Journal,Plan},prepare,validate};
use meguri_model::proto::{ProtoBlob,deck::{DeckCommon,DeckKind,DeckKindMessage,NormalDeck},deck_config::DeckConfigMessage,notetype::{NotetypeConfig,FieldConfig,TemplateConfig}};
use rusqlite::params;
use std::{os::unix::fs::OpenOptionsExt,path::PathBuf};

const NOW:i64=1_800_000_000_000;
struct Runtime(Cell<u64>);
impl WriteRuntime for Runtime {
    fn now_millis(&self)->Result<i64> {Ok(NOW)}
    fn guid_random_u64(&self)->Result<u64> {let n=self.0.get();self.0.set(n+1);Ok(n)}
    fn random_position(&self,_:u32)->Result<u32> {panic!("generated ordered deck")}
}
struct Auth {context:Context,allowed:bool}
impl Authority for Auth {
    type Guard=();
    fn context(&self)->&Context {&self.context}
    fn admit(&self,_:bool)->Result<()> {if self.allowed {Ok(())}else{Err(Error::new("insufficient_scope"))}}
    fn recheck(&self,_:&())->Result<()> {self.admit(false)}
}
struct Fixture {dir:tempfile::TempDir,path:PathBuf,c:Connection,backend:Backend,auth:Auth,stage:Cell<usize>}
impl Fixture {
    fn new(cards:usize)->Self {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("generated.anki2");
        std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();
        crate::collection::schema::create_blank(&path,1_700_000_000,1).unwrap();
        let c=crate::collection::schema::open_mcp(&path,true).unwrap();
        let mut normal=NormalDeck::default();normal.config_id=1;
        c.execute("INSERT INTO decks VALUES(1,'Generated',0,0,?1,?2)",params![ProtoBlob::new(DeckCommon::default()).to_bytes().as_ref(),ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().as_ref()]).unwrap();
        c.execute("INSERT INTO deck_config VALUES(1,'Generated',0,0,?1)",[ProtoBlob::new(DeckConfigMessage::builtin_defaults()).to_bytes().as_ref()]).unwrap();
        c.execute("INSERT INTO notetypes VALUES(10,'Generated',0,0,?1)",[ProtoBlob::new(NotetypeConfig::default()).to_bytes().as_ref()]).unwrap();
        for (ord,name) in [(0,"Front"),(1,"Back")] {
            c.execute("INSERT INTO fields VALUES(10,?1,?2,?3)",params![ord,name,ProtoBlob::new(FieldConfig::default()).to_bytes().as_ref()]).unwrap();
        }
        let mut template=TemplateConfig::default();template.q_format="{{Front}}".into();template.a_format="{{Back}}".into();
        c.execute("INSERT INTO templates VALUES(10,0,'Generated',0,0,?1)",[ProtoBlob::new(template).to_bytes().as_ref()]).unwrap();
        c.execute("INSERT INTO config VALUES('nextPos',0,0,?1)",[serde_json::to_vec(&(cards+1)).unwrap()]).unwrap();
        let tx=c.unchecked_transaction().unwrap();
        for id in 1..=cards as i64 {
            tx.execute("INSERT INTO notes VALUES(?1,?2,10,0,0,'',?3,'',0,0,'')",params![id,format!("generated-{id}"),format!("Generated {id}\u{1f}Answer")]).unwrap();
            tx.execute("INSERT INTO cards VALUES(?1,?1,1,0,0,0,0,0,1,0,0,0,0,0,0,0,0,'{}')",[id]).unwrap();
        }
        tx.commit().unwrap();
        Self {dir,path,c,backend:Backend::new([7;32]),auth:Auth {context:Context {account:"generated".into(),publication:"1:0:generated".into()},allowed:true},stage:Cell::new(0)}
    }
    fn binding(&self)->Binding {Binding {context:self.auth.context.clone(),grant:"generated".into()}}
    fn preview(&self,action:&str,args:Value)->Result<Plan> {
        let rpc=json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"preview_changes","arguments":{"action":action,"arguments":args}}});
        let raw=serde_json::to_vec(&rpc).unwrap();
        let parsed=super::super::super::read_json::parse(&raw).unwrap();
        let wrapper=&parsed["params"]["arguments"];
        validate("preview_changes",wrapper)?;
        let index=self.stage.get();self.stage.set(index+1);
        let path=self.dir.path().join(format!("stage-{index}.anki2"));
        std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();
        crate::collection::schema::snapshot(&self.c,&path).unwrap();
        let mut c=crate::collection::schema::open_mcp(&path,true).unwrap();
        prepare(&self.backend,&mut c,self.binding(),action.into(),wrapper["arguments"].clone(),None,&Runtime(Cell::new(100)))
    }
    fn commit(&self,plan:&Plan,request:&str)->Value {
        let path=self.dir.path().join("journal.sqlite");let journal=Journal::open(&path).unwrap();
        let id=journal.insert_plan(plan).unwrap();
        let preview=plan.preview(&id).unwrap();assert!(super::super::super::size(&preview).unwrap()<3*1024,"{preview}");
        assert_eq!(journal.plan(&self.binding(),&id).unwrap().arguments,plan.arguments);
        let receipt=self.backend.apply_management(&self.path,&self.auth,&journal,&self.binding(),&id,request).unwrap();
        assert_eq!(receipt["status"],"committed");assert_eq!(receipt["effects"],preview["effects"]);
        assert!(super::super::super::size(&receipt).unwrap()<3*1024,"{receipt}");
        drop(journal);
        let journal=Journal::open(&path).unwrap();
        assert_eq!(self.backend.apply_management(&self.path,&self.auth,&journal,&self.binding(),&id,request).unwrap(),receipt);
        let operation=journal.operation(&self.binding(),receipt["operation_id"].as_str().unwrap()).unwrap();
        assert_eq!(operation.receipt().unwrap(),receipt);
        receipt
    }
    fn stamps(&self)->(i64,i64,i64) {
        self.c.query_row("SELECT mod,usn,scm FROM col",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap()
    }
}
fn reposition(count:usize)->Value {
    json!({"card_ids":(1..=count).map(|id|id.to_string()).collect::<Vec<_>>(),"start":1,"step":1})
}
fn creation(action:&str,count:usize)->Value {
    let fields=|index|json!({"Front":format!("Generated {index}: <img src=\"generated-{index}.png\">"),"Back":"Generated answer"});
    if action=="create_notes" {
        json!({"readback":"summary","notes":(0..count).map(|i|json!({"deck_id":"1","note_type_id":"10","fields":fields(i)})).collect::<Vec<_>>()})
    }else{
        json!({"readback":"summary","deck_id":"1","note_type_id":"10","field_mapping":{"front":"Front","back":"Back"},"duplicate_policy":"skip",
            "rows":(0..count).map(|i|json!({"values":{"front":fields(i)["Front"],"back":fields(i)["Back"]},"tags":[]})).collect::<Vec<_>>()})
    }
}
fn compact(result:&Value) {
    assert!(result["affected"].is_object());assert!(result["readback"].is_object());
    assert_eq!(result["readback"]["mode"],"summary");
    assert_eq!(result["readback"]["digest"].as_str().unwrap().len(),43);
    for key in ["card_ids","note_ids","affected_note_ids","affected_card_ids","generated_card_ids","deleted_note_ids","deleted_card_ids","changes","rows","notes","fields"] {
        assert!(result.get(key).is_none(),"{key}");
    }
    for key in ["card_ids_sample","note_ids_sample"] {assert!(result["affected"][key].as_array().unwrap().len()<=SAMPLE_IDS);}
    assert!(result["readback"].get("cards").is_none());
}

#[test]
fn thousand_repositions_preview_apply_and_retry_are_compact_with_exact_counts() {
    let f=Fixture::new(1000);let before=f.stamps();
    let plan=f.preview("reposition_cards",reposition(1000)).unwrap();compact(&plan.result);
    assert_eq!(plan.result["changed"],999);assert_eq!(plan.result["unchanged"],1);
    assert_eq!(plan.result["counts"]["target_cards"],1000);assert_eq!(plan.result["counts"]["target_notes"],1000);
    assert_eq!(plan.result["counts"]["displaced_cards"],0);assert_eq!(plan.result["losses"],json!([]));
    assert_eq!(plan.result["affected"]["card_ids_sample"],json!(["1","2","3","4","5"]));
    assert_eq!(plan.result["readback"]["start"],1);assert_eq!(plan.result["readback"]["step"],1);assert_eq!(plan.result["readback"]["last_position"],1000);
    assert_eq!(f.stamps(),before);assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE due=1",[],|r|r.get::<_,i64>(0)).unwrap(),1000);
    f.commit(&plan,"generated-thousand");
    assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE due=id AND nid=id AND data='{}'",[],|r|r.get::<_,i64>(0)).unwrap(),1000);
}

#[test]
fn hundreds_of_creations_and_imports_inherit_summary_through_receipts_and_retries() {
    for action in ["create_notes","import_notes"] {
        let f=Fixture::new(0);let plan=f.preview(action,creation(action,552)).unwrap();compact(&plan.result);
        assert_eq!(plan.result["changed"],552);assert_eq!(plan.result["unchanged"],0);
        assert_eq!(plan.result["counts"]["notes_created"],552);assert_eq!(plan.result["counts"]["cards_generated"],552);
        assert_eq!(plan.result["counts"]["affected_notes"],552);assert_eq!(plan.result["counts"]["affected_cards"],552);
        if action=="import_notes" {assert_eq!(plan.result["counts"]["rows_skipped"],0);assert_eq!(plan.result["counts"]["input_rows"],552);}
        f.commit(&plan,"generated-summary-creation");
        assert_eq!(f.c.query_row("SELECT count(*) FROM notes WHERE mod=?1",[NOW/1000],|r|r.get::<_,i64>(0)).unwrap(),552);
        assert_eq!(f.c.query_row("SELECT count(*) FROM cards",[],|r|r.get::<_,i64>(0)).unwrap(),552);
        let front:String=f.c.query_row("SELECT flds FROM notes ORDER BY id LIMIT 1",[],|r|r.get(0)).unwrap();
        assert_eq!(front,"Generated 0: <img src=\"generated-0.png\">\u{1f}Generated answer");
    }
}

#[test]
fn summary_import_reports_mixed_skips_and_all_skipped_noop_truthfully() {
    let f=Fixture::new(0);
    let first=f.preview("create_notes",creation("create_notes",10)).unwrap();f.commit(&first,"generated-seed");
    let mixed=f.preview("import_notes",creation("import_notes",20)).unwrap();compact(&mixed.result);
    assert_eq!(mixed.result["changed"],10);assert_eq!(mixed.result["unchanged"],10);
    assert_eq!(mixed.result["counts"]["input_rows"],20);assert_eq!(mixed.result["counts"]["rows_created"],10);assert_eq!(mixed.result["counts"]["rows_skipped"],10);
    f.commit(&mixed,"generated-mixed");let before=f.stamps();
    let skipped=f.preview("import_notes",creation("import_notes",20)).unwrap();compact(&skipped.result);
    assert_eq!(skipped.result["changed"],0);assert_eq!(skipped.result["unchanged"],20);assert_eq!(skipped.result["counts"]["notes_created"],0);
    assert_eq!(skipped.result["counts"]["rows_skipped"],20);assert_eq!(skipped.result["affected"]["note_ids_sample"],json!([]));
    assert!(skipped.changes.is_empty());f.commit(&skipped,"generated-all-skipped");assert_eq!(f.stamps(),before);
}

#[test]
fn reposition_full_defaults_summary_opt_in_and_noop_empty_bounds() {
    let f=Fixture::new(101);
    for count in [0,1,100] {
        let plan=f.preview("reposition_cards",reposition(count)).unwrap();
        assert_eq!(plan.result["readback"]["cards"].as_array().unwrap().len(),count);
        assert_eq!(plan.result["card_ids"],reposition(count)["card_ids"]);
        assert!(plan.result["readback"].get("mode").is_none());
        let mut args=reposition(count);args["readback"]=json!("summary");
        let summary=f.preview("reposition_cards",args).unwrap();compact(&summary.result);
        for key in ["changed","unchanged","losses"] {assert_eq!(plan.result[key],summary.result[key]);}
        if count==0 {assert!(summary.result["readback"]["last_position"].is_null());}
    }
    // The former 101-card rejection now takes the automatic summary path.
    compact(&f.preview("reposition_cards",reposition(101)).unwrap().result);
    let mut args=reposition(1);args["readback"]=json!("summary");let before=f.stamps();
    let noop=f.preview("reposition_cards",args).unwrap();assert!(noop.changes.is_empty());
    assert_eq!(noop.result["changed"],0);assert_eq!(noop.result["unchanged"],1);f.commit(&noop,"generated-position-noop");assert_eq!(f.stamps(),before);
}

#[test]
fn creation_defaults_keep_full_fields_ids_rows_and_timestamps() {
    for action in ["create_notes","import_notes"] {
        for count in [1,51] {
            let f=Fixture::new(0);let mut args=creation(action,count);args.as_object_mut().unwrap().remove("readback");
            let plan=f.preview(action,args).unwrap();
            assert_eq!(plan.result["readback"].as_array().unwrap().len(),count);
            assert_eq!(plan.result["affected_note_ids"].as_array().unwrap().len(),count);
            assert!(plan.result["readback"][0]["note"]["fields"]["Front"].is_string());
            assert_eq!(plan.result["readback"][0]["note"].get("added_at").is_some(),count<=50);
            if action=="import_notes" {assert_eq!(plan.result["rows"].as_array().unwrap().len(),count);}
        }
    }
}

#[test]
fn strict_options_and_caps_do_not_extend_other_tools_or_atomic_plan() {
    let f=Fixture::new(1);let before=f.stamps();
    for action in ["reposition_cards","create_notes","import_notes"] {
        let base=if action=="reposition_cards" {reposition(1)}else{creation(action,1)};
        for option in [Value::Null,json!("full"),json!("SUMMARY"),json!(true),json!({"mode":"summary"}),json!(["summary"])] {
            let mut args=base.clone();args["readback"]=option;
            assert_eq!(validate(action,&args).unwrap_err().code,"invalid_input");
            assert_eq!(validate("preview_changes",&json!({"action":action,"arguments":args})).unwrap_err().code,"invalid_input");
        }
        let mut args=base.clone();args["extra"]=json!(true);assert_eq!(validate(action,&args).unwrap_err().code,"invalid_input");
    }
    for (action,args) in [("reposition_cards",reposition(1001)),("create_notes",creation("create_notes",1001)),("import_notes",creation("import_notes",1001))] {
        assert_eq!(validate(action,&args).unwrap_err().code,"invalid_input");
    }
    for args in [json!({"card_ids":["1","01"],"start":1,"readback":"summary"}),json!({"card_ids":["1"],"start":1,"step":0,"readback":"summary"})] {
        assert!(f.preview("reposition_cards",args).is_err());
    }
    for (action,args) in [("set_due_date",json!({"card_ids":["1"],"days":"1","readback":"summary"})),("edit_notes",json!({"notes":[],"readback":"summary"})),("preview_changes",json!({"action":"reposition_cards","arguments":reposition(1),"readback":"summary"})),("apply_changes",json!({"plan_id":"p".repeat(43),"request_id":"generated","readback":"summary"}))] {
        assert_eq!(validate(action,&args).unwrap_err().code,"invalid_input");
    }
    for action in ["reposition_cards","create_notes","import_notes"] {
        let args=if action=="reposition_cards" {reposition(1)}else{creation(action,1)};
        assert_eq!(validate("atomic_plan",&json!({"actions":[{"action":action,"arguments":args}]})).unwrap_err().code,"invalid_input");
    }
    let due=super::super::super::manual::descriptors().into_iter().find(|d|d.0=="set_due_date").unwrap();
    assert_eq!(due.2["properties"]["card_ids"]["maxItems"],100);
    assert_eq!(f.stamps(),before);
}

#[test]
fn non_sampled_unchanged_reposition_readback_remains_bound_even_without_stamp_change() {
    for all_noop in [false,true] {
        let f=Fixture::new(1000);
        if all_noop {f.c.execute_batch("UPDATE cards SET due=id").unwrap();}else{f.c.execute_batch("UPDATE cards SET due=id WHERE id=1000").unwrap();}
        let plan=f.preview("reposition_cards",reposition(1000)).unwrap();
        assert!(plan.changes.iter().all(|change|change.layout.table!="cards" || !change.key.contains(&images::Atom::Integer(1000))));
        let stamp=f.stamps();f.c.execute_batch("UPDATE cards SET flags=4 WHERE id=1000").unwrap();assert_eq!(f.stamps(),stamp);
        let journal=Journal::open(&f.dir.path().join("journal.sqlite")).unwrap();let id=journal.insert_plan(&plan).unwrap();
        assert_eq!(f.backend.apply_management(&f.path,&f.auth,&journal,&f.binding(),&id,"generated-stale-noop").unwrap_err().code,"conflict");
        assert_eq!(f.stamps(),stamp);assert_eq!(f.c.query_row("SELECT due FROM cards WHERE id=2",[],|r|r.get::<_,i64>(0)).unwrap(),if all_noop {2}else{1});
    }
}

#[test]
fn omitted_import_duplicate_id_lists_still_revalidate_exactly() {
    let f=Fixture::new(0);let mut args=creation("create_notes",2);
    args["notes"][1]["fields"]=args["notes"][0]["fields"].clone();
    let seed=f.preview("create_notes",args).unwrap();f.commit(&seed,"generated-duplicates");
    let plan=f.preview("import_notes",creation("import_notes",1)).unwrap();
    assert_eq!(plan.result["unchanged"],1);assert!(plan.changes.is_empty());
    let stamp=f.stamps();
    f.c.execute_batch("UPDATE notes SET flds='Different',csum=0 WHERE id=(SELECT max(id) FROM notes)").unwrap();
    assert_eq!(f.stamps(),stamp);
    let journal=Journal::open(&f.dir.path().join("journal.sqlite")).unwrap();let id=journal.insert_plan(&plan).unwrap();
    assert_eq!(f.backend.apply_management(&f.path,&f.auth,&journal,&f.binding(),&id,"generated-stale-skips").unwrap_err().code,"conflict");
    assert_eq!(f.stamps(),stamp);assert_eq!(f.c.query_row("SELECT count(*) FROM notes",[],|r|r.get::<_,i64>(0)).unwrap(),2);
}

#[test]
fn summary_keeps_reposition_validation_and_durable_actor_binding() {
    let f=Fixture::new(2);let mut args=reposition(2);args["readback"]=json!("summary");
    for sql in ["UPDATE cards SET type=2 WHERE id=2","UPDATE cards SET odid=1 WHERE id=2"] {
        f.c.execute_batch(sql).unwrap();assert_eq!(f.preview("reposition_cards",args.clone()).err().unwrap().code,"invalid_input");
        f.c.execute_batch("UPDATE cards SET type=0,odid=0 WHERE id=2").unwrap();
    }
    let mut overflow=args.clone();overflow["start"]=json!(u32::MAX);assert_eq!(f.preview("reposition_cards",overflow).err().unwrap().code,"invalid_input");
    f.c.execute_batch("UPDATE cards SET data='{\"pos\":1.0}' WHERE id=2").unwrap();
    assert_eq!(f.preview("reposition_cards",args.clone()).err().unwrap().code,"unsupported_collection");f.c.execute_batch("UPDATE cards SET data='{}' WHERE id=2").unwrap();
    let plan=f.preview("reposition_cards",args).unwrap();let journal=Journal::open(&f.dir.path().join("journal.sqlite")).unwrap();let id=journal.insert_plan(&plan).unwrap();
    let denied=Auth {context:f.auth.context.clone(),allowed:false};
    assert_eq!(f.backend.apply_management(&f.path,&denied,&journal,&f.binding(),&id,"generated-denied").unwrap_err().code,"insufficient_scope");
    let mut other=f.binding();other.grant="another-grant".into();
    assert!(f.backend.apply_management(&f.path,&f.auth,&journal,&other,&id,"generated-other").is_err());
    assert_eq!(f.c.query_row("SELECT due FROM cards WHERE id=2",[],|r|r.get::<_,i64>(0)).unwrap(),1);
}
