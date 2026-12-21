// SPDX-License-Identifier: MIT
use super::*;

#[test]
fn clone_patches_effective_settings_and_assigns_only_selected_empty_decks() {
    let f=Fixture::new();let mid=f.create_type();f.note(mid.parse().unwrap(),1,true);
    f.deck(2,1);f.deck(9_007_199_254_740_993,77);
    let mut cfg=DeckConfigMessage::builtin_defaults();
    cfg.maximum_review_interval=0;cfg.historical_retention=f32::NAN;
    let mut raw=unknown(&ProtoBlob::new(cfg));
    raw.extend_from_slice(&[0x1a,4]);raw.extend_from_slice(&1.25f32.to_le_bytes());
    raw.extend_from_slice(&[0x2a,4]);raw.extend_from_slice(&2.5f32.to_le_bytes());
    f.c.execute("UPDATE deck_config SET config=?1 WHERE id=1",[&raw]).unwrap();
    let mut deck=read::deck(&f.c,2).unwrap().unwrap();
    if let DeckKind::Normal(n)=&mut deck.kind.kind {
        n.new_limit=Some(7);n.desired_retention=Some(0.91);
        let mut day=DayLimit::default();day.limit=8;day.today=5;n.new_limit_today=Some(day);
    }
    let kind=unknown(&deck.kind);let common=unknown(&deck.common);
    f.c.execute("UPDATE decks SET kind=?1,common=?2 WHERE id=2",params![kind,common]).unwrap();
    let selected=read::deck(&f.c,2).unwrap().unwrap();
    let source=f.c.query_row("SELECT * FROM deck_config WHERE id=1",[],row_values::<rusqlite::types::Value>).unwrap();
    let source_deck=read::deck(&f.c,1).unwrap().unwrap();
    let cards=f.c.query_row("SELECT * FROM cards WHERE id=9001",[],row_values::<rusqlite::types::Value>).unwrap();
    let before=f.snapshot();let stamp=f.stamp();
    let args=json!({"mode":"clone","source_preset_id":"1","name":"Configured clone",
        "settings":{"new_per_day":42,"learn_steps":"2m","new_card_insert_order":1,"desired_retention":0.85},
        "deck_ids":["9007199254740993","2"]});
    let preview=f.call_with("manage_presets",args.clone(),false,&Runtime::new(200_000)).unwrap();
    assert_eq!(f.snapshot(),before);
    let applied=f.call_with("manage_presets",args,true,&Runtime::new(200_000)).unwrap();
    assert_eq!(applied,preview);assert_eq!(applied["changed"],3);assert_eq!(applied["unchanged"],0);
    assert_eq!(applied["counts"],json!({"presets_created":1,"decks_changed":2,"decks_selected":2}));
    assert_eq!(applied["affected"],json!({"preset_ids":["200000"],"deck_ids":["9007199254740993","2"]}));
    assert_eq!(applied["readback"]["preset_id"],"200000");
    assert_eq!(applied["readback"]["settings"]["new_per_day"],42);
    assert_eq!(applied["readback"]["settings"]["learn_steps_minutes"],json!([2.0]));
    assert_eq!(applied["readback"]["decks"][0]["deck_id"],"9007199254740993");
    assert_eq!(applied["readback"]["decks"][1]["deck_id"],"2");
    for d in applied["readback"]["decks"].as_array().unwrap() {
        assert_eq!(d["preset_id"],"200000");assert!(d["revision"].is_string());
    }
    let saved:Vec<u8>=f.c.query_row("SELECT config FROM deck_config WHERE id=200000",[],|r|r.get(0)).unwrap();
    let saved=blob::<DeckConfigMessage>(&saved).unwrap();let original=blob::<DeckConfigMessage>(&raw).unwrap();
    assert_eq!(saved.maximum_review_interval,36500);assert_eq!(saved.historical_retention,0.9);
    assert_eq!(saved.desired_retention,0.85);
    assert_eq!((saved.other(),saved.unknown_fields(),saved.fsrs_params_4(),saved.fsrs_params_5(),saved.fsrs_params_6()),
        (original.other(),original.unknown_fields(),original.fsrs_params_4(),original.fsrs_params_5(),original.fsrs_params_6()));
    let mut expected=selected.kind.clone();
    if let DeckKind::Normal(n)=&mut expected.kind {n.config_id=200_000;}
    let saved=read::deck(&f.c,2).unwrap().unwrap();
    assert_eq!(saved.kind.to_bytes(),expected.to_bytes());assert_eq!(saved.common.to_bytes(),selected.common.to_bytes());
    assert_eq!((saved.name,saved.mtime.0,saved.usn.0),(selected.name,200,stamp.1 as i32));
    assert_eq!(read::deck(&f.c,1).unwrap().unwrap().kind.to_bytes(),source_deck.kind.to_bytes());
    assert_eq!(f.c.query_row("SELECT * FROM deck_config WHERE id=1",[],row_values::<rusqlite::types::Value>).unwrap(),source);
    assert_eq!(f.c.query_row("SELECT * FROM cards WHERE id=9001",[],row_values::<rusqlite::types::Value>).unwrap(),cards);
    assert_eq!(f.stamp(),(200_000,stamp.1+1,stamp.2));
}

#[test]
fn clone_without_effective_settings_edits_preserves_raw_config_even_with_assignment() {
    for settings in [None,Some(json!({"maximum_review_interval":36500}))] {
        for assign in [false,true] {
            let f=Fixture::new();f.deck(2,77);
            let mut raw=unknown(&ProtoBlob::new(DeckConfigMessage::default()));
            raw.extend_from_slice(&[0x48,0]); // explicit default; retain noncanonical bytes
            f.c.execute("UPDATE deck_config SET config=?1 WHERE id=1",[&raw]).unwrap();
            let before=read::deck(&f.c,1).unwrap().unwrap();
            let mut args=json!({"mode":"clone","source_preset_id":"1","name":"Raw clone"});
            if let Some(settings)=&settings {args["settings"]=settings.clone();}
            if assign {args["deck_ids"]=json!(["2"]);}
            let r=f.call("manage_presets",args).unwrap();
            let saved:Vec<u8>=f.c.query_row("SELECT config FROM deck_config WHERE id=?1",[r["readback"]["preset_id"].as_str().unwrap()],|r|r.get(0)).unwrap();
            assert_eq!(saved,raw);assert_eq!(r["changed"],1+usize::from(assign));
            assert_eq!(r["counts"]["decks_changed"],usize::from(assign));
            assert_eq!(r["readback"]["settings"]["maximum_review_interval"],36500);
            assert_eq!(r["readback"].get("decks").is_some(),assign);
            assert_eq!(read::deck(&f.c,1).unwrap().unwrap().kind.to_bytes(),before.kind.to_bytes());
            let DeckKind::Normal(n)=read::deck(&f.c,2).unwrap().unwrap().kind.kind.clone() else {panic!()};
            assert_eq!(n.config_id,if assign {100_000} else {77});
        }
    }
}

#[test]
fn clone_rejects_bad_options_and_does_not_widen_other_modes_atomically() {
    let f=Fixture::new();f.deck(2,1);
    let base=json!({"mode":"clone","source_preset_id":"1","name":"Rejected clone",
        "settings":{"new_per_day":42},"deck_ids":["2","1"]});
    let mut cases=Vec::new();
    for settings in [json!({}),json!({"new_per_day":10000}),json!({"bury_new":1}),json!({"learn_steps":"0s"}),
        json!({"fsrs_params_6":[1]}),Value::Null] {
        let mut args=base.clone();args["settings"]=settings;cases.push((args,"invalid_input"));
    }
    for ids in [json!([]),json!(["2","2"]),json!([2]),json!(["0"]),json!(["9223372036854775808"]),
        json!((1..=201).map(|id|id.to_string()).collect::<Vec<_>>())] {
        let mut args=base.clone();args["deck_ids"]=ids;cases.push((args,"invalid_input"));
    }
    let mut missing=base.clone();missing["source_preset_id"]=json!("999");cases.push((missing,"not_found"));
    let mut missing=base.clone();missing["deck_ids"]=json!(["2","999"]);cases.push((missing,"not_found"));
    for args in [json!({"mode":"create","name":"X","deck_ids":["2"]}),
        json!({"mode":"rename","preset_id":"1","name":"X","deck_ids":["2"]}),
        json!({"mode":"update","preset_id":"1","settings":{"new_per_day":42},"deck_ids":["2"]}),
        json!({"mode":"assign","preset_id":"1","deck_ids":["2"],"settings":{"new_per_day":42}})] {
        cases.push((args,"invalid_input"));
    }
    let before=f.snapshot();
    for (args,code) in cases {
        for commit in [false,true] {
            assert_eq!(f.call_with("manage_presets",args.clone(),commit,&Runtime::new(200_000)).unwrap_err().code,code,"{args}/{commit}");
            assert_eq!(f.snapshot(),before);
        }
    }
}

#[test]
fn clone_assignment_failures_rollback_new_preset_all_decks_and_stamps() {
    for case in ["populated","filtered_home","filtered","name","readback"] {
        let f=Fixture::new();f.deck(2,1);
        match case {
            "populated"|"filtered_home"=>{
                let mid=f.create_type();f.note(mid.parse().unwrap(),1,true);
                if case=="filtered_home" {
                    f.deck(3,1);
                    let kind=ProtoBlob::new(DeckKindMessage::new(DeckKind::Filtered(FilteredDeck::default())));
                    f.c.execute("UPDATE decks SET kind=?1 WHERE id=3",[kind.to_bytes().as_ref()]).unwrap();
                    f.c.execute("UPDATE cards SET did=3,odid=1 WHERE id=9001",[]).unwrap();
                }
            },
            "filtered"=>{
                let kind=ProtoBlob::new(DeckKindMessage::new(DeckKind::Filtered(FilteredDeck::default())));
                f.c.execute("UPDATE decks SET kind=?1 WHERE id=1",[kind.to_bytes().as_ref()]).unwrap();
            },
            "name"=>{f.c.execute("UPDATE decks SET name=' Unnormalized ' WHERE id=1",[]).unwrap();},
            "readback"=>{
                let mut d=read::deck(&f.c,1).unwrap().unwrap();
                if let DeckKind::Normal(n)=&mut d.kind.kind {n.desired_retention=Some(f32::NAN);}
                f.c.execute("UPDATE decks SET kind=?1 WHERE id=1",[d.kind.to_bytes().as_ref()]).unwrap();
            },
            _=>unreachable!(),
        }
        let args=json!({"mode":"clone","source_preset_id":"1","name":"Atomic clone",
            "settings":{"new_per_day":42},"deck_ids":["2","1"]});
        let before=f.snapshot();
        for commit in [false,true] {
            let error=f.call_with("manage_presets",args.clone(),commit,&Runtime::new(200_000)).unwrap_err();
            assert_eq!(error.code,if case=="filtered" {"invalid_input"} else {"unsupported_collection"},"{case}/{commit}");
            assert_eq!(f.snapshot(),before,"{case}/{commit}");
        }
    }
}

#[test]
fn clone_options_keep_exact_allocation_and_collection_deck_caps() {
    for allocation in 0..3 {
        let f=Fixture::new();let now=9_007_199_254_740_993i64;
        let candidate=if allocation==0 {now} else {
            f.c.execute("INSERT INTO deck_config SELECT ?1,'Occupied timestamp',0,0,config FROM deck_config WHERE id=1",[now]).unwrap();
            if allocation==2 {f.c.execute("INSERT INTO deck_config SELECT ?1,'Future preset',0,0,config FROM deck_config WHERE id=1",[now+86_400_000]).unwrap();}
            now+1
        };
        f.deck(2,candidate);let before=f.snapshot();
        let args=json!({"mode":"clone","source_preset_id":"1","name":"No adoption",
            "settings":{"new_per_day":42},"deck_ids":["2"]});
        for commit in [false,true] {
            assert_eq!(f.call_with("manage_presets",args.clone(),commit,&Runtime::new(now)).unwrap_err().code,"unsupported_collection");
            assert_eq!(f.snapshot(),before);
        }
    }
    let f=Fixture::new();for id in 2..=201 {f.deck(id,1);}
    let before=f.snapshot();
    let args=json!({"mode":"clone","source_preset_id":"1","name":"Too many decks",
        "settings":{"new_per_day":42},"deck_ids":["1"]});
    for commit in [false,true] {
        assert_eq!(f.call_with("manage_presets",args.clone(),commit,&Runtime::new(200_000)).unwrap_err().code,"result_too_large");
        assert_eq!(f.snapshot(),before);
    }
}
