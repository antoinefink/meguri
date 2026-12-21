// SPDX-License-Identifier: MIT
use super::*;
mod templates;
use meguri_model::proto::{ProtoBlob,notetype::{NotetypeConfig,FieldConfig,TemplateConfig},deck::{DeckCommon,DeckKindMessage,DeckKind,NormalDeck}};
fn fixture(count:i64)->Connection {
    let c=Connection::open_in_memory().unwrap();
    crate::collection::unicase::register(&c).unwrap();c.execute_batch(include_str!("../../../schema.sql")).unwrap();
    c.execute_batch("INSERT INTO col VALUES(1,1700000000,1,1,18,0,0,0,'','','','','')").unwrap();
    c.execute("INSERT INTO notetypes VALUES(1,'Generated',0,0,?1)",[ProtoBlob::new(NotetypeConfig::default()).to_bytes().as_ref()]).unwrap();
    c.execute("INSERT INTO fields VALUES(1,0,'Frequency',?1)",[ProtoBlob::new(FieldConfig::default()).to_bytes().as_ref()]).unwrap();
    c.execute("INSERT INTO fields VALUES(1,1,'Front',?1)",[ProtoBlob::new(FieldConfig::default()).to_bytes().as_ref()]).unwrap();
    let mut template=TemplateConfig::default();template.q_format="{{Front}}".into();
    c.execute("INSERT INTO templates VALUES(1,0,'Generated',0,0,?1)",[ProtoBlob::new(template).to_bytes().as_ref()]).unwrap();
    for (id,name) in [(1,"Generated Deck"),(2,"Generated Deck\u{1f}Child"),(3,"Other")] {
        c.execute("INSERT INTO decks VALUES(?1,?2,0,0,?3,?4)",params![id,name,ProtoBlob::new(DeckCommon::default()).to_bytes().as_ref(),ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(NormalDeck::default()))).to_bytes().as_ref()]).unwrap();
    }
    let tx=c.unchecked_transaction().unwrap();
    for id in 1..=count {
        tx.execute("INSERT INTO notes VALUES(?1,?2,1,0,0,' generated::tag ',?3,'',0,0,'')",params![id,format!("generated{id}"),format!("{}\u{1f}Σ .* literal",count-id)]).unwrap();
        tx.execute("INSERT INTO cards VALUES(?1,?1,?2,0,0,0,0,?3,1,10,2500,0,4,0,0,0,0,'{\"s\":2.5,\"d\":5.5,\"lrt\":1896429600}')",params![id,if id>count-10 {2}else{3},if id>count-10 {-1}else{0}]).unwrap();
    }
    tx.commit().unwrap();c
}
fn ctx()->Context {Context {account:"generated".into(),publication:"generated".into()}}
#[test]
fn sparse_structured_filters_are_before_limit_and_literals_remain_literals() {
    let c=fixture(600);
    for args in [json!({"home_deck_id":"2"}),json!({"state":"suspended"}),json!({"home_deck_id":"2","state":"suspended","lapses_min":4,"query":"σ .*"})] {
        let p=super::super::structured(&c,&args).unwrap();
        assert_eq!(p.ids(&c,0,201,"c.id").unwrap(),(591..=600).collect::<Vec<_>>());
    }
    assert!(super::super::structured(&c,&json!({"query":"Front:missing"})).unwrap().ids(&c,0,201,"c.id").unwrap().is_empty());
}
#[test]
fn expressions_numeric_fields_descendants_boolean_and_unsupported_admission() {
    let c=fixture(600);let timing=super::super::super::history::Timing::read(&c,1897293600).unwrap();
    let p=compile(&c,&json!({"search":"deck:\"Generated Deck\" is:new is:suspended tag:generated","numeric_fields":[{"field":"Frequency","operator":"<=","value":5}]}),&timing).unwrap();
    assert_eq!(p.ids(&c,0,1000,"c.id").unwrap(),(595..=600).collect::<Vec<_>>());
    let nested=compile(&c,&json!({"search":"deck:\"Generated Deck::Child\""}),&timing).unwrap();
    assert_eq!(nested.ids(&c,0,1000,"c.id").unwrap(),(591..=600).collect::<Vec<_>>());
    let p=compile(&c,&json!({"search":"(cid:1 or cid:2) -is:suspended Front:*literal"}),&timing).unwrap();
    assert_eq!(p.ids(&c,0,1000,"c.id").unwrap(),vec![1,2]);
    for search in ["resched:3","prop:unsupported=2","is:learning","is:NEW","(is:new","is:new OR","prop:r<inf"] {assert!(compile(&c,&json!({"search":search}),&timing).is_err(),"{search}");}
    c.execute("UPDATE notes SET flds='500oops'||char(31)||'text' WHERE id=600",[]).unwrap();
    let p=compile(&c,&json!({"search":"cid:600","numeric_fields":[{"field":"Frequency","operator":"<=","value":500}]}),&timing).unwrap();
    assert!(p.ids(&c,0,10,"c.id").unwrap().is_empty());
}
#[test]
fn compact_numeric_pages_progress_beyond_255_and_stale_cursors_refuse() {
    let c=fixture(1300);let b=Backend::new([2;32]);
    let args=json!({"search":"is:new","numeric_sort_field":"Frequency","fields":["Frequency"],"limit":1000});
    let first=query(&b,&c,&ctx(),"search_cards",&args).unwrap();
    assert_eq!(first["matching_count"],1300);
    assert_eq!(first["cards"][0]["card_id"],"1300");
    let returned=first["cards"].as_array().unwrap().len();assert!(returned>255);
    let mut next=args.clone();next["cursor"]=first["next_cursor"].clone();
    let second=query(&b,&c,&ctx(),"search_cards",&next).unwrap();
    assert_eq!(second["cards"][0]["card_id"],(1300-returned).to_string());
    c.execute_batch("UPDATE col SET mod=mod+1").unwrap();
    assert!(query(&b,&c,&ctx(),"search_cards",&next).is_err());
}
#[test]
fn memory_properties_compare_decimal_f32_boundaries() {
    let c=fixture(1);let t=super::super::super::history::Timing::read(&c,1897293600).unwrap();
    c.execute("UPDATE cards SET data=?1",[r#"{"s":2.3,"d":3.7}"#]).unwrap();
    for (property,operand,expected) in [("s","2.3",[false,true,false,true,false,true]),("d","0.3",[false,false,true,false,true,true])] {
        for (op,expected) in ["=","<=",">=","<",">","!="].into_iter().zip(expected) {
            let search=format!("prop:{property}{op}{operand}");
            assert_eq!(compile(&c,&json!({"search":search}),&t).unwrap().ids(&c,0,10,"c.id").unwrap(),
                if expected {vec![1]}else{vec![]},"{search}");
        }
    }
}
#[test]
fn retrievability_vectors_keep_binary32_rounding_and_unknown_memory() {
    let f=Fields::parse(r#"{"s":2.5,"d":5.5,"lrt":1896429600}"#);
    assert_eq!(retrievability(f,35,10,30,1897293600),Some(0.7182781));
    let f=Fields::parse(r#"{"s":5,"d":5}"#);
    assert_eq!(retrievability(f,35,20,30,1897293600),Some(0.7661308));
    assert_eq!(retrievability(Fields::parse("{}"),35,20,30,1897293600),None);
    let f=Fields::parse(r#"{"s":5,"d":5,"lrt":1897293601}"#);
    assert_eq!(retrievability(f,35,20,30,1897293600),Some(1.0));
}
#[test]
fn due_uses_queue_learning_ahead_and_property_day_rules() {
    let c=fixture(3);let t=super::super::super::history::Timing::read(&c,1897293600).unwrap();
    c.execute("UPDATE cards SET type=1,queue=1,due=?1 WHERE id=1",[t.now+1200]).unwrap();
    c.execute("UPDATE cards SET type=2,queue=2,due=?1 WHERE id=2",[i64::from(t.today)-1]).unwrap();
    c.execute("UPDATE cards SET type=2,queue=-1,due=?1 WHERE id=3",[i64::from(t.today)-1]).unwrap();
    assert_eq!(compile(&c,&json!({"search":"is:due"}),&t).unwrap().ids(&c,0,10,"c.id").unwrap(),vec![1,2]);
    assert_eq!(compile(&c,&json!({"search":"prop:due<0"}),&t).unwrap().ids(&c,0,10,"c.id").unwrap(),vec![2]);
}
#[test]
fn counts_and_workload_are_exact_about_selection_and_label_assumptions() {
    let c=fixture(12);let b=Backend::new([2;32]);
    let count=query(&b,&c,&ctx(),"count_cards",&json!({"search":"is:new","group_by":"state"})).unwrap();
    assert_eq!(count["matching_count"],12);assert_eq!(count["groups"]["suspended"],10);
    let result=query(&b,&c,&ctx(),"simulate_workload",&json!({"search":"is:new","desired_retention":0.9,"new_per_day":1,"days":3,"backlog_spread_days":2})).unwrap();
    assert_eq!(result["excluded_suspended_or_buried"],10);assert_eq!(result["days"][0]["new"],1);assert!(result["estimate"].as_bool().unwrap());
    assert!(!result["assumptions"].as_array().unwrap().is_empty());
}

#[test]
fn deck_patterns_keep_hierarchy_separators_while_literals_split_fields() {
    let c=fixture(12);let t=super::super::super::history::Timing::read(&c,1897293600).unwrap();
    c.execute_batch("INSERT INTO decks SELECT 4,'Generated Deck'||char(31)||'Child'||char(31)||'Leaf',mtime_secs,usn,common,kind FROM decks WHERE id=2;
        UPDATE decks SET name='Generated Deckish' WHERE id=3;
        UPDATE cards SET did=1 WHERE id=1; UPDATE cards SET did=4 WHERE id=12;").unwrap();
    for (search,expected) in [
        ("deck:\"Generated Deck\"",[vec![1],(3..=12).collect()].concat()),
        ("deck:\"Generated Deck::Child\"",(3..=12).collect()),
        ("deck:\"Generated Deck::Child::Leaf\"",vec![12]),
    ] {
        assert_eq!(compile(&c,&json!({"search":search}),&t).unwrap().ids(&c,0,100,"c.id").unwrap(),expected,"{search}");
    }
    let literal=super::super::structured(&c,&json!({"query":"11\u{1f}Σ"})).unwrap();
    assert!(literal.ids(&c,0,100,"c.id").unwrap().is_empty(),"a literal cannot span separate note fields");
    let flags:i64=c.query_row("SELECT flags FROM pragma_function_list WHERE name='mg_pattern'",[],|r|r.get(0)).unwrap();
    assert_ne!(flags & i64::from(rusqlite::functions::FunctionFlags::SQLITE_DIRECTONLY.bits()),0);
    assert_ne!(flags & i64::from(rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC.bits()),0);
}

#[test]
fn negative_predicates_refuse_invalid_text_and_oversized_values() {
    let c=fixture(1);let t=super::super::super::history::Timing::read(&c,1897293600).unwrap();
    for (column,search) in [("flds","-missing"),("flds","-Front:missing"),("tags","-tag:missing")] {
        c.execute(&format!("UPDATE notes SET {column}=CAST(X'FF' AS TEXT)"),[]).unwrap();
        let error=compile(&c,&json!({"search":search}),&t).unwrap().ids(&c,0,10,"c.id").unwrap_err();
        assert_eq!(error.code,"unsupported_collection","{search}");
        c.execute_batch("UPDATE notes SET flds='1'||char(31)||'generated',tags=' generated '").unwrap();
    }
    for value in ["CAST(X'FF' AS TEXT)","X'FF'"] {
        c.execute(&format!("UPDATE cards SET data={value}"),[]).unwrap();
        let error=compile(&c,&json!({"search":"-prop:s>1"}),&t).unwrap().ids(&c,0,10,"c.id").unwrap_err();
        assert_eq!(error.code,"unsupported_collection");
    }
    let bytes=MAX_OBJECT_BYTES+1;
    c.execute("UPDATE notes SET flds=?1",["x".repeat(bytes)]).unwrap();
    let error=compile(&c,&json!({"search":"-missing"}),&t).unwrap().ids(&c,0,10,"c.id").unwrap_err();
    assert_eq!(error.code,"result_too_large");assert_eq!(error.mcp_size,Some((bytes as u64,MAX_OBJECT_BYTES as u64,"working_set_bytes")));
}

#[test]
fn overflow_reports_the_entire_population_for_search_count_and_selection() {
    let c=fixture(1);let total=MAX_MATCHES as i64+123;
    c.execute("WITH RECURSIVE n(i) AS (VALUES(2) UNION ALL SELECT i+1 FROM n WHERE i<?1)
        INSERT INTO notes SELECT i,'generated-'||i,1,0,0,'','1'||char(31)||'generated','',0,0,'' FROM n",[total]).unwrap();
    c.execute("INSERT INTO cards SELECT id,id,1,0,0,0,0,0,1,10,2500,0,4,0,0,0,0,'{}' FROM notes WHERE id>1",[]).unwrap();
    let b=Backend::new([2;32]);
    for name in ["search_cards","count_cards"] {
        let args=if name=="search_cards" {json!({"search":"is:new","numeric_sort_field":"Frequency"})}else{json!({"search":"is:new"})};
        let error=query(&b,&c,&ctx(),name,&args).unwrap_err();
        assert_eq!(error.mcp_size,Some((total as u64,MAX_MATCHES as u64,"candidates")),"{name}");
    }
    let error=selection(&c,&json!({"search":"is:new"}),1897293600).unwrap_err();
    assert_eq!(error.mcp_size,Some((total as u64,MAX_SELECTION as u64,"rows")));
}

#[test]
fn memory_negation_preserves_unknowns_and_new_retrievability_is_false() {
    let c=fixture(4);let t=super::super::super::history::Timing::read(&c,1897293600).unwrap();
    c.execute_batch("UPDATE cards SET type=2,queue=2; UPDATE cards SET data='{}' WHERE id=2;
        UPDATE cards SET data='{\"s\":2.5}' WHERE id=3;
        UPDATE cards SET type=0,queue=0,data='{}' WHERE id=4;").unwrap();
    for (search,expected) in [
        ("-prop:s>1",vec![]),("-prop:s>3",vec![1,3]),("-prop:d>0",vec![]),("-prop:r>0",vec![4]),
        ("-(prop:s>1 OR prop:r>0)",vec![]),("--prop:r>0",vec![1]),
    ] {
        assert_eq!(compile(&c,&json!({"search":search}),&t).unwrap().ids(&c,0,10,"c.id").unwrap(),expected,"{search}");
    }
}

#[test]
fn tags_handle_exact_lowercase_special_values_and_hierarchy() {
    let c=fixture(8);let t=super::super::super::history::Timing::read(&c,1897293600).unwrap();
    for (id,tags) in [(1,""),(2," None "),(3," generated::Child "),(4," other generated::Leaf "),
        (5," generatedish "),(6," GENERATED "),(7," literal* "),(8," none::child ")] {
        c.execute("UPDATE notes SET tags=?1 WHERE id=?2",params![tags,id]).unwrap();
    }
    for (search,expected) in [
        ("tag:*",(1..=8).collect()),("tag:none",vec![1]),("tag:None",vec![2,8]),("tag:NONE",vec![2,8]),
        ("tag:_*",(2..=8).collect()),("-tag:*",vec![]),("-tag:none",(2..=8).collect()),
        ("tag:generated",vec![3,4,6]),("tag:generated::*",vec![3,4]),("tag:Child",vec![]),
        ("tag:literal\\*",vec![7]),("-tag:generated",vec![1,2,5,7,8]),
    ] {
        assert_eq!(compile(&c,&json!({"search":search}),&t).unwrap().ids(&c,0,10,"c.id").unwrap(),expected,"{search}");
    }
    assert_eq!(compile(&c,&json!({"search":"tag:"}),&t).err().unwrap().code,"invalid_input");
}

#[test]
fn collection_rollover_predicates_and_preview_home_schedule() {
    let c=fixture(10);let t=super::super::super::history::Timing::read(&c,1897293600).unwrap();
    c.execute_batch("UPDATE cards SET type=1,queue=1,ivl=100,data='{}'").unwrap();
    for (id,due) in [(1,t.next-86401),(2,t.next-86400),(3,t.next-1),(4,t.next),(5,t.next+86399),(6,t.next+86400)] {
        c.execute("UPDATE cards SET due=?1 WHERE id=?2",params![due,id]).unwrap();
    }
    c.execute("UPDATE cards SET type=2,queue=4,odid=1,odue=?1,due=?2 WHERE id=7",params![i64::from(t.today)+1,t.now-1]).unwrap();
    c.execute("UPDATE cards SET queue=4,odid=1,odue=?1,due=?2 WHERE id=8",params![t.next,t.now-1]).unwrap();
    c.execute("UPDATE cards SET type=2,queue=4,odid=1,odue=?1,due=?2 WHERE id=9",params![i64::from(t.today),t.next]).unwrap();
    c.execute("UPDATE cards SET type=0,queue=4,due=0 WHERE id=10",[]).unwrap();
    for (search,expected) in [
        ("prop:due<0",vec![1,2,7,9,10]),("prop:due=0",vec![3,4,5,8]),("prop:due=1",vec![6]),("prop:due=2",vec![]),
        ("is:due",vec![1,2,7,8,10]),
    ] {
        assert_eq!(compile(&c,&json!({"search":search}),&t).unwrap().ids(&c,0,20,"c.id").unwrap(),expected,"{search}");
    }
    let args=json!({"desired_retention":0.9,"new_per_day":0,"days":3});
    for id in [4,7,8] {
        let result=simulate(&c,&[id],&args,&t).unwrap();
        assert_eq!(result["days"][0]["reviews"],0);assert_eq!(result["days"][1]["reviews"],1);
    }
    let review=compact(&c,7,&json!({}),&t,&mut 0).unwrap();
    assert_eq!(review["due_unit"],"unix_seconds");assert_eq!(review["home_due_unit"],"collection_day");
    let learning=compact(&c,8,&json!({}),&t,&mut 0).unwrap();assert_eq!(learning["home_due_unit"],"unix_seconds");
    c.execute_batch("UPDATE cards SET odue=0 WHERE id=9").unwrap();
    assert_eq!(compact(&c,9,&json!({}),&t,&mut 0).unwrap()["home_due"],0);
}

#[test]
fn generated_original_due_units_agree_across_queues() {
    let c=fixture(1);let t=super::super::super::history::Timing::read(&c,1897293600).unwrap();
    let args=json!({"desired_retention":0.9,"new_per_day":0,"days":3});
    for kind in [1,2,3] {for queue in [1,2,3,4] {for odid in [0,1] {
        // Generate original schedules on either side of the day/seconds boundary.
        for (odue,seconds,offset,overdue) in [
            (i64::from(t.today)-1,false,-1,true),
            (i64::from(t.today),false,0,false),
            (i64::from(t.today)+1,false,1,false),
            (1_000_000_000,false,1_000_000_000-i64::from(t.today),false),
            (1_000_000_001,kind!=2,if kind!=2 {collection_day_offset(1_000_000_001,t.next)}else{1_000_000_001-i64::from(t.today)},kind!=2),
            (t.next-86400,kind!=2,if kind!=2 {0}else{t.next-86400-i64::from(t.today)},kind!=2),
            (t.next,kind!=2,if kind!=2 {1}else{t.next-i64::from(t.today)},false),
            (0,false,-i64::from(t.today),true),
        ] {
            if odid==0 && odue==0 {continue;}
            let current=if matches!(queue,1|4) {t.now-1}else{i64::from(t.today)-1};
            c.execute("UPDATE cards SET type=?1,queue=?2,odid=?3,odue=?4,due=?5,ivl=?6,data='{}'",
                params![kind,queue,odid,odue,current,i64::from(u32::MAX)]).unwrap();
            let case=format!("type={kind} queue={queue} odid={odid} odue={odue}");
            let value=compact(&c,1,&json!({}),&t,&mut 0).unwrap();
            assert_eq!(value["home_due"],odue,"{case}");
            assert_eq!(value["home_due_unit"],if seconds {"unix_seconds"}else{"collection_day"},"{case}");
            assert_eq!(value["interval"],u32::MAX,"{case}");
            // Predicates use stored queues; simulation retains original units.
            let predicate_due=if odue!=0 {odue}else{current};
            let predicate_offset=if matches!(queue,1|4) {(predicate_due-t.next)/86400}else{predicate_due-i64::from(t.today)};
            for (search,expected) in [("is:due".to_owned(),true),(format!("prop:due={predicate_offset}"),true),(format!("prop:due>{predicate_offset}"),false)] {
                let ids=compile(&c,&json!({"search":search}),&t).unwrap().ids(&c,0,10,"c.id").unwrap();
                assert_eq!(ids,if expected {vec![1]}else{vec![]},"{case} {search}");
            }
            let result=simulate(&c,&[1],&args,&t).unwrap();
            assert_eq!(result["overdue_cards_spread"],usize::from(overdue),"{case}");
            for day in 0..3 {
                assert_eq!(result["days"][day]["reviews"],usize::from(day as i64==offset.max(0)),"{case} day={day}");
            }
        }
    }}}
}

#[test]
fn compact_tolerates_due_and_interval_and_skips_unrequested_text() {
    let c=fixture(2);let t=super::super::super::history::Timing::read(&c,1897293600).unwrap();
    c.execute_batch("UPDATE cards SET due='bad',odue=9223372036854775807,ivl=3.9").unwrap();
    c.execute("UPDATE notes SET flds=?1,tags=?1",["x".repeat(MAX_OBJECT_BYTES+1)]).unwrap();
    let value=compact(&c,1,&json!({}),&t,&mut 0).unwrap();
    assert_eq!(value["due"],0);assert_eq!(value["home_due"],0);assert_eq!(value["interval"],3);
    let p=super::super::structured(&c,&json!({"due_min":0,"due_max":0,"interval_min":3,"interval_max":3})).unwrap();
    assert_eq!(p.ids(&c,0,10,"c.id").unwrap(),vec![1,2]);
    assert_eq!(compact(&c,1,&json!({"fields":["Front"]}),&t,&mut 0).unwrap_err().code,"result_too_large");
    c.execute_batch("DELETE FROM notes WHERE id=2").unwrap();
    assert_eq!(compact(&c,2,&json!({}),&t,&mut 0).unwrap_err().code,"unsupported_collection");
    c.execute_batch("UPDATE cards SET queue=99 WHERE id=1").unwrap();
    assert_eq!(compact(&c,1,&json!({}),&t,&mut 0).unwrap_err().code,"unsupported_collection");
}

#[test]
fn adjacent_quotes_split_terms_but_keep_quoted_values_and_keys() {
    assert_eq!(lex(r#"red"blue"(tail)"#).unwrap(),vec![Token::Word("red".into()),Token::Literal("blue".into()),Token::Open,Token::Word("tail".into()),Token::Close]);
    assert_eq!(lex(r#"Front:"red blue""#).unwrap(),vec![Token::Word("Front:red blue".into())]);
    let c=fixture(3);let t=super::super::super::history::Timing::read(&c,1897293600).unwrap();
    for (id,text) in [(1,"1\u{1f}red blue"),(2,"2\u{1f}redblue"),(3,"3\u{1f}red only")] {
        c.execute("UPDATE notes SET flds=?1 WHERE id=?2",params![text,id]).unwrap();
    }
    for (search,expected) in [(r#"red"blue""#,vec![1,2]),(r#"Front:"red blue""#,vec![1]),(r#""Front:red blue""#,vec![1]),(r#""Front":"red blue""#,vec![1])] {
        assert_eq!(compile(&c,&json!({"search":search}),&t).unwrap().ids(&c,0,10,"c.id").unwrap(),expected,"{search}");
    }
    c.execute("UPDATE fields SET name='Front Name' WHERE ord=1",[]).unwrap();
    assert_eq!(compile(&c,&json!({"search":r#""Front Name":"red blue""#}),&t).unwrap().ids(&c,0,10,"c.id").unwrap(),vec![1]);
}

#[test]
fn advanced_input_budget_covers_predicates_zero_matches_sort_and_grouping_and_resets() {
    let c=fixture(520);let b=Backend::new([2;32]);
    // Shared note storage is small, but each callback still processes its input.
    c.execute("UPDATE cards SET nid=1",[]).unwrap();
    c.execute("UPDATE notes SET flds=?1 WHERE id=1",["x".repeat(256*1024)]).unwrap();
    for name in ["count_cards","simulate_workload"] {
        let error=query(&b,&c,&ctx(),name,&json!({"search":"absent","desired_retention":0.9,"new_per_day":0})).unwrap_err();
        let (actual,limit,unit)=error.mcp_size.unwrap();
        assert!(actual>limit);assert_eq!((limit,unit),(128*1024*1024,"scan_bytes"));
        assert_eq!(query(&b,&c,&ctx(),"count_cards",&json!({"search":"is:new","group_by":"state"})).unwrap()["matching_count"],520);
    }
    assert_eq!(query(&b,&c,&ctx(),"search_cards",&json!({"search":"absent"})).unwrap()["matching_count"],0);
    // Streaming predicates can exceed the old cumulative cap, including zero
    // matches and multiple callbacks on a single row. Sorts stay cumulative.
    c.execute("UPDATE notes SET flds=?1 WHERE id=1",["x".repeat(140*1024)]).unwrap();
    assert_eq!(query(&b,&c,&ctx(),"search_cards",&json!({"search":"-absent","limit":1})).unwrap()["matching_count"],520);
    assert_eq!(query(&b,&c,&ctx(),"search_cards",&json!({"search":"-absent -other","limit":1})).unwrap()["matching_count"],520);
    for args in [json!({"search":"is:new","numeric_sort_field":"Frequency"})] {
        let error=query(&b,&c,&ctx(),"search_cards",&args).unwrap_err();
        let (actual,limit,_)=error.mcp_size.unwrap();assert!(actual>limit);assert_eq!(limit,128*1024*1024);
    }
    c.execute("UPDATE notes SET flds=?1,tags=?2 WHERE id=1",params!["x".repeat(200*1024),format!(" {} ","t".repeat(100*1024))]).unwrap();
    let error=query(&b,&c,&ctx(),"count_cards",&json!({"search":"-absent","group_by":"tag"})).unwrap_err();
    let (actual,limit,_)=error.mcp_size.unwrap();assert!(actual>limit);assert_eq!(limit,128*1024*1024);
    c.execute("UPDATE cards SET data=?1",[format!("{{\"padding\":\"{}\"}}","p".repeat(100*1024))]).unwrap();
    let error=query(&b,&c,&ctx(),"simulate_workload",&json!({"search":"-absent","desired_retention":0.9,"new_per_day":0})).unwrap_err();
    let (actual,limit,_)=error.mcp_size.unwrap();assert!(actual>limit);assert_eq!(limit,128*1024*1024);
    assert!(INPUT_BYTES.with(|v|v.get()).is_none());assert!(take_limit_error().is_none());
    c.execute("UPDATE notes SET flds=?1 WHERE id=1",["x".repeat(MAX_OBJECT_BYTES+1)]).unwrap();
    assert!(c.query_row("SELECT mg_literal(flds,'x') FROM notes WHERE id=1",[],|r|r.get::<_,i64>(0)).is_err());
    assert_eq!(query(&b,&c,&ctx(),"count_cards",&json!({"search":"is:new"})).unwrap()["matching_count"],520);
    assert!(take_limit_error().is_none());
}

#[test]
fn event_limit_counts_new_cards() {
    let c=fixture(5641);let t=super::super::super::history::Timing::read(&c,1897293600).unwrap();
    c.execute("UPDATE cards SET queue=0,data='{}'",[]).unwrap();
    c.execute("UPDATE cards SET type=2,queue=2,ivl=1,due=?1 WHERE id<=5464",[i64::from(t.today)]).unwrap();
    let args=json!({"desired_retention":0.9,"new_per_day":1,"days":366});
    let result=simulate(&c,&(1..=5640).collect::<Vec<_>>(),&args,&t).unwrap();
    let total:u64=result["days"].as_array().unwrap().iter().map(|d|d["total"].as_u64().unwrap()).sum();
    assert_eq!(total,2_000_000);
    let error=simulate(&c,&(1..=5641).collect::<Vec<_>>(),&args,&t).unwrap_err();
    assert_eq!(error.mcp_size,Some((2_000_001,2_000_000,"events")));
}

#[test]
fn expired_burial_due_search_keeps_stored_inspection_and_effective_workload() {
    let c=fixture(10);
    let observed=1894762800; // 2030-01-16 04:00 +01:00, exact rollover.
    c.execute("UPDATE col SET crt=1894676400",[]).unwrap();
    for (key,value) in [("creationOffset",b"-60".as_slice()),("localOffset",b"-60".as_slice())] {
        c.execute("INSERT INTO config VALUES(?1,0,0,?2)",params![key,value]).unwrap();
    }
    c.execute("UPDATE cards SET type=2,queue=-2,due=0,ivl=21,mod=0,data='{}'",[]).unwrap();
    for (id,kind,queue,due,modified) in [(2,2,-3,1,0),(3,1,-2,observed+1,0),
        (4,3,-3,0,0),(5,0,-2,1,0),(6,2,-1,0,0),(7,2,-3,1,observed),
        (8,2,-3,1,observed+86400),(9,2,-3,1,0)] {
        c.execute("UPDATE cards SET type=?2,queue=?3,due=?4,mod=?5 WHERE id=?1",params![id,kind,queue,due,modified]).unwrap();
    }
    c.execute("UPDATE cards SET mod='unknown' WHERE id=9",[]).unwrap();
    c.execute("UPDATE cards SET did=2,odid=1,odue=1,due=-100000 WHERE id=10",[]).unwrap();
    for (marker,expired) in [(None,true),(Some(0),true),(Some(1),false),(Some(8),false),(Some(9),true)] {
        c.execute("DELETE FROM config WHERE key='lastUnburied'",[]).unwrap();
        if let Some(marker)=marker {c.execute("INSERT INTO config VALUES('lastUnburied',0,0,?1)",[serde_json::to_vec(&marker).unwrap()]).unwrap();}
        let changes=c.total_changes();
        let t=super::super::super::history::Timing::read(&c,observed).unwrap();
        assert_eq!(t.today,1);
        for (search,ids) in [("is:due",vec![1,2,3,4,10]),("prop:due<0",vec![1,4]),
            ("prop:due=0",vec![2,3,10])] {
            assert_eq!(compile(&c,&json!({"search":search}),&t).unwrap().ids(&c,0,20,"c.id").unwrap(),
                if expired {ids}else{vec![]},"{search}");
        }
        assert_eq!(compile(&c,&json!({"search":"is:buried"}),&t).unwrap().ids(&c,0,20,"c.id").unwrap(),vec![1,2,3,4,5,7,8,9,10]);
        assert_eq!(super::super::structured(&c,&json!({"state":"buried"})).unwrap().ids(&c,0,20,"c.id").unwrap(),vec![1,2,3,4,5,7,8,9,10]);
        let value=compact(&c,2,&json!({}),&t,&mut 0).unwrap();
        assert_eq!(value["state"],"buried");assert_eq!(value["queue"],-3);
        assert_eq!(value["effective_queue"],if expired {2}else{-3});
        if expired {
            let p=compile(&c,&json!({"search":"is:due"}),&t).unwrap();
            let value=counts(&Backend::new([2;32]),&c,&ctx(),&json!({"group_by":"state"}),&p,&t).unwrap();
            assert_eq!(value["groups"]["buried"],5);
            let estimate=simulate(&c,&[1,2,3,4,10],&json!({"desired_retention":0.9,"new_per_day":0,"days":1}),&t).unwrap();
            assert_eq!(estimate["excluded_suspended_or_buried"],0);
            assert_eq!(estimate["days"][0]["reviews"],5);
        }
        assert_eq!(c.total_changes(),changes);
    }
}

#[test]
fn cursor_freezes_local_clock_and_rejects_timing_changes_without_collection_stamp() {
    let c=fixture(3);let b=Backend::new([2;32]);
    let observed=now()-60;
    c.execute("INSERT INTO config VALUES('localOffset',0,0,?1)",[b"-120".as_slice()]).unwrap();
    let revision=super::super::super::management::expected_revision(&b,&c,&ctx()).unwrap();
    let t=super::super::super::history::Timing::read(&c,observed).unwrap();
    let args=json!({"search":"is:new","limit":1});
    let shape=tokens::shape(&(args.clone(),revision.clone(),t.inputs())).unwrap();
    let cursor=b.page_token(&ctx(),"search_cards",&shape,0,observed*65536).unwrap();
    let mut page_args=args.clone();page_args["cursor"]=json!(cursor);
    let changes=c.total_changes();
    let page=query(&b,&c,&ctx(),"search_cards",&page_args).unwrap();
    assert_eq!(page["day_boundary"]["observed_at_seconds"],observed.to_string());
    assert_eq!(page["day_boundary"]["utc_offset_seconds"],7200);
    assert_eq!(c.total_changes(),changes);
    for (key,bytes) in [("localOffset",b"-60".as_slice()),("creationOffset",b"0".as_slice()),
        ("rollover",b"8".as_slice()),("lastUnburied",b"4294967295".as_slice())] {
        c.execute("INSERT OR REPLACE INTO config VALUES(?1,0,0,?2)",params![key,bytes]).unwrap();
        assert_eq!(super::super::super::management::expected_revision(&b,&c,&ctx()).unwrap(),revision);
        assert!(query(&b,&c,&ctx(),"search_cards",&page_args).is_err(),"{key}");
        // Restore this input so each key independently invalidates the cursor.
        c.execute("DELETE FROM config WHERE key=?1",[key]).unwrap();
        if key=="localOffset" {c.execute("INSERT INTO config VALUES('localOffset',0,0,?1)",[b"-120".as_slice()]).unwrap();}
    }
    c.execute("UPDATE col SET crt=crt+86400",[]).unwrap();
    assert!(query(&b,&c,&ctx(),"search_cards",&page_args).is_err());
}

#[test]
fn compact_search_combines_all_structured_filters_with_expression_and_numeric_sort() {
    let c=fixture(600);let b=Backend::new([2;32]);
    let args=json!({"search":"is:new", "deck_id":"1", "home_deck_id":"2", "current_deck_id":"2", "note_type_id":"1", "template_ordinal":0, "state":"suspended", "flag":0, "query":"σ .* literal", "tag":"generated::tag", "due_min":1, "due_max":1, "interval_min":10, "interval_max":10, "lapses_min":4, "lapses_max":4, "numeric_fields":[{"field":"Frequency","operator":"<=","value":5}], "numeric_sort_field":"Frequency", "descending":true, "fields":["Front"], "limit":1000});
    Backend::validate_read("search_cards",&args).unwrap();
    let result=query(&b,&c,&ctx(),"search_cards",&args).unwrap();
    assert_eq!(result["matching_count"],6);assert_eq!(result["cards"][0]["card_id"],"595");
    assert_eq!(result["cards"][0]["fields"]["Front"],"Σ .* literal");
    for (key,value) in [("query",json!("absent")),("tag",json!("absent")),("note_id",json!("1")),("state",json!("review")),("flag",json!(1)),("interval_max",json!(9))] {
        let mut selected=args.clone();selected[key]=value;
        // interval_max intentionally conflicts with the inclusive lower bound.
        if key=="interval_max" {assert!(Backend::validate_read("search_cards",&selected).is_err());continue;}
        let result=query(&b,&c,&ctx(),"search_cards",&selected).unwrap();assert_eq!(result["matching_count"],0,"{key}");
    }
}
