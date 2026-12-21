// SPDX-License-Identifier: MIT
use super::*;
use crate::collection::mcp::bulk::{self, limits::{self, TestLimits}};

#[test]
fn optional_template_catalog_cannot_interrupt_completed_native_reads() {
    let f = Fixture::new(1);
    f.c.execute("INSERT INTO notetypes VALUES(20,'Generated unused type',0,0,?1)",
        [ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned()]).unwrap();
    let tx = f.c.unchecked_transaction().unwrap();
    for ord in 0..4095 {
        tx.execute("INSERT INTO templates VALUES(20,?1,?2,0,0,?3)", params![ord,
            format!("Generated unused {ord}"), ProtoBlob::new(TemplateConfig::default()).to_bytes().into_owned()]).unwrap();
    }
    tx.commit().unwrap();
    let budget = TestLimits { sqlite_instructions:Some(20_000), ..Default::default() };
    // The full names-only diagnostic query would exhaust the shared handler,
    // even without spending any instructions on the preceding selection.
    let error = limits::with_test_limits(budget, ||f.backend.transaction_inner(&f.path,&f.access,false,false,Some("bulk_scan"),|c,_| {
        let mut q = c.prepare("SELECT CASE WHEN typeof(name)='text' AND octet_length(name)<=4096 THEN name END FROM templates ORDER BY ntid,ord LIMIT 4097").map_err(sql_error)?;
        let mut rows = q.query([]).map_err(sql_error)?;
        while rows.next().map_err(sql_error)?.is_some() {}
        Ok(())
    },None).unwrap_err());
    assert_eq!(error.mcp_size,Some((20_000,20_000,"sqlite_instructions")));
    for (tool,args) in [
        ("search_cards",json!({"search":"-card:Absent","fields":["Back"],"output":"table","limit":1})),
        ("search_notes",json!({"search":"-card:Absent","fields":["Back"],"output":"table","limit":1})),
        ("audit_cards",json!({"search":"-card:Absent","rendered_lengths":[{"side":"front","operator":">","value":0}],"example_limit":0,"limit":1})),
        ("count_cards",json!({"search":"-card:Absent"})),
        ("simulate_workload",json!({"search":"-card:Absent","desired_retention":0.9,"new_per_day":1,"days":1})),
    ] {
        let result = limits::with_test_limits(budget, ||f.run(tool,args.clone()).unwrap());
        assert!(result.get("warnings").is_none(),"{tool}");
        assert!(result["matching_count"].as_u64().unwrap() > 0,"{tool}");
        // A subsequent request still gets complete diagnostics. Compare the
        // selection payload without depending on observation timestamps.
        let complete = f.run(tool,args).unwrap();
        assert_eq!(complete["warnings"][0]["code"],"template_not_found","{tool}");
        for key in ["matching_count","examined_count","matched_count","returned_count","row_count","rows","groups","matching_card_ids"] {
            assert_eq!(result.get(key),complete.get(key),"{tool}: {key}");
        }
        assert_eq!(result["next_cursor"].is_string(),complete["next_cursor"].is_string(),"{tool}");
    }
}

#[test]
fn count_and_simulation_clock_precedes_authority_admission() {
    use std::time::Instant;
    struct ClockAccess<'a> { inner: &'a Access, started: Cell<Option<Instant>> }
    impl Authority for ClockAccess<'_> {
        type Guard = ();
        fn context(&self) -> &Context {
            self.started.set(Some(bulk::scan_started()));
            self.inner.context()
        }
        fn admit(&self, write: bool) -> Result<()> {
            assert_eq!(Some(bulk::scan_started()),self.started.get());
            self.inner.admit(write)
        }
        fn recheck(&self, guard: &()) -> Result<()> {
            assert_eq!(Some(bulk::scan_started()),self.started.get());
            self.inner.recheck(guard)
        }
    }
    let f = Fixture::new(1);
    let access = ClockAccess { inner:&f.access, started:Cell::new(None) };
    for (tool,args) in [("count_cards",json!({"search":""})),
        ("simulate_workload",json!({"search":"","desired_retention":0.9,"new_per_day":1,"days":1}))] {
        f.backend.read_tool(&f.path,&access,tool,args).unwrap();
    }
}

#[test]
fn production_request_audits_50000_cards_past_cumulative_input_cap() {
    let f = Fixture::new(25_000);
    let mut config = NotetypeConfig::default();
    config.css = ".wrapper.variant .hint {display:none}".into();
    f.c.execute("UPDATE notetypes SET config=?1", [ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
    // Small rendered lesson examples exercise repeated HTML and FrontSide. The
    // much larger unused field keeps this test practical in unoptimized CI.
    let lesson = "<details><summary>Lesson</summary><p>Compare the planets.</p><table><tr><td>Mars</td><td>Venus</td></tr></table></details>";
    for (ord, name, class) in [(0, "Generated", "wrapper variant"), (1, "Sibling", "wrapper")] {
        let mut t = TemplateConfig::default();
        t.q_format = format!("<div class='{class}'>{{{{Front}}}}{lesson}{lesson}</div>");
        t.a_format = format!("{{{{FrontSide}}}}<hr><div class=answer>{{{{Back}}}}</div>{lesson}{lesson}");
        if ord == 0 {
            f.c.execute("UPDATE templates SET config=?1 WHERE ntid=10 AND ord=0", [ProtoBlob::new(t).to_bytes().into_owned()]).unwrap();
        } else {
            f.c.execute("INSERT INTO templates VALUES(10,?1,?2,0,0,?3)", params![ord, name, ProtoBlob::new(t).to_bytes().into_owned()]).unwrap();
        }
    }
    let front = "<p>Choose the planet: Mars / <span class=hint>Venus</span>.</p>";
    let stored = format!("{front}\u{1f}Venus\u{1f}{}", lesson.repeat(24));
    let candidates = 50_000usize;
    assert!(stored.len() < 4096);
    assert!(stored.len() * candidates > bulk::WORK_BYTES,
        "{} bytes/card * {candidates} cards must exceed {} bytes", stored.len(), bulk::WORK_BYTES);
    f.c.execute("UPDATE notes SET flds=?1", [&stored]).unwrap();
    f.c.execute("UPDATE cards SET ord=1 WHERE id>100000", []).unwrap();
    // Exact original production arguments, real read_tool, unchanged 60s and
    // 300M-instruction limits. No test budget override on this request.
    let args = json!({"example_limit":0,"group_by":"deck","limit":1,"whole_word":true});
    let result = f.run("audit_cards", args.clone()).unwrap();
    assert_eq!(result["examined_count"], 50_000);
    assert_eq!(result["reliable_count"], 50_000);
    assert_eq!(result["skipped_count"], 0);
    assert_eq!(result["unreliable_count"], 0);
    assert_eq!(result["excluded_count"], 0);
    assert_eq!(result["matching_count"], 25_000);
    assert_eq!(result["matched_count"], 25_000);
    assert_eq!(result["page_total"], 25_000);
    assert_eq!(result["returned_count"], 1);
    assert_eq!(result["matching_card_ids"], json!(["100001"]));
    assert_eq!(result["examples"], json!([]));
    assert_eq!(result["groups"], json!([{"group_by":"deck","key":"1","deck_id":"1",
        "examined_count":50_000,"matched_count":25_000,"reliable_count":50_000,
        "skipped_count":0,"unreliable_count":0}]));
    assert!(result["next_cursor"].is_string());
    assert!(Backend::result_json(&result).unwrap().len() <= MAX_RESULT_BYTES);
    // Verify the stable continuation without doing another 50k render pass.
    let observation = bulk::observe(&f.backend, &f.c, f.access.context(), "audit_cards", &args).unwrap();
    let page = f.backend.page(result["next_cursor"].as_str(), f.access.context(), "audit_cards", &observation.shape).unwrap().unwrap();
    assert_eq!(page.kind, 0);
    assert_eq!(page.after % 65536, 1);
    assert!((observation.now-600..=observation.now).contains(&(page.after / 65536)));
}

#[test]
fn selectors_compact_notes_cards_and_projected_download_stream_past_128_mib() {
    let f = Fixture::new(1100);
    let stored = format!("<b>Front</b>\u{1f}answer\u{1f}{}", "x".repeat(125_000));
    assert!(stored.len() + " generated ".len() < MAX_RECORD_BYTES);
    assert!(stored.len() * 1100 > bulk::WORK_BYTES);
    f.c.execute("UPDATE notes SET flds=?1", [&stored]).unwrap();
    let args = json!({"query":"Front","search":"Front:<b>Front</b>","fields":["Back"],"output":"table","limit":1,
        "field_regex":[{"field":"Front","pattern":"front"}],
        "field_comparisons":[{"left":"Front","operator":"equals","right":"Front"}]});
    let notes = f.run("search_notes", args.clone()).unwrap();
    assert_eq!(notes["matching_count"], 1100);
    assert_eq!(notes["rows"], json!([["1","10","answer"]]));
    assert!(notes["next_cursor"].is_string());
    let cards = f.run("search_cards", json!({"query":"Front","search":"Front:<b>Front</b>",
        "fields":["Back"],"output":"table","limit":1})).unwrap();
    assert_eq!(cards["matching_count"], 2200);
    assert_eq!(cards["rows"][0][0], "1");
    assert_eq!(cards["rows"][0].as_array().unwrap().last().unwrap(), "answer");
    assert!(cards["next_cursor"].is_string());
    let bytes = f.file(&args, "jsonl");
    let text = std::str::from_utf8(&bytes).unwrap();
    assert_eq!(text.lines().count(), 1100);
    for (offset, line) in text.lines().enumerate() {
        let row: Value = serde_json::from_str(line).unwrap();
        assert_eq!(row["note_id"], (offset+1).to_string());
        assert_eq!(row["fields"], json!({"Back":"answer"}));
    }
}

#[test]
fn compact_note_memory_predicate_preserves_cardless_join_null() {
    let f = Fixture::new(2);
    f.c.execute("DELETE FROM cards WHERE nid=2", []).unwrap();
    f.c.execute("UPDATE cards SET data='{\"s\":2.5}'", []).unwrap();
    let notes = f.run("search_notes", json!({"search":"prop:s>1",
        "fields":["Back"],"output":"table"})).unwrap();
    assert_eq!(notes["matching_count"], 1);
    assert_eq!(notes["rows"], json!([["1","10","1"]]));
    assert!(notes["next_cursor"].is_null());
}

#[test]
fn audit_errors_measure_working_set_time_sql_instructions_and_completed_candidates() {
    let f = Fixture::new(8);
    let args = json!({"example_limit":0,"group_by":"deck","limit":1,"whole_word":true});
    // A scratch reservation fails before a note or render is loaded. Zero is
    // examined even though the entire candidate ID selection already exists.
    let error = limits::with_test_limits(TestLimits { working_bytes:Some(4*1024*1024), ..Default::default() },
        ||f.run("audit_cards", args.clone()).unwrap_err());
    assert_eq!(error.code, "result_too_large");
    assert_eq!(error.mcp_progress, Some(0));
    let (actual, limit, unit) = error.mcp_size.unwrap();
    assert!(actual > limit);
    assert_eq!((limit, unit), (4*1024*1024, "working_set_bytes"));
    for after in [0, 3] {
        let error = limits::with_test_limits(TestLimits { timeout_after:Some(after), ..Default::default() },
            ||f.run("audit_cards", args.clone()).unwrap_err());
        assert_eq!(error.code, "result_too_large");
        assert_eq!(error.mcp_progress, Some(after));
        assert_eq!(error.mcp_size, Some((bulk::SCAN_MILLIS,bulk::SCAN_MILLIS,"milliseconds")));
    }
    let large = Fixture::new(2500);
    let error = limits::with_test_limits(TestLimits { sqlite_instructions:Some(20_000), ..Default::default() },
        ||large.run("audit_cards", args.clone()).unwrap_err());
    assert_eq!(error.code, "result_too_large");
    assert_eq!(error.mcp_progress, Some(0));
    assert_eq!(error.mcp_size, Some((20_000,20_000,"sqlite_instructions")));
    // Hooks and diagnostics are scoped to this request, including early exits.
    assert_eq!(f.run("audit_cards", args).unwrap()["examined_count"], 16);
}

#[test]
fn oversized_audit_input_is_rejected_by_measurement_before_materialization() {
    let f = Fixture::new(1);
    f.c.execute("UPDATE notes SET data=zeroblob(?1)", [(bulk::WORK_BYTES+1) as i64]).unwrap();
    let error = f.run("audit_cards", json!({"example_limit":0})).unwrap_err();
    assert_eq!(error.code, "result_too_large");
    assert_eq!(error.mcp_progress, Some(0));
    let (actual, limit, unit) = error.mcp_size.unwrap();
    assert!(actual > limit);
    assert_eq!((limit,unit),(bulk::WORK_BYTES as u64,"working_set_bytes"));
}
