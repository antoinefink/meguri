// SPDX-License-Identifier: MIT
//! Generated, disposable SQLite fixtures. Integration owns transport authority,
//! frozen baseline/epoch matching, receipts, backups and independent sync proof.
use super::*;
use meguri_model::proto::{deck::{DeckCommon,DeckKind,DeckKindMessage,NormalDeck,DayLimit,FilteredDeck},
    deck_config::DeckConfigMessage};
use std::cell::Cell;

fn row_values<T: rusqlite::types::FromSql>(row: &rusqlite::Row<'_>) -> rusqlite::Result<Vec<T>> {
    (0..row.as_ref().column_count()).map(|column| row.get(column)).collect()
}

struct Runtime { now: i64, counter: Cell<u64>, fail_positions: bool }
impl Runtime { fn new(now: i64) -> Self { Self {now,counter:Cell::new(1),fail_positions:false} } }
impl WriteRuntime for Runtime {
    fn now_millis(&self) -> Result<i64> { Ok(self.now) }
    fn guid_random_u64(&self) -> Result<u64> { let n=self.counter.get();self.counter.set(n+1);Ok(u64::MAX-n) }
    fn random_position(&self,_: u32) -> Result<u32> {
        if self.fail_positions { Err(unsupported()) } else { Ok(12) }
    }
}
struct Fixture { c: Connection, b: Backend, ctx: Context }
impl Fixture {
    fn new() -> Self {
        let c=Connection::open_in_memory().unwrap();
        super::super::super::unicase::register(&c).unwrap();
        c.execute_batch(include_str!("../../schema.sql")).unwrap();
        c.execute("INSERT INTO col VALUES(1,1,1,1,18,0,0,0,'','','','','')",[]).unwrap();
        let common=ProtoBlob::new(DeckCommon::default()).to_bytes().into_owned();
        let mut normal=NormalDeck::default();normal.config_id=1;
        let kind=ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned();
        c.execute("INSERT INTO decks VALUES(1,'Generated',0,0,?1,?2)",params![common,kind]).unwrap();
        let p=ProtoBlob::new(DeckConfigMessage::builtin_defaults()).to_bytes().into_owned();
        c.execute("INSERT INTO deck_config VALUES(1,'Generated preset',0,0,?1)",[p]).unwrap();
        c.execute("INSERT INTO config VALUES('nextPos',0,0,?1)",[b"1".as_slice()]).unwrap();
        Self {c,b:Backend::new([41;32]),ctx:Context {account:"generated-authoring".into(),publication:"generated-publication".into()}}
    }
    fn call_with(&self,name: &str,args: Value,commit: bool,runtime: &impl WriteRuntime) -> Result<Value> {
        let tx=self.c.unchecked_transaction().unwrap();
        let value=execute(&self.b,&tx,&self.ctx,name,&args,runtime)?;
        if commit {tx.commit().unwrap();} else {tx.rollback().unwrap();}
        Ok(value)
    }
    fn call(&self,name: &str,args: Value) -> Result<Value> { self.call_with(name,args,true,&Runtime::new(100_000)) }
    fn stamp(&self) -> (i64,i64,i64) {
        self.c.query_row("SELECT mod,usn,scm FROM col",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap()
    }
    fn snapshot(&self) -> Vec<Vec<rusqlite::types::Value>> {
        let mut out=Vec::new();
        for table in ["col","notetypes","fields","templates","deck_config","decks","config","notes","cards","revlog","graves"] {
            let mut q=self.c.prepare(&format!("SELECT * FROM {table} ORDER BY 1,2")).unwrap();
            let rows=q.query_map([],row_values).unwrap();
            for row in rows { out.push(row.unwrap()); }
        }
        out
    }
    fn create_type(&self) -> String {
        self.call("create_note_type",draft()).unwrap()["readback"]["note_type_id"].as_str().unwrap().to_owned()
    }
    fn deck(&self,id: i64,preset: i64) {
        let d=read::deck(&self.c,1).unwrap().unwrap();let mut kind=d.kind;
        if let DeckKind::Normal(n)=&mut kind.kind {n.config_id=preset;}
        self.c.execute("INSERT INTO decks VALUES(?1,?2,0,0,?3,?4)",params![id,format!("Generated {id}"),d.common.to_bytes().as_ref(),kind.to_bytes().as_ref()]).unwrap();
    }
    fn note(&self,mid: i64,nid: i64,card: bool) {
        let fields="prompt\u{1f}answer\u{1f}";
        self.c.execute("INSERT INTO notes VALUES(?1,'generated-guid',?2,9,0,'',?3,'prompt',0,0,'opaque note')",params![nid,mid,fields]).unwrap();
        if card {
            self.c.execute("INSERT INTO cards VALUES(?1,?2,1,0,9,0,2,2,50,10,2500,9,3,0,0,0,5,'opaque card')",params![nid+9000,nid]).unwrap();
        }
    }
}
fn draft() -> Value {
    json!({"name":"Generated type","kind":"standard","css":".card { color: navy; }",
        "fields":[{"name":"Front"},{"name":"Back"},{"name":"Reverse"}],
        "templates":[{"name":"Forward","front":"{{Front}}","back":"{{FrontSide}} / {{Back}}"},
        {"name":"Reverse","front":"{{#Reverse}}{{Back}}{{/Reverse}}","back":"{{Front}}"}]})
}
fn unknown<M: BlobMessage>(config: &ProtoBlob<M>) -> Vec<u8> {
    let mut bytes=config.to_bytes().into_owned();
    bytes.extend_from_slice(&[0xc0,0x0c,0x07]); // generated unknown field 200
    bytes.extend_from_slice(&[0xfa,0x0f,0x03,0xff,0x00,0x80]); // opaque other
    bytes
}

#[test]
fn discovery_has_only_five_incremental_tools_and_no_framework_arguments() {
    let tools=descriptors();
    assert_eq!(tools.len(),5);
    for (name,description,schema) in tools {
        assert!(!description.is_empty(),"{name}");
        assert_eq!(schema["type"],"object");assert_eq!(schema["additionalProperties"],false);
        assert!(schema["properties"].get("plan_id").is_none());
        assert!(schema["properties"].get("request_id").is_none());
        assert!(schema.get("oneOf").is_none());
    }
    let f=Fixture::new();
    for name in ["delete_note_type","manage_empty_cards"] {
        assert_eq!(f.call(name,json!({})).unwrap_err().code,"unknown_tool");
    }
    assert_eq!(execute(&f.b,&f.c,&f.ctx,"create_note_type",&draft(),&Runtime::new(100)).unwrap_err().code,"invalid_input");
}

#[test]
fn custom_create_and_clone_preserve_large_ids_identity_and_schema_stamp() {
    let f=Fixture::new();
    let time=9_007_199_254_740_993;
    let result=f.call_with("create_note_type",draft(),true,&Runtime::new(time)).unwrap();
    assert_eq!(result["changed"],1);assert_eq!(result["readback"]["note_type_id"],time.to_string());
    assert_eq!(result["counts"]["fields_created"],3);assert_eq!(f.stamp(),(time,1,1));
    let nt=read::notetype(&f.c,time).unwrap();
    assert_eq!(nt.fields[0].config.id,Some(-2));
    assert_eq!(nt.fields[0].config.font_name,"Arial");assert_eq!(nt.fields[0].config.font_size,20);
    assert_eq!(nt.templates[0].mtime.0,0);assert_eq!(nt.templates[0].usn.0,0);
    assert_eq!(nt.config.reqs[0].kind,1);assert_eq!(nt.config.reqs[0].field_ords,vec![0]);
    assert_eq!(nt.config.reqs[1].kind,2);assert_eq!(nt.config.reqs[1].field_ords,vec![1,2]);
    assert_eq!(config(&f.c,"curModel").unwrap(),Some(json!(time)));
    let bytes=unknown(&nt.config);
    f.c.execute("UPDATE notetypes SET config=?1 WHERE id=?2",params![bytes,time]).unwrap();
    let before=read::notetype(&f.c,time).unwrap();
    let cloned=f.call_with("create_note_type",json!({"name":"Clone","source_note_type_id":time.to_string()}),true,&Runtime::new(time+1)).unwrap();
    let clone=read::notetype(&f.c,time+1).unwrap();
    assert_eq!(cloned["counts"]["cards_created"],0);
    assert_eq!((clone.config.unknown_fields(),clone.config.other()),(before.config.unknown_fields(),before.config.other()));
    for (a,b) in before.fields.iter().zip(&clone.fields) {assert_eq!(a.config.to_bytes(),b.config.to_bytes());}
    for (a,b) in before.templates.iter().zip(&clone.templates) {assert_eq!(a.config.to_bytes(),b.config.to_bytes());}
    assert_eq!(f.stamp().2,1);
}

#[test]
fn malformed_arguments_and_unsupported_modes_leave_every_row_unchanged() {
    let f=Fixture::new();let mid=f.create_type();
    let before=f.snapshot();
    let cases=vec![
        ("create_note_type",json!({"name":"X","source_note_type_id":mid,"css":""})),
        ("create_note_type",json!({"name":"X","kind":"standard","css":"","fields":[],"templates":[]})),
        ("update_note_type",json!({"note_type_id":mid,"fields":[{"ordinal":0,"name":"X"},{"ordinal":0,"name":"Y"}]})),
        ("update_note_type",json!({"note_type_id":mid,"fields":[{"ordinal":0.0,"name":"X"}]})),
        ("update_note_type",json!({"note_type_id":mid,"fields":[{"ordinal":0,"id":"3"}]})),
        ("update_note_type",json!({"note_type_id":mid,"templates":[{"ordinal":0,"deck_id":"1","clear_deck_override":true}]})),
        ("update_note_type",json!({"note_type_id":mid,"templates":[{"ordinal":0,"front":"{{Unknown}}"}]})),
        ("update_note_type",json!({"note_type_id":mid,"sort_field_idx":1})),
        ("update_note_type",json!({"note_type_id":mid,"css":null})),
        ("update_note_type",json!({"note_type_id":mid,"fields":[{"ordinal":0,"sticky":"true"}]})),
        ("update_deck_options",json!({"deck_id":"1","scope":"today","settings":{"new_limit":4}})),
        ("update_deck_options",json!({"deck_id":"1","scope":"deck","settings":{"new_limit":9999.1}})),
        ("update_deck_options",json!({"deck_id":"1","scope":"deck","settings":{"new_limit":3},"clear":["new_limit"]})),
        ("update_deck_options",json!({"deck_id":"1","scope":"deck","clear":["new_limit","new_limit"]})),
        ("manage_presets",json!({"mode":"remove","preset_id":"1"})),
        ("manage_presets",json!({"mode":"assign","preset_id":"1","deck_ids":["1","1"]})),
        ("manage_presets",json!({"mode":"assign","preset_id":"1","deck_ids":[1]})),
        ("manage_presets",json!({"mode":"update","preset_id":"1","settings":{"fsrs_params_6":[1]}})),
        ("manage_presets",json!({"mode":"update","preset_id":"1","settings":{"review_order":13}})),
        ("manage_presets",json!({"mode":"update","preset_id":"1","settings":{"bury_new":1}})),
        ("update_scheduling_preferences",json!({})),
        ("update_scheduling_preferences",json!({"rollover":5})),
        ("update_scheduling_preferences",json!({"learn_ahead_minutes":1000})),
    ];
    for (name,args) in cases {
        assert_eq!(f.call(name,args).unwrap_err().code,"invalid_input","{name}");
        assert_eq!(f.snapshot(),before,"{name}");
    }
    assert_eq!(f.call("update_note_type",json!({"note_type_id":"9223372036854775807","css":""})).unwrap_err().code,"not_found");
    assert_eq!(f.snapshot(),before);
}

#[test]
fn checked_template_failures_and_unicode_name_normalization() {
    let f=Fixture::new();
    for front in ["plain text","<!--{{Front}}-->","{{#Front}}x","{{/Front}}","{{Unknown}}"] {
        let mut v=draft();v["templates"][0]["front"]=json!(front);
        assert_eq!(f.call("create_note_type",v).unwrap_err().code,"invalid_input");
    }
    let mut v=draft();v["templates"][1]["front"]=json!("{{Front}}");
    assert_eq!(f.call("create_note_type",v).unwrap_err().code,"invalid_input");
    let mut v=draft();v["kind"]=json!("cloze");
    assert_eq!(f.call("create_note_type",v.clone()).unwrap_err().code,"invalid_input");
    v["templates"][0]["front"]=json!("{{cloze:Front}}");v["templates"][0]["back"]=json!("{{cloze:Front}}");
    f.call("create_note_type",v).unwrap();
    let mut v=draft();v["name"]=json!("\"Cafe\u{301}\"");v["fields"][0]["name"]=json!("  # Fr:o{n}t\"");
    let r=f.call("create_note_type",v).unwrap();
    assert_eq!(r["readback"]["name"],"Café");assert_eq!(r["readback"]["fields"][0]["name"],"Front");
    let mut v=draft();v["name"]=json!("CAFÉ");
    assert_eq!(f.call("create_note_type",v).unwrap()["readback"]["name"],"CAFÉ+");
}

#[test]
fn option_edits_preserve_all_unknowns_unedited_bytes_and_template_metadata() {
    let f=Fixture::new();let mid=f.create_type();let id=mid.parse::<i64>().unwrap();
    let nt=read::notetype(&f.c,id).unwrap();
    f.c.execute("UPDATE notetypes SET config=?1 WHERE id=?2",params![unknown(&nt.config),id]).unwrap();
    f.c.execute("UPDATE fields SET config=?1 WHERE ntid=?2 AND ord=0",params![unknown(&nt.fields[0].config),id]).unwrap();
    f.c.execute("UPDATE templates SET config=?1,mtime_secs=77,usn=17 WHERE ntid=?2 AND ord=0",params![unknown(&nt.templates[0].config),id]).unwrap();
    let before=read::notetype(&f.c,id).unwrap();
    f.note(id,1,true);let note=read::stored_note(&f.c,1).unwrap().unwrap();
    let card:Vec<u8>=f.c.query_row("SELECT CAST(data AS BLOB) FROM cards",[],|r|r.get(0)).unwrap();
    let r=f.call("update_note_type",json!({"note_type_id":mid,"css":".card { font-size: 19px; }",
        "fields":[{"ordinal":0,"font_size":22,"rtl":true}],"templates":[{"ordinal":0,"browser_font_size":13}]})).unwrap();
    assert_eq!(r["changed"],1);assert_eq!(r["counts"]["cards_created"],0);
    let after=read::notetype(&f.c,id).unwrap();
    let actual=(after.config.other(),after.config.unknown_fields(),
        after.fields[0].config.other(),after.fields[0].config.unknown_fields(),
        after.templates[0].config.other(),after.templates[0].config.unknown_fields());
    let expected=(before.config.other(),before.config.unknown_fields(),
        before.fields[0].config.other(),before.fields[0].config.unknown_fields(),
        before.templates[0].config.other(),before.templates[0].config.unknown_fields());
    assert_eq!(actual,expected);
    assert_eq!(after.fields[1].config.to_bytes(),before.fields[1].config.to_bytes());
    assert_eq!(after.templates[1].config.to_bytes(),before.templates[1].config.to_bytes());
    assert_eq!((after.templates[0].mtime.0,after.templates[0].usn.0),(77,17));
    let after_note=read::stored_note(&f.c,1).unwrap().unwrap();assert_eq!(note.fields,after_note.fields);assert_eq!(note.modified,after_note.modified);
    assert_eq!(f.c.query_row::<Vec<u8>,_,_>("SELECT CAST(data AS BLOB) FROM cards",[],|r|r.get(0)).unwrap(),card);
    let snapshot=f.snapshot();let stamp=f.stamp();
    let r=f.call("update_note_type",json!({"note_type_id":mid,"fields":[{"ordinal":0,"font_size":22,"rtl":true}]})).unwrap();
    assert_eq!(r["changed"],0);assert_eq!(r["unchanged"],1);assert_eq!(f.stamp(),stamp);assert_eq!(f.snapshot(),snapshot);
}

#[test]
fn simultaneous_field_swap_rewrites_once_preserves_notes_and_updates_requirements() {
    let f=Fixture::new();let mid=f.create_type();let id=mid.parse::<i64>().unwrap();f.note(id,1,true);
    let before=read::stored_note(&f.c,1).unwrap().unwrap();
    f.call("update_note_type",json!({"note_type_id":mid,"templates":[{"ordinal":0,
        "front":"{{Front}}<!--{{Front}}-->","back":"{{text:Back}} {{#Front}}{{Back}}{{/Front}}",
        "browser_front":"{{=<% %>=}}<%Front%>","browser_back":"{{Back}}"}]})).unwrap();
    let r=f.call("update_note_type",json!({"note_type_id":mid,"fields":[{"ordinal":0,"name":"Back"},{"ordinal":1,"name":"Front"}]})).unwrap();
    assert_eq!(r["readback"]["fields"][0]["name"],"Back");assert_eq!(r["readback"]["fields"][1]["name"],"Front");
    let nt=read::notetype(&f.c,id).unwrap();
    let template=&nt.templates[0].config;
    let actual=(template.q_format.as_str(),template.a_format.as_str(),
        template.q_format_browser.as_str(),template.a_format_browser.as_str(),nt.config.reqs[0].field_ords.as_slice());
    let expected=("{{Back}}<!--{{Front}}-->","{{text:Front}} {{#Back}}{{Front}}{{/Back}}",
        "{{=<% %>=}}<%Back%>","{{Front}}",[0].as_slice());
    assert_eq!(actual,expected);
    let after=read::stored_note(&f.c,1).unwrap().unwrap();assert_eq!(before.fields,after.fields);assert_eq!(before.modified,after.modified);
    assert_eq!(f.stamp().2,1);
}

#[test]
fn front_edit_generates_only_missing_cards_and_keeps_cardless_notes_and_history() {
    let f=Fixture::new();let mid=f.create_type();let id=mid.parse::<i64>().unwrap();f.note(id,1,true);f.note(id,2,false);
    let scheduling="SELECT due,ivl,reps,lapses,flags,data,mod,usn FROM cards WHERE id=9001";
    let original=f.c.query_row(scheduling,[],row_values::<rusqlite::types::Value>).unwrap();
    f.c.execute("INSERT INTO revlog VALUES(500,9001,0,3,10,7,2500,100,1)",[]).unwrap();
    let r=f.call("update_note_type",json!({"note_type_id":mid,"templates":[{"ordinal":1,"front":"{{Back}}"}]})).unwrap();
    assert_eq!(r["counts"]["cards_created"],1);assert_eq!(r["affected"]["card_ids"].as_array().unwrap().len(),1);
    assert_eq!(f.c.query_row::<i64,_,_>("SELECT count(*) FROM cards WHERE nid=2",[],|r|r.get(0)).unwrap(),0);
    assert_eq!(f.c.query_row::<i64,_,_>("SELECT count(*) FROM revlog",[],|r|r.get(0)).unwrap(),1);
    let after=f.c.query_row(scheduling,[],row_values::<rusqlite::types::Value>).unwrap();
    assert_eq!(original,after);
    let stamp=f.stamp();assert_eq!(f.call("update_note_type",json!({"note_type_id":mid,"templates":[{"ordinal":1,"front":"{{Back}}"}]})).unwrap()["changed"],0);assert_eq!(f.stamp(),stamp);
}

#[test]
fn preview_replays_identical_result_and_generation_failure_rolls_back_parent_save() {
    let f=Fixture::new();let baseline=f.snapshot();
    let preview=f.call_with("create_note_type",draft(),false,&Runtime::new(100_000)).unwrap();
    assert_eq!(f.snapshot(),baseline);
    let applied=f.call_with("create_note_type",draft(),true,&Runtime::new(100_000)).unwrap();
    assert_eq!(preview,applied);
    let mid=applied["readback"]["note_type_id"].as_str().unwrap();let id=mid.parse().unwrap();f.note(id,1,true);
    let mut p=DeckConfigMessage::builtin_defaults();p.new_card_insert_order=1;
    f.c.execute("UPDATE deck_config SET config=?1 WHERE id=1",[ProtoBlob::new(p).to_bytes().as_ref()]).unwrap();
    let before=f.snapshot();
    let runtime=Runtime {fail_positions:true,..Runtime::new(200_000)};
    let r=f.call_with("update_note_type",json!({"note_type_id":mid,"templates":[{"ordinal":1,"front":"{{Back}}"}]}),true,&runtime);
    assert_eq!(r.unwrap_err().code,"unsupported_collection");assert_eq!(f.snapshot(),before);
}

#[test]
fn preset_create_clone_edit_and_assignment_keep_unknowns_and_report_shared_impact() {
    let f=Fixture::new();f.deck(2,1);f.deck(3,77);
    let original=ProtoBlob::new(DeckConfigMessage::builtin_defaults());let mut raw=unknown(&original);
    raw.extend_from_slice(&[0x1a,4]);raw.extend_from_slice(&1.25f32.to_le_bytes());
    raw.extend_from_slice(&[0x2a,4]);raw.extend_from_slice(&2.5f32.to_le_bytes());
    f.c.execute("UPDATE deck_config SET config=?1 WHERE id=1",[&raw]).unwrap();
    let r=f.call("manage_presets",json!({"mode":"update","preset_id":"1","settings":{"new_per_day":35,"learn_steps":"2s 20s 3h","bury_new":true}})).unwrap();
    assert_eq!(r["affected"]["deck_ids"],json!(["1","2","3"]));assert_eq!(r["counts"]["decks_using_preset"],3);
    let cfg:Vec<u8>=f.c.query_row("SELECT config FROM deck_config WHERE id=1",[],|r|r.get(0)).unwrap();
    let before=blob::<DeckConfigMessage>(&raw).unwrap();let after=blob::<DeckConfigMessage>(&cfg).unwrap();
    let actual=(after.other(),after.unknown_fields(),after.fsrs_params_4(),after.fsrs_params_5());
    let expected=(before.other(),before.unknown_fields(),before.fsrs_params_4(),before.fsrs_params_5());
    assert_eq!(actual,expected);
    assert_eq!(after.learn_steps,vec![(2.0f64/60.0) as f32,(20.0f64/60.0) as f32,180.0]);
    let clone=f.call("manage_presets",json!({"mode":"clone","source_preset_id":"1","name":"Cloned preset"})).unwrap();
    let pid=clone["readback"]["preset_id"].as_str().unwrap();
    let cloned:Vec<u8>=f.c.query_row("SELECT config FROM deck_config WHERE id=?1",[pid],|r|r.get(0)).unwrap();assert_eq!(cfg,cloned);
    let assign=f.call("manage_presets",json!({"mode":"assign","preset_id":pid,"deck_ids":["2","1"]})).unwrap();
    assert_eq!(assign["counts"]["decks_changed"],2);assert_eq!(assign["readback"][0]["deck_id"],"2");
    let snapshot=f.snapshot();
    let repeat=f.call("manage_presets",json!({"mode":"assign","preset_id":pid,"deck_ids":["2","1"]})).unwrap();
    assert_eq!(repeat["changed"],0);assert_eq!(repeat["unchanged"],2);assert_eq!(f.snapshot(),snapshot);
    let created=f.call("manage_presets",json!({"mode":"create","name":"Fresh"})).unwrap();
    let p:Vec<u8>=f.c.query_row("SELECT config FROM deck_config WHERE id=?1",[created["readback"]["preset_id"].as_str().unwrap()],|r|r.get(0)).unwrap();
    assert_eq!(blob::<DeckConfigMessage>(&p).unwrap().fsrs_params_6().len(),21);
    assert_eq!(f.stamp().2,1);
}

#[test]
fn preset_allocation_refuses_dangling_live_deck_references_without_adoption() {
    // Cover I2's free timestamp and maximum+1 paths and I3's capped gap path,
    // including IDs that cannot be represented exactly as JSON numbers.
    for now in [100_000i64,9_007_199_254_740_993] {
        for allocation in 0..3 {
            for mode in ["create","clone"] {
                for populated in [false,true] {
                    let f=Fixture::new();
                    let candidate=if allocation==0 { now } else {
                        f.c.execute("INSERT INTO deck_config SELECT ?1,'Occupied timestamp',0,0,config FROM deck_config WHERE id=1",[now]).unwrap();
                        if allocation==2 {
                            f.c.execute("INSERT INTO deck_config SELECT ?1,'Future preset',0,0,config FROM deck_config WHERE id=1",[now+86_400_000]).unwrap();
                        }
                        now+1
                    };
                    f.deck(2,candidate);
                    if populated {
                        let mid=f.create_type();f.note(mid.parse().unwrap(),1,true);
                        f.c.execute("UPDATE cards SET did=2 WHERE id=9001",[]).unwrap();
                    }
                    assert_eq!(write::allocate(&f.c,"deck_config",now).unwrap(),candidate);
                    let args=if mode=="create" { json!({"mode":mode,"name":"Unassigned"}) }
                        else { json!({"mode":mode,"name":"Unassigned","source_preset_id":"1"}) };
                    let before=f.snapshot();
                    for commit in [false,true] {
                        let error=f.call_with("manage_presets",args.clone(),commit,&Runtime::new(now)).unwrap_err();
                        assert_eq!(error.code,"unsupported_collection","{mode}/{allocation}/{populated}/{commit}");
                        assert_eq!(f.snapshot(),before);
                    }
                }
            }
        }
    }
}

#[test]
fn unassigned_presets_keep_unrelated_dangling_decks_and_filtered_cards_unchanged() {
    for mode in ["create","clone"] {
        let f=Fixture::new();let mid=f.create_type();f.note(mid.parse().unwrap(),1,true);
        f.deck(2,77);
        let filtered=ProtoBlob::new(DeckKindMessage::new(DeckKind::Filtered(FilteredDeck::default())));
        f.c.execute("UPDATE decks SET kind=?1 WHERE id=1",[filtered.to_bytes().as_ref()]).unwrap();
        f.c.execute("UPDATE cards SET odid=2 WHERE id=9001",[]).unwrap();
        f.c.execute("INSERT INTO revlog VALUES(500,9001,0,3,10,7,2500,100,1)",[]).unwrap();
        let before=f.snapshot();let stamps=f.stamp();
        let args=if mode=="create" { json!({"mode":mode,"name":"Unassigned"}) }
            else { json!({"mode":mode,"name":"Unassigned","source_preset_id":"1"}) };
        let r=f.call("manage_presets",args).unwrap();
        assert_eq!(r["readback"]["preset_id"],"100000");
        assert_eq!(r["affected"]["deck_ids"],json!([]));assert_eq!(r["counts"]["decks_changed"],0);
        assert_eq!(f.stamp(),(stamps.0+1,stamps.1+1,stamps.2));
        // Remove only the new preset and restore the collection stamps so a
        // complete snapshot proves no implicit assignment or scheduling edit.
        f.c.execute("DELETE FROM deck_config WHERE id=100000",[]).unwrap();
        f.c.execute("UPDATE col SET mod=?1,usn=?2",params![stamps.0,stamps.1]).unwrap();
        assert_eq!(f.snapshot(),before);
    }
}

#[test]
fn malformed_steps_and_partial_assignment_do_not_publish_any_changes() {
    let f=Fixture::new();
    let before=f.snapshot();
    for text in ["0m","-5","5x","1.5m","1M","2147483649s","99999999999999999999999999d"] {
        assert_eq!(f.call("manage_presets",json!({"mode":"update","preset_id":"1","settings":{"learn_steps":text}})).unwrap_err().code,"invalid_input");assert_eq!(f.snapshot(),before);
    }
    let r=f.call("manage_presets",json!({"mode":"assign","preset_id":"1","deck_ids":["1","999"]}));
    assert_eq!(r.unwrap_err().code,"not_found");assert_eq!(f.snapshot(),before);
}

#[test]
fn deck_override_changes_retain_today_values_and_clear_explicitly() {
    let f=Fixture::new();
    let d=read::deck(&f.c,1).unwrap().unwrap();let mut kind=d.kind;
    if let DeckKind::Normal(n)=&mut kind.kind {
        let mut day=DayLimit::default();day.limit=8;day.today=5;n.new_limit_today=Some(day);
    }
    f.c.execute("UPDATE decks SET kind=?1 WHERE id=1",[kind.to_bytes().as_ref()]).unwrap();
    let r=f.call("update_deck_options",json!({"deck_id":"1","scope":"deck","settings":{"new_limit":30,"desired_retention":0.92}})).unwrap();
    assert_eq!(r["readback"]["new_limit"],30);assert_eq!(r["readback"]["new_limit_today"],json!({"limit":8,"day":5}));
    let r=f.call("update_deck_options",json!({"deck_id":"1","scope":"deck","clear":["new_limit","desired_retention"]})).unwrap();
    assert!(r["readback"]["new_limit"].is_null());assert!(r["readback"]["desired_retention"].is_null());
    assert_eq!(r["readback"]["new_limit_today"],json!({"limit":8,"day":5}));
    let before=f.snapshot();
    assert_eq!(f.call("update_deck_options",json!({"deck_id":"1","scope":"preset","preset_id":"999","settings":{"new_per_day":1}})).unwrap_err().code,"conflict");assert_eq!(f.snapshot(),before);
}

#[test]
fn preferences_materialize_defaults_keep_omitted_seconds_and_preserve_unrelated_bytes() {
    let f=Fixture::new();
    f.c.execute("INSERT INTO config VALUES('private-opaque',8,9,?1)",[b"\xff\0generated".as_slice()]).unwrap();
    let r=f.call("update_scheduling_preferences",json!({"load_balancer_enabled":true})).unwrap();
    assert_eq!(r["changed"],2);assert_eq!(config(&f.c,"collapseTime").unwrap(),Some(json!(1200)));
    let before=f.snapshot();assert_eq!(f.call("update_scheduling_preferences",json!({"load_balancer_enabled":true})).unwrap()["changed"],0);assert_eq!(f.snapshot(),before);
    f.c.execute("UPDATE config SET val=?1 WHERE key='collapseTime'",[b" 333 ".as_slice()]).unwrap();
    f.call("update_scheduling_preferences",json!({"load_balancer_enabled":false})).unwrap();
    assert_eq!(f.c.query_row::<Vec<u8>,_,_>("SELECT val FROM config WHERE key='collapseTime'",[],|r|r.get(0)).unwrap(),b" 333 ");
    f.c.execute("UPDATE config SET val='false' WHERE key='loadBalancerEnabled'",[]).unwrap();
    f.call("update_scheduling_preferences",json!({"learn_ahead_minutes":2})).unwrap();
    assert_eq!(config(&f.c,"loadBalancerEnabled").unwrap(),Some(json!(true)));
    assert_eq!(config(&f.c,"collapseTime").unwrap(),Some(json!(120)));
    assert_eq!(f.c.query_row::<Vec<u8>,_,_>("SELECT val FROM config WHERE key='private-opaque'",[],|r|r.get(0)).unwrap(),b"\xff\0generated");
}

#[test]
fn work_caps_and_oversized_request_refuse_without_writes() {
    let f=Fixture::new();let mid=f.create_type();let id=mid.parse().unwrap();
    for nid in 1..=201 {f.note(id,nid,true);}
    let baseline=f.snapshot();
    let error=f.call("update_note_type",json!({"note_type_id":mid,"templates":[{"ordinal":1,"front":"{{Back}}"}]})).unwrap_err();
    assert_eq!(error.code,"result_too_large");assert_eq!(error.mcp_size,Some((201,200,"notes")));assert_eq!(f.snapshot(),baseline);
    for id in 2..=201 {f.deck(id,1);}
    let baseline=f.snapshot();
    assert_eq!(f.call("manage_presets",json!({"mode":"update","preset_id":"1","settings":{"new_per_day":30}})).unwrap_err().code,"result_too_large");assert_eq!(f.snapshot(),baseline);
    for args in [json!({"mode":"create","name":"Too many decks"}),json!({"mode":"clone","name":"Too many decks","source_preset_id":"1"})] {
        assert_eq!(f.call("manage_presets",args).unwrap_err().code,"result_too_large");assert_eq!(f.snapshot(),baseline);
    }
    assert_eq!(f.call("update_note_type",json!({"note_type_id":mid,"css":"x".repeat(super::super::MAX_REQUEST_BYTES)})).unwrap_err().code,"invalid_input");assert_eq!(f.snapshot(),baseline);
}

#[test]
fn inert_template_rewrite_and_legacy_requirements_vectors() {
    let map=std::collections::BTreeMap::from([("Front".into(),"Question".into()),("Back".into(),"Response".into())]);
    for (before,after,front,cloze) in [
        ("{{text:Front}} / {{Back}}","{{text:Question}} / {{Response}}",true,false),
        ("{{#Front}}{{Back}}{{/Front}}","{{#Question}}{{Response}}{{/Question}}",true,false),
        ("<!--{{Front}}-->{{Back}}","<!--{{Front}}-->{{Response}}",true,false),
        ("{{=<% %>=}}<%Front%>","{{=<% %>=}}<%Question%>",true,false),
        ("{{#Front}}plain{{/Front}}","{{#Question}}plain{{/Question}}{{Question}}",true,false),
        ("{{Front}}{{#Back}}","{{Front}}{{#Back}}",true,false),
        ("{{Front}}","{{Question}}{{cloze:Question}}",false,true),
    ] {
        assert_eq!(syntax::rewrite(before,&map,front,cloze,"Question").unwrap(),after);
    }
    let f=Fixture::new();let mid=f.create_type();let id=mid.parse().unwrap();
    for (front,kind,ords) in [("{{Front}}",1,vec![0]),("{{#Reverse}}{{Back}}{{/Reverse}}",2,vec![1,2]),("{{^Front}}{{Front}}{{/Front}}",1,vec![0]),("{{#Front}}literal{{/Front}}",0,vec![])] {
        let mut nt=read::notetype(&f.c,id).unwrap();nt.templates[0].config.q_format=front.into();
        syntax::requirements(&mut nt).unwrap();assert_eq!(nt.config.reqs[0].kind,kind);assert_eq!(nt.config.reqs[0].field_ords,ords);
    }
}

#[test]
fn scheduling_dependent_edits_are_withheld_for_populated_and_filtered_home_decks() {
    let f=Fixture::new();let mid=f.create_type();f.note(mid.parse().unwrap(),1,true);
    // Retention needs recomputation only for non-New cards with history.
    f.c.execute("INSERT INTO revlog VALUES(500,9001,0,3,10,7,2500,100,1)",[]).unwrap();
    f.deck(2,1);
    let filtered=ProtoBlob::new(DeckKindMessage::new(DeckKind::Filtered(FilteredDeck::default())));
    f.c.execute("UPDATE decks SET kind=?1 WHERE id=2",[filtered.to_bytes().as_ref()]).unwrap();
    f.c.execute("UPDATE cards SET did=2,odid=1 WHERE id=9001",[]).unwrap();
    let new=f.call("manage_presets",json!({"mode":"create","name":"Another"})).unwrap();
    let preset=new["readback"]["preset_id"].as_str().unwrap();
    let before=f.snapshot();
    for (name,args) in [
        ("manage_presets",json!({"mode":"update","preset_id":"1","settings":{"learn_steps":"2m"}})),
        ("manage_presets",json!({"mode":"update","preset_id":"1","settings":{"new_card_insert_order":1}})),
        ("manage_presets",json!({"mode":"update","preset_id":"1","settings":{"desired_retention":0.95}})),
        ("manage_presets",json!({"mode":"assign","preset_id":preset,"deck_ids":["1"]})),
        ("update_deck_options",json!({"deck_id":"1","scope":"deck","settings":{"desired_retention":0.92}})),
    ] {
        assert_eq!(f.call(name,args).unwrap_err().code,"unsupported_collection");assert_eq!(f.snapshot(),before);
    }
    // Limits and harmless preset presentation/options are real supported
    // incremental edits even when cards use the preset.
    let changed=f.call("manage_presets",json!({"mode":"update","preset_id":"1","settings":{"new_per_day":25,"bury_new":true}})).unwrap();
    assert_eq!(changed["changed"],1);
}

#[test]
fn g9_complete_note_shortcut_and_empty_front_rename_fallback() {
    let f=Fixture::new();let mid=f.create_type();let id=mid.parse().unwrap();f.note(id,1,true);
    // G9's shortcut is by card count, not expected ordinal membership.
    f.c.execute("INSERT INTO cards SELECT 9002,nid,did,7,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM cards WHERE id=9001",[]).unwrap();
    f.c.execute("UPDATE notes SET flds='foreign field-count mismatch' WHERE id=1",[]).unwrap();
    let result=f.call("update_note_type",json!({"note_type_id":mid,"templates":[{"ordinal":1,"front":"{{Back}}"}]})).unwrap();
    assert_eq!(result["counts"]["cards_created"],0);assert_eq!(result["counts"]["notes_examined"],1);
    let map=std::collections::BTreeMap::from([("Front".into(),"Question".into())]);
    assert_eq!(syntax::rewrite("",&map,true,false,"Question").unwrap(),"{{Question}}");
    assert_eq!(syntax::rewrite("",&map,false,true,"Question").unwrap(),"{{cloze:Question}}");
}

#[test]
fn front_edit_skips_complete_and_cardless_notes_before_candidate_cap_and_reaches_late_incomplete_note() {
    let f=Fixture::new();let mid=f.create_type();let id=mid.parse().unwrap();
    for nid in 1..=225 {f.note(id,nid,true);}
    f.c.execute_batch("INSERT INTO cards SELECT id+10000,nid,did,7,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM cards;
        UPDATE notes SET flds='foreign field-count mismatch';").unwrap();
    f.note(id,226,false);
    f.c.execute("UPDATE notes SET flds='also skipped' WHERE id=226",[]).unwrap();
    let front=format!("{{{{Back}}}}{}","x".repeat(492));assert_eq!(front.len(),500);
    let patch=json!({"note_type_id":mid,"templates":[{"ordinal":1,"front":front}]});
    let before=f.snapshot();
    let preview=f.call_with("update_note_type",patch.clone(),false,&Runtime::new(200_000)).unwrap();
    assert_eq!(preview["counts"]["notes_examined"],226);assert_eq!(preview["counts"]["cards_created"],0);
    assert_eq!(f.snapshot(),before);
    // The scan must reach an incomplete note after more than 200 skips.
    f.note(id,227,true);
    let result=f.call("update_note_type",patch).unwrap();
    assert_eq!(result["counts"]["notes_examined"],227);assert_eq!(result["counts"]["cards_created"],1);
    assert_eq!(read::notetype(&f.c,id).unwrap().templates[1].config.q_format,front);
    assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE nid=226",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE nid=227 AND ord=1",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE data='opaque card'",[],|r|r.get::<_,i64>(0)).unwrap(),451);
}

#[test]
fn regeneration_counts_all_225_generating_notes_and_refuses_atomically_for_standard_and_cloze() {
    for cloze in [false,true] {
        let f=Fixture::new();let created=f.call("create_note_type",if cloze {cloze_draft()} else {draft()}).unwrap();
        let mid=created["readback"]["note_type_id"].as_str().unwrap();let id=mid.parse().unwrap();
        for nid in 1..=225 {f.note(id,nid,true);}
        if cloze {f.c.execute("UPDATE notes SET flds=?1",["{{c1::prompt}} {{c2::answer}}\u{1f}\u{1f}"]).unwrap();}
        // Every note genuinely needs ordinal 1, including cloze notes with as
        // many existing cards as templates. Count them all before any save.
        let front=if cloze {"{{cloze:Front}}!"} else {"{{Back}}!"};
        let before=f.snapshot();
        let error=f.call("update_note_type",json!({"note_type_id":mid,"templates":[{"ordinal":if cloze {0} else {1},"front":front}]})).unwrap_err();
        assert_eq!(error.code,"result_too_large");assert_eq!(error.mcp_size,Some((225,200,"notes")));
        assert_eq!(f.snapshot(),before);
    }
}

#[test]
fn front_edit_accepts_225_optional_reverse_or_cloze_notes_requiring_no_new_cards() {
    for cloze in [false,true] {
        let f=Fixture::new();let created=f.call("create_note_type",if cloze {cloze_draft()} else {draft()}).unwrap();
        let mid=created["readback"]["note_type_id"].as_str().unwrap();let id=mid.parse().unwrap();
        for nid in 1..=225 {f.note(id,nid,true);}
        if cloze {
            f.c.execute("UPDATE notes SET flds=?1",["{{c1::prompt}}\u{1f}answer\u{1f}"]).unwrap();
            // Imported fronts would exceed 100 MiB across these 225 notes if
            // charged. Cloze generation reads fields, never template fronts.
            for ord in 0..8i64 {
                let mut config=meguri_model::proto::notetype::TemplateConfig::default();
                let prefix="{{cloze:Front}}";
                config.q_format=format!("{prefix}{}",char::from(b'a'+ord as u8).to_string().repeat(60*1024-prefix.len()));
                config.a_format=prefix.into();
                f.c.execute("INSERT OR REPLACE INTO templates VALUES(?1,?2,?3,0,0,?4)",params![id,ord,format!("Generated cloze {ord}"),ProtoBlob::new(config).to_bytes().as_ref()]).unwrap();
            }
        }
        let front=if cloze {format!("{{{{cloze:Front}}}}{}!","a".repeat(60*1024-"{{cloze:Front}}".len()-1))} else {"{{#Reverse}}{{Back}}{{/Reverse}}!".into()};
        let patch=json!({"note_type_id":mid,"templates":[{"ordinal":if cloze {0} else {1},"front":front}]});
        let before=f.snapshot();
        let preview=f.call_with("update_note_type",patch.clone(),false,&Runtime::new(100_000)).unwrap();
        assert_eq!(preview["counts"]["notes_examined"],225);assert_eq!(preview["counts"]["cards_created"],0);
        assert_eq!(f.snapshot(),before);
        assert_eq!(f.call("update_note_type",patch).unwrap(),preview);
        assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE data='opaque card'",[],|r|r.get::<_,i64>(0)).unwrap(),225);
        // A later generating note still gets its missing card after all skips.
        f.note(id,226,true);
        let fields=if cloze {"{{c1::prompt}} {{c2::answer}}\u{1f}answer\u{1f}"} else {"prompt\u{1f}answer\u{1f}yes"};
        f.c.execute("UPDATE notes SET flds=?1 WHERE id=226",[fields]).unwrap();
        let result=f.call("update_note_type",json!({"note_type_id":mid,"templates":[{"ordinal":if cloze {0} else {1},"front":format!("{front}!")}]})).unwrap();
        assert_eq!(result["counts"]["notes_examined"],226);assert_eq!(result["counts"]["cards_created"],1);
        assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE nid=226 AND ord=1",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    }
}

#[test]
fn regeneration_front_work_is_bounded_even_when_no_notes_need_cards() {
    for overflow in [false,true] {
        let f=Fixture::new();let mid=f.create_type();let id=mid.parse().unwrap();
        // Two 64 KiB fronts reach exactly 100 MiB after 800 evaluations.
        let first=format!("{{{{Front}}}}{}","x".repeat(MAX_TEXT-9));
        let reverse="{{#Reverse}}{{Back}}{{/Reverse}}";
        let second=format!("{reverse}{}","y".repeat(MAX_TEXT-reverse.len()));
        let count=800+i64::from(overflow);
        for nid in 1..=count {f.note(id,nid,true);}
        let before=f.snapshot();
        let result=f.call_with("update_note_type",json!({"note_type_id":mid,"templates":[{"ordinal":0,"front":first},{"ordinal":1,"front":second}]}),false,&Runtime::new(100_000));
        if overflow {
            let error=result.unwrap_err();assert_eq!(error.code,"result_too_large");
            assert_eq!(error.mcp_size,Some((801*2*MAX_TEXT as u64,100*1024*1024,"bytes")));
        } else {
            let result=result.unwrap();assert_eq!(result["counts"]["notes_examined"],800);assert_eq!(result["counts"]["cards_created"],0);
        }
        assert_eq!(f.snapshot(),before);
    }
}

#[test]
fn regeneration_scan_is_bounded_even_when_all_notes_are_cardless() {
    let f=Fixture::new();let mid=f.create_type();let id=mid.parse().unwrap();
    for nid in 1..=10_000 {f.note(id,nid,false);}
    let result=f.call("update_note_type",json!({"note_type_id":mid,"templates":[{"ordinal":0,"front":"{{Front}}!"}]})).unwrap();
    assert_eq!(result["counts"]["notes_examined"],10_000);assert_eq!(result["counts"]["cards_created"],0);
    f.note(id,10_001,false);let before=f.snapshot();
    let error=f.call("update_note_type",json!({"note_type_id":mid,"templates":[{"ordinal":0,"front":"{{Front}}!!"}]})).unwrap_err();
    assert_eq!(error.mcp_size,Some((10_001,10_000,"notes")));assert_eq!(f.snapshot(),before);
}

#[test]
fn regeneration_byte_caps_report_measurements_and_leave_edits_unapplied() {
    for case in ["content","record","work"] {
        let f=Fixture::new();let mid=f.create_type();let id=mid.parse().unwrap();
        let count=if case=="work" {17} else {1};
        for nid in 1..=count {f.note(id,nid,true);}
        let (actual,limit)=match case {
            "record"=>{
                f.c.execute("UPDATE notes SET data=?1",["x".repeat(super::super::MAX_OBJECT_BYTES)]).unwrap();
                let actual:i64=f.c.query_row("SELECT octet_length(guid)+octet_length(tags)+octet_length(flds)+octet_length(sfld)+octet_length(data) FROM notes WHERE id=1",[],|r|r.get(0)).unwrap();
                (u64::try_from(actual).unwrap(),super::super::MAX_OBJECT_BYTES as u64)
            },
            _=>{
                let size=super::super::MAX_RECORD_BYTES+usize::from(case=="content");
                f.c.execute("UPDATE notes SET flds=?1",[format!("{}\u{1f}\u{1f}","x".repeat(size-2))]).unwrap();
                (size as u64*count as u64,if case=="work" {super::super::MAX_PAGE_WORK_BYTES} else {super::super::MAX_RECORD_BYTES} as u64)
            },
        };
        let before=f.snapshot();
        let error=f.call("update_note_type",json!({"note_type_id":mid,"templates":[{"ordinal":0,"front":"{{Front}}!"}]})).unwrap_err();
        assert_eq!(error.code,"result_too_large");assert_eq!(error.mcp_size,Some((actual,limit,"bytes")),"{case}");
        assert_eq!(f.snapshot(),before);
    }
}

#[test]
fn regeneration_sibling_caps_are_measured_before_any_edit() {
    for per_note in [true,false] {
        let f=Fixture::new();let mid=f.create_type();let id=mid.parse().unwrap();
        let notes=if per_note {1} else {3};let siblings=if per_note {2049} else {2048};
        for nid in 1..=notes {
            f.note(id,nid,true);
            f.c.execute("WITH RECURSIVE ids(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM ids WHERE n<?1)
                INSERT INTO cards SELECT ?2*100000+n,nid,did,n,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM ids,cards WHERE cards.id=?2+9000",
                params![siblings-1,nid]).unwrap();
        }
        let before=f.snapshot();
        let error=f.call("update_note_type",json!({"note_type_id":mid,"templates":[{"ordinal":0,"front":"{{Front}}!"}]})).unwrap_err();
        assert_eq!(error.mcp_size,Some(if per_note {(2049,2048,"cards")} else {(6144,4096,"cards")}));
        assert_eq!(f.snapshot(),before);
    }
}

#[test]
fn oversized_scalar_config_blobs_refuse_preferences_and_cur_model_with_rollback() {
    for key in ["collapseTime","loadBalancerEnabled","curModel"] {
        for clone in [false,true] {
            let f=Fixture::new();let source=f.create_type();
            let scalar=if key=="loadBalancerEnabled" {"true"} else {"333"};
            let padded=format!("{}{}\n", " ".repeat(1025),scalar).into_bytes();
            f.c.execute("INSERT OR REPLACE INTO config VALUES(?1,0,9,?2)",params![key,padded]).unwrap();
            let (tool,args)=if key=="curModel" {
                ("create_note_type",if clone {json!({"name":"Clone","source_note_type_id":source})} else {draft()})
            } else {
                ("update_scheduling_preferences",if clone {json!({"learn_ahead_minutes":2,"load_balancer_enabled":false})}
                    else {json!({"load_balancer_enabled":true})})
            };
            let before=f.snapshot();
            for commit in [false,true] {
                assert_eq!(f.call_with(tool,args.clone(),commit,&Runtime::new(100_000)).unwrap_err().code,"result_too_large");
                assert_eq!(f.snapshot(),before,"{key}/{clone}/{commit}");
            }
        }
    }
}

#[test]
fn config_sets_validate_existing_usn_even_for_equal_values_and_rollback_earlier_writes() {
    use rusqlite::types::Value as SqlValue;
    for bad in [SqlValue::Real(0.5),SqlValue::Text("unreadable".into()),SqlValue::Blob(vec![0])] {
        for key in ["collapseTime","loadBalancerEnabled","curModel"] {
            for equal in [false,true] {
                let f=Fixture::new();let source=f.create_type();
                f.call("update_scheduling_preferences",json!({"load_balancer_enabled":true})).unwrap();
                let candidate=write::allocate(&f.c,"notetypes",100_000).unwrap();
                let val=if key=="curModel" {serde_json::to_vec(&if equal {candidate} else {1}).unwrap()}
                    else if key=="collapseTime" {b"1200".to_vec()} else {b"true".to_vec()};
                f.c.execute("INSERT OR REPLACE INTO config VALUES(?1,?2,9,?3)",params![key,bad,val]).unwrap();
                // C3 can still read this value; only a set must read its USN.
                assert!(config(&f.c,key).unwrap().is_some());
                let (tool,args)=if key=="curModel" {
                    ("create_note_type",json!({"name":"Clone","source_note_type_id":source}))
                } else if equal {
                    ("update_scheduling_preferences",json!({"load_balancer_enabled":true}))
                } else {
                    ("update_scheduling_preferences",json!({"learn_ahead_minutes":2,"load_balancer_enabled":false}))
                };
                let before=f.snapshot();
                for commit in [false,true] {
                    assert_eq!(f.call_with(tool,args.clone(),commit,&Runtime::new(100_000)).unwrap_err().code,"unsupported_collection");
                    assert_eq!(f.snapshot(),before,"{key}/{equal}/{commit}");
                }
            }
        }
    }
    // R1 accepts the full INTEGER range, including values outside i32.
    for usn in [i64::MIN,2_147_483_648,4_294_967_297,i64::MAX] {
        let f=Fixture::new();
        f.call("update_scheduling_preferences",json!({"load_balancer_enabled":true})).unwrap();
        f.c.execute("UPDATE config SET usn=?1",[usn]).unwrap();
        let before=f.snapshot();
        assert_eq!(f.call("update_scheduling_preferences",json!({"load_balancer_enabled":true})).unwrap()["changed"],0);
        assert_eq!(f.snapshot(),before);
        assert_eq!(f.call("update_scheduling_preferences",json!({"load_balancer_enabled":false})).unwrap()["changed"],1);
    }
}

#[test]
fn preset_settings_compare_effective_defaults_and_write_all_v3_bounds() {
    for retention in [0.0,f32::NAN,f32::INFINITY,f32::NEG_INFINITY] {
        let f=Fixture::new();let mid=f.create_type();f.note(mid.parse().unwrap(),1,true);
        let mut cfg=DeckConfigMessage::builtin_defaults();
        cfg.desired_retention=retention;cfg.historical_retention=f32::NAN;
        cfg.initial_ease=f32::NAN;cfg.hard_multiplier=f32::INFINITY;
        cfg.reviews_per_day=10_000;cfg.maximum_review_interval=0;
        let raw=unknown(&ProtoBlob::new(cfg));
        f.c.execute("UPDATE deck_config SET config=?1",[&raw]).unwrap();
        let before=f.snapshot();
        for (tool,args) in [
            ("manage_presets",json!({"mode":"update","preset_id":"1","settings":{"desired_retention":0.9}})),
            ("update_deck_options",json!({"deck_id":"1","scope":"preset","preset_id":"1","settings":{"historical_retention":0.9}})),
        ] {
            let r=f.call(tool,args).unwrap();assert_eq!(r["changed"],0);assert_eq!(f.snapshot(),before);
            assert!((r["readback"]["settings"]["desired_retention"].as_f64().unwrap()-0.9).abs()<0.000001);
            assert_eq!(r["readback"]["settings"]["reviews_per_day"],200);
        }
        let result=f.call("manage_presets",json!({"mode":"update","preset_id":"1","settings":{"new_per_day":25}})).unwrap();
        assert_eq!(result["changed"],1);
        let saved:Vec<u8>=f.c.query_row("SELECT config FROM deck_config WHERE id=1",[],|r|r.get(0)).unwrap();
        let saved=blob::<DeckConfigMessage>(&saved).unwrap();let original=blob::<DeckConfigMessage>(&raw).unwrap();
        let actual=(saved.desired_retention,saved.historical_retention,saved.initial_ease,saved.hard_multiplier,
            saved.reviews_per_day,saved.maximum_review_interval,saved.other(),saved.unknown_fields());
        let expected=(0.9,0.9,2.5,1.2,200,36500,original.other(),original.unknown_fields());
        assert_eq!(actual,expected);
    }
}

#[test]
fn preset_rename_and_clone_keep_raw_bounds_but_readback_uses_effective_values() {
    let f=Fixture::new();let cfg=unknown(&ProtoBlob::new(DeckConfigMessage::default()));
    f.c.execute("UPDATE deck_config SET config=?1",[&cfg]).unwrap();
    for args in [json!({"mode":"rename","preset_id":"1","name":"Renamed"}),
        json!({"mode":"clone","source_preset_id":"1","name":"Clone"})] {
        let r=f.call("manage_presets",args).unwrap();
        let raw:Vec<u8>=f.c.query_row("SELECT config FROM deck_config WHERE id=?1",[r["readback"]["preset_id"].as_str().unwrap()],|r|r.get(0)).unwrap();
        assert_eq!(raw,cfg);assert_eq!(r["readback"]["settings"]["maximum_review_interval"],36500);
    }
}

#[test]
fn nonfinite_unbounded_readback_refuses_and_rolls_back() {
    for value in [f32::NAN,f32::INFINITY,f32::NEG_INFINITY] {
        for field in 0..4 {
            let f=Fixture::new();let mut cfg=DeckConfigMessage::builtin_defaults();
            match field {0=>cfg.learn_steps=vec![value],1=>cfg.relearn_steps=vec![value],
                2=>cfg.seconds_to_show_question=value,_=>cfg.seconds_to_show_answer=value}
            f.c.execute("UPDATE deck_config SET config=?1",[ProtoBlob::new(cfg).to_bytes().as_ref()]).unwrap();
            let before=f.snapshot();
            assert_eq!(f.call("manage_presets",json!({"mode":"update","preset_id":"1","settings":{"new_per_day":25}})).unwrap_err().code,"unsupported_collection");
            assert_eq!(f.snapshot(),before);
        }
        let f=Fixture::new();let mut d=read::deck(&f.c,1).unwrap().unwrap();
        if let DeckKind::Normal(n)=&mut d.kind.kind { n.desired_retention=Some(value); }
        f.c.execute("UPDATE decks SET kind=?1",[d.kind.to_bytes().as_ref()]).unwrap();
        let before=f.snapshot();
        for (tool,args) in [
            ("update_deck_options",json!({"deck_id":"1","scope":"deck","settings":{"new_limit":25}})),
            ("manage_presets",json!({"mode":"assign","preset_id":"1","deck_ids":["1"]})),
        ] {
            assert_eq!(f.call(tool,args).unwrap_err().code,"unsupported_collection");assert_eq!(f.snapshot(),before);
        }
        let r=f.call("update_deck_options",json!({"deck_id":"1","scope":"deck","clear":["desired_retention"]})).unwrap();
        assert_eq!(r["changed"],1);assert!(r["readback"]["desired_retention"].is_null());
    }
}

#[test]
fn clone_preserves_synced_field_and_template_names_without_normalizing_them() {
    let f=Fixture::new();let mid=f.create_type();let id=mid.parse::<i64>().unwrap();
    let nt=read::notetype(&f.c,id).unwrap();let mut template=nt.templates[0].config.clone();
    // Synced field names need not be NFC; templates reference exact spelling.
    let field="Cafe\u{301}";template.q_format=format!("{{{{{field}}}}}");
    f.c.execute("UPDATE fields SET name=?1 WHERE ntid=?2 AND ord=0",params![field,id]).unwrap();
    f.c.execute("UPDATE fields SET name=' # imported ' WHERE ntid=?1 AND ord=2",[id]).unwrap();
    f.c.execute("UPDATE templates SET name=?1,config=?2 WHERE ntid=?3 AND ord=0",params!["\"Cafe\u{301}\"",template.to_bytes().as_ref(),id]).unwrap();
    let mut reverse=nt.templates[1].config.clone();reverse.a_format=format!("{{{{{field}}}}}");
    reverse.q_format="{{Back}}".into();
    f.c.execute("UPDATE templates SET config=?1 WHERE ntid=?2 AND ord=1",params![reverse.to_bytes().as_ref(),id]).unwrap();
    let source=read::notetype(&f.c,id).unwrap();
    let r=f.call("create_note_type",json!({"name":"\"Clone\"","source_note_type_id":mid})).unwrap();
    let cloned=read::notetype(&f.c,r["readback"]["note_type_id"].as_str().unwrap().parse().unwrap()).unwrap();
    assert_eq!(cloned.name,"Clone");
    for (a,b) in source.fields.iter().zip(&cloned.fields) {assert_eq!(a.name,b.name);assert_eq!(a.config.to_bytes(),b.config.to_bytes());}
    for (a,b) in source.templates.iter().zip(&cloned.templates) {assert_eq!(a.name,b.name);assert_eq!(a.config.to_bytes(),b.config.to_bytes());}
    assert_eq!(read::notetype(&f.c,id).unwrap().fields[0].name,field);
}

fn cloze_draft() -> Value {
    json!({"name":"Generated cloze","kind":"cloze","css":"",
        "fields":[{"name":"Front"},{"name":"Back"},{"name":"Reverse"}],
        "templates":[{"name":"Cloze","front":"{{cloze:Front}}","back":"{{cloze:Front}} {{Back}}"}]})
}

#[test]
fn cloze_regeneration_accepts_200_notes_and_field_rename_without_potential_ordinal_overcount() {
    let f=Fixture::new();let r=f.call("create_note_type",cloze_draft()).unwrap();
    let mid=r["readback"]["note_type_id"].as_str().unwrap();let id=mid.parse().unwrap();
    for nid in 1..=200 {f.note(id,nid,true);}
    f.c.execute("UPDATE notes SET flds=?1",["{{c1::a {{c3::b}}}}\u{1f}{{c700::extra}} {{c999::same ordinal}}\u{1f}"]).unwrap();
    let r=f.call("update_note_type",json!({"note_type_id":mid,"templates":[{"ordinal":0,"front":"{{cloze:Front}}!"}]})).unwrap();
    assert_eq!(r["counts"]["cards_created"],400);assert_eq!(r["counts"]["notes_examined"],200);
    let r=f.call("update_note_type",json!({"note_type_id":mid,"fields":[{"ordinal":0,"name":"Text"}]})).unwrap();
    assert_eq!(r["counts"]["cards_created"],0);assert_eq!(r["counts"]["notes_examined"],200);
    assert_eq!(f.c.query_row::<i64,_,_>("SELECT count(*) FROM cards WHERE ord=499",[],|r|r.get(0)).unwrap(),200);
}

#[test]
fn actual_creation_cap_allows_1000_and_refuses_1001_before_parent_save() {
    for overflow in [false,true] {
        let f=Fixture::new();let r=f.call("create_note_type",cloze_draft()).unwrap();
        let mid=r["readback"]["note_type_id"].as_str().unwrap();let id=mid.parse().unwrap();
        for nid in 1..=4 {f.note(id,nid,true);}
        let text=(1..=251).map(|n|format!("{{{{c{n}::v}}}}" )).collect::<String>();
        f.c.execute("UPDATE notes SET flds=?1",[format!("{text}\u{1f}\u{1f}")]).unwrap();
        if overflow {
            f.c.execute("UPDATE notes SET flds=flds||'{{c252::extra}}' WHERE id=4",[]).unwrap();
            f.c.execute_batch("CREATE TRIGGER forbid_parent_save BEFORE UPDATE ON notetypes BEGIN SELECT RAISE(FAIL,'preflight must refuse first'); END;").unwrap();
        }
        let before=f.snapshot();
        let result=f.call("update_note_type",json!({"note_type_id":mid,"templates":[{"ordinal":0,"front":"{{cloze:Front}}!"}]}));
        if overflow {
            let error=result.unwrap_err();assert_eq!(error.code,"result_too_large");assert_eq!(error.mcp_size,Some((1001,1000,"cards")));
            assert_eq!(f.snapshot(),before);
        }
        else {assert_eq!(result.unwrap()["counts"]["cards_created"],1000);}
    }
}

#[test]
fn empty_deck_settings_refuse_even_with_clear_and_schema_advertises_it() {
    let f=Fixture::new();let before=f.snapshot();
    for scope in ["deck","preset"] {
        let args=if scope=="deck" {json!({"deck_id":"1","scope":scope,"settings":{},"clear":["new_limit"]})}
            else {json!({"deck_id":"1","scope":scope,"preset_id":"1","settings":{}})};
        assert_eq!(f.call("update_deck_options",args).unwrap_err().code,"invalid_input");assert_eq!(f.snapshot(),before);
    }
    let (_,_,schema)=descriptors().into_iter().find(|(name,_,_)|*name=="update_deck_options").unwrap();
    assert_eq!(schema["properties"]["settings"]["minProperties"],1);
}

#[test]
fn revision_frames_entity_and_components_and_binds_raw_effectively_equal_presets() {
    let f=Fixture::new();
    let revision=|tag: &[u8],parts: &[&[u8]]| {
        let mut hash=RecordHash::new(tag);for part in parts {hash.part(part);}hash.finish(&f.b,&f.ctx).unwrap()
    };
    assert_ne!(revision(b"preset",&[b"a",b"bc"]),revision(b"preset",&[b"ab",b"c"]));
    assert_ne!(revision(b"preset",&[b"same"]),revision(b"deck",&[b"same"]));
    assert_ne!(revision(b"notetype",&[b"same"]),revision(b"preset",&[b"same"]));
    let mut revisions=Vec::new();
    for retention in [0.0,f32::NAN,f32::INFINITY] {
        let mut cfg=DeckConfigMessage::builtin_defaults();cfg.desired_retention=retention;
        f.c.execute("UPDATE deck_config SET config=?1",[ProtoBlob::new(cfg).to_bytes().as_ref()]).unwrap();
        let r=f.call("manage_presets",json!({"mode":"update","preset_id":"1","settings":{"desired_retention":0.9}})).unwrap();
        assert_eq!(r["changed"],0);revisions.push(r["readback"]["revision"].clone());
    }
    assert_ne!(revisions[0],revisions[1]);assert_ne!(revisions[1],revisions[2]);
}

#[test]
fn missing_ordinal_preflight_agrees_with_generation_on_synthetic_edge_vectors() {
    for fields in [
        "{{c2::a {{c4::b}}}} {{c1,3::list}} {{c700::x}}\u{1f}\u{1f}",
        "{{c0::label}} {{c65536::invalid}} {{c1::open\u{1f}\u{1f}",
        "{{c2::unfinished {{c4::nested}}}\u{1f}{{c500,501,999::once}}\u{1f}",
        "{{c1::{{c2::{{c3::{{c4::{{c5::{{c6::{{c7::{{c8::{{c9::{{c10::{{c11::x}}}}}}}}}}}}}}}}}}}}}}\u{1f}\u{1f}",
    ] {
        let f=Fixture::new();let r=f.call("create_note_type",cloze_draft()).unwrap();
        let id=r["readback"]["note_type_id"].as_str().unwrap().parse().unwrap();f.note(id,1,true);
        let nt=read::notetype(&f.c,id).unwrap();
        let planned=syntax::missing_cards(&nt,fields,"",&std::collections::BTreeSet::from([0])).unwrap();
        let tx=f.c.unchecked_transaction().unwrap();
        super::super::generation::generate(&tx,1,&nt,fields,"",None,100_000,1,&Runtime::new(100_000)).unwrap();
        let actual:i64=tx.query_row("SELECT count(*)-1 FROM cards",[],|r|r.get(0)).unwrap();
        assert_eq!(planned,actual as usize,"{fields}");tx.rollback().unwrap();
    }
    let f=Fixture::new();let mid=f.create_type();let id=mid.parse().unwrap();f.note(id,1,true);
    let mut nt=read::notetype(&f.c,id).unwrap();
    for (front,fields,tags) in [
        ("{{^Front}}{{Back}}{{/Front}}","<br>\u{1f}value\u{1f}",""),
        ("{{#Tags}}{{Back}}{{/Tags}}","\u{1f}value\u{1f}"," generated "),
        ("<!--{{Back}}-->","\u{1f}value\u{1f}",""),
        ("{{#Back}}{{Back}}","\u{1f}value\u{1f}",""),
        ("{{=<% %>=}}<%Back%>","\u{1f}value\u{1f}",""),
    ] {
        nt.templates[1].config.q_format=front.into();
        let planned=syntax::missing_cards(&nt,fields,tags,&std::collections::BTreeSet::from([0])).unwrap();
        let tx=f.c.unchecked_transaction().unwrap();
        super::super::generation::generate(&tx,1,&nt,fields,tags,None,100_000,1,&Runtime::new(100_000)).unwrap();
        let actual:i64=tx.query_row("SELECT count(*)-1 FROM cards",[],|r|r.get(0)).unwrap();
        assert_eq!(planned,actual as usize,"{front}");tx.rollback().unwrap();
    }
}

#[test]
fn assignment_hashes_large_raw_blobs_with_compact_readback_and_preserves_bytes() {
    let f=Fixture::new();for id in 2..=4 {f.deck(id,1);}
    let d=read::deck(&f.c,1).unwrap().unwrap();let mut bytes=d.common.to_bytes().into_owned();
    bytes.extend_from_slice(&[0xca,0x0c]); // generated length-delimited unknown 201
    let mut length=384*1024usize;
    while length>=128 {bytes.push((length as u8 & 127)|128);length>>=7;}
    bytes.push(length as u8);bytes.extend(std::iter::repeat_n(0xff,384*1024));
    f.c.execute("UPDATE decks SET common=?1",[&bytes]).unwrap();
    let before=f.snapshot();
    let r=f.call("manage_presets",json!({"mode":"assign","preset_id":"1","deck_ids":["4","2","1","3"]})).unwrap();
    assert_eq!(r["changed"],0);assert_eq!(r["unchanged"],4);assert_eq!(f.snapshot(),before);
    assert!(serde_json::to_vec(&r).unwrap().len()<4096);
    let revisions=r["readback"].as_array().unwrap().iter().map(|d|d["revision"].as_str().unwrap()).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(revisions.len(),4);
}
