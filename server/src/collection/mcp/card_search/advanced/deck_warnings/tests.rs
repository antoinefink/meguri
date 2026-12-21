// SPDX-License-Identifier: MIT
use super::*;

fn fixture() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    crate::collection::unicase::register(&c).unwrap();
    register(&c).unwrap();
    c.execute_batch(include_str!("../../../../schema.sql")).unwrap();
    c.execute_batch("INSERT INTO col VALUES(1,1700000000,1,1,18,0,0,0,'','','','','');
        INSERT INTO notetypes VALUES(1,'Generated',0,0,X'');
        INSERT INTO notes VALUES(1,'generated1',1,0,0,'','text','',0,0,'');
        INSERT INTO notes VALUES(2,'generated2',1,0,0,'','other','',0,0,'');
        INSERT INTO cards VALUES(1,1,2,0,0,0,0,0,1,0,0,0,0,0,0,0,0,'{}');
        INSERT INTO cards VALUES(2,2,3,0,0,0,0,0,1,0,0,0,0,0,0,0,0,'{}');").unwrap();
    for (id, name) in [(1,"Course"),(2,"Course\u{1f}Unit 1"),(3,"Other"),(4,"Empty"),
        (5,"Course\u{1f}A*B"),(6,"Course\u{1f}A_B"),(7,"Course\u{1f}A\\B"),
        (8,"Virtual\u{1f}Leaf"),(9,"Course\u{1f}A\"B")] {
        c.execute("INSERT INTO decks VALUES(?1,?2,0,0,X'',X'')", params![id,name]).unwrap();
    }
    c
}

fn diagnostic(c: &Connection, search: &str) -> Value {
    let mut result = json!({});
    attach(c, &json!({"search":search}), &mut result).unwrap();
    result
}

#[test]
fn unresolved_leaf_suggests_full_paths_and_ids_case_insensitively() {
    let c = fixture();
    c.execute("INSERT INTO decks VALUES(10,?1,0,0,X'',X'')",["Another\u{1f}UNIT 1"]).unwrap();
    let result = diagnostic(&c, "deck:\"unit 1\"");
    let warning = &result["warnings"][0];
    assert_eq!(warning["code"], "deck_not_found");
    assert_eq!(warning["suggestions"], json!([
        {"deck_name":"Course::Unit 1","deck_id":"2"},
        {"deck_name":"Another::UNIT 1","deck_id":"10"}
    ]));
    // A wrong full prefix can also be repaired by its parsed leaf.
    assert_eq!(diagnostic(&c,"deck:\"Missing::unit 1\"")["warnings"][0]["suggestions"],warning["suggestions"]);
    assert!(diagnostic(&c,"deck:Absent")["warnings"][0]["suggestions"].as_array().unwrap().is_empty());
}

#[test]
fn escaped_terms_special_sets_and_literal_query_text_use_parser_semantics() {
    let c = fixture();
    for search in [r#"deck:"Course::A\*B""#,r#"deck:"Course::A\_B""#,
        r#"deck:"Course::A\\B""#,r#"deck:"Course::A\"B""#,
        r#"deck:"Course::Unit 1""#, "deck:Empty", "deck:Virtual", "deck:current", "deck:filtered", "deck:*",
        "deck:Course*", "deck:Nothing*", "deck:Nothing_", r#"deck\:Missing"#] {
        assert!(diagnostic(&c, search).get("warnings").is_none(),"{search}");
    }
    for search in [r#"deck:"A\*B""#, r#"deck:"A\_B""#,r#"deck:"A\\B""#, r#"deck:"A\"B""#] {
        assert_eq!(diagnostic(&c,search)["warnings"][0]["suggestions"].as_array().unwrap().len(),1,"{search}");
    }
    let mut result = json!({});
    attach(&c,&json!({"query":"deck:Missing","rendered_queries":[{"pattern":"deck:Missing"}]}),&mut result).unwrap();
    assert!(result.get("warnings").is_none());
}

#[test]
fn nested_boolean_terms_warn_without_widening_or_reinterpreting_selection() {
    let c = fixture();
    let backend = Backend::new([2;32]);
    let ctx = Context { account:"generated".into(), publication:"generated".into() };
    for (search, total) in [
        (r#"deck:"Unit 1""#,0),
        (r#"-(deck:"Unit 1")"#,2),
        (r#"(deck:"Unit 1" OR (deck:Other cid:2))"#,1),
        (r#"-(-deck:"Unit 1")"#,0),
    ] {
        for tool in ["search_cards","count_cards","simulate_workload"] {
            let args = json!({"search":search,"desired_retention":0.9,"new_per_day":1,"days":1});
            let result = super::super::query(&backend,&c,&ctx,tool,&args).unwrap();
            assert_eq!(result["matching_count"],total,"{tool}: {search}");
            assert_eq!(result["warnings"][0]["code"],"deck_not_found","{tool}: {search}");
        }
    }
    for search in ["deck:Empty",r#"deck:"Course::Unit 1" is:suspended"#] {
        let result=super::super::query(&backend,&c,&ctx,"search_cards",&json!({"search":search})).unwrap();
        assert_eq!(result["matching_count"],0);
        assert!(result.get("warnings").is_none());
    }
    assert_eq!(diagnostic(&c,"deck:Missing OR (deck:missing -deck:MISSING)")["warnings"].as_array().unwrap().len(),1);
}

#[test]
fn suggestion_and_diagnostic_work_and_bytes_are_bounded() {
    let c=fixture();
    for id in 20..30 {
        c.execute("INSERT INTO decks VALUES(?1,?2,0,0,X'',X'')",params![id,format!("Course {id}\u{1f}Unit 1")]).unwrap();
    }
    let result=diagnostic(&c,r#"deck:"Unit 1""#);
    assert_eq!(result["warnings"][0]["suggestions"].as_array().unwrap().len(),MAX_SUGGESTIONS);
    assert_eq!(result["warnings"][0]["suggestions_truncated"],true);
    let expression=(0..12).map(|id|format!("deck:Missing{id}")).collect::<Vec<_>>().join(" OR ");
    let result=diagnostic(&c,&expression);
    assert_eq!(result["warnings"].as_array().unwrap().len(),MAX_WARNINGS);
    assert_eq!(result["deck_warnings_truncated"],true);
    assert!(super::super::super::super::size(&result["warnings"]).unwrap()<=MAX_WARNING_BYTES);
    // Unrelated huge names are not decoded by the suggestion pass.
    c.execute("INSERT INTO decks VALUES(100,?1,0,0,X'',X'')",["x".repeat(MAX_NAME_BYTES+1)]).unwrap();
    assert_eq!(diagnostic(&c,"deck:Missing")["warnings"][0]["suggestions_truncated"],true);
    // The scan stops before a matching name beyond its row budget.
    for id in 101..=MAX_DECKS as i64+101 {
        c.execute("INSERT INTO decks VALUES(?1,?2,0,0,X'',X'')",params![id,format!("Generated {id}")]).unwrap();
    }
    c.execute("INSERT INTO decks VALUES(10000,?1,0,0,X'',X'')",["Far\u{1f}Missing"]).unwrap();
    let result=diagnostic(&c,"deck:Missing");
    assert!(result["warnings"][0]["suggestions"].as_array().unwrap().is_empty());
    assert_eq!(result["warnings"][0]["suggestions_truncated"],true);
}

#[test]
fn existing_diagnostics_are_preserved_and_final_response_limit_is_enforced() {
    let c=fixture();
    let mut result=json!({"warnings":["existing"]});
    attach(&c,&json!({"search":"deck:Missing"}),&mut result).unwrap();
    assert_eq!(result["warnings"][0],"existing");
    assert_eq!(result["warnings"][1]["code"],"deck_not_found");
    let mut result=json!({"data":"x".repeat(MAX_RESULT_BYTES)});
    assert_eq!(attach(&c,&json!({"search":"deck:Missing"}),&mut result).unwrap_err().code,"result_too_large");
}

#[test]
fn escaped_json_suggestions_share_one_byte_budget_and_respect_deadlines() {
    let c=fixture();
    // Serialized names cost much more than their stored byte length.
    for id in 20..25 {
        c.execute("INSERT INTO decks VALUES(?1,?2,0,0,X'',X'')",params![id,format!("{} {id}\u{1f}Unit 1","\u{1}".repeat(3900))]).unwrap();
    }
    let result=diagnostic(&c,r#"deck:"Unit 1""#);
    assert!(super::super::super::super::size(&result["warnings"]).unwrap()<=MAX_WARNING_BYTES);
    assert_eq!(result["warnings"][0]["suggestions_truncated"],true);
    let _clock=super::super::super::super::bulk::ScanClock::new_at(
        std::time::Instant::now()-std::time::Duration::from_secs(61));
    let error=attach(&c,&json!({"search":"deck:Empty"}),&mut json!({})).unwrap_err();
    assert_eq!(error.code,"result_too_large");
    assert_eq!(error.mcp_size.unwrap().2,"milliseconds");
}

#[test]
fn resolution_uses_search_case_folding_even_when_index_collation_is_broader() {
    let c=fixture();
    c.execute("INSERT INTO decks VALUES(20,?1,0,0,X'',X'')",["Straße"]).unwrap();
    assert!(diagnostic(&c,"deck:straße").get("warnings").is_none());
    assert_eq!(diagnostic(&c,"deck:STRASSE")["warnings"][0]["code"],"deck_not_found");
    for search in ["deck:straße OR deck:STRASSE", "deck:STRASSE OR deck:straße"] {
        let result = diagnostic(&c,search);
        assert_eq!(result["warnings"].as_array().unwrap().len(),1);
        assert_eq!(result["warnings"][0]["deck_name"],"STRASSE");
    }
}

#[test]
fn indexed_probes_bound_oversized_names_even_without_a_search_scope() {
    let c = fixture();
    c.execute("INSERT INTO decks VALUES(20,?1,0,0,X'',X'')",
        [format!("Prefix\u{1f}{}","x".repeat(MAX_OBJECT_BYTES))]).unwrap();
    let error = attach(&c,&json!({"search":"deck:Prefix"}),&mut json!({})).unwrap_err();
    assert_eq!(error.code,"result_too_large");
}

#[test]
fn optional_warnings_preserve_a_page_that_already_fits_the_result_budget() {
    let c = fixture();
    let mut page = json!({"cards":[{"card_id":"1","text":"x".repeat(MAX_RESULT_BYTES-1024)}],
        "matching_count":2,"next_cursor":"generated continuation"});
    let original = page.clone();
    attach(&c,&json!({"search":"deck:Other OR deck:Missing"}),&mut page).unwrap();
    assert_eq!(page["cards"],original["cards"]);
    assert_eq!(page["next_cursor"],original["next_cursor"]);
    assert_eq!(page["matching_count"],2);
    assert!(Backend::result_json(&page).unwrap().len()<=MAX_RESULT_BYTES);
    // Almost no envelope space remains: optional diagnostics may be omitted.
    let mut full = json!({"data":""});
    let overhead = super::super::super::super::size(&full).unwrap();
    full["data"] = json!("x".repeat(MAX_RESULT_BYTES-overhead));
    let original = full.clone();
    attach(&c,&json!({"search":"deck:Other OR deck:Missing"}),&mut full).unwrap();
    assert_eq!(full,original);
}
