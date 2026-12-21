// SPDX-License-Identifier: MIT
//! Generated-only large native creation through the real management executor.
use super::*;
use super::super::management::{self, journal};
use meguri_model::proto::{ProtoBlob,deck::{DeckCommon,DeckKind,DeckKindMessage,NormalDeck},deck_config::DeckConfigMessage,notetype::{NotetypeConfig,FieldConfig,TemplateConfig}};
use std::{cell::Cell,os::unix::fs::OpenOptionsExt,path::PathBuf};

const NOW: i64 = 1_800_000_000_000;
struct Runtime(Cell<u64>);
impl WriteRuntime for Runtime {
    fn now_millis(&self) -> Result<i64> { Ok(NOW) }
    fn guid_random_u64(&self) -> Result<u64> { let n=self.0.get(); self.0.set(n+1); Ok(n) }
    fn random_position(&self,_: u32) -> Result<u32> { panic!("ordered generated deck") }
}
struct Auth(Context);
impl Authority for Auth {
    type Guard=();
    fn context(&self) -> &Context { &self.0 }
    fn admit(&self,_: bool) -> Result<()> { Ok(()) }
    fn recheck(&self,_: &()) -> Result<()> { Ok(()) }
}
struct Fixture { dir: tempfile::TempDir, path: PathBuf, c: Connection, backend: Backend, auth: Auth }
impl Fixture {
    fn new() -> Self {
        let dir=tempfile::tempdir().unwrap(); let path=dir.path().join("generated.anki2");
        std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();
        crate::collection::schema::create_blank(&path,123,456).unwrap();
        let c=crate::collection::schema::open_mcp(&path,true).unwrap();
        let mut normal=NormalDeck::default(); normal.config_id=1;
        c.execute("INSERT INTO decks VALUES(1,'Generated',0,0,?1,?2)",params![ProtoBlob::new(DeckCommon::default()).to_bytes().as_ref(),ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().as_ref()]).unwrap();
        c.execute("INSERT INTO deck_config VALUES(1,'Generated',0,0,?1)",[ProtoBlob::new(DeckConfigMessage::default()).to_bytes().as_ref()]).unwrap();
        c.execute("INSERT INTO notetypes VALUES(10,'Generated',0,0,?1)",[ProtoBlob::new(NotetypeConfig::default()).to_bytes().as_ref()]).unwrap();
        for (ord,name) in [(0,"Front"),(1,"Back")] {
            c.execute("INSERT INTO fields VALUES(10,?1,?2,?3)",params![ord,name,ProtoBlob::new(FieldConfig::default()).to_bytes().as_ref()]).unwrap();
            let mut template=TemplateConfig::default(); template.q_format=format!("{{{{{name}}}}}");
            c.execute("INSERT INTO templates VALUES(10,?1,?2,0,0,?3)",params![ord,name,ProtoBlob::new(template).to_bytes().as_ref()]).unwrap();
        }
        c.execute("INSERT INTO config VALUES('nextPos',0,0,?1)",[b"1".as_slice()]).unwrap();
        Self {dir,path,c,backend:Backend::new([7;32]),auth:Auth(Context {account:"generated".into(),publication:"1:0:generated".into()})}
    }
    fn binding(&self) -> journal::Binding { journal::Binding {context:self.auth.0.clone(),grant:"generated".into()} }
    fn preview(&self,action: &str,args: Value) -> journal::Plan {
        // Exercise the same raw JSON structure, argument and schema admissions
        // as a tools/call, including the preview_changes wrapper.
        let rpc=json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"preview_changes","arguments":{"action":action,"arguments":args}}});
        let raw=serde_json::to_vec(&rpc).unwrap();
        let parsed=super::super::read_json::parse(&raw).unwrap();
        let wrapper=&parsed["params"]["arguments"];
        management::validate("preview_changes",wrapper).unwrap();
        let stage=self.dir.path().join("stage.anki2");
        std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&stage).unwrap();
        crate::collection::schema::snapshot(&self.c,&stage).unwrap();
        let mut c=crate::collection::schema::open_mcp(&stage,true).unwrap();
        let plan=management::prepare(&self.backend,&mut c,self.binding(),action.into(),wrapper["arguments"].clone(),None,&Runtime(Cell::new(100))).unwrap();
        assert_eq!(c.query_row("SELECT count(*) FROM notes",[],|r|r.get::<_,i64>(0)).unwrap(),self.c.query_row("SELECT count(*) FROM notes",[],|r|r.get::<_,i64>(0)).unwrap());
        plan
    }
    fn run(&self,action: &str,args: &Value) -> Result<Value> {
        let tx=self.c.unchecked_transaction().unwrap();
        let result=execute(&self.backend,&tx,&self.auth.0,action,args,&Runtime(Cell::new(100)))?;
        tx.commit().unwrap(); Ok(result)
    }
}
fn fields(index: usize,images: bool) -> Value {
    if images {
        json!({"Front":format!("Generated cafe\u{301} prompt {index}: identify this structure.<br><img src=\"meguri-{index:064x}-flag-blur.png\">"),"Back":format!("Generated explanation {index}: a short answer with context.")})
    } else { json!({"Front":format!("Generated {index}"),"Back":""}) }
}
fn arguments(action: &str,count: usize,images: bool) -> Value {
    if action=="create_notes" {
        json!({"notes":(0..count).map(|i|json!({"deck_id":"1","note_type_id":"10","fields":fields(i,images),"tags":["Generated::import"]})).collect::<Vec<_>>()})
    } else {
        json!({"deck_id":"1","note_type_id":"10","field_mapping":{"Front":"Front","Back":"Back"},"rows":(0..count).map(|i|json!({"values":fields(i,images),"tags":["Generated::import"]})).collect::<Vec<_>>(),"duplicate_policy":"skip"})
    }
}

#[test]
fn hundreds_of_image_notes_preview_apply_and_durable_retry_preserve_every_row() {
    for (action,count,images) in [("create_notes",552,true),("import_notes",552,true),("import_notes",1000,false)] {
        let f=Fixture::new(); let args=arguments(action,count,images);
        let plan=f.preview(action,args);
        let cards=count*if images {2} else {1};
        assert_eq!(plan.result["counts"]["notes_created"],count);
        assert_eq!(plan.result["generated_card_ids"].as_array().unwrap().len(),cards);
        assert_eq!(plan.result["readback"].as_array().unwrap().len(),count);
        assert_eq!(plan.tape.random.len(),count);
        assert_eq!(plan.changes.iter().filter(|c|c.layout.table=="notes").count(),count);
        assert_eq!(plan.changes.iter().filter(|c|c.layout.table=="cards").count(),cards);
        assert_eq!(f.c.query_row("SELECT count(*) FROM notes",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        if action=="import_notes" {assert_eq!(plan.result["rows"].as_array().unwrap().len(),count);}
        for (index,entry) in plan.result["readback"].as_array().unwrap().iter().enumerate() {
            let note=&entry["note"];
            assert_eq!(note["note_id"],(NOW+index as i64).to_string());
            assert_eq!(note["note_type_id"],"10");
            assert_eq!(note["fields"]["Front"],fields(index,images)["Front"].as_str().unwrap().nfc().collect::<String>());
            assert_eq!(note["fields"]["Back"],fields(index,images)["Back"]);
            assert_eq!(note["tags"],json!(["Generated::import"]));
            assert!(note["revision"].as_str().is_some_and(|s|!s.is_empty()));
            assert!(note.get("added_at").is_none() && note.get("edited_at").is_none());
        }
        let journal_path=f.dir.path().join("journal.sqlite");
        let j=journal::Journal::open(&journal_path).unwrap();
        let id=j.insert_plan(&plan).unwrap();
        assert_eq!(j.plan(&f.binding(),&id).unwrap().result,plan.result);
        assert_eq!(plan.preview(&id).unwrap()["effects"],plan.result);
        let receipt=f.backend.apply_management(&f.path,&f.auth,&j,&f.binding(),&id,"generated-large-import").unwrap();
        assert_eq!(receipt["status"],"committed"); assert_eq!(receipt["effects"],plan.result);
        drop(j);
        let j=journal::Journal::open(&journal_path).unwrap();
        assert_eq!(f.backend.apply_management(&f.path,&f.auth,&j,&f.binding(),&id,"generated-large-import").unwrap(),receipt);
        let counts:(i64,i64,i64,i64)=f.c.query_row("SELECT count(*),count(DISTINCT guid),min(id),max(id) FROM notes",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap();
        assert_eq!(counts,(count as i64,count as i64,NOW,NOW+count as i64-1));
        assert_eq!(f.c.query_row("SELECT count(*) FROM notes WHERE mod=?1",[NOW/1000],|r|r.get::<_,i64>(0)).unwrap(),count as i64);
        assert_eq!(f.c.query_row("SELECT count(*) FROM cards",[],|r|r.get::<_,i64>(0)).unwrap(),cards as i64);
        assert_eq!(f.c.query_row("SELECT CAST(val AS TEXT) FROM config WHERE key='nextPos'",[],|r|r.get::<_,String>(0)).unwrap(),(count+1).to_string());
        for entry in plan.result["readback"].as_array().unwrap() {
            let id=input::id(entry["note"]["note_id"].as_str().unwrap()).unwrap();
            let stored=read::stored_note(&f.c,id).unwrap().unwrap();
            let live=f.backend.note_result(&f.auth.0,&stored,&read::notetype(&f.c,stored.mid).unwrap()).unwrap();
            assert_eq!(live.revision,entry["note"]["revision"]);
            assert_eq!(serde_json::to_value(live.fields).unwrap(),entry["note"]["fields"]);
            assert_eq!(json!(siblings(&f.c,id).unwrap()),entry["card_ids"]);
        }
    }
}

#[test]
fn creation_limits_do_not_raise_other_batch_limits_and_small_readbacks_stay_full() {
    let schemas=descriptors();
    for (action,key) in [("create_notes","notes"),("import_notes","rows")] {
        let schema=&schemas.iter().find(|d|d.0==action).unwrap().2;
        assert_eq!(schema["properties"][key]["maxItems"],1000);
        let f=Fixture::new(); let args=arguments(action,1001,false);
        assert_eq!(management::validate(action,&args).unwrap_err().code,"invalid_input");
        assert_eq!(f.run(action,&args).unwrap_err().code,"invalid_input");
    }
    for action in ["edit_notes","delete_notes","generate_cards","manage_tags","find_and_replace","merge_notes"] {
        assert_eq!(schemas.iter().find(|d|d.0==action).unwrap().2["properties"]["notes"]["maxItems"],50);
    }
    let f=Fixture::new(); let args=arguments("import_notes",50,false);
    let first=f.run("import_notes",&args).unwrap();
    assert!(first["readback"].as_array().unwrap().iter().all(|v|v["note"].get("added_at").is_some() && v["note"].get("edited_at").is_some()));
    // 51 proposals but only one creation must retain the small readback shape.
    let second=f.run("import_notes",&arguments("import_notes",51,false)).unwrap();
    assert_eq!(second["counts"]["notes_created"],1);
    assert!(second["readback"][0]["note"].get("added_at").is_some());
    assert_eq!(second["rows"].as_array().unwrap().len(),51);
}

#[test]
fn all_skipped_duplicate_rows_charge_result_bytes_without_note_readback() {
    let f=Fixture::new();
    let item=json!({"deck_id":"1","note_type_id":"10","fields":{"Front":"same","Back":""}});
    f.run("create_notes",&json!({"notes":vec![item;200]})).unwrap();
    let args=json!({"deck_id":"1","note_type_id":"10","field_mapping":{"Front":"Front","Back":"Back"},"rows":vec![json!({"values":{"Front":"same","Back":""},"tags":[]});1000],"duplicate_policy":"skip"});
    let stamp:(i64,i64)=f.c.query_row("SELECT mod,usn FROM col",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!(f.run("import_notes",&args).unwrap_err().code,"result_too_large");
    assert_eq!(f.c.query_row("SELECT mod,usn FROM col",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).unwrap(),stamp);
    assert_eq!(f.c.query_row("SELECT count(*) FROM notes",[],|r|r.get::<_,i64>(0)).unwrap(),200);
}
