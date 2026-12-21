// SPDX-License-Identifier: MIT
use super::*;

fn named_fixture()->Connection {
    let c=fixture(3);
    c.execute_batch("UPDATE templates SET name='Front Name' WHERE ntid=1 AND ord=0;
        INSERT INTO templates SELECT ntid,1,'Flag',mtime_secs,usn,config FROM templates WHERE ord=0;
        INSERT INTO templates SELECT ntid,2,'Flagship',mtime_secs,usn,config FROM templates WHERE ord=0;
        INSERT INTO notetypes SELECT 2,'Other type',mtime_secs,usn,config FROM notetypes WHERE id=1;
        INSERT INTO fields SELECT 2,ord,name,config FROM fields WHERE ntid=1;
        INSERT INTO templates SELECT 2,0,'Flag',mtime_secs,usn,config FROM templates WHERE ntid=1 AND ord=0;
        UPDATE notes SET mid=2 WHERE id=3;
        UPDATE cards SET nid=1,ord=1,did=2,odid=3,odue=1,due=-100000 WHERE id=2;
        UPDATE cards SET nid=2 WHERE id=3;
        INSERT INTO cards SELECT 4,2,did,2,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM cards WHERE id=1;
        INSERT INTO cards SELECT 30,3,did,0,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM cards WHERE id=1;").unwrap();
    c
}

#[test]
fn template_names_and_ordinals_match_cards_not_siblings_or_coincident_note_ids() {
    let c=named_fixture();let t=super::super::super::super::history::Timing::read(&c,1897293600).unwrap();
    for (search,expected) in [
        ("card:Flag",vec![2,30]),("CARD:fLaG",vec![2,30]),(r#"card:"fLaG""#,vec![2,30]),
        (r#""card:Flag""#,vec![2,30]),(r#"card:"front name""#,vec![1,3]),
        ("card:1",vec![1,3,30]),("card:2",vec![2]),("card:03",vec![4]),
        ("-card:Flag",vec![1,3,4]),("--card:Flag",vec![2,30]),
        ("-(card:Flag OR card:3)",vec![1,3]),("(card:Flag OR card:3) -nid:3",vec![2,4]),
        ("nid:1 card:Flag",vec![2]),("cid:3 card:Flag",vec![]),("card:Flag card:1",vec![30]),
        ("deck:filtered card:Flag",vec![2]),("card:Flag*",vec![]),
    ] {
        let p=compile_search(&c,&json!({"search":search}),&t).unwrap();
        assert_eq!(p.ids(&c,0,100,"c.id").unwrap(),expected,"{search}");
        assert_eq!(selection(&c,&json!({"search":search}),t.now).unwrap(),expected,"{search}");
    }
    // Both selectors must agree on each card, including a filtered sibling.
    let p=super::super::super::super::bulk::predicate(&c,&json!({"search":"card:Flag","template_name":"fLaG"}),&t).unwrap();
    assert_eq!(p.ids(&c,0,100,"c.id").unwrap(),vec![2,30]);
    let p=super::super::super::super::bulk::predicate(&c,&json!({"search":"card:1","template_name":"Flag"}),&t).unwrap();
    assert_eq!(p.ids(&c,0,100,"c.id").unwrap(),vec![30]);
    let b=Backend::new([2;32]);
    assert_eq!(query(&b,&c,&ctx(),"count_cards",&json!({"search":"card:Flag"})).unwrap()["matching_count"],2);
    let notes=super::super::super::super::bulk::search(&b,&c,&ctx(),&json!({"search":"card:Flag"})).unwrap();
    assert_eq!(notes["matching_count"],2);
    assert_eq!(notes["notes"].as_array().unwrap().iter().map(|n|n["note_id"].as_str().unwrap()).collect::<Vec<_>>(),vec!["1","3"]);
}

#[test]
fn note_search_preserves_cardless_unknowns_for_template_names_and_numbers() {
    let c=fixture(3);let b=Backend::new([2;32]);
    c.execute_batch("UPDATE templates SET name='Exercise';
        INSERT INTO templates SELECT ntid,1,'Answer',mtime_secs,usn,config FROM templates WHERE ord=0;
        UPDATE cards SET ord=1 WHERE id=2;
        DELETE FROM cards WHERE id=3;").unwrap();
    for (search,expected) in [
        ("",vec!["1","2","3"]),
        ("card:Exercise",vec!["1"]),("card:1",vec!["1"]),
        ("-card:Exercise",vec!["2"]),("-card:1",vec!["2"]),
        ("--card:Exercise",vec!["1"]),("--card:1",vec!["1"]),
        ("card:Answer",vec!["2"]),("card:2",vec!["2"]),
        ("card:Exercise OR card:2",vec!["1","2"]),
        ("-(card:Exercise OR card:2)",vec![]),
        ("card:Exercise OR nid:3",vec!["1","3"]),
        ("-card:Exercise OR nid:3",vec!["2","3"]),
        ("-card:1 OR nid:3",vec!["2","3"]),
    ] {
        let notes=super::super::super::super::bulk::search(&b,&c,&ctx(),&json!({"search":search})).unwrap();
        assert_eq!(notes["matching_count"],expected.len(),"{search}");
        assert_eq!(notes["notes"].as_array().unwrap().iter().map(|n|n["note_id"].as_str().unwrap()).collect::<Vec<_>>(),expected,"{search}");
    }
}

#[test]
fn exact_template_names_bind_quotes_wildcards_and_unicode() {
    let c=fixture(1);let t=super::super::super::super::history::Timing::read(&c,1897293600).unwrap();
    for (stored,search) in [
        ("Vénus",r#"card:"VÉNUS""#),
        ("A*B_",r#"card:"A*B_""#),
        ("A*B_",r#"card:"A\*B\_""#),
        ("A\\B:tail",r#"card:"A\\B\:tail""#),
        ("A\"B",r#"card:"A\"B""#),
        ("x' OR 1=1 --",r#"card:"x' OR 1=1 --""#),
    ] {
        c.execute("UPDATE templates SET name=?1",[stored]).unwrap();
        let p=compile_search(&c,&json!({"search":search}),&t).unwrap();
        assert_eq!(p.ids(&c,0,10,"c.id").unwrap(),vec![1],"{search}");
        assert!(!p.sql.contains(stored),"collection names are bound values");
    }
    assert!(compile_search(&c,&json!({"search":"card:absent"}),&t).unwrap().ids(&c,0,10,"c.id").unwrap().is_empty());
}

#[test]
fn cloze_names_use_the_single_template_but_numbers_use_stored_ordinals() {
    let c=fixture(2);let mut config=NotetypeConfig::default();config.kind=1;
    c.execute("UPDATE notetypes SET config=?1",[ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
    c.execute_batch("UPDATE templates SET name='Cloze Flag'; UPDATE cards SET nid=1,ord=3 WHERE id=2;").unwrap();
    let t=super::super::super::super::history::Timing::read(&c,1897293600).unwrap();
    for (search,expected) in [
        (r#"card:"cloze flag""#,vec![1,2]),("card:1",vec![1]),("card:4",vec![2]),("card:2",vec![]),
        (r#"-card:"Cloze Flag""#,vec![]),(r#"card:"Cloze Flag" -card:1"#,vec![2]),
    ] {
        let p=compile_search(&c,&json!({"search":search}),&t).unwrap();
        assert_eq!(p.ids(&c,0,10,"c.id").unwrap(),expected,"{search}");
    }
    let p=super::super::super::super::bulk::predicate(&c,&json!({"template_name":"Cloze Flag"}),&t).unwrap();
    assert_eq!(p.ids(&c,0,10,"c.id").unwrap(),vec![1,2]);
    let b=Backend::new([2;32]);
    let page=query(&b,&c,&ctx(),"search_cards",&json!({"search":"card:4"})).unwrap();
    assert_eq!(page["cards"][0]["card_id"],"2");assert_eq!(page["cards"][0]["template_ordinal"],3);
}

#[test]
fn malformed_templates_refuse_and_persisted_search_grammar_stays_closed() {
    let c=fixture(1);let t=super::super::super::super::history::Timing::read(&c,1897293600).unwrap();
    for search in ["card:","card:0","card:000",r#"card:"""#,r#"card:"unfinished"#,"card:Flag\\",
        "card:9223372036854775808","(card:Flag","card:Flag OR"] {
        assert_eq!(compile_search(&c,&json!({"search":search}),&t).err().unwrap().code,"invalid_input","{search}");
    }
    for search in ["card:Flag","card:1",r#"card:"Front Name""#,r#""card:Flag""#,"-card:Flag","(cid:1 OR card:Flag)"] {
        assert!(compile_search(&c,&json!({"search":search}),&t).is_ok(),"{search}");
        assert_eq!(compile(&c,&json!({"search":search}),&t).err().unwrap().code,"invalid_input","saved {search}");
    }
    for search in ["is:new","rated:1","-rated:1","added:1"] {assert!(compile(&c,&json!({"search":search}),&t).is_ok());}
    assert!(selector_schema()["properties"]["search"]["description"].as_str().unwrap().contains("card:1"));
}

#[test]
fn template_callback_registration_is_connection_local_and_safe_with_active_outer_rows() {
    let c=named_fixture();let t=super::super::super::super::history::Timing::read(&c,1897293600).unwrap();
    let p=compile_search(&c,&json!({"search":"card:Flag tag:generated"}),&t).unwrap();
    let mut outer=c.prepare(&format!("SELECT c.id {FROM} WHERE {} ORDER BY c.id",p.sql)).unwrap();
    let mut rows=outer.query(rusqlite::params_from_iter(&p.values)).unwrap();
    assert_eq!(rows.next().unwrap().unwrap().get::<_,i64>(0).unwrap(),2);
    // Nested predicate compilation must not replace callbacks used by outer.
    let nested=super::super::super::super::bulk::predicate(&c,&json!({"search":"-card:Flag","template_name":"Front Name"}),&t).unwrap();
    assert_eq!(nested.ids(&c,0,100,"c.id").unwrap(),vec![1,3]);
    assert_eq!(rows.next().unwrap().unwrap().get::<_,i64>(0).unwrap(),30);
    let other=named_fixture();
    assert_eq!(compile_search(&other,&json!({"search":"card:Flag"}),&t).unwrap().ids(&other,0,100,"c.id").unwrap(),vec![2,30]);
    let flags:i64=c.query_row("SELECT flags FROM pragma_function_list WHERE name='mg_bulk_cloze'",[],|r|r.get(0)).unwrap();
    assert_ne!(flags & i64::from(FunctionFlags::SQLITE_DIRECTONLY.bits()),0);
    assert_ne!(flags & i64::from(FunctionFlags::SQLITE_DETERMINISTIC.bits()),0);
}

#[test]
fn malformed_or_oversized_cloze_config_cannot_broaden_negated_template_search() {
    let c=fixture(1);let t=super::super::super::super::history::Timing::read(&c,1897293600).unwrap();
    c.execute_batch("UPDATE templates SET name='Flag'; UPDATE cards SET ord=3;").unwrap();
    for config in [Sql::Blob(vec![0x80]),Sql::Text("bad".into())] {
        c.execute("UPDATE notetypes SET config=?1",[config]).unwrap();
        let p=compile_search(&c,&json!({"search":"-card:Flag"}),&t).unwrap();
        assert_eq!(p.ids(&c,0,10,"c.id").unwrap_err().code,"unsupported_collection");
    }
    let bytes=MAX_OBJECT_BYTES+1;
    c.execute("UPDATE notetypes SET config=?1",[vec![0u8;bytes]]).unwrap();
    let _scope=SearchScope::streaming();
    let p=compile_search(&c,&json!({"search":"-card:Flag"}),&t).unwrap();
    let error=p.ids(&c,0,10,"c.id").unwrap_err();
    assert_eq!(error.mcp_size,Some((bytes as u64,MAX_OBJECT_BYTES as u64,"working_set_bytes")));
}

#[test]
fn compact_template_ordinals_have_the_same_unsigned_16_bit_domain_as_simple_reads() {
    let c=fixture(1);let t=super::super::super::super::history::Timing::read(&c,1897293600).unwrap();
    for ordinal in [0,1,65535] {
        c.execute("UPDATE cards SET ord=?1",[ordinal]).unwrap();
        assert_eq!(compact(&c,1,&json!({}),&t,&mut 0).unwrap()["template_ordinal"],ordinal);
    }
    for value in [Sql::Integer(-1),Sql::Integer(65536),Sql::Text("bad".into()),Sql::Real(0.5)] {
        c.execute("UPDATE cards SET ord=?1",[value]).unwrap();
        assert_eq!(compact(&c,1,&json!({}),&t,&mut 0).unwrap_err().code,"unsupported_collection");
    }
}

#[test]
fn missing_template_warnings_keep_exact_native_read_totals_under_boolean_queries() {
    let c=fixture(3);let b=Backend::new([2;32]);
    c.execute_batch("UPDATE templates SET name='Flag of country';
        INSERT INTO templates SELECT ntid,1,'Empty',mtime_secs,usn,config FROM templates WHERE ord=0;").unwrap();
    for (search,total,warns) in [
        ("card:Flag",0,true),("-card:Flag",3,true),("--card:Flag",0,true),
        ("(card:Flag OR cid:1) -card:Absent",1,true),
        ("card:Empty",0,false),("card:Empty cid:999",0,false),("card:3",0,false),
        (r#"card:"FLAG OF COUNTRY" cid:999"#,0,false),
    ] {
        for tool in ["search_cards","count_cards","search_notes"] {
            let args=json!({"search":search});
            let result=if tool=="search_notes" {
                super::super::super::super::bulk::search(&b,&c,&ctx(),&args).unwrap()
            }else {query(&b,&c,&ctx(),tool,&args).unwrap()};
            assert_eq!(result["matching_count"],total,"{tool}: {search}");
            assert_eq!(result.get("warnings").is_some(),warns,"{tool}: {search}");
            if warns {assert_eq!(result["warnings"][0]["code"],"template_not_found");}
        }
    }
    let mixed=query(&b,&c,&ctx(),"count_cards",&json!({"search":"deck:Missing OR card:Flag"})).unwrap();
    assert_eq!(mixed["matching_count"],0);
    assert_eq!(mixed["warnings"][0]["code"],"deck_not_found");
    assert_eq!(mixed["warnings"][1]["code"],"template_not_found");
}

#[test]
fn template_warnings_preserve_table_limits_and_revision_bound_continuations() {
    let c=fixture(3);let b=Backend::new([2;32]);
    c.execute("UPDATE templates SET name='Flag of country'",[]).unwrap();
    for tool in ["search_cards","search_notes"] {
        let args=json!({"search":"-card:Flag","output":"table","limit":1});
        let read=|args:&Value| if tool=="search_notes" {
            super::super::super::super::bulk::search(&b,&c,&ctx(),args).unwrap()
        }else {query(&b,&c,&ctx(),tool,args).unwrap()};
        let mut next=args.clone();
        let mut ids=Vec::new();
        loop {
            let result=read(&next);
            assert_eq!(result["matching_count"],3);
            assert_eq!(result["format"],"table");
            assert_eq!(result["rows"].as_array().unwrap().len(),1);
            assert_eq!(result["warnings"][0]["suggestions"],json!([{"template_name":"Flag of country"}]));
            ids.push(result["rows"][0][0].clone());
            assert!(ids.len()<=3);
            assert!(Backend::result_json(&result).unwrap().len()<=MAX_RESULT_BYTES);
            if result["next_cursor"].is_null() {break;}
            next["cursor"]=result["next_cursor"].clone();
        }
        assert_eq!(ids,json!(["1","2","3"]).as_array().unwrap().clone());
    }
}

#[test]
fn structured_template_diagnostics_use_the_same_exact_selector_without_search_text() {
    let c=fixture(1);let b=Backend::new([2;32]);
    c.execute("UPDATE templates SET name='Flag of country'",[]).unwrap();
    for name in ["Flag","FLAG OF COUNTRY"] {
        let args=json!({"template_name":name});
        Backend::validate_read("search_notes",&args).unwrap();
        let result=super::super::super::super::bulk::search(&b,&c,&ctx(),&args).unwrap();
        assert_eq!(result["matching_count"],if name=="Flag" {0}else{1});
        assert_eq!(result.get("warnings").is_some(),name=="Flag");
    }
}
