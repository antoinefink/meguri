// SPDX-License-Identifier: MIT
//! Disposable generated schema-18 fixtures; no reference or private inputs.
use super::*;
use meguri_model::proto::{ProtoBlob, deck::{DeckCommon, DeckKind, DeckKindMessage, NormalDeck, FilteredDeck, SearchTerm}, deck_config::DeckConfigMessage};
use rusqlite::types::Value as SqlValue;

struct Runtime;
impl WriteRuntime for Runtime {
    fn now_millis(&self) -> Result<i64> { Ok(10_000) }
    fn guid_random_u64(&self) -> Result<u64> { Ok(0x5eed_f17e_1234_5678) }
    fn random_position(&self, _: u32) -> Result<u32> { panic!("organization actions do not use insertion randomness") }
}
struct Fixture { c: Connection, backend: Backend, ctx: Context }
impl Fixture {
    fn new() -> Self {
        let c = Connection::open_in_memory().unwrap();
        crate::collection::unicase::register(&c).unwrap();
        c.execute_batch(include_str!("../../schema.sql")).unwrap();
        c.execute("INSERT INTO col VALUES(1,0,10,5,18,0,7,0,'','','','','')",[]).unwrap();
        let f = Self {c,backend:Backend::new([47;32]),ctx:Context {account:"generated-account".into(),publication:"generated-publication".into()}};
        f.deck(1,"Generated",None);
        f
    }
    fn deck(&self, id: i64, native: &str, preview: Option<bool>) {
        let mut common = DeckCommon::default(); common.study_collapsed=true; common.browser_collapsed=true;
        let mut normal = NormalDeck::default(); normal.config_id=1;
        let kind = match preview {
            None => DeckKind::Normal(normal),
            Some(preview) => {let mut f=FilteredDeck::default();f.reschedule = !preview;DeckKind::Filtered(f)},
        };
        self.c.execute("INSERT INTO decks VALUES(?1,?2,3,4,?3,?4)",params![id,native,ProtoBlob::new(common).to_bytes().as_ref(),ProtoBlob::new(DeckKindMessage::new(kind)).to_bytes().as_ref()]).unwrap();
    }
    fn card(&self, id: i64, note: i64, deck: i64, kind: u8, queue: i8, due: i32) {
        self.c.execute("INSERT OR IGNORE INTO notes VALUES(?1,'generated',1,3,4,'','fixture','fixture',0,0,'')",[note]).unwrap();
        self.c.execute("INSERT INTO cards VALUES(?1,?2,?3,0,3,4,?4,?5,?6,10,2500,12,3,1002,0,0,131,'{}')",params![id,note,deck,kind,queue,due]).unwrap();
    }
    fn filtered_terms(&self, deck: i64, terms: Vec<SearchTerm>) {
        let mut d=super::super::read::deck(&self.c,deck).unwrap().unwrap();
        let DeckKind::Filtered(definition)=&mut d.kind.kind else {panic!("fixture filtered kind")};
        definition.search_terms=terms;
        self.c.execute("UPDATE decks SET kind=?1 WHERE id=?2",params![d.kind.to_bytes().as_ref(),deck]).unwrap();
    }
    fn set_config(&self, key: &str, value: &str) {
        self.c.execute("INSERT INTO config VALUES(?1,4,3,?2) ON CONFLICT(key) DO UPDATE SET val=excluded.val",params![key,value.as_bytes()]).unwrap();
    }
    fn preset(&self, id: i64, cutoff: &str) {
        let mut preset=DeckConfigMessage::default();preset.ignore_revlogs_before_date=cutoff.into();
        self.c.execute("INSERT OR REPLACE INTO deck_config VALUES(?1,'Generated preset',3,4,?2)",params![id,ProtoBlob::new(preset).to_bytes().as_ref()]).unwrap();
    }
    fn assign_preset(&self, deck: i64, preset: i64) {
        let mut normal=NormalDeck::default();normal.config_id=preset;
        self.c.execute("UPDATE decks SET kind=?1 WHERE id=?2",params![ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().as_ref(),deck]).unwrap();
    }
    fn call(&self, name: &str, args: Value) -> Result<Value> {
        let tx=self.c.unchecked_transaction().unwrap();
        let result=execute(&self.backend,&tx,&self.ctx,name,&args,&Runtime)?;
        tx.commit().unwrap(); Ok(result)
    }
    fn preview(&self, name: &str, args: Value) -> Result<Value> {
        let tx=self.c.unchecked_transaction().unwrap();
        let result=execute(&self.backend,&tx,&self.ctx,name,&args,&Runtime)?;
        tx.rollback().unwrap(); Ok(result)
    }
    fn names(&self) -> Vec<(i64,String)> {
        self.c.prepare("SELECT id,name FROM decks ORDER BY id").unwrap().query_map([],|r|Ok((r.get(0)?,r.get(1)?))).unwrap().map(|r|r.unwrap()).collect()
    }
    fn state(&self) -> Vec<Vec<Vec<SqlValue>>> {
        ["col","decks","cards","notes","graves","revlog","config","deck_config"].iter().map(|table| {
            let mut q=self.c.prepare(&format!("SELECT * FROM {table} ORDER BY 1")).unwrap();
            let count=q.column_count();
            q.query_map([],|r|(0..count).map(|i|r.get(i)).collect::<std::result::Result<Vec<SqlValue>,_>>()).unwrap().map(|r|r.unwrap()).collect()
        }).collect()
    }
    fn stamp(&self) -> (i64,i32,i64) {
        self.c.query_row("SELECT mod,usn,scm FROM col",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap()
    }
    fn graves(&self) -> Vec<(i64,i64,i32)> {
        self.c.prepare("SELECT oid,type,usn FROM graves ORDER BY type,oid").unwrap().query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap().map(|r|r.unwrap()).collect()
    }
}

#[test]
fn create_normalizes_allocates_nearest_ancestor_first_and_saves_once() {
    let f=Fixture::new();
    let result=f.call("create_deck",json!({"name":"a::b::e\u{1}\u{301}"})).unwrap();
    assert_eq!(f.names(),vec![(1,"Generated".into()),(10000,"a\u{1f}b".into()),(10001,"a".into()),(10002,"a\u{1f}b\u{1f}é".into())]);
    assert_eq!(result["results"][0]["deck_id"],"10002");
    assert_eq!(result["counts"]["decks_created"],3);
    assert_eq!(f.stamp(),(10000,8,5));
    let stamps: Vec<(i64,i32)> = f.c.prepare("SELECT mtime_secs,usn FROM decks WHERE id!=1").unwrap().query_map([],|r|Ok((r.get(0)?,r.get(1)?))).unwrap().map(|r|r.unwrap()).collect();
    assert_eq!(stamps,vec![(10,7);3]);
}

#[test]
fn existing_casefolded_create_is_exact_noop_with_readback() {
    let f=Fixture::new();f.deck(2,"Straße",None);
    let before=f.state();
    let r=f.call("create_deck",json!({"name":"STRASSE"})).unwrap();
    assert_eq!(r["changed"],0);assert_eq!(r["unchanged"],1);
    assert_eq!(r["readback"]["decks"][0]["name"],"Straße");
    assert_eq!(f.state(),before);
}

#[test]
fn create_adopts_nearest_spelling_and_refuses_filtered_or_deep_parentage() {
    let f=Fixture::new(); f.deck(2,"Alpha",None);f.deck(3,"Filtered",Some(false));
    f.call("create_deck",json!({"name":"alpha::child"})).unwrap();
    assert!(f.names().iter().any(|(_,n)|n=="Alpha\u{1f}child"));
    for name in ["Filtered::child".to_owned(),(1..=12).map(|n|n.to_string()).collect::<Vec<_>>().join("::")] {
        let before=f.state();
        assert_eq!(f.call("create_deck",json!({"name":name})).unwrap_err().code,"invalid_input");
        assert_eq!(f.state(),before);
    }
    // D3 checks only the nearest existing ancestor, including damaged imported
    // trees which have a normal child beneath a filtered ancestor.
    f.deck(4,"Filtered\u{1f}Normal",None);
    f.call("create_deck",json!({"name":"Filtered::Normal::child"})).unwrap();
}

#[test]
fn rename_under_old_root_recreates_missing_ancestors_and_preserves_suffixes() {
    let f=Fixture::new();f.deck(2,"A",None);f.deck(3,"A\u{1f}kid ",None);
    f.call("update_deck",json!({"deck_id":"2","name":"A::Z::A"})).unwrap();
    let names=f.names();
    assert!(names.contains(&(2,"A\u{1f}Z\u{1f}A".into())));
    assert!(names.contains(&(3,"A\u{1f}Z\u{1f}A\u{1f}kid ".into())));
    for name in ["A","A\u{1f}Z","A\u{1f}Z\u{1f}A\u{1f}Z"] { assert!(names.iter().any(|(_,n)|n==name),"missing {name:?}"); }
    assert_eq!(f.stamp().1,8);
}

#[test]
fn rename_into_existing_descendant_is_refused_and_collision_gets_plus() {
    let f=Fixture::new();f.deck(2,"A",None);f.deck(3,"A\u{1f}child",None);f.deck(4,"Other",None);
    let before=f.state();
    assert_eq!(f.call("update_deck",json!({"deck_id":"2","name":"a::child::A"})).unwrap_err().code,"invalid_input");
    assert_eq!(f.state(),before);
    f.call("update_deck",json!({"deck_id":"2","name":"OTHER"})).unwrap();
    assert!(f.names().contains(&(2,"OTHER+".into())));
    assert!(f.names().contains(&(3,"OTHER+\u{1f}child".into())));
}

#[test]
fn description_preserves_opaque_blobs_and_exact_text_and_equal_edit_is_noop() {
    let f=Fixture::new();f.deck(2,"A",None);
    let common:Vec<u8>=vec![8,1,16,1,0xa0,6,7];
    let kind:Vec<u8>=vec![10,5,8,1,0xa0,6,9,0xa8,6,11];
    f.c.execute("UPDATE decks SET common=?1,kind=?2 WHERE id=2",params![common,kind]).unwrap();
    let args=json!({"deck_id":"2","description":"  e\u{301}\r\n<div>inert</div>  ","markdown_description":true});
    f.call("update_deck",args.clone()).unwrap();
    let d=super::super::read::deck(&f.c,2).unwrap().unwrap();
    assert_eq!(d.common.to_bytes().as_ref(),common.as_slice());
    assert!(d.kind.to_bytes().windows(3).any(|w|w==[0xa0,6,9]));
    assert!(d.kind.to_bytes().windows(3).any(|w|w==[0xa8,6,11]));
    let DeckKind::Normal(n)=&d.kind.kind else {panic!()};
    assert_eq!(n.description,"  e\u{301}\r\n<div>inert</div>  ");assert!(n.markdown_description);
    let before=f.state();let r=f.call("update_deck",args).unwrap();
    assert_eq!(r["changed"],0);assert_eq!(f.state(),before);
}

#[test]
fn moving_decks_obeys_input_order_component_boundaries_and_stored_bytes() {
    let f=Fixture::new();f.deck(2,"a",None);f.deck(3,"x ",None);f.deck(4,"x \u{1f}kid ",None);f.deck(5,"ab",None);
    let r=f.call("move_decks",json!({"deck_ids":["3","4"],"target_deck_id":"2"})).unwrap();
    assert_eq!(r["changed"],2);
    assert!(f.names().contains(&(3,"a\u{1f}x ".into())));
    assert!(f.names().contains(&(4,"a\u{1f}kid ".into())));
    f.call("move_decks",json!({"deck_ids":["2"],"target_deck_id":"5"})).unwrap();
    assert!(f.names().contains(&(2,"ab\u{1f}a".into())));
    let before=f.state();
    let r=f.call("move_decks",json!({"deck_ids":["5"],"target_deck_id":"3"})).unwrap();
    assert_eq!(r["changed"],0);assert_eq!(f.state(),before);
}

#[test]
fn flags_preserve_high_bits_modification_time_siblings_and_unknown_data() {
    let f=Fixture::new();f.card(10,100,1,2,2,20);f.card(11,100,1,0,0,1);
    f.c.execute("UPDATE cards SET data=?1 WHERE id=10",[r#"{"future":{"n":9007199254740993},"s":4.56789,"d":5.048}"#]).unwrap();
    let r=f.call("set_card_flags",json!({"card_ids":["10"],"flag":5})).unwrap();
    let row:(i64,i64,i32,String)=f.c.query_row("SELECT flags,mod,usn,data FROM cards WHERE id=10",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap();
    assert_eq!((row.0,row.1,row.2),(133,3,7));
    assert!(row.3.contains(r#""future":{"n":9007199254740993}"#));
    assert_eq!(r["readback"]["cards"][0]["flags"],133);
    assert_eq!(f.c.query_row("SELECT usn FROM cards WHERE id=11",[],|r|r.get::<_,i32>(0)).unwrap(),4);
    let before=f.state();
    let r=f.call("set_card_flags",json!({"card_ids":["10"],"flag":5})).unwrap();
    assert_eq!(r["unchanged"],1);assert_eq!(f.state(),before);
}

#[test]
fn restoring_queues_uses_type_and_due_and_bury_respects_suspension() {
    let f=Fixture::new();
    for (id,kind,queue,due) in [(10,0,-1,1),(11,1,-2,1_000_000_001),(12,3,-3,3),(13,2,-1,7),(14,0,0,4)] {
        f.card(id,id+100,1,kind,queue,due);
    }
    f.call("set_card_state",json!({"card_ids":["10","11","12","13","14"],"state":"unbury"})).unwrap();
    let queues:Vec<i8>=f.c.prepare("SELECT queue FROM cards ORDER BY id").unwrap().query_map([],|r|r.get(0)).unwrap().map(|r|r.unwrap()).collect();
    assert_eq!(queues,vec![0,1,3,2,0]);
    f.call("set_card_state",json!({"card_ids":["10"],"state":"suspend"})).unwrap();
    f.call("set_card_state",json!({"card_ids":["10","11"],"state":"bury"})).unwrap();
    assert_eq!(f.c.query_row("SELECT queue FROM cards WHERE id=10",[],|r|r.get::<_,i8>(0)).unwrap(),-1);
    assert_eq!(f.c.query_row("SELECT queue FROM cards WHERE id=11",[],|r|r.get::<_,i8>(0)).unwrap(),-3);
    assert_eq!(f.c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),0);
}

#[test]
fn empty_filtered_restores_all_states_and_preview_day_zero_without_logs() {
    let f=Fixture::new();f.deck(2,"Preview",Some(true));
    for (id,kind,queue,odue,due,home) in [(10,2,4,0,1_700_000_000,1),(11,3,-3,2,-100000,1),(12,1,4,1_700_000_000,-99999,1),(13,0,0,0,5,0)] {
        f.card(id,id+100,2,kind,queue,due);
        f.c.execute("UPDATE cards SET odid=?1,odue=?2 WHERE id=?3",params![home,odue,id]).unwrap();
    }
    let kind:Vec<u8>=f.c.query_row("SELECT kind FROM decks WHERE id=2",[],|r|r.get(0)).unwrap();
    let r=f.call("manage_filtered_deck",json!({"deck_id":"2","mode":"empty"})).unwrap();
    assert_eq!(r["counts"]["cards_updated"],4);assert_eq!(r["counts"]["review_logs_added"],0);
    assert_eq!(r["filtered"]["released"],3);assert_eq!(r["filtered"]["membership_count"],1);
    assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE mod=10 AND usn=7",[],|r|r.get::<_,i64>(0)).unwrap(),4);
    let actual:Vec<(i64,i8,i32,i64,i32)>=f.c.prepare("SELECT did,queue,due,odid,odue FROM cards ORDER BY id").unwrap().query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).unwrap().map(|r|r.unwrap()).collect();
    assert_eq!(actual,vec![(1,2,0,0,0),(1,-3,2,0,0),(1,1,1_700_000_000,0,0),(2,0,5,0,0)]);
    assert_eq!(f.c.query_row("SELECT kind FROM decks WHERE id=2",[],|r|r.get::<_,Vec<u8>>(0)).unwrap(),kind);
}

#[test]
fn deleting_subtree_accounts_for_home_cards_orphan_notes_keys_and_retained_history() {
    let f=Fixture::new();f.deck(2,"Root",None);f.deck(3,"Root\u{1f}Child",None);f.deck(4,"OutsideFiltered",Some(false));
    f.card(10,100,2,2,2,4);f.card(11,101,4,2,2,-100000);f.card(12,101,1,0,0,1);
    f.c.execute("UPDATE cards SET odid=3,odue=6 WHERE id=11",[]).unwrap();
    f.c.execute("INSERT INTO revlog VALUES(500,10,4,3,10,7,2500,0,1)",[]).unwrap();
    for (id,kind) in [(10,0),(100,1),(2,2)] {
        f.c.execute("INSERT INTO graves VALUES(?1,?2,2)",params![id,kind]).unwrap();
    }
    for key in ["_deck_2_","_deck_2_setting","_deck_20_setting","curDeck"] {f.set_config(key,"2");}
    let r=f.call("delete_decks",json!({"deck_ids":["2","3"]})).unwrap();
    assert_eq!(r["changed"],2);assert_eq!(r["unchanged"],0);
    assert_eq!(r["results"][1],json!({"deck_id":"3","changed":true}));
    assert_eq!(r["counts"]["cards_deleted"],2);assert_eq!(r["counts"]["notes_deleted"],1);
    assert_eq!(r["counts"]["decks_deleted"],2);assert_eq!(r["counts"]["config_deleted"],1);
    assert_eq!(f.graves(),vec![(10,0,7),(11,0,7),(100,1,7),(2,2,7),(3,2,7)]);
    assert_eq!(f.c.query_row("SELECT count(*) FROM notes WHERE id=101",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    assert_eq!(f.c.query_row("SELECT count(*) FROM revlog WHERE cid=10",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    for key in ["_deck_2_","_deck_20_setting","curDeck"] {assert!(super::super::write::config(&f.c,key).unwrap().is_some());}
}

#[test]
fn deleting_filtered_deck_returns_cards_and_default_deck_is_preserved_with_unique_name() {
    let f=Fixture::new();f.deck(2,"Default",None);f.deck(3,"Preview",Some(true));f.card(10,100,3,2,4,1_700_000_000);
    f.c.execute("UPDATE cards SET odid=1,odue=0 WHERE id=10",[]).unwrap();
    let r=f.call("delete_decks",json!({"deck_ids":["3"]})).unwrap();
    assert_eq!(r["counts"]["cards_deleted"],0);
    assert_eq!(f.c.query_row("SELECT due FROM cards WHERE id=10",[],|r|r.get::<_,i32>(0)).unwrap(),0);
    let r=f.call("delete_decks",json!({"deck_ids":["1"]})).unwrap();
    assert_eq!(r["counts"]["cards_deleted"],1);
    assert!(f.names().contains(&(1,"Default+".into())));
    assert!(!f.graves().iter().any(|(id,kind,_)|*id==1 && *kind==2));
}

#[test]
fn moving_cards_remaps_steps_returns_home_and_keeps_other_siblings() {
    let f=Fixture::new();f.deck(2,"Target",None);f.deck(3,"Filtered",Some(false));f.set_config("fsrs","false");
    let mut preset=DeckConfigMessage::default();preset.learn_steps=vec![1.0,1.0,10.0];
    f.c.execute("INSERT INTO deck_config VALUES(1,'Generated steps',0,0,?1)",[ProtoBlob::new(preset).to_bytes().as_ref()]).unwrap();
    f.card(10,100,3,1,-3,-100000);f.card(11,100,1,0,0,3);
    f.c.execute("UPDATE cards SET odid=1,odue=5,data=?1 WHERE id=10",[r#"{"pos":4,"s":2,"d":5,"dr":0.9,"decay":0.5,"lrt":9,"future":[1,2]}"#]).unwrap();
    let r=f.call("move_cards",json!({"card_ids":["10"],"deck_id":"2"})).unwrap();
    let card=&r["readback"]["cards"][0];
    assert_eq!(card["deck_id"],"2");assert_eq!(card["queue"],-3);assert_eq!(card["due"],5);assert_eq!(card["remaining_steps"],1);
    let data:Value=serde_json::from_str(card["data"].as_str().unwrap()).unwrap();
    assert_eq!(data,json!({"pos":4,"s":2,"d":5,"dr":0.9,"decay":0.5,"lrt":9,"future":[1,2]}));
    assert_eq!(f.c.query_row("SELECT did FROM cards WHERE id=11",[],|r|r.get::<_,i64>(0)).unwrap(),1);
}

#[test]
fn fsrs_move_preserves_existing_target_cards_and_never_reduces_history() {
    let f=Fixture::new();f.deck(2,"Target",None);f.set_config("fsrs","true");
    f.card(10,100,1,2,2,1);f.card(11,101,2,2,2,5);
    let data=r#"{ "s":2.3,"d":5.5,"lrt":123,"decay":0.1542,"dr":0.9,"future":1e400 }"#;
    f.c.execute("UPDATE cards SET data=?1 WHERE id=10",[data]).unwrap();
    f.c.execute("INSERT INTO revlog VALUES(500,11,4,3,10,7,2500,0,1)",[]).unwrap();
    f.call("move_cards",json!({"card_ids":["10"],"deck_id":"2"})).unwrap();
    assert_eq!(f.c.query_row("SELECT data FROM cards WHERE id=10",[],|r|r.get::<_,String>(0)).unwrap(),data);
    assert_eq!(f.c.query_row("SELECT due FROM cards WHERE id=11",[],|r|r.get::<_,i64>(0)).unwrap(),5);
    assert_eq!(f.c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),1);
}

#[test]
fn forget_restores_positions_wraps_counter_preserves_keys_and_adds_ordered_markers() {
    let f=Fixture::new();f.deck(2,"Filtered",Some(false));f.set_config("nextPos","4294967295");
    f.card(10,100,1,2,-1,3);f.card(11,101,2,0,0,-100000);f.card(12,102,1,2,2,7);f.card(13,103,1,2,2,8);
    f.c.execute("UPDATE cards SET data=?1 WHERE id=10",[r#"{"pos":2,"s":2,"d":5,"dr":0.9,"decay":0.5,"lrt":9,"cd":"kept","future":true}"#]).unwrap();
    f.c.execute("UPDATE cards SET odid=1,odue=4 WHERE id=11",[]).unwrap();
    let r=f.call("forget_cards",json!({"card_ids":["12","10","11","13"],"restore_position":true,"reset_counts":true,"context":"browser"})).unwrap();
    let positions:Vec<i32>=f.c.prepare("SELECT due FROM cards ORDER BY id").unwrap().query_map([],|r|r.get(0)).unwrap().map(|r|r.unwrap()).collect();
    assert_eq!(positions,vec![2,4,-1,0]);
    assert_eq!(super::super::write::config(&f.c,"nextPos").unwrap(),Some(json!(1)));
    let rows:Vec<(i64,i64,i64,i64,i64)>=f.c.prepare("SELECT id,cid,lastIvl,factor,type FROM revlog ORDER BY id").unwrap().query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).unwrap().map(|r|r.unwrap()).collect();
    assert_eq!(rows,vec![(10000,12,10,0,4),(10001,10,10,0,4),(10002,11,10,0,4),(10003,13,10,0,4)]);
    assert_eq!(r["losses"]["repetitions"],48);assert_eq!(r["losses"]["lapses"],12);
    let text:String=f.c.query_row("SELECT data FROM cards WHERE id=10",[],|r|r.get(0)).unwrap();
    let data:Value=serde_json::from_str(&text).unwrap();
    assert_eq!(data,json!({"dr":0.9,"decay":0.5,"lrt":9,"cd":"kept","future":true}));
    assert_eq!(f.c.query_row("SELECT left FROM cards WHERE id=11",[],|r|r.get::<_,i64>(0)).unwrap(),1002);
    assert_eq!(f.stamp(),(10000,8,5));
}

#[test]
fn preview_and_apply_match_on_frozen_baseline_without_preview_publication() {
    let f=Fixture::new();f.card(9007199254740993,100,1,2,2,7);
    let args=json!({"card_ids":["9007199254740993"],"restore_position":false,"reset_counts":false});
    let before=f.state();let preview=f.preview("forget_cards",args.clone()).unwrap();
    assert_eq!(f.state(),before);
    let applied=f.call("forget_cards",args).unwrap();assert_eq!(preview,applied);
    assert_eq!(applied["results"][0]["card_id"],"9007199254740993");
}

#[test]
fn strict_types_unknowns_nulls_duplicate_ids_and_stale_targets_are_atomic() {
    let f=Fixture::new();f.card(10,100,1,0,0,1);f.deck(2,"Filtered",Some(false));
    for (tool,args,code) in [
        ("set_card_flags",json!({"card_ids":["10"],"flag":1.0}),"invalid_input"),
        ("set_card_flags",json!({"card_ids":["10"],"flag":true}),"invalid_input"),
        ("set_card_flags",json!({"card_ids":["10","010"],"flag":1}),"invalid_input"),
        ("set_card_flags",json!({"card_ids":[10],"flag":1}),"invalid_input"),
        ("set_card_flags",json!({"card_ids":["10","999"],"flag":1}),"not_found"),
        ("set_card_flags",json!({"card_ids":["10"],"flag":8}),"invalid_input"),
        ("set_card_state",json!({"card_ids":["10"],"state":"toggle"}),"invalid_input"),
        ("update_deck",json!({"deck_id":"1","description":null}),"invalid_input"),
        ("update_deck",json!({"deck_id":"1"}),"invalid_input"),
        ("update_deck",json!({"deck_id":"2","description":"text"}),"invalid_input"),
        ("create_deck",json!({"name":"x","sql":"private argument"}),"invalid_input"),
        ("move_decks",json!({"deck_ids":["1"],"target_deck_id":null}),"invalid_input"),
        ("move_cards",json!({"card_ids":["10"],"deck_id":"2"}),"invalid_input"),
        ("delete_decks",json!({"deck_ids":["1","999"]}),"not_found"),
        ("manage_filtered_deck",json!({"deck_id":"2","mode":"rebuild"}),"invalid_input"),
    ] {
        let before=f.state();let error=f.call(tool,args).unwrap_err();
        assert_eq!(error.code,code,"{tool}");assert_eq!(f.state(),before,"{tool}");
    }
    assert!(Backend::parse::<UpdateDeck>(br#"{"deck_id":"1","name":"a","name":"b"}"#).is_err());
    assert!(Backend::parse::<Forget>(br#"{"card_ids":["10"],"restore_position":true,"reset_counts":false,"context":null}"#).is_err());
}

#[test]
fn excessive_secondary_work_and_oversized_output_roll_back() {
    let f=Fixture::new();f.deck(2,"Root",None);
    for id in 10..1011 { f.deck(id,&format!("Root\u{1f}{id}"),None); }
    let before=f.state();
    assert_eq!(f.call("move_decks",json!({"deck_ids":["2"]})).unwrap()["changed"],0);
    assert_eq!(f.call("update_deck",json!({"deck_id":"2","name":"Moved"})).unwrap_err().code,"result_too_large");
    assert_eq!(f.state(),before);
    let f=Fixture::new();
    for id in 10..20 {
        f.card(id,id+100,1,0,0,1);
        let data=json!({"future":"x".repeat(60_000)}).to_string();
        f.c.execute("UPDATE cards SET data=?1 WHERE id=?2",params![data,id]).unwrap();
    }
    let before=f.state();
    let args=json!({"card_ids":(10..20).map(|id|id.to_string()).collect::<Vec<_>>(),"flag":5});
    assert_eq!(f.call("set_card_flags",args).unwrap_err().code,"result_too_large");
    assert_eq!(f.state(),before);
}

#[test]
fn discovery_exposes_filtered_modes_and_preserves_other_action_limits() {
    let ds=descriptors();assert_eq!(ds.len(),9);
    assert!(!ds.iter().any(|(name,_,_)|matches!(*name,"set_due_date"|"reposition_cards")));
    for (_,_,schema) in &ds {
        assert_eq!(schema["type"],"object");assert_eq!(schema["additionalProperties"],false);
        assert!(schema["properties"].get("plan_id").is_none());
        assert!(schema["properties"].get("request_id").is_none());
    }
    let filtered=ds.iter().find(|(name,_,_)|*name=="manage_filtered_deck").unwrap();
    assert_eq!(filtered.2["properties"]["limit"]["maximum"],5000);
    assert_eq!(ds.iter().find(|(name,_,_)|*name=="move_cards").unwrap().2["properties"]["card_ids"]["maxItems"],100);
    let f=Fixture::new();
    for name in ["set_due_date","reposition_cards"] {
        assert_eq!(f.call(name,json!({})).unwrap_err().code,"unknown_tool");
    }
}

#[test]
fn control_separator_in_a_typed_component_is_removed_without_creating_a_parent() {
    let f=Fixture::new();
    let r=f.call("create_deck",json!({"name":"one\u{1f}two"})).unwrap();
    assert_eq!(r["counts"]["decks_created"],1);
    assert!(f.names().contains(&(10000,"onetwo".into())));
}

#[test]
fn exhausted_stamps_allow_exact_noops_but_rollback_effective_changes() {
    let f=Fixture::new();f.card(10,100,1,0,0,1);
    f.c.execute("UPDATE col SET usn=2147483647,mod=9223372036854775807",[]).unwrap();
    let before=f.state();
    let r=f.call("set_card_flags",json!({"card_ids":["10"],"flag":3})).unwrap();
    assert_eq!(r["changed"],0);assert_eq!(f.state(),before);
    assert_eq!(f.call("set_card_flags",json!({"card_ids":["10"],"flag":5})).unwrap_err().code,"unsupported_collection");
    assert_eq!(f.state(),before);
}

#[test]
fn typed_components_strip_controls_before_composition_and_trimming() {
    let f=Fixture::new();
    let r=f.call("create_deck",json!({"name":" \u{1f}:e\u{7f}\u{301}: ::\u{1f}\t::last\u{1f}part"})).unwrap();
    assert_eq!(r["counts"]["decks_created"],3);
    assert!(f.names().contains(&(10002,"é\u{1f}blank\u{1f}lastpart".into())));
    assert_eq!(f.names().len(),4);
}

#[test]
fn adopted_rename_is_exact_noop_and_description_only_stamps_its_target() {
    let f=Fixture::new();f.deck(2,"A",None);f.deck(3,"A\u{1f}B",None);f.deck(4,"A\u{1f}B\u{1f}C",None);
    f.c.execute("UPDATE col SET usn=2147483647,mod=9223372036854775807",[]).unwrap();
    let before=f.state();
    let r=f.call("update_deck",json!({"deck_id":"3","name":"a::B"})).unwrap();
    assert_eq!(r["changed"],0);assert_eq!(r["unchanged"],1);
    assert_eq!(r["affected"]["deck_ids"],json!([]));assert_eq!(f.state(),before);
    f.c.execute("UPDATE col SET usn=7,mod=10",[]).unwrap();
    let child:Vec<SqlValue>=f.c.query_row("SELECT name,mtime_secs,usn,common,kind FROM decks WHERE id=4",[],|r|(0..5).map(|i|r.get(i)).collect()).unwrap();
    let r=f.call("update_deck",json!({"deck_id":"3","name":"a::B","description":"changed"})).unwrap();
    assert_eq!(r["affected"]["deck_ids"],json!(["3"]));
    let after:Vec<SqlValue>=f.c.query_row("SELECT name,mtime_secs,usn,common,kind FROM decks WHERE id=4",[],|r|(0..5).map(|i|r.get(i)).collect()).unwrap();
    assert_eq!(child,after);
    assert_eq!(f.stamp(),(10000,8,5));
}

#[test]
fn twelve_level_self_nesting_rename_recreates_ancestors_without_second_depth_refusal() {
    let f=Fixture::new();f.deck(2,"1",None);
    let components=(1..=12).map(|n|n.to_string()).collect::<Vec<_>>();
    let name=components.join("\u{1f}");
    let r=f.call("update_deck",json!({"deck_id":"2","name":components.join("::")})).unwrap();
    assert_eq!(r["changed"],1);assert_eq!(r["counts"]["decks_created"],21);
    let names=f.names();assert!(names.contains(&(2,name.clone())));
    for count in 1..12 {
        assert!(names.iter().any(|(_,n)|n==&components[..count].join("\u{1f}")));
    }
    // First-pass ancestors beneath the old root move with the root.
    assert!(names.iter().any(|(_,n)|n==&format!("{name}\u{1f}2")));
}

#[test]
fn unrelated_oversized_deck_does_not_enter_the_descendant_range() {
    let f=Fixture::new();f.deck(2,"A",None);f.deck(3,"A\u{1f}Child",None);
    f.deck(4,&format!("A {}","x".repeat(2000)),None);
    let outside=f.names().into_iter().find(|(id,_)|*id==4).unwrap();
    let r=f.call("update_deck",json!({"deck_id":"2","name":"Moved"})).unwrap();
    assert_eq!(r["affected"]["deck_ids"],json!(["2","3"]));
    assert!(f.names().contains(&outside));
    assert!(f.names().contains(&(3,"Moved\u{1f}Child".into())));
}

#[test]
fn reset_revlog_allocation_uses_cap_gaps_and_allows_the_exact_boundary() {
    for (largest, expected) in [(10000+86_400_000,10001),(10000+86_400_000-1,10000+86_400_000)] {
        let f=Fixture::new();f.card(10,100,1,2,2,8);
        for id in [10000,largest] {
            f.c.execute("INSERT INTO revlog VALUES(?1,10,4,3,10,7,2500,0,1)",[id]).unwrap();
        }
        let before:Vec<(i64,i64)>=f.c.prepare("SELECT id,usn FROM revlog ORDER BY id").unwrap().query_map([],|r|Ok((r.get(0)?,r.get(1)?))).unwrap().map(|r|r.unwrap()).collect();
        let r=f.call("forget_cards",json!({"card_ids":["10"],"restore_position":false,"reset_counts":false})).unwrap();
        assert_eq!(r["affected"]["revlog_ids"],json!([expected.to_string()]));
        for (id,usn) in before {
            assert_eq!(f.c.query_row("SELECT usn FROM revlog WHERE id=?1",[id],|r|r.get::<_,i64>(0)).unwrap(),usn);
        }
    }
}

#[test]
fn organization_config_treats_text_as_missing_and_replaces_it_with_blob() {
    let f=Fixture::new();f.card(10,100,1,2,2,8);
    for (key,value) in [("nextPos","99"),("restorePositionBrowser","false"),("resetCountsBrowser","false")] {
        f.c.execute("INSERT INTO config VALUES(?1,4,3,?2)",params![key,value]).unwrap();
    }
    let r=f.call("forget_cards",json!({"card_ids":["10"],"restore_position":false,"reset_counts":false,"context":"browser"})).unwrap();
    assert_eq!(r["readback"]["cards"][0]["due"],0);
    assert_eq!(r["counts"]["config_updated"],3);
    for key in ["nextPos","restorePositionBrowser","resetCountsBrowser"] {
        let row:(String,i64,i64)=f.c.query_row("SELECT typeof(val),usn,mtime_secs FROM config WHERE key=?1",[key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!(row,("blob".into(),7,10));
    }
    // C3 also applies to the FSRS switch: TEXT true does not activate it.
    let f=Fixture::new();f.deck(2,"Target",None);f.card(10,100,1,2,2,8);
    f.c.execute("INSERT INTO config VALUES('fsrs',4,3,'true')",[]).unwrap();
    f.c.execute("INSERT INTO revlog VALUES(500,10,4,3,10,7,2500,0,1)",[]).unwrap();
    f.call("move_cards",json!({"card_ids":["10"],"deck_id":"2"})).unwrap();
    assert_eq!(f.c.query_row("SELECT typeof(val) FROM config WHERE key='fsrs'",[],|r|r.get::<_,String>(0)).unwrap(),"text");
}

#[test]
fn oversized_config_blobs_refuse_moves_and_forgets_without_effects() {
    for key in ["fsrs","nextPos","restorePositionBrowser","resetCountsBrowser"] {
        let f=Fixture::new();f.deck(2,"Target",None);f.card(10,100,1,2,2,8);
        let scalar=if key=="nextPos" {"41"} else {"true"};
        let padded=format!("{}{scalar}"," ".repeat(1025-scalar.len()));
        f.set_config(key,&padded);
        let before=f.state();
        let (tool,args)=if key=="fsrs" {("move_cards",json!({"card_ids":["10"],"deck_id":"2"}))}
            else {("forget_cards",json!({"card_ids":["10"],"restore_position":false,"reset_counts":false,"context":"browser"}))};
        assert_eq!(f.call(tool,args).unwrap_err().code,"result_too_large","{key}");
        assert_eq!(f.state(),before,"{key}");
    }
    // At the exact cap an FSRS move preserves memory and existing history.
    let f=Fixture::new();f.deck(2,"Target",None);f.card(10,100,1,2,2,8);
    f.set_config("fsrs",&format!("{}true"," ".repeat(1020)));
    let data=r#"{ "s":4,"d":5,"lrt":9,"dr":0.9,"decay":0.5,"future":1e400 }"#;
    f.c.execute("UPDATE cards SET data=?1 WHERE id=10",[data]).unwrap();
    f.c.execute("INSERT INTO revlog VALUES(500,10,4,3,10,7,2500,0,1)",[]).unwrap();
    let history=f.state()[5].clone();
    let result=f.call("move_cards",json!({"card_ids":["10"],"deck_id":"2"})).unwrap();
    assert_eq!(result["changed"],1);assert_eq!(result["readback"]["cards"][0]["deck_id"],"2");
    assert_eq!(result["readback"]["cards"][0]["data"],data);
    assert_eq!(f.c.query_row("SELECT data FROM cards WHERE id=10",[],|r|r.get::<_,String>(0)).unwrap(),data);
    assert_eq!(f.state()[5],history);assert_eq!(result["losses"]["review_history"],0);
    let f=Fixture::new();f.card(10,100,1,2,2,8);
    f.set_config("nextPos",&format!("{}41"," ".repeat(1022)));
    let result=f.call("forget_cards",json!({"card_ids":["10"],"restore_position":false,"reset_counts":false})).unwrap();
    assert_eq!(result["readback"]["cards"][0]["due"],41);
    assert_eq!(super::super::write::config(&f.c,"nextPos").unwrap(),Some(json!(42)));
}

#[test]
fn config_usn_types_are_checked_on_reads_and_equal_value_writes() {
    for key in ["fsrs","nextPos","restorePositionBrowser","resetCountsBrowser"] {
        for usn in [SqlValue::Text("broken".into()),SqlValue::Real(0.5),SqlValue::Blob(vec![0])] {
            let f=Fixture::new();f.deck(2,"Target",None);f.card(10,100,1,0,0,8);
            f.set_config(key,if key=="nextPos" {"0"} else if key=="restorePositionBrowser" {"true"} else {"false"});
            f.c.execute("UPDATE config SET usn=?1 WHERE key=?2",params![usn,key]).unwrap();
            let before=f.state();
            // Restored positions leave nextPos unchanged, and remembered
            // choices match, exercising validation before comparisons.
            let (tool,args)=if key=="fsrs" {("move_cards",json!({"card_ids":["10"],"deck_id":"2"}))}
                else {("forget_cards",json!({"card_ids":["10"],"restore_position":true,"reset_counts":false,"context":"browser"}))};
            assert_eq!(f.call(tool,args).unwrap_err().code,"unsupported_collection","{key}");
            assert_eq!(f.state(),before,"{key}");
        }
    }
}

#[test]
fn preview_day_zero_restore_requires_an_existing_normal_home() {
    for (home, preview, kind, queue, odue, expected_due) in [
        (1,true,2,4,0,0), (999,true,2,4,0,1_700_000_000),
        (3,true,2,4,0,1_700_000_000), (1,false,2,4,0,1_700_000_000),
        (1,true,1,4,0,1_700_000_000), (1,true,2,-1,0,1_700_000_000),
        (1,true,2,4,6,6),
    ] {
        for delete in [false,true] {
            let f=Fixture::new();f.deck(2,"Source",Some(preview));f.deck(3,"OtherFiltered",Some(true));
            f.card(10,100,2,kind,queue,1_700_000_000);
            f.c.execute("UPDATE cards SET odid=?1,odue=?2 WHERE id=10",params![home,odue]).unwrap();
            let (tool,args)=if delete {("delete_decks",json!({"deck_ids":["2"]}))} else {("manage_filtered_deck",json!({"deck_id":"2","mode":"empty"}))};
            let r=f.call(tool,args).unwrap();let card=&r["readback"]["cards"][0];
            assert_eq!(card["due"],expected_due,"home={home} preview={preview} kind={kind} queue={queue} delete={delete}");
            assert_eq!(card["deck_id"],home.to_string());assert_eq!(card["original_due"],0);
            assert_eq!(card["queue"],if queue<0 {queue} else if kind==2 {2} else {1});
        }
    }
}

#[test]
fn reset_preserves_damaged_original_due_without_filtered_membership() {
    let f=Fixture::new();f.deck(2,"Filtered",Some(true));
    f.card(10,100,1,2,2,8);f.card(11,101,2,2,4,1_700_000_000);
    f.c.execute("UPDATE cards SET odue=17",[]).unwrap();
    f.c.execute("UPDATE cards SET odid=1 WHERE id=11",[]).unwrap();
    let r=f.call("forget_cards",json!({"card_ids":["10","11"],"restore_position":false,"reset_counts":false})).unwrap();
    let cards=&r["readback"]["cards"];
    assert_eq!(cards[0]["original_due"],17);assert_eq!(cards[1]["original_due"],0);
    for card in cards.as_array().unwrap() {assert_eq!(card["deck_id"],"1");assert_eq!(card["queue"],0);}
}

#[test]
fn supported_card_storage_tolerances_are_used_for_restoration_and_reset() {
    let f=Fixture::new();f.card(10,100,1,2,-1,8);
    f.c.execute("UPDATE cards SET type=258,queue=255,due=1099511627776,odue='unreadable',ivl=12.9,mod=3.9,data=x'0102' WHERE id=10",[]).unwrap();
    let r=f.call("set_card_state",json!({"card_ids":["10"],"state":"unsuspend"})).unwrap();
    let card=&r["readback"]["cards"][0];
    assert_eq!(card["type"],2);assert_eq!(card["queue"],2);
    assert_eq!(card["due"],0);assert_eq!(card["original_due"],0);assert_eq!(card["interval"],12);assert_eq!(card["data"],"{}");
    let r=f.call("forget_cards",json!({"card_ids":["10"],"restore_position":false,"reset_counts":false})).unwrap();
    assert_eq!(r["counts"]["review_logs_added"],1);
    assert_eq!(f.c.query_row("SELECT lastIvl FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),12);
    for sql in ["UPDATE cards SET type=263", "UPDATE cards SET type=2,queue=265", "UPDATE cards SET queue=2,ivl=-1"] {
        f.c.execute(sql,[]).unwrap();let before=f.state();
        assert_eq!(f.call("set_card_flags",json!({"card_ids":["10"],"flag":5})).unwrap_err().code,"unsupported_collection");
        assert_eq!(f.state(),before);
    }
}

#[test]
fn flags_and_state_preserve_filtered_scheduling_and_membership() {
    let f=Fixture::new();f.deck(2,"Preview",Some(true));f.card(10,100,2,2,4,1_700_000_000);
    f.c.execute("UPDATE cards SET odid=1,odue=0,data=?1 WHERE id=10",[r#"{"s":4,"d":5,"pos":7,"future":true}"#]).unwrap();
    for (tool,args) in [
        ("set_card_flags",json!({"card_ids":["10"],"flag":5})),
        ("set_card_state",json!({"card_ids":["10"],"state":"suspend"})),
        ("set_card_state",json!({"card_ids":["10"],"state":"unbury"})),
    ] {
        let r=f.call(tool,args).unwrap();let card=&r["readback"]["cards"][0];
        assert_eq!(card["deck_id"],"2");assert_eq!(card["original_deck_id"],"1");
        assert_eq!(card["due"],1_700_000_000);assert_eq!(card["original_due"],0);
        assert_eq!(card["interval"],10);assert_eq!(card["remaining_steps"],1002);
        let data:Value=serde_json::from_str(card["data"].as_str().unwrap()).unwrap();
        assert_eq!(data["s"].as_f64(),Some(4.0));assert_eq!(data["d"].as_f64(),Some(5.0));
        assert_eq!(data["pos"],7);assert_eq!(data["future"],true);
        assert_eq!(data.as_object().unwrap().len(),4);
    }
}

#[test]
fn missing_query_indexes_fail_closed_and_rollback_all_effects() {
    for index in ["idx_decks_name","ix_cards_sched","idx_cards_odid","ix_cards_nid","ix_revlog_cid"] {
        let f=Fixture::new();f.deck(2,"Root",None);f.deck(3,"Target",None);
        f.card(10,100,2,2,2,8);f.card(11,101,3,2,2,8);f.set_config("fsrs","true");
        f.c.execute("INSERT INTO revlog VALUES(500,11,4,3,10,7,2500,0,1)",[]).unwrap();
        f.c.execute(&format!("DROP INDEX {index}"),[]).unwrap();
        let before=f.state();
        let (tool,args)=if index=="ix_revlog_cid" {
            ("manage_filtered_deck",json!({"mode":"create","name":"Filtered","search":"","order":0}))
        } else {("delete_decks",json!({"deck_ids":["2"]}))};
        assert_eq!(f.call(tool,args).unwrap_err().code,"unsupported_collection","{index}");
        assert_eq!(f.state(),before,"{index}");
    }
}

#[test]
fn oversized_home_deck_and_preset_are_refused_without_any_writes() {
    for oversized_preset in [false,true] {
        let f=Fixture::new();f.deck(2,"Home",None);f.deck(3,"Target",None);f.card(10,100,2,1,-1,7);
        if oversized_preset {
            f.c.execute("INSERT INTO deck_config VALUES(1,'Generated',0,0,zeroblob(65537))",[]).unwrap();
        } else {
            f.c.execute("UPDATE decks SET name=?1 WHERE id=2",["x".repeat(1025)]).unwrap();
        }
        let before=f.state();
        assert_eq!(f.call("move_cards",json!({"card_ids":["10"],"deck_id":"3"})).unwrap_err().code,"result_too_large");
        assert_eq!(f.state(),before);
    }
}

#[test]
fn equal_blob_config_keeps_bytes_and_invalid_config_usn_rolls_back() {
    let f=Fixture::new();f.card(10,100,1,0,0,7);f.set_config("nextPos"," 99 ");
    let before:(i64,i64,Vec<u8>)=f.c.query_row("SELECT usn,mtime_secs,val FROM config WHERE key='nextPos'",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    let r=f.call("forget_cards",json!({"card_ids":["10"],"restore_position":true,"reset_counts":false})).unwrap();
    assert_eq!(r["counts"]["config_updated"],0);
    let after:(i64,i64,Vec<u8>)=f.c.query_row("SELECT usn,mtime_secs,val FROM config WHERE key='nextPos'",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(before,after);
    f.c.execute("UPDATE config SET usn='damaged' WHERE key='nextPos'",[]).unwrap();
    let before=f.state();
    assert_eq!(f.call("forget_cards",json!({"card_ids":["10"],"restore_position":true,"reset_counts":false})).unwrap_err().code,"unsupported_collection");
    assert_eq!(f.state(),before);
    f.c.execute("DELETE FROM config",[]).unwrap();f.deck(2,"Root",None);
    f.set_config("_deck_2_setting","true");
    f.c.execute("UPDATE config SET usn='damaged'",[]).unwrap();
    let before=f.state();
    assert_eq!(f.call("delete_decks",json!({"deck_ids":["2"]})).unwrap_err().code,"unsupported_collection");
    assert_eq!(f.state(),before);
}

#[test]
fn card_reads_reject_nonnumeric_storage_before_flags_or_reset() {
    for column in ["usn","ivl","mod"] {
        let mut values=vec![SqlValue::Text("damaged".into()),SqlValue::Blob(b"12".to_vec())];
        if column=="usn" {values.push(SqlValue::Real(4.5));}
        for value in values {
            let f=Fixture::new();f.card(10,100,1,2,2,8);
            f.c.execute(&format!("UPDATE cards SET {column}=?1 WHERE id=10"),[value]).unwrap();
            let before=f.state();
            for (tool,args) in [
                ("set_card_flags",json!({"card_ids":["10"],"flag":3})),
                ("set_card_flags",json!({"card_ids":["10"],"flag":5})),
                ("forget_cards",json!({"card_ids":["10"],"restore_position":false,"reset_counts":false})),
            ] {
                assert_eq!(f.call(tool,args).unwrap_err().code,"unsupported_collection","{column}");
                assert_eq!(f.state(),before,"{column}");
            }
        }
    }
}

#[test]
fn card_reads_accept_full_integer_usns_and_truncate_numeric_mod_and_interval() {
    for usn in [i64::MIN,2147483648,4294967297,i64::MAX] {
        let f=Fixture::new();f.card(10,100,1,2,2,8);
        f.c.execute("UPDATE cards SET usn=?1,mod=3.9,ivl=12.9 WHERE id=10",[usn]).unwrap();
        let before=f.state();
        assert_eq!(f.call("set_card_flags",json!({"card_ids":["10"],"flag":3})).unwrap()["changed"],0);
        assert_eq!(f.state(),before);
        f.call("set_card_flags",json!({"card_ids":["10"],"flag":5})).unwrap();
        let row:(i64,i64,i64)=f.c.query_row("SELECT usn,mod,ivl FROM cards WHERE id=10",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!(row,(7,3,12));assert_eq!(f.stamp(),(10000,8,5));
        f.call("forget_cards",json!({"card_ids":["10"],"restore_position":false,"reset_counts":false})).unwrap();
        assert_eq!(f.c.query_row("SELECT lastIvl FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),12);
    }
}

#[test]
fn rename_recreation_stops_at_existing_ancestor_in_damaged_tree() {
    let f=Fixture::new();f.deck(2,"F",Some(false));f.deck(3,"F\u{1f}A\u{1f}B",None);
    f.deck(4,"Source",None);f.deck(5,"Source\u{1f}Child",None);
    let ancestor:Vec<SqlValue>=f.c.query_row("SELECT * FROM decks WHERE id=3",[],|r|(0..6).map(|i|r.get(i)).collect()).unwrap();
    let r=f.call("update_deck",json!({"deck_id":"4","name":"f::a::b::C"})).unwrap();
    assert_eq!(r["counts"]["decks_created"],0);
    assert_eq!(r["affected"]["deck_ids"],json!(["4","5"]));
    assert!(f.names().contains(&(4,"F\u{1f}A\u{1f}B\u{1f}C".into())));
    assert!(f.names().contains(&(5,"F\u{1f}A\u{1f}B\u{1f}C\u{1f}Child".into())));
    assert!(!f.names().iter().any(|(_,name)|name=="F\u{1f}A"));
    let after:Vec<SqlValue>=f.c.query_row("SELECT * FROM decks WHERE id=3",[],|r|(0..6).map(|i|r.get(i)).collect()).unwrap();
    assert_eq!(ancestor,after);assert_eq!(f.stamp(),(10000,8,5));
    let stamps:Vec<(i64,i64)>=f.c.prepare("SELECT mtime_secs,usn FROM decks WHERE id IN (4,5)").unwrap().query_map([],|r|Ok((r.get(0)?,r.get(1)?))).unwrap().map(|r|r.unwrap()).collect();
    assert_eq!(stamps,vec![(10,7);2]);
}

#[test]
fn fsrs_move_validates_effective_preset_before_any_write_without_processed_cards() {
    // Both direct and missing-preset fallback reads must validate, for new
    // cards as well as review cards without history.
    for (assigned,effective) in [(7,7),(7,1),(1,1)] {
        for kind in [0,2] {
            for corrupt_blob in [false,true] {
                let f=Fixture::new();f.deck(2,"Target",None);f.assign_preset(2,assigned);
                f.set_config("fsrs","true");f.card(10,100,1,kind,kind as i8,8);
                f.preset(effective,"2026-02-30");
                if corrupt_blob {
                    f.c.execute("UPDATE deck_config SET config=x'ff' WHERE id=?1",[effective]).unwrap();
                }
                let before=f.state();let changes=f.c.total_changes();
                assert_eq!(f.call("move_cards",json!({"card_ids":["10"],"deck_id":"2"})).unwrap_err().code,"unsupported_collection");
                assert_eq!(f.c.total_changes(),changes);assert_eq!(f.state(),before);
            }
        }
    }
}

#[test]
fn fsrs_move_cutoff_validation_follows_lenient_gregorian_dates() {
    for (cutoff,valid) in [
        ("",true),("2026-01-03",true),("2026-1-3",true),("\u{2003}2026- 1-\t3",true),
        ("+2026-01-03",true),("26-01-03",true),("-2026-01-03",true),("0000-2-29",true),
        ("2000-2-29",true),("-262143-1-1",true),("+262142-12-31",true),
        ("2026-01-03 ",false),("02026-01-03",false),("2026-02-30",false),("1900-2-29",false),
        ("2026-13-01",false),("2026/01/03",false),("2026-01-03T00:00",false),("garbage",false),
        ("+ 2026-1-1",false),("+262143-1-1",false),("-262144-1-1",false),
        ("+999999999999999999999-1-1",false),("2026-001-1",false),("2026-1-0",false),
    ] {
        let f=Fixture::new();f.deck(2,"Target",None);f.preset(1,cutoff);
        f.set_config("fsrs","true");f.card(10,100,1,0,0,8);
        let before=f.state();let result=f.call("move_cards",json!({"card_ids":["10"],"deck_id":"2"}));
        if valid {
            let r=result.unwrap();assert_eq!(r["readback"]["cards"][0]["deck_id"],"2");
            assert_eq!(f.stamp(),(10000,8,5));
        } else {
            assert_eq!(result.unwrap_err().code,"unsupported_collection","{cutoff:?}");
            assert_eq!(f.state(),before);
        }
    }
}

#[test]
fn fsrs_target_preset_fallback_and_validation_apply_only_to_effective_fsrs_moves() {
    for (fsrs,moved) in [(false,true),(true,false)] {
        let f=Fixture::new();f.deck(2,"Target",None);f.preset(1,"invalid");
        f.set_config("fsrs",if fsrs {"true"} else {"false"});
        f.card(10,100,if moved {1} else {2},0,0,8);
        let before=f.state();
        let r=f.call("move_cards",json!({"card_ids":["10"],"deck_id":"2"})).unwrap();
        assert_eq!(r["changed"],usize::from(moved));
        if !moved {assert_eq!(f.state(),before);}
    }
    // A valid assigned preset wins over an invalid default; when both are
    // missing the built-in cutoff is empty and no preset is written.
    for have_preset in [false,true] {
        let f=Fixture::new();f.deck(2,"Target",None);f.assign_preset(2,7);
        if have_preset {f.preset(7,"");f.preset(1,"invalid");}
        f.set_config("fsrs","true");f.card(10,100,1,0,0,8);
        f.call("move_cards",json!({"card_ids":["10"],"deck_id":"2"})).unwrap();
        assert_eq!(f.c.query_row("SELECT count(*) FROM deck_config",[],|r|r.get::<_,i64>(0)).unwrap(),if have_preset {2} else {0});
    }
}

#[test]
fn filtered_create_rebuild_and_empty_preserve_memory_and_home_schedule() {
    fn assert_schedule_and_memory(c: &Connection, expected: [i64; 5], data: &str) {
        let [deck,home,home_due,due,queue]=expected;
        let matches:bool=c.query_row(
            "SELECT (did,odid,odue,due,queue,data)=(?1,?2,?3,?4,?5,?6) FROM cards WHERE id=10",
            params![deck,home,home_due,due,queue,data],|row|row.get(0),
        ).unwrap();
        assert!(matches,"unexpected schedule or memory for card 10: {expected:?}");
    }
    let f=Fixture::new();f.card(10,100,1,2,2,20);f.card(11,101,1,0,-1,3);
    let data=r#"{ "s":4,"d":5,"lrt":9,"future":1e400 }"#;
    f.c.execute("UPDATE cards SET data=?1 WHERE id=10",[data]).unwrap();
    let result=f.call("manage_filtered_deck",json!({"mode":"create","name":"Generated Filtered","search":"is:review","limit":100,"order":6,"reschedule":false})).unwrap();
    let id=result["readback"]["decks"].as_array().unwrap().iter().find(|d|d["name"]=="Generated Filtered").unwrap()["deck_id"].as_str().unwrap().to_owned();
    let id_number=id.parse::<i64>().unwrap();
    let stored=super::super::read::deck(&f.c,id_number).unwrap().unwrap();
    let meguri_model::proto::deck::DeckKind::Filtered(definition)=&stored.kind.kind else {panic!("filtered protobuf required")};
    assert!(!definition.reschedule);assert_eq!(definition.search_terms[0].search,"is:review");
    assert_schedule_and_memory(&f.c,[id_number,1,20,-100000,2],data);
    assert_eq!(f.c.query_row("SELECT did FROM cards WHERE id=11",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    f.call("manage_filtered_deck",json!({"mode":"rebuild","deck_id":id,"order":2})).unwrap();
    f.call("manage_filtered_deck",json!({"mode":"empty","deck_id":id})).unwrap();
    assert_schedule_and_memory(&f.c,[1,0,0,20,2],data);
    assert_eq!(f.c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),0);
}
#[test]
fn filtered_no_match_or_normal_name_collision_rolls_back_definition_and_members() {
    let f=Fixture::new();f.card(10,100,1,2,2,20);
    let before=f.state();
    assert_eq!(f.call("manage_filtered_deck",json!({"mode":"create","name":"Generated Empty","search":"cid:999"})).unwrap_err().code,"no_matching_cards");
    assert_eq!(f.state(),before);
    assert_eq!(f.call("manage_filtered_deck",json!({"mode":"create","name":"Generated","search":"is:review"})).unwrap_err().code,"invalid_input");
    assert_eq!(f.state(),before);
    f.call("manage_filtered_deck",json!({"mode":"create","name":"Generated Empty","search":"cid:999","allow_empty":true})).unwrap();
}

#[test]
fn empty_filtered_rebuild_is_exact_noop_even_with_exhausted_stamps() {
    let f=Fixture::new();
    let created=f.call("manage_filtered_deck",json!({"mode":"create","name":"Generated Empty","search":"cid:999","order":5,"allow_empty":true})).unwrap();
    let id=created["results"][0]["deck_id"].as_str().unwrap();
    f.c.execute("UPDATE decks SET mtime_secs=1,usn=2 WHERE id=?1",[id]).unwrap();
    f.c.execute("UPDATE col SET usn=?1",[i32::MAX]).unwrap();
    let before=f.state();
    for args in [
        json!({"mode":"rebuild","deck_id":id}),
        json!({"mode":"rebuild","deck_id":id,"name":"Generated Empty","search":"cid:999","order":5,"reschedule":true,"allow_empty":true}),
    ] {
        let preview=f.preview("manage_filtered_deck",args.clone()).unwrap();
        let applied=f.call("manage_filtered_deck",args).unwrap();
        assert_eq!(preview,applied);assert_eq!(applied["changed"],0);assert_eq!(applied["unchanged"],1);
        assert_eq!(applied["results"][0]["changed"],false);
        assert_eq!(applied["counts"]["decks_updated"],0);assert_eq!(applied["counts"]["cards_updated"],0);
        assert_eq!(applied["filtered"]["released"],0);assert_eq!(applied["filtered"]["gathered"],0);
        assert_eq!(applied["readback"]["decks"][0]["deck_id"],id);
        assert_eq!(f.state(),before);
    }
}

#[test]
fn filtered_membership_only_rebuild_stamps_collection_and_keeps_deck_readback() {
    let f=Fixture::new();f.card(10,100,1,2,2,20);
    let created=f.call("manage_filtered_deck",json!({"mode":"create","name":"Generated Filtered","search":"cid:10","order":5})).unwrap();
    let id=created["results"][0]["deck_id"].as_str().unwrap();
    let deck_before:Vec<SqlValue>=f.c.query_row("SELECT * FROM decks WHERE id=?1",[id],|r|(0..6).map(|i|r.get(i)).collect()).unwrap();
    let stamp_before=f.stamp();
    // Suspending the member makes the rebuild release it without gathering.
    f.c.execute("UPDATE cards SET queue=-1 WHERE id=10",[]).unwrap();
    let args=json!({"mode":"rebuild","deck_id":id});let before=f.state();
    let preview=f.preview("manage_filtered_deck",args.clone()).unwrap();assert_eq!(f.state(),before);
    let rebuilt=f.call("manage_filtered_deck",args).unwrap();assert_eq!(rebuilt,preview);
    assert_eq!(rebuilt["changed"],1);assert_eq!(rebuilt["results"][0]["changed"],true);
    assert_eq!(rebuilt["counts"]["decks_updated"],0);assert_eq!(rebuilt["counts"]["cards_updated"],1);
    assert_eq!(rebuilt["affected"]["deck_ids"],json!([]));
    assert_eq!(rebuilt["filtered"]["released"],1);assert_eq!(rebuilt["filtered"]["gathered"],0);
    assert_eq!(rebuilt["readback"]["decks"][0]["deck_id"],id);
    assert_eq!(rebuilt["readback"]["cards"][0]["deck_id"],"1");
    let deck_after:Vec<SqlValue>=f.c.query_row("SELECT * FROM decks WHERE id=?1",[id],|r|(0..6).map(|i|r.get(i)).collect()).unwrap();
    assert_eq!(deck_after,deck_before);
    assert_eq!(f.stamp().1,stamp_before.1+1);
}

#[test]
fn filtered_optional_members_reject_null_and_empty_rejects_explicit_false() {
    let f=Fixture::new();f.deck(2,"Filtered",Some(false));f.card(10,100,2,2,2,-100000);
    f.c.execute("UPDATE cards SET odid=1,odue=20",[]).unwrap();
    let before=f.state();
    for key in ["deck_id","name","search","limit","order","reschedule","allow_empty"] {
        let mut args=json!({"mode":"rebuild","deck_id":"2"});args[key]=Value::Null;
        assert_eq!(f.call("manage_filtered_deck",args).unwrap_err().code,"invalid_input","{key}");
        assert_eq!(f.state(),before);
    }
    for value in [json!(false),json!(true),Value::Null] {
        assert_eq!(f.call("manage_filtered_deck",json!({"mode":"empty","deck_id":"2","allow_empty":value})).unwrap_err().code,"invalid_input");
        assert_eq!(f.state(),before);
    }
}

#[test]
fn filtered_disjoint_rebuilds_keep_exact_counts_and_compact_identity_readbacks() {
    for n in [999i64,5000] {
        let f=Fixture::new();f.deck(2,"Other",None);
        for i in 0..n {
            f.card(10+i,100_000+i,1,2,2,20);
            f.card(20_000+i,200_000+i,2,2,2,30);
        }
        // Exercise work beyond the ordinary two-MiB action budget as well.
        if n==5000 {
            f.c.execute("UPDATE cards SET data=?1",[json!({"future":"x".repeat(256)}).to_string()]).unwrap();
        }
        // The largest build also exercises the bounded target + ten parents.
        let name=if n==5000 {"a::b::c::d::e::f::g::h::i::j::Filtered"} else {"Filtered"};
        let first=f.call("manage_filtered_deck",json!({"mode":"create","name":name,"search":"did:1","limit":n,"order":5})).unwrap();
        let id=first["results"][0]["deck_id"].as_str().unwrap();
        assert_eq!(first["filtered"]["gathered"],n);
        assert_eq!(first["filtered"]["membership_count"],n);
        let preview=f.preview("manage_filtered_deck",json!({"mode":"rebuild","deck_id":id,"search":"did:2"})).unwrap();
        let rebuilt=f.call("manage_filtered_deck",json!({"mode":"rebuild","deck_id":id,"search":"did:2"})).unwrap();
        assert_eq!(preview,rebuilt);
        assert_eq!(rebuilt["filtered"]["released"],n);assert_eq!(rebuilt["filtered"]["gathered"],n);
        assert_eq!(rebuilt["counts"]["cards_updated"],2*n);
        assert_eq!(rebuilt["filtered"]["affected_card_count"],2*n);
        assert_eq!(rebuilt["filtered"]["membership_count"],n);
        assert_ne!(rebuilt["filtered"]["membership_sha256"],first["filtered"]["membership_sha256"]);
        assert_eq!(rebuilt["filtered"]["membership_sha256"].as_str().unwrap().len(),64);
        assert_eq!(rebuilt["filtered"]["sampled"],true);
        assert!(rebuilt["readback"]["cards"].as_array().unwrap().len()<=FILTERED_SAMPLE);
        assert!(rebuilt["affected"]["card_ids"].as_array().unwrap().len()<=FILTERED_SAMPLE);
        assert!(serde_json::to_vec(&rebuilt).unwrap().len()<=super::super::MAX_RESULT_BYTES);
        let number=id.parse::<i64>().unwrap();
        let actual:Vec<i64>=f.c.prepare("SELECT id FROM cards WHERE did=?1 ORDER BY id").unwrap().query_map([number],|r|r.get(0)).unwrap().map(|r|r.unwrap()).collect();
        assert_eq!(actual,(20_000..20_000+n).collect::<Vec<_>>());
        assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE did=1 AND due=20 AND odid=0 AND odue=0 AND mod=10 AND usn=8",[],|r|r.get::<_,i64>(0)).unwrap(),n);
        let empty=f.call("manage_filtered_deck",json!({"mode":"empty","deck_id":id})).unwrap();
        assert_eq!(empty["filtered"]["released"],n);assert_eq!(empty["filtered"]["membership_count"],0);
        assert_eq!(f.c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    }
}

#[test]
fn filtered_empty_has_a_separate_ten_thousand_card_cap_and_keeps_definition() {
    let f=Fixture::new();f.deck(2,"Filtered",Some(false));
    for id in 10..10+MAX_FILTERED_CHANGES as i64+1 {f.card(id,id+100_000,2,2,2,-100000);}
    f.c.execute("UPDATE cards SET odid=1,odue=20",[]).unwrap();
    let before=f.c.total_changes();
    assert_eq!(f.call("manage_filtered_deck",json!({"mode":"empty","deck_id":"2"})).unwrap_err().code,"result_too_large");
    assert_eq!(f.c.total_changes(),before);
    f.c.execute("DELETE FROM cards WHERE id=?1",[10+MAX_FILTERED_CHANGES as i64]).unwrap();
    let kind:Vec<u8>=f.c.query_row("SELECT kind FROM decks WHERE id=2",[],|r|r.get(0)).unwrap();
    let r=f.call("manage_filtered_deck",json!({"mode":"empty","deck_id":"2"})).unwrap();
    assert_eq!(r["counts"]["cards_updated"],10_000);assert_eq!(r["filtered"]["released"],10_000);
    assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE did=1 AND due=20 AND odid=0 AND odue=0",[],|r|r.get::<_,i64>(0)).unwrap(),10_000);
    assert_eq!(f.c.query_row("SELECT kind FROM decks WHERE id=2",[],|r|r.get::<_,Vec<u8>>(0)).unwrap(),kind);
    assert!(serde_json::to_vec(&r).unwrap().len()<=super::super::MAX_RESULT_BYTES);
}

#[test]
fn filtered_preview_release_reuses_shared_deck_reads_and_restores_day_zero() {
    let f=Fixture::new();f.deck(2,"Preview",Some(true));
    let mut home=NormalDeck::default();home.config_id=1;home.description="x".repeat(60_000);
    f.c.execute("UPDATE decks SET kind=?1 WHERE id=1",[ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(home))).to_bytes().as_ref()]).unwrap();
    // Re-reading this home for each member would exceed the 32 MiB work cap.
    for id in 10..610 {f.card(id,id+1000,2,2,4,1_700_000_000);}
    f.c.execute("UPDATE cards SET odid=1,odue=0",[]).unwrap();
    let args=json!({"mode":"empty","deck_id":"2"});let before=f.state();
    let preview=f.preview("manage_filtered_deck",args.clone()).unwrap();assert_eq!(f.state(),before);
    let result=f.call("manage_filtered_deck",args).unwrap();assert_eq!(result,preview);
    assert_eq!(result["filtered"]["released"],600);
    assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE did=1 AND due=0 AND queue=2 AND odid=0 AND odue=0",[],|r|r.get::<_,i64>(0)).unwrap(),600);
}

#[test]
fn filtered_gathering_skips_damaged_filtered_members_before_the_limit() {
    for reschedule in [true,false] {
        let f=Fixture::new();f.deck(2,"Filtered",Some(false));f.deck(3,"Elsewhere",Some(true));
        for (deck,cases) in [
            // Eligible cards: (id, note, type, queue, due).
            (1,&[(10,100,0,0,0),(11,101,1,1,1_700_000_000),(12,102,3,3,-7),(13,103,2,2,20)][..]),
            // A missing odid does not make a current filtered deck a normal home.
            (3,&[(14,90,2,2,1),(15,91,2,2,2)][..]),
            // Suspended and buried cards stay excluded.
            (1,&[(16,92,2,-1,3),(17,93,2,-3,4)][..]),
        ] {
            for &(id,note,kind,queue,due) in cases {f.card(id,note,deck,kind,queue,due);}
        }
        f.c.execute("UPDATE cards SET odid=1 WHERE id=15",[]).unwrap();
        f.c.execute("UPDATE cards SET ivl=-1 WHERE id=14",[]).unwrap();
        let mut definition=FilteredDeck::default();definition.reschedule=reschedule;
        definition.search_terms=vec![
            meguri_model::proto::deck::SearchTerm::new("cid:10,11,12".into(),3,5),
            meguri_model::proto::deck::SearchTerm::new(String::new(),1,5),
        ];
        f.c.execute("UPDATE decks SET kind=?1 WHERE id=2",[ProtoBlob::new(DeckKindMessage::new(DeckKind::Filtered(definition))).to_bytes().as_ref()]).unwrap();
        let r=f.call("manage_filtered_deck",json!({"mode":"rebuild","deck_id":"2"})).unwrap();
        assert_eq!(r["filtered"]["gathered"],4);assert_eq!(r["filtered"]["sampled"],false);
        assert_eq!(r["readback"]["cards"].as_array().unwrap().len(),4);
        let actual:Vec<Vec<i64>>=f.c.prepare("SELECT id,due,queue,odue,type FROM cards WHERE did=2 ORDER BY id").unwrap().query_map([],|r|(0..5).map(|i|r.get(i)).collect()).unwrap().map(|r|r.unwrap()).collect();
        assert_eq!(actual,vec![
            vec![10,0,if reschedule {0}else{2},0,0],
            vec![11,-99999,if reschedule {1}else{2},1_700_000_000,1],
            vec![12,-7,if reschedule {3}else{2},-7,3],
            vec![13,-99997,2,20,2],
        ]);
        assert_eq!(f.c.query_row("SELECT odid FROM cards WHERE id=14",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        // No self-loop when damaged cards remain in the rebuilt target itself.
        f.c.execute("UPDATE cards SET odid=0 WHERE id=13",[]).unwrap();
        f.call("manage_filtered_deck",json!({"mode":"rebuild","deck_id":"2"})).unwrap();
        assert_eq!(f.c.query_row("SELECT odid FROM cards WHERE id=13",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    }
}

#[test]
fn filtered_candidates_use_existing_card_and_deck_validation_atomically() {
    for damage in ["UPDATE cards SET did=999 WHERE id=10", "UPDATE cards SET did=10000 WHERE id=10",
        "UPDATE decks SET kind=x'ff' WHERE id=1", "UPDATE cards SET ivl=-1 WHERE id=10",
        "UPDATE cards SET queue=265 WHERE id=10", "UPDATE cards SET queue=256 WHERE id=10",
        "UPDATE cards SET type=256 WHERE id=10", "UPDATE cards SET usn='damaged' WHERE id=10"] {
        let f=Fixture::new();f.card(10,100,1,2,2,20);f.card(11,101,1,2,2,21);
        f.c.execute(damage,[]).unwrap();let before=f.state();
        assert_eq!(f.call("manage_filtered_deck",json!({"mode":"create","name":"Filtered","search":"","order":5})).unwrap_err().code,"unsupported_collection","{damage}");
        assert_eq!(f.state(),before,"{damage}");
    }
}

#[test]
fn filtered_all_orders_use_frozen_fixture_randomness_and_keep_small_readbacks() {
    let f=Fixture::new();
    for id in 10..14 {f.card(id,id+100,1,2,2,20);}
    for order in 0..=10 {
        let args=json!({"mode":"create","name":"Filtered","search":"","order":order,"limit":2});
        let preview=f.preview("manage_filtered_deck",args.clone()).unwrap();
        let applied=f.call("manage_filtered_deck",args).unwrap();
        assert_eq!(preview,applied,"order={order}");
        assert_eq!(applied["filtered"]["gathered"],2);assert_eq!(applied["filtered"]["sampled"],false);
        assert_eq!(applied["readback"]["cards"].as_array().unwrap().len(),2);
        let id=applied["results"][0]["deck_id"].as_str().unwrap();
        f.call("delete_decks",json!({"deck_ids":[id]})).unwrap();
    }
}

#[test]
fn filtered_edit_preserves_unknowns_at_every_protobuf_level() {
    let f=Fixture::new();f.deck(2,"Filtered",Some(false));f.card(10,100,1,2,2,20);
    // Synthetic field 100 at the container, filtered definition and search term.
    let mut term=vec![0x0a,9];term.extend_from_slice(b"is:review");term.extend_from_slice(&[0x10,5,0x18,2,0xa0,0x06,7]);
    let mut definition=vec![8,1,0x12,term.len() as u8];definition.extend(term);definition.extend_from_slice(&[0x38,60,0xa0,0x06,8]);
    let mut kind=vec![0x12,definition.len() as u8];kind.extend(definition);kind.extend_from_slice(&[0xa0,0x06,9]);
    let common=vec![0x10u8,1,0xa0,0x06,10];
    f.c.execute("UPDATE decks SET kind=?1,common=?2 WHERE id=2",params![kind,common]).unwrap();
    let before=super::super::read::deck(&f.c,2).unwrap().unwrap();
    f.call("manage_filtered_deck",json!({"mode":"rebuild","deck_id":"2","search":"","limit":1,"order":1,"reschedule":false})).unwrap();
    let after=super::super::read::deck(&f.c,2).unwrap().unwrap();
    assert_eq!(before.common.to_bytes(),after.common.to_bytes());
    assert_eq!(before.kind.unknown_fields(),after.kind.unknown_fields());
    let (DeckKind::Filtered(a),DeckKind::Filtered(b))=(&before.kind.kind,&after.kind.kind) else {panic!("fixture filtered kind")};
    assert_eq!(a.unknown_fields(),b.unknown_fields());
    let (before_term,term)=(&a.search_terms[0],&b.search_terms[0]);
    assert_eq!(before_term.unknown_fields(),term.unknown_fields());
    assert_eq!(b.preview_again_secs,60);assert!(!b.reschedule);
    assert_eq!((term.search.as_str(),term.limit,term.order),("",1,1));
    f.call("manage_filtered_deck",json!({"mode":"empty","deck_id":"2"})).unwrap();
    assert_eq!(f.c.query_row("SELECT kind FROM decks WHERE id=2",[],|r|r.get::<_,Vec<u8>>(0)).unwrap(),after.kind.to_bytes().into_owned());
}

#[test]
fn filtered_build_limits_and_parent_validation_rollback() {
    let f=Fixture::new();f.card(10,100,1,2,2,20);
    f.deck(2,"Parent\u{1f}Existing",None);f.deck(3,"Filtered",Some(false));
    let before=f.state();
    for args in [
        json!({"mode":"create","name":"Parent","search":""}),
        json!({"mode":"create","name":"Filtered::Child","search":""}),
        json!({"mode":"create","name":"Other","search":"","limit":5001}),
        json!({"mode":"create","name":"Other","search":"","limit":0}),
        json!({"mode":"rebuild","deck_id":"3","limit":5001}),
        json!({"mode":"create","name":"a::b::c::d::e::f::g::h::i::j::k::Filtered","search":""}),
    ] {
        assert_eq!(f.call("manage_filtered_deck",args).unwrap_err().code,"invalid_input");assert_eq!(f.state(),before);
    }
    for limits in [vec![5001],vec![3000,3000]] {
        let total=limits.iter().map(|limit|u64::from(*limit)).sum::<u64>();
        let mut definition=FilteredDeck::default();definition.reschedule=true;
        definition.search_terms=limits.into_iter().map(|limit|meguri_model::proto::deck::SearchTerm::new(String::new(),limit,5)).collect();
        f.c.execute("UPDATE decks SET kind=?1 WHERE id=3",[ProtoBlob::new(DeckKindMessage::new(DeckKind::Filtered(definition))).to_bytes().as_ref()]).unwrap();
        let before=f.state();
        let error=f.call("manage_filtered_deck",json!({"mode":"rebuild","deck_id":"3"})).unwrap_err();
        assert_eq!(error.code,"result_too_large");assert_eq!(error.mcp_size,Some((total,5000,"cards")));
        assert_eq!(f.state(),before);
    }
}

#[test]
fn filtered_create_and_rename_normalize_adopted_ancestor_spelling() {
    for creating in [false,true] {
        let f=Fixture::new();f.deck(2,"\u{212a}",None);f.card(10,100,1,2,2,20);
        let mut args=json!({"mode":"create","name":"k::child","search":"","order":5});
        if !creating {
            f.deck(3,"Before",Some(false));args["mode"]=json!("rebuild");args["deck_id"]=json!("3");
        }
        let result=f.call("manage_filtered_deck",args).unwrap();
        let id=result["results"][0]["deck_id"].as_str().unwrap().parse::<i64>().unwrap();
        assert!(f.names().contains(&(id,"K\u{1f}child".into())));
        assert!(f.names().contains(&(2,"\u{212a}".into())));
    }
}

#[test]
fn filtered_payload_sampling_does_not_change_card_data_or_break_small_builds() {
    let f=Fixture::new();
    let data=json!({"future":"x".repeat(60_000)}).to_string();
    for id in 10..20 {
        f.card(id,id+100,1,2,2,20);
        f.c.execute("UPDATE cards SET data=?1 WHERE id=?2",params![data,id]).unwrap();
    }
    let r=f.call("manage_filtered_deck",json!({"mode":"create","name":"Filtered","search":"","order":5})).unwrap();
    assert_eq!(r["filtered"]["sampled"],true);assert_eq!(r["filtered"]["membership_count"],10);
    assert_eq!(r["counts"]["cards_updated"],10);
    assert!(r["readback"]["cards"].as_array().unwrap().len()<10);
    assert!(serde_json::to_vec(&r).unwrap().len()<=super::super::MAX_RESULT_BYTES);
    assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE data=?1",[data],|r|r.get::<_,i64>(0)).unwrap(),10);
}

#[test]
fn filtered_rebuild_change_budget_rolls_back_releases_and_partial_gathering() {
    let f=Fixture::new();f.deck(2,"Filtered",Some(false));
    for i in 0..5001 {f.card(10+i,100_000+i,2,2,2,-100000);}
    for i in 0..5000 {f.card(20_000+i,200_000+i,1,2,2,30);}
    f.c.execute("UPDATE cards SET odid=1,odue=20 WHERE did=2",[]).unwrap();
    let before_rebuild=f.state();
    assert_eq!(f.call("manage_filtered_deck",json!({"mode":"rebuild","deck_id":"2","search":"did:1","limit":5000,"order":5})).unwrap_err().code,"result_too_large");
    assert_eq!(f.state(),before_rebuild);
}

#[test]
fn filtered_mode_schemas_enforce_exact_members_through_wire_parsing() {
    fn accepts(args: &Value) -> bool {
        let parsed:Value=Backend::parse(&serde_json::to_vec(args).unwrap()).unwrap();
        let direct=super::super::management::validate("manage_filtered_deck",&parsed).is_ok();
        let preview=super::super::management::validate("preview_changes",&json!({"action":"manage_filtered_deck","arguments":parsed})).is_ok();
        assert_eq!(direct,preview);
        direct
    }
    let good=[
        json!({"mode":"empty","deck_id":"2"}),
        json!({"mode":"create","name":"Filtered","search":""}),
        json!({"mode":"rebuild","deck_id":"2"}),
    ];
    for args in &good {
        assert!(accepts(args));
        let mut revised=args.clone();revised["expected_revision"]=json!("r".repeat(43));
        // Revision belongs to direct tool arguments, outside preview's domain arguments.
        super::super::management::validate("manage_filtered_deck",&revised).unwrap();
        for required in if args["mode"]=="create" {vec!["mode","name","search"]} else {vec!["mode","deck_id"]} {
            let mut missing=args.clone();missing.as_object_mut().unwrap().remove(required);
            assert!(!accepts(&missing),"{missing}");
        }
        for (key,value) in [("name",json!("Filtered")),("search",json!("")),("limit",json!(1)),("order",json!(5)),("reschedule",json!(false)),("allow_empty",json!(false))] {
            let mut extended=args.clone();extended[key]=value;
            assert_eq!(accepts(&extended),args["mode"]!="empty","{extended}");
        }
    }
    let mut create=good[1].clone();create["deck_id"]=json!("2");assert!(!accepts(&create));
    for args in &good[1..] {
        let mut zero=args.clone();zero["limit"]=json!(0);assert!(!accepts(&zero));
    }
    let schema=descriptors().into_iter().find(|d|d.0=="manage_filtered_deck").unwrap().2;
    for branch in schema["oneOf"].as_array().unwrap() {
        let mode=branch["properties"]["mode"]["const"].as_str().unwrap();
        let expected=match mode {
            "empty"=>vec!["mode","deck_id"],
            "create"=>vec!["mode","name","search","limit","order","reschedule","allow_empty"],
            "rebuild"=>vec!["mode","deck_id","name","search","limit","order","reschedule","allow_empty"],
            _=>panic!("unexpected mode"),
        };
        assert_eq!(branch["additionalProperties"],false);
        assert_eq!(branch["properties"].as_object().unwrap().keys().map(String::as_str).collect::<BTreeSet<_>>(),expected.into_iter().collect());
    }
}

#[test]
fn filtered_membership_and_moves_leave_opaque_storage_untouched() {
    for data in [SqlValue::Blob(vec![0,255,1]),SqlValue::Text(r#" { "s":4,"d":5,"future":[1,2] } "#.into())] {
        for reschedule in [true,false] {
            let f=Fixture::new();f.deck(2,"Other",None);f.card(10,100,1,2,2,20);
            f.c.execute("UPDATE cards SET data=?1",[&data]).unwrap();
            let created=f.call("manage_filtered_deck",json!({"mode":"create","name":"Filtered","search":"","order":5,"reschedule":reschedule})).unwrap();
            let id=created["results"][0]["deck_id"].as_str().unwrap();
            let actions=[
                ("manage_filtered_deck",json!({"mode":"rebuild","deck_id":id})),
                ("move_cards",json!({"card_ids":["10"],"deck_id":"2"})),
                ("manage_filtered_deck",json!({"mode":"rebuild","deck_id":id})),
                ("manage_filtered_deck",json!({"mode":"empty","deck_id":id})),
                ("move_cards",json!({"card_ids":["10"],"deck_id":"1"})),
            ];
            for action in std::iter::once(None).chain(actions.into_iter().map(Some)) {
                if let Some((tool,args))=action {f.call(tool,args).unwrap();}
                assert_eq!(f.c.query_row("SELECT data FROM cards WHERE id=10",[],|r|r.get::<_,SqlValue>(0)).unwrap(),data);
            }
        }
    }
    let f=Fixture::new();f.card(10,100,1,2,2,20);
    f.c.execute("UPDATE cards SET data=x'00ff01'",[]).unwrap();
    f.call("forget_cards",json!({"card_ids":["10"],"restore_position":false,"reset_counts":false})).unwrap();
    assert_eq!(f.c.query_row("SELECT data FROM cards WHERE id=10",[],|r|r.get::<_,SqlValue>(0)).unwrap(),SqlValue::Text("{}".into()));
}

#[test]
fn stored_zero_limit_terms_skip_search_validation_and_gathering() {
    for terms in [vec![(0,"(")],vec![(0,"")],vec![(0,"("),(1,"cid:10")],vec![(1,"cid:10"),(0,"(")],vec![(0,"("),(0,"")]] {
        let expected=terms.iter().map(|(limit,_)|*limit).sum::<u32>();
        let f=Fixture::new();f.deck(2,"Filtered",Some(false));f.card(10,100,1,2,2,20);
        f.filtered_terms(2,terms.into_iter().map(|(limit,search)|SearchTerm::new(search.into(),limit,5)).collect());
        let kind:Vec<u8>=f.c.query_row("SELECT kind FROM decks WHERE id=2",[],|r|r.get(0)).unwrap();
        let before=f.state();let args=json!({"mode":"rebuild","deck_id":"2"});
        let preview=f.preview("manage_filtered_deck",args.clone()).unwrap();assert_eq!(f.state(),before);
        let result=f.call("manage_filtered_deck",args).unwrap();assert_eq!(result,preview);
        assert_eq!(result["filtered"]["gathered"],expected);
        assert_eq!(result["filtered"]["membership_count"],expected);
        assert_eq!(f.c.query_row("SELECT kind FROM decks WHERE id=2",[],|r|r.get::<_,Vec<u8>>(0)).unwrap(),kind);
        if expected==0 {assert_eq!(f.state(),before);}
    }
}

#[test]
fn damaged_filtered_members_are_stamped_but_only_real_releases_are_counted() {
    for mode in ["empty","rebuild"] {
        let f=Fixture::new();f.deck(2,"Filtered",Some(false));
        f.filtered_terms(2,vec![SearchTerm::new("cid:999".into(),1,5)]);
        for id in [10,11] {f.card(id,id+100,2,2,2,-100000);}
        f.c.execute("UPDATE cards SET odue=20,odid=CASE id WHEN 10 THEN 1 ELSE 0 END",[]).unwrap();
        let result=f.call("manage_filtered_deck",json!({"mode":mode,"deck_id":"2"})).unwrap();
        assert_eq!(result["filtered"]["released"],1);assert_eq!(result["filtered"]["membership_count"],1);
        assert_eq!(result["counts"]["cards_updated"],2);
        assert_eq!(f.c.query_row("SELECT count(*) FROM cards WHERE mod=10 AND usn=7 AND odue=0 AND odid=0",[],|r|r.get::<_,i64>(0)).unwrap(),2);
        assert_eq!(f.stamp(),(10000,8,5));
    }
}

#[test]
fn filtered_readbacks_reserve_the_real_journal_preview_envelope() {
    use super::super::management::{self,journal};
    let f=Fixture::new();
    for id in 10..19 {f.card(id,id+100,1,2,2,20);}
    let args=json!({"mode":"create","name":"Filtered","search":"","order":5});
    let base=f.preview("manage_filtered_deck",args.clone()).unwrap();
    // Put the complete effects just below the raw result cap: wrapping those
    // effects in the real Plan preview would overflow without early sampling.
    let payload=super::super::MAX_RESULT_BYTES-128-super::super::size(&base).unwrap()+2*9;
    for i in 0..9 {
        f.c.execute("UPDATE cards SET data=?1 WHERE id=?2",params!["x".repeat(payload/9+usize::from(i<payload%9)),10+i as i64]).unwrap();
    }
    let result=f.preview("manage_filtered_deck",args.clone()).unwrap();
    assert_eq!(result["filtered"]["sampled"],true);
    assert_eq!(result["filtered"]["membership_count"],9);
    let revision=management::expected_revision(&f.backend,&f.c,&f.ctx).unwrap();
    let plan=journal::Plan {
        binding:journal::Binding {context:f.ctx.clone(),grant:"generated".into()},
        action:"manage_filtered_deck".into(),arguments:args,expected_revision:revision.clone(),post_revision:revision,
        tape:management::Tape {now:10_000,random:vec![],positions:vec![]},changes:vec![],result,
        expires:600,dependencies:String::new(),undo:None,safety:None,
    };
    let preview=plan.preview(&"p".repeat(43)).unwrap();
    assert!(super::super::size(&preview).unwrap()<=super::super::MAX_RESULT_BYTES);
}
