// SPDX-License-Identifier: MIT
use super::*;
use meguri_model::proto::{ProtoBlob, deck::{DeckCommon, DeckKind, DeckKindMessage, FilteredDeck, NormalDeck, SearchTerm}, deck_config::DeckConfigMessage, notetype::{NotetypeConfig, FieldConfig, TemplateConfig}};
use rusqlite::types::Value as SqlValue;

const CRT: i64 = 1_893_456_000; // 2030-01-01 UTC
const NOW: i64 = (CRT + 20 * 86_400 + 12 * 3600) * 1000;

fn fixture() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    crate::collection::unicase::register(&c).unwrap();
    c.execute_batch(include_str!("../../../schema.sql")).unwrap();
    c.execute("INSERT INTO col VALUES(1,?1,123,42,18,0,7,0,'','','','','')", [CRT]).unwrap();
    normal(&c, 1, "Home");
    normal(&c, 2, "Home\u{1f}Child");
    normal(&c, 3, "Other");
    let preset = ProtoBlob::new(DeckConfigMessage::builtin_defaults()).to_bytes().into_owned();
    c.execute("INSERT INTO deck_config VALUES(1,'Generated preset',0,0,?1)", [preset]).unwrap();
    let nt = ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned();
    c.execute("INSERT INTO notetypes VALUES(10,'Generated type',0,0,?1)", [nt]).unwrap();
    let field = ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned();
    c.execute("INSERT INTO fields VALUES(10,0,'Front',?1)", [field]).unwrap();
    let template = ProtoBlob::new(TemplateConfig::default()).to_bytes().into_owned();
    c.execute("INSERT INTO templates VALUES(10,0,'Generated card',0,0,?1)", [template]).unwrap();
    for (key,value) in [("creationOffset",json!(0)),("rollover",json!(4)),("fsrs",json!(true)),("lastUnburied",json!(20))] { setting(&c, key, value); }
    c
}
fn setting(c: &Connection, key: &str, value: Value) {
    c.execute("INSERT OR REPLACE INTO config VALUES(?1,0,0,?2)", params![key,serde_json::to_vec(&value).unwrap()]).unwrap();
}
fn normal(c: &Connection, id: i64, name: &str) {
    let mut normal = NormalDeck::default(); normal.config_id = 1;
    let kind = ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned();
    let common = ProtoBlob::new(DeckCommon::default()).to_bytes().into_owned();
    c.execute("INSERT INTO decks VALUES(?1,?2,0,0,?3,?4)",params![id,name,common,kind]).unwrap();
}
fn filtered(c: &Connection, id: i64, name: &str, reschedule: bool, terms: &[(&str,u32,i32)]) {
    let mut f = FilteredDeck::default(); f.reschedule = reschedule;
    f.preview_again_secs = 60; f.preview_hard_secs = 600;
    for (text,limit,order) in terms {
        let mut term = SearchTerm::default(); term.search=(*text).into(); term.limit=*limit; term.order=*order;
        f.search_terms.push(term);
    }
    let kind = ProtoBlob::new(DeckKindMessage::new(DeckKind::Filtered(f))).to_bytes().into_owned();
    let common = ProtoBlob::new(DeckCommon::default()).to_bytes().into_owned();
    c.execute("INSERT INTO decks VALUES(?1,?2,0,0,?3,?4)", params![id,name,common,kind]).unwrap();
}
fn add_card(c: &Connection, id: i64, note: i64, deck: i64, kind: i64, queue: i64, due: i64) {
    c.execute("INSERT OR IGNORE INTO notes VALUES(?1,'generated-guid',10,111,0,' generated leech ','synthetic',0,0,0,'opaque note')", [note]).unwrap();
    c.execute("INSERT INTO cards VALUES(?1,?2,?3,0,111,3,?4,?5,?6,10,2500,9,2,123,0,0,160,?7)",
        params![id,note,deck,kind,queue,due," {\"future\": [1, 2]} "]).unwrap();
}
fn apply(c: &mut Connection, name: &str, request: Value) -> Result<Value> {
    let tx = c.transaction().unwrap();
    let value = run(&tx, NOW, 0, name, &request)?;
    tx.commit().unwrap(); Ok(value)
}
fn action(c: &mut Connection, action: Value) -> Result<Value> { apply(c,"action",json!({"action":action})) }
fn deck_action(c: &mut Connection, id: i64, kind: &str) -> Result<Value> { apply(c,"deck-action",json!({"action":{"kind":kind,"deck_id":id.to_string()}})) }
fn custom(c: &mut Connection, id: i64, custom: Value) -> Result<Value> { apply(c,"custom",json!({"deck_id":id.to_string(),"custom":custom})) }
fn scalar(c: &Connection, sql: &str) -> i64 { c.query_row(sql,[],|r|r.get(0)).unwrap() }
fn text(c: &Connection, sql: &str) -> String { c.query_row(sql,[],|r|r.get(0)).unwrap() }
fn dump(c: &Connection) -> Vec<(String,Vec<SqlValue>)> {
    let mut result = Vec::new();
    for (table,key) in [("col","id"),("notes","id"),("cards","id"),("decks","id"),("deck_config","id"),("config","key"),("revlog","id"),("graves","oid,type"),("tags","tag")] {
        let mut statement = c.prepare(&format!("SELECT * FROM {table} ORDER BY {key}")).unwrap();
        let columns = statement.column_count();
        let values = statement.query_map([],|r| (0..columns).map(|i|r.get(i)).collect::<rusqlite::Result<Vec<SqlValue>>>()).unwrap();
        for value in values { result.push((table.into(),value.unwrap())); }
    }
    result
}

#[test]
fn settings_reads_and_effective_noops_keep_opaque_values_and_missing_keys() {
    let mut c = fixture();
    setting(&c,"collapseTime",json!(90));
    setting(&c,"rollover",json!(30));
    c.execute("INSERT INTO config VALUES('hideAudioPlayButtons',0,0,'true')",[]).unwrap();
    let before = dump(&c);
    let settings = apply(&mut c,"settings",json!({"changes":{}})).unwrap();
    assert_eq!(settings,json!({"show_play_buttons":true,"interrupt_audio":true,"learn_ahead_minutes":1,"rollover_hour":23}));
    assert_eq!(apply(&mut c,"settings",json!({"changes":settings})).unwrap(),settings);
    assert_eq!(dump(&c),before);
    assert_eq!(text(&c,"SELECT typeof(val) FROM config WHERE key='hideAudioPlayButtons'"),"text");
}

#[test]
fn settings_patch_validates_first_and_publishes_only_supplied_changed_keys() {
    let mut c = fixture();
    setting(&c,"localOffset",json!(-60));
    let before = dump(&c);
    for changes in [json!({"show_play_buttons":false,"rollover_hour":24}),json!({"learn_ahead_minutes":1.0}),json!({"interrupt_audio":null}),json!({"fsrs":false})] {
        assert_eq!(apply(&mut c,"settings",json!({"changes":changes})).unwrap_err().code,"invalid_request");
        assert_eq!(dump(&c),before);
    }
    let result=apply(&mut c,"settings",json!({"changes":{"show_play_buttons":false,"interrupt_audio":false,"learn_ahead_minutes":999}})).unwrap();
    assert_eq!(result["show_play_buttons"],false); assert_eq!(result["learn_ahead_minutes"],999);
    assert_eq!(config(&c,"hideAudioPlayButtons").unwrap(),Some(json!(true)));
    assert_eq!(config(&c,"collapseTime").unwrap(),Some(json!(59_940)));
    assert_eq!(config(&c,"localOffset").unwrap(),Some(json!(-60)));
    assert_eq!(scalar(&c,"SELECT usn FROM col"),8);
    assert_eq!(scalar(&c,"SELECT count(*) FROM config WHERE usn=7"),3);
}

#[test]
fn flag_and_mark_noops_preserve_rows_and_real_changes_publish() {
    let mut c=fixture(); add_card(&c,100,1000,1,2,2,20);
    let data=text(&c,"SELECT data FROM cards WHERE id=100");
    assert_eq!(action(&mut c,json!({"kind":"flag","card_id":"100","flag":7})).unwrap(),Value::Null);
    assert_eq!(scalar(&c,"SELECT flags FROM cards WHERE id=100"),167);
    assert_eq!(text(&c,"SELECT data FROM cards WHERE id=100"),data);
    let after=dump(&c);
    action(&mut c,json!({"kind":"flag","card_id":"100","flag":7})).unwrap(); assert_eq!(dump(&c),after);
    action(&mut c,json!({"kind":"mark","note_id":"1000","marked":true})).unwrap();
    assert!(text(&c,"SELECT tags FROM notes WHERE id=1000").contains(" marked "));
    let after=dump(&c);
    action(&mut c,json!({"kind":"mark","note_id":"1000","marked":true})).unwrap(); assert_eq!(dump(&c),after);
    action(&mut c,json!({"kind":"mark","note_id":"1000","marked":false})).unwrap();
    assert_eq!(text(&c,"SELECT tags FROM notes WHERE id=1000")," generated leech ");
    assert_eq!(scalar(&c,"SELECT count(*) FROM revlog"),0);
}

#[test]
fn note_bury_skips_suspended_cards_and_establishes_browser_day_marker() {
    let mut c=fixture();
    for (id,queue) in [(100,0),(101,-1),(102,-2),(103,-3)] { add_card(&c,id,1000,1,0,queue,1); }
    setting(&c,"lastUnburied",json!(19));
    let tx=c.transaction().unwrap();
    run(&tx,NOW,-60,"action",&json!({"action":{"kind":"bury_note","note_id":"1000"}})).unwrap(); tx.commit().unwrap();
    assert_eq!(scalar(&c,"SELECT count(*) FROM cards WHERE queue=-3"),3);
    assert_eq!(scalar(&c,"SELECT mod FROM cards WHERE id=101"),111);
    assert_eq!(scalar(&c,"SELECT mod FROM cards WHERE id=103"),111);
    assert_eq!(config(&c,"lastUnburied").unwrap(),Some(json!(20)));
    assert_eq!(config(&c,"localOffset").unwrap(),None);
    action(&mut c,json!({"kind":"suspend_note","note_id":"1000"})).unwrap();
    assert_eq!(scalar(&c,"SELECT count(*) FROM cards WHERE queue=-1"),4);
}

#[test]
fn unbury_uses_current_deck_tree_and_restores_learning_by_due() {
    let mut c=fixture();
    add_card(&c,100,1000,1,0,-2,1); add_card(&c,101,1001,2,1,-3,20);
    add_card(&c,102,1002,2,3,-2,NOW/1000); add_card(&c,103,1003,2,2,-1,20);
    add_card(&c,104,1004,3,2,-3,20);
    c.execute("UPDATE cards SET odid=1 WHERE id=104",[]).unwrap();
    deck_action(&mut c,1,"unbury").unwrap();
    assert_eq!(scalar(&c,"SELECT queue FROM cards WHERE id=100"),0);
    assert_eq!(scalar(&c,"SELECT queue FROM cards WHERE id=101"),3);
    assert_eq!(scalar(&c,"SELECT queue FROM cards WHERE id=102"),1);
    assert_eq!(scalar(&c,"SELECT queue FROM cards WHERE id=103"),-1);
    assert_eq!(scalar(&c,"SELECT queue FROM cards WHERE id=104"),-3);
    let before=dump(&c); deck_action(&mut c,999,"unbury").unwrap(); assert_eq!(dump(&c),before);
}

#[test]
fn set_due_uses_browser_day_shared_rules_and_manual_history_server_stamps() {
    let mut c=fixture(); add_card(&c,100,1000,1,2,2,25);
    let boundary=CRT+21*86400+4*3600;
    c.execute("UPDATE cards SET data=?1",[format!(r#"{{"s":4.5,"d":5.048,"lrt":{},"future":{{"keep": [1, 2]}}}}"#,boundary-5*86400-64800)]).unwrap();
    action(&mut c,json!({"kind":"set_due","card_id":"100","days":"3!"})).unwrap();
    assert_eq!(scalar(&c,"SELECT due FROM cards WHERE id=100"),23);
    assert_eq!(scalar(&c,"SELECT ivl FROM cards WHERE id=100"),8);
    assert_eq!(scalar(&c,"SELECT factor FROM revlog"),549);
    assert_eq!(scalar(&c,"SELECT type FROM revlog"),4);
    assert_eq!(scalar(&c,"SELECT usn FROM revlog"),7);
    assert_eq!(scalar(&c,"SELECT usn FROM cards"),7);
    assert_eq!(scalar(&c,"SELECT usn FROM col"),8);
    assert_eq!(config(&c,"setDueReviewer").unwrap(),Some(json!("3!")));
    assert!(text(&c,"SELECT data FROM cards").contains(r#""future":{"keep": [1, 2]}"#));
}

#[test]
fn forget_restores_position_counts_choices_and_leech_tag_with_reset_marker() {
    let mut c=fixture(); add_card(&c,100,1000,1,2,2,20);
    c.execute("UPDATE cards SET data=?1",[r#"{"pos":42,"s":4,"d":5,"dr":0.9,"lrt":123,"future":true}"#]).unwrap();
    setting(&c,"nextPos",json!(99));
    action(&mut c,json!({"kind":"forget","card_id":"100","restore_position":true,"reset_counts":false})).unwrap();
    assert_eq!(scalar(&c,"SELECT due FROM cards"),42); assert_eq!(scalar(&c,"SELECT reps FROM cards"),9);
    assert_eq!(scalar(&c,"SELECT left FROM cards"),123); assert_eq!(scalar(&c,"SELECT ivl FROM revlog"),0);
    assert_eq!(scalar(&c,"SELECT lastIvl FROM revlog"),10); assert_eq!(scalar(&c,"SELECT factor FROM revlog"),0);
    assert_eq!(config(&c,"nextPos").unwrap(),Some(json!(99)));
    assert!(text(&c,"SELECT tags FROM notes").contains(" leech "));
    let data:Value=serde_json::from_str(&text(&c,"SELECT data FROM cards")).unwrap();
    assert_eq!(data.get("s"),None); assert_eq!(data.get("pos"),None); assert_eq!(data["lrt"],123); assert_eq!(data["future"],true);
    action(&mut c,json!({"kind":"forget","card_id":"100","restore_position":false,"reset_counts":true})).unwrap();
    assert_eq!(scalar(&c,"SELECT due FROM cards"),99); assert_eq!(scalar(&c,"SELECT reps FROM cards"),0);
    assert_eq!(config(&c,"nextPos").unwrap(),Some(json!(100)));
    assert_eq!(config(&c,"resetCountsReviewer").unwrap(),Some(json!(true)));
}

#[test]
fn lossy_scheduling_inputs_are_refused_without_mutating_any_row() {
    let mut c=fixture(); add_card(&c,100,1000,1,2,2,20);
    for data in ["not JSON",r#"{"s":4}"#,r#"{"s":4,"s":5,"d":5}"#,r#"{"s":1e40,"d":5}"#,r#"{"cd":null}"#] {
        c.execute("UPDATE cards SET data=?1",[data]).unwrap(); let before=dump(&c);
        for value in [json!({"kind":"forget","card_id":"100","restore_position":true,"reset_counts":true}),json!({"kind":"set_due","card_id":"100","days":"1"})] {
            assert_eq!(action(&mut c,value).unwrap_err().code,"unsupported_collection"); assert_eq!(dump(&c),before);
        }
    }
}

#[test]
fn delete_binds_exact_sibling_ids_and_count_and_refreshes_existing_graves() {
    let mut c=fixture(); add_card(&c,100,1000,1,2,2,20); add_card(&c,101,1000,1,2,2,20);
    let revision=note_revision(&c,1000).unwrap();
    let before=dump(&c);
    assert_eq!(action(&mut c,json!({"kind":"delete_note","note_id":"1000","note_revision":revision,"note_card_count":1})).unwrap_err().code,"note_conflict");
    assert_eq!(dump(&c),before);
    c.execute("UPDATE cards SET id=102 WHERE id=101",[]).unwrap(); let before=dump(&c);
    assert_eq!(action(&mut c,json!({"kind":"delete_note","note_id":"1000","note_revision":revision,"note_card_count":2})).unwrap_err().code,"note_conflict");
    assert_eq!(dump(&c),before);
    c.execute("INSERT INTO graves VALUES(100,0,1)",[]).unwrap();
    c.execute("INSERT INTO revlog VALUES(?1,100,0,3,1,1,1,0,1)",[NOW-1]).unwrap();
    let revision=note_revision(&c,1000).unwrap();
    action(&mut c,json!({"kind":"delete_note","note_id":"1000","note_revision":revision,"note_card_count":2})).unwrap();
    assert_eq!(scalar(&c,"SELECT count(*) FROM cards"),0); assert_eq!(scalar(&c,"SELECT count(*) FROM notes"),0);
    assert_eq!(scalar(&c,"SELECT count(*) FROM graves WHERE usn=7"),3); assert_eq!(scalar(&c,"SELECT count(*) FROM revlog"),1);
}

#[test]
fn filtered_rebuild_intersects_whole_expressions_and_second_term_membership() {
    let mut c=fixture();
    add_card(&c,100,1000,1,0,0,0); add_card(&c,101,1001,1,2,2,20); add_card(&c,102,1002,1,2,-1,20);
    filtered(&c,4,"Generated filtered",true,&[("cid:100 OR cid:102",100,5),("cid:100 OR cid:101",100,6)]);
    let data=text(&c,"SELECT data FROM cards WHERE id=100");
    deck_action(&mut c,4,"rebuild").unwrap();
    assert_eq!(scalar(&c,"SELECT count(*) FROM cards WHERE did=4"),2);
    assert_eq!(scalar(&c,"SELECT due FROM cards WHERE id=100"),0);
    assert_eq!(scalar(&c,"SELECT due FROM cards WHERE id=101"),-99_999);
    assert_eq!(scalar(&c,"SELECT odue FROM cards WHERE id=101"),20);
    assert_eq!(text(&c,"SELECT data FROM cards WHERE id=100"),data);
    deck_action(&mut c,4,"return_cards").unwrap();
    assert_eq!(scalar(&c,"SELECT count(*) FROM cards WHERE did=1"),3);
    assert_eq!(scalar(&c,"SELECT count(*) FROM cards WHERE odid!=0"),0);
}

#[test]
fn filtered_preview_zero_due_survives_return_and_invalid_second_term_rolls_back() {
    let mut c=fixture(); add_card(&c,100,1000,1,2,2,0);
    filtered(&c,4,"Generated preview",false,&[("cid:100",100,6)]);
    deck_action(&mut c,4,"rebuild").unwrap();
    c.execute("UPDATE cards SET queue=4,due=?1 WHERE id=100",[NOW/1000+60]).unwrap();
    deck_action(&mut c,4,"return_cards").unwrap();
    assert_eq!(scalar(&c,"SELECT due FROM cards"),0); assert_eq!(scalar(&c,"SELECT queue FROM cards"),2);
    let mut deck=deck(&c,4).unwrap();
    let DeckKind::Filtered(ref mut f)=deck.kind.kind else { panic!() };
    let mut term=SearchTerm::default(); term.search="(".into(); term.limit=100; f.search_terms.push(term);
    c.execute("UPDATE decks SET kind=?1 WHERE id=4",[deck.kind.to_bytes().as_ref()]).unwrap();
    let before=dump(&c); assert_eq!(deck_action(&mut c,4,"rebuild").unwrap_err().code,"invalid_request"); assert_eq!(dump(&c),before);
}

#[test]
fn more_new_records_parent_receipts_without_touching_children_or_selection() {
    let mut c=fixture(); setting(&c,"applyAllParentLimits",json!(true));
    normal(&c,4,"Home\u{1f}Child\u{1f}Grandchild");
    add_card(&c,100,1000,2,0,0,1);
    assert_eq!(custom(&mut c,2,json!({"kind":"more_new","count":5})).unwrap(),json!({"deck_id":"2","custom":{"kind":"more_new","count":5},"ids":["100"],"done":[]}));
    for id in [1,2] {
        let deck=deck(&c,id).unwrap(); assert_eq!(deck.common.new_studied,-5); assert_eq!(deck.common.last_day_studied,20);
        let receipt=meguri_model::schema11::deck::custom_study_data(&deck.common).unwrap();
        let receipt:Value=serde_json::from_str(&receipt).unwrap();
        assert_eq!(receipt["receipts"][0]["source"],2); assert_eq!(receipt["receipts"][0]["targets"],json!([1,2]));
    }
    assert_eq!(deck(&c,4).unwrap().common.new_studied,0);
    assert_eq!(config(&c,"curDeck").unwrap(),None);
    custom(&mut c,2,json!({"kind":"more_new","count":3})).unwrap();
    assert_eq!(deck(&c,1).unwrap().common.new_studied,-8);
    let DeckKind::Normal(normal)=deck(&c,2).unwrap().kind.kind.clone() else { panic!() }; assert_eq!(normal.extend_new,3);
}

#[test]
fn practice_is_ephemeral_literal_deck_scoped_and_excludes_inactive_and_assigned_cards() {
    let mut c=fixture();
    c.execute("UPDATE decks SET name=?1 WHERE id=1",["Quote \" * OR tag:x"]).unwrap();
    c.execute("UPDATE decks SET name=?1 WHERE id=2",["Quote \" * OR tag:x\u{1f}Child"]).unwrap();
    add_card(&c,100,1000,1,0,0,1); add_card(&c,101,1001,2,2,2,99);
    add_card(&c,102,1002,3,2,2,20); add_card(&c,103,1003,1,2,-1,20);
    add_card(&c,104,1004,1,2,-3,20); add_card(&c,105,1005,1,2,2,20);
    c.execute("UPDATE cards SET odid=3 WHERE id=105",[]).unwrap();
    setting(&c,"lastUnburied",json!(19)); let before=dump(&c);
    let scope=custom(&mut c,1,json!({"kind":"practice"})).unwrap();
    let mut ids=scope["ids"].as_array().unwrap().iter().map(|v|v.as_str().unwrap()).collect::<Vec<_>>(); ids.sort();
    assert_eq!(ids,vec!["100","101"]); assert_eq!(scope["done"],json!([])); assert_eq!(dump(&c),before);
}

#[test]
fn ahead_saves_filtered_definition_receipt_and_keeps_old_session_on_no_matches() {
    let mut c=fixture(); add_card(&c,100,1000,1,2,2,22); add_card(&c,101,1001,3,2,2,20);
    let scope=custom(&mut c,1,json!({"kind":"ahead","days":3})).unwrap();
    let id=scope["deck_id"].as_str().unwrap().parse::<i64>().unwrap(); let generated=deck(&c,id).unwrap();
    let DeckKind::Filtered(ref f)=generated.kind.kind else { panic!() };
    assert!(f.reschedule); assert_eq!(f.search_terms[0].order,6);
    assert_eq!(scalar(&c,"SELECT did FROM cards WHERE id=101"),3);
    let receipt:Value=serde_json::from_str(&meguri_model::schema11::deck::custom_study_data(&generated.common).unwrap()).unwrap();
    assert_eq!(receipt["session"]["source"],1); assert_eq!(receipt["session"]["request"]["mode"],"Ahead");
    let before=dump(&c); assert_eq!(custom(&mut c,2,json!({"kind":"ahead","days":1})).unwrap(),Value::Null); assert_eq!(dump(&c),before);
    assert_eq!(config(&c,"curDeck").unwrap(),None);
}

#[test]
fn forgotten_uses_recent_again_answers_and_preview_membership() {
    let mut c=fixture(); add_card(&c,100,1000,1,2,2,22); add_card(&c,101,1001,1,2,2,20);
    c.execute("INSERT INTO revlog VALUES(?1,100,0,1,1,1,0,1000,1)",[NOW-1000]).unwrap();
    c.execute("INSERT INTO revlog VALUES(?1,101,0,3,1,1,0,1000,1)",[NOW-2000]).unwrap();
    let result=custom(&mut c,1,json!({"kind":"forgotten","days":1})).unwrap();
    let id=result["deck_id"].as_str().unwrap().parse::<i64>().unwrap();
    assert_eq!(scalar(&c,&format!("SELECT count(*) FROM cards WHERE did={id}")),1);
    assert_eq!(scalar(&c,"SELECT odid FROM cards WHERE id=100"),1);
    let DeckKind::Filtered(ref f)=deck(&c,id).unwrap().kind.kind.clone() else { panic!() }; assert!(!f.reschedule);
    assert_eq!(scalar(&c,"SELECT count(*) FROM revlog"),2);
}

#[test]
fn custom_refusals_do_not_enable_fsrs_or_repair_clock_keys() {
    let mut c=fixture(); add_card(&c,100,1000,1,2,-3,20); setting(&c,"lastUnburied",json!(19));
    for value in [json!({"kind":"more_new","count":0}),json!({"kind":"forgotten","days":31}),json!({"kind":"ahead","days":0}),json!({"kind":"practice","extra":true})] {
        let before=dump(&c); assert_eq!(custom(&mut c,1,value).unwrap_err().code,"invalid_request"); assert_eq!(dump(&c),before);
    }
    setting(&c,"fsrs",json!(false)); let before=dump(&c);
    assert_eq!(custom(&mut c,1,json!({"kind":"more_new","count":1})).unwrap_err().code,"fsrs_policy_pending"); assert_eq!(dump(&c),before);
}

#[test]
fn actual_custom_start_unburies_without_card_stamp_changes() {
    let mut c=fixture(); add_card(&c,100,1000,1,0,-3,1); setting(&c,"lastUnburied",json!(19));
    custom(&mut c,1,json!({"kind":"more_new","count":1})).unwrap();
    assert_eq!(scalar(&c,"SELECT queue FROM cards"),0); assert_eq!(scalar(&c,"SELECT mod FROM cards"),111); assert_eq!(scalar(&c,"SELECT usn FROM cards"),3);
    assert_eq!(config(&c,"lastUnburied").unwrap(),Some(json!(20)));
    assert_eq!(config(&c,"localOffset").unwrap(),None);
}

#[test]
fn card_info_is_read_only_including_manual_history_and_current_filtered_deck() {
    let mut c=fixture(); add_card(&c,100,1000,1,2,-1,20);
    c.execute("INSERT INTO revlog VALUES(?1,100,0,3,-60,1,1,3456,0)",[NOW-2]).unwrap();
    c.execute("INSERT INTO revlog VALUES(?1,100,0,0,1,1,0,0,4)",[NOW-1]).unwrap();
    let before=dump(&c); let value=apply(&mut c,"card-info",json!({"card_id":"100"})).unwrap();
    assert_eq!(value["state"],"suspended"); assert_eq!(value["card_type"],"Generated card"); assert_eq!(value["note_type"],"Generated type");
    assert_eq!(value["history"][0]["rating"],Value::Null); assert_eq!(value["history"][1]["rating"],"good");
    assert_eq!(value["history"][1]["interval"],"1 minute"); assert_eq!(value["history"][1]["milliseconds"],3456);
    assert_eq!(dump(&c),before);
}
