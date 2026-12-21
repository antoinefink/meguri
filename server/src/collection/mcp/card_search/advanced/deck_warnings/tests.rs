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
    let mixed = diagnostic(&c,&format!("{expression} card:Absent"));
    assert_eq!(mixed["warnings"].as_array().unwrap().len(),MAX_WARNINGS+1);
    assert_eq!(mixed["warnings"][MAX_WARNINGS]["code"],"template_not_found");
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

fn template(c: &Connection, ntid: i64, ord: i64, name: &str) {
    c.execute("INSERT INTO templates VALUES(?1,?2,?3,0,0,X'')",params![ntid,ord,name]).unwrap();
}

#[test]
fn missing_templates_suggest_literal_longer_names_with_deterministic_case_dedup() {
    let c = fixture();
    template(&c,1,0,"Flag of country");
    template(&c,2,0,"FLAG OF COUNTRY");
    template(&c,3,0,"Country flag reverse");
    template(&c,4,0,"Unrelated");
    let result = diagnostic(&c,"card:Flag OR -CARD:flag");
    assert_eq!(result["warnings"].as_array().unwrap().len(),1);
    let warning = &result["warnings"][0];
    assert_eq!(warning["code"],"template_not_found");
    assert_eq!(warning["template_name"],"Flag");
    assert!(warning["message"].as_str().unwrap().starts_with("No template named \"Flag\"."));
    assert!(warning["message"].as_str().unwrap().contains("full template name or a one-based number"));
    assert_eq!(warning["suggestions"],json!([
        {"template_name":"Flag of country"},{"template_name":"Country flag reverse"}
    ]));
    assert_eq!(warning["suggestions_truncated"],false);
    for id in 10..20 { template(&c,id,0,&format!("Flag {id}")); }
    let bounded = diagnostic(&c,"card:Flag");
    assert_eq!(bounded["warnings"][0]["suggestions"].as_array().unwrap().len(),MAX_SUGGESTIONS);
    assert_eq!(bounded["warnings"][0]["suggestions_truncated"],true);
    template(&c,5,0,"Flag");
    c.execute("UPDATE templates SET config=X'80'",[]).unwrap();
    assert!(diagnostic(&c,"card:FLAG cid:999").get("warnings").is_none());
}

#[test]
fn template_suggestions_use_simple_unicode_folding_and_collation_dedup() {
    let c = fixture();
    template(&c,1,0,"Straße Flag");
    template(&c,2,0,"STRASSE FLAG");
    assert_eq!(diagnostic(&c,"card:Flag")["warnings"][0]["suggestions"],json!([
        {"template_name":"Straße Flag"}
    ]));
    assert_eq!(diagnostic(&c,"card:STRASSE")["warnings"][0]["suggestions"],json!([
        {"template_name":"STRASSE FLAG"}
    ]));
    template(&c,3,0,"Prefix Σuffix");
    template(&c,4,0,"Prefix ſuffix");
    assert_eq!(diagnostic(&c,"card:ςuffix")["warnings"][0]["suggestions"],json!([
        {"template_name":"Prefix Σuffix"}
    ]));
    assert_eq!(diagnostic(&c,"card:suffix")["warnings"][0]["suggestions"],json!([
        {"template_name":"Prefix ſuffix"}
    ]));
}

#[test]
fn optional_template_scan_preserves_an_exhausted_read_input_allowance() {
    let c = fixture();
    template(&c,1,0,"Flag of country");
    let _scope = SearchScope::new(true);
    charge_input(super::super::super::MAX_INPUT_BYTES as usize).unwrap();
    assert_eq!(diagnostic(&c,"card:Flag")["warnings"][0]["suggestions"],json!([
        {"template_name":"Flag of country"}
    ]));
    charge_input(0).unwrap();
}

#[test]
fn template_diagnostics_share_exact_parser_escaping_unicode_and_numeric_semantics() {
    let c = fixture();
    for (ord,name) in ["Vénus","Straße","A*B_","A\\B:tail","A\"B","3"].into_iter().enumerate() {
        template(&c,1,ord as i64,name);
    }
    for search in [r#"card:"VÉNUS""#,r#""card:STRASSE""#,r#"card:"A\*B\_""#,
        r#"card:"A\\B\:tail""#,r#"card:"A\"B""#,"card:3","card:03",r#"card\:Missing"#,"Missing"] {
        assert!(diagnostic(&c,search).get("warnings").is_none(),"{search}");
    }
    template(&c,2,0,"Prefix A*B_ suffix");
    // Wildcards in template names stay literal, even in suggestions.
    let warning = diagnostic(&c,"card:A*B");
    assert_eq!(warning["warnings"][0]["suggestions"],json!([
        {"template_name":"A*B_"},{"template_name":"Prefix A*B_ suffix"}
    ]));
    let mut result = json!({});
    attach(&c,&json!({"query":"card:Missing"}),&mut result).unwrap();
    assert!(result.get("warnings").is_none());
    attach(&c,&json!({"template_name":"3"}),&mut result).unwrap();
    assert!(result.get("warnings").is_none());
    attach(&c,&json!({"template_name":"A\\B:tail"}),&mut result).unwrap();
    assert!(result.get("warnings").is_none());
    attach(&c,&json!({"template_name":"Absent"}),&mut result).unwrap();
    assert_eq!(result["warnings"][0]["template_name"],"Absent");
}

#[test]
fn incomplete_template_catalogs_never_claim_missing_names_or_decode_configs() {
    for large in [false,true] {
        let c = fixture();
        template(&c,1,0,"Flag of country");
        if large {
            template(&c,2,0,&"x".repeat(MAX_NAME_BYTES+1));
        } else {
            c.execute("INSERT INTO templates VALUES(2,0,X'80',0,0,X'80')",[]).unwrap();
        }
        let result = diagnostic(&c,"deck:Missing card:Flag");
        assert_eq!(result["warnings"].as_array().unwrap().len(),1);
        assert_eq!(result["warnings"][0]["code"],"deck_not_found");
    }
    let c = fixture();
    for id in 1..=MAX_TEMPLATES as i64 {
        template(&c,id,0,&format!("Generated {id}"));
    }
    // An exact match beyond the row cap must not produce a missing claim.
    template(&c,10_000,0,"Flag");
    assert!(diagnostic(&c,"card:Flag").get("warnings").is_none());
    c.execute("DELETE FROM templates",[]).unwrap();
    for id in 1..=300 {
        template(&c,id,0,&format!("{id}{}","x".repeat(4000)));
    }
    template(&c,10_000,0,"Flag");
    assert!(diagnostic(&c,"card:Flag").get("warnings").is_none());
}

#[test]
fn template_warning_counts_bytes_suggestions_and_response_envelope_are_bounded() {
    let c = fixture();
    for id in 1..=10 {
        template(&c,id,0,&format!("{} {id} Flag","\u{1}".repeat(3900)));
    }
    let result = diagnostic(&c,"deck:Missing card:Flag");
    assert_eq!(result["warnings"][0]["code"],"deck_not_found");
    assert_eq!(result["warnings"][1]["suggestions_truncated"],true);
    assert!(super::super::super::super::size(&result["warnings"]).unwrap()<=MAX_WARNING_BYTES);
    let expression=(0..12).map(|id|format!("card:Missing{id}")).collect::<Vec<_>>().join(" OR ");
    let result=diagnostic(&c,&expression);
    assert_eq!(result["warnings"].as_array().unwrap().len(),MAX_WARNINGS);
    assert_eq!(result["template_warnings_truncated"],true);
    let mut page=json!({"data":"","next_cursor":"continuation","warnings":["existing"]});
    let overhead=super::super::super::super::size(&page).unwrap();
    page["data"]=json!("x".repeat(MAX_RESULT_BYTES-overhead));
    let original=page.clone();
    attach(&c,&json!({"search":"card:Flag"}),&mut page).unwrap();
    assert_eq!(page,original);
    let _clock=super::super::super::super::bulk::ScanClock::new_at(
        std::time::Instant::now()-std::time::Duration::from_secs(61));
    let mut page=json!({"cards":[{"card_id":"1"}],"matching_count":2,
        "next_cursor":"continuation","warnings":[{"code":"deck_not_found"}]});
    let original=page.clone();
    attach(&c,&json!({"search":"card:Flag"}),&mut page).unwrap();
    assert_eq!(page,original);
    // An exhausted selection still refuses before optional diagnostics.
    let backend=Backend::new([2;32]);
    let ctx=Context { account:"generated".into(), publication:"generated".into() };
    let error=super::super::query(&backend,&c,&ctx,"search_cards",&json!({"search":"card:Flag"})).unwrap_err();
    assert_eq!(error.mcp_size.unwrap().2,"milliseconds");
}

#[test]
fn template_cutoff_respects_short_queries_without_shortening_searches() {
    use std::time::{Duration, Instant};
    let cutoff = super::super::super::super::history::WORK_MILLIS - 1000;
    assert!(template_time_left(Duration::from_millis(cutoff - 1)));
    assert!(!template_time_left(Duration::from_millis(cutoff)));
    let c = fixture();
    template(&c,1,0,"Flag of country");
    let backend = Backend::new([2;32]);
    let ctx = Context { account:"generated".into(), publication:"generated".into() };
    let _clock = super::super::super::super::bulk::ScanClock::new_at(
        Instant::now() - Duration::from_millis(cutoff + 2000));
    let args = json!({"search":"card:Flag","desired_retention":0.9,"new_per_day":1,"days":1});
    let result = super::super::query(&backend,&c,&ctx,"search_cards",&args).unwrap();
    assert_eq!(result["matching_count"],0);
    assert!(result.get("warnings").is_none());
    for tool in ["count_cards","simulate_workload"] {
        let error = super::super::query(&backend,&c,&ctx,tool,&args).unwrap_err();
        let (actual,limit,unit) = error.mcp_size.unwrap();
        assert!(actual >= limit);
        assert_eq!((limit,unit),(super::super::super::super::history::WORK_MILLIS,"milliseconds"));
    }
}

#[test]
fn template_deadline_discards_incomplete_catalogs_and_partial_diagnostics() {
    let c=fixture();
    template(&c,1,0,"Flag of country");
    template(&c,2,0,"Flag");
    let existing=vec![json!({"code":"deck_not_found"})];
    // Exhaust each cooperative checkpoint in turn, including catalog scan,
    // exact resolution and suggestion work. No partial missing claim escapes.
    let mut checkpoints=0;
    let complete=template_warnings_with_budget(&c,vec!["Absent".into(),"Flag".into()],&existing,|| {
        checkpoints+=1;true
    }).unwrap();
    assert_eq!(complete.0.len(),1);
    assert_eq!(complete.0[0]["template_name"],"Absent");
    for stop in 0..checkpoints {
        let mut remaining=stop;
        let result=template_warnings_with_budget(&c,vec!["Absent".into(),"Flag".into()],&existing,|| {
            if remaining==0 {return false;}
            remaining-=1;true
        }).unwrap();
        assert_eq!(result,(vec![],false),"checkpoint {stop}");
    }
    assert_eq!(existing,vec![json!({"code":"deck_not_found"})]);
}

#[test]
fn optional_template_scan_preserves_sql_errors_and_native_progress_handler() {
    let mut c=fixture();
    template(&c,1,0,"Flag of country");
    c.progress_handler(1,Some(||true)).unwrap();
    assert!(template_warnings_with_budget(&c,vec!["Flag".into()],&[],||true).is_err());
    // The diagnostic pass neither replaces nor clears the request's handler.
    assert!(c.query_row("SELECT count(*) FROM templates",[],|r|r.get::<_,i64>(0)).is_err());
    c.progress_handler(0,None::<fn()->bool>).unwrap();
    c.execute_batch("DROP TABLE templates").unwrap();
    assert!(template_warnings_with_budget(&c,vec!["Flag".into()],&[],||true).is_err());
}
