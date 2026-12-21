// SPDX-License-Identifier: MIT
use super::*;
use super::tests::Fixture;

#[test]
fn note_search_and_audit_warn_on_missing_names_but_keep_empty_and_filtered_totals() {
    let f=Fixture::new(4);
    f.c.execute("UPDATE decks SET name=?1 WHERE id=2",["Generated\u{1f}Unit 1"]).unwrap();
    f.c.execute_batch("INSERT INTO decks SELECT 4,'Empty',mtime_secs,usn,common,kind FROM decks WHERE id=1").unwrap();
    for tool in ["search_notes","audit_cards"] {
        let result=f.run(tool,json!({"search":"deck:\"Unit 1\""})).unwrap();
        assert_eq!(result["matching_count"],0);
        assert_eq!(result["warnings"][0]["code"],"deck_not_found");
        assert_eq!(result["warnings"][0]["suggestions"],json!([{"deck_name":"Generated::Unit 1","deck_id":"2"}]));
        for search in ["deck:Empty", "deck:\"Generated::Unit 1\" cid:999", "deck:Generated is:suspended"] {
            let result=f.run(tool,json!({"search":search})).unwrap();
            assert_eq!(result["matching_count"],0,"{tool}: {search}");
            assert!(result.get("warnings").is_none(),"{tool}: {search}");
        }
        let result=f.run(tool,json!({"search":"(deck:\"Unit 1\" OR (deck:Generated -cid:999))"})).unwrap();
        assert_eq!(result["warnings"][0]["code"],"deck_not_found");
        if tool=="search_notes" { assert_eq!(result["matching_count"],4); }
        else { assert_eq!(result["examined_count"],8); }
        assert_eq!(f.run(tool,json!({"deck_id":"999"})).unwrap_err().code,"not_found");
    }
    let result=f.run("search_notes",json!({"search":"deck:\"Generated::Unit 1\""})).unwrap();
    assert_eq!(result["matching_count"],2);
    assert!(result.get("warnings").is_none());
}

#[test]
fn diagnostics_bound_queried_prefix_names_after_empty_note_and_audit_scans() {
    let f = Fixture::new(0);
    f.c.execute("UPDATE decks SET name=?1 WHERE id=2",
        [format!("Prefix\u{1f}{}","x".repeat(MAX_OBJECT_BYTES))]).unwrap();
    // No cards invoke the search scalar. The outer diagnostic probe must still
    // guard its indexed descendant lookup after the streaming scope has ended.
    for tool in ["search_notes","audit_cards"] {
        let error = f.run(tool,json!({"search":"deck:Prefix"})).unwrap_err();
        assert_eq!(error.code,"result_too_large","{tool}");
        if tool == "audit_cards" { assert_eq!(error.mcp_progress,Some(0)); }
    }
}

#[test]
fn mixed_or_note_pages_keep_continuations_with_optional_diagnostics() {
    let f = Fixture::new(6);
    for id in 1..=6 { f.fields(id,&"x".repeat(103_000),"Venus",""); }
    for id in 20..25 {
        f.c.execute("INSERT INTO decks SELECT ?1,?2,mtime_secs,usn,common,kind FROM decks WHERE id=1",
            params![id,format!("{} {id}\u{1f}Missing","x".repeat(3900))]).unwrap();
    }
    let args = json!({"search":"deck:Generated OR deck:Missing","fields":["Front"],"limit":6});
    let first = f.run("search_notes",args.clone()).unwrap();
    assert_eq!(first["matching_count"],6);
    assert!(first["next_cursor"].is_string());
    assert!(Backend::result_json(&first).unwrap().len()<=MAX_RESULT_BYTES);
    assert_eq!(first["deck_warnings_truncated"],true);
    let mut ids = first["notes"].as_array().unwrap().iter().map(|n|n["note_id"].clone()).collect::<Vec<_>>();
    let mut cursor = first["next_cursor"].clone();
    while !cursor.is_null() {
        let mut next = args.clone(); next["cursor"] = cursor;
        let page = f.run("search_notes",next).unwrap();
        assert_eq!(page["matching_count"],6);
        assert!(Backend::result_json(&page).unwrap().len()<=MAX_RESULT_BYTES);
        assert!(!page["notes"].as_array().unwrap().is_empty());
        ids.extend(page["notes"].as_array().unwrap().iter().map(|n|n["note_id"].clone()));
        assert!(ids.len()<=6);
        cursor = page["next_cursor"].clone();
    }
    assert_eq!(ids,json!(["1","2","3","4","5","6"]).as_array().unwrap().clone());
}
