// SPDX-License-Identifier: MIT
use super::*;
use meguri_model::proto::{
    ProtoBlob, notetype::{
        NotetypeConfig, FieldConfig, TemplateConfig
    }, deck::{
        DeckCommon, DeckKindMessage, DeckKind, NormalDeck
    }
};
pub(super) struct Fixture {
    pub(super) c: Connection,
    backend: Backend,
    ctx: Context,
}

impl Fixture {
    pub(super) fn new(count: i64) -> Self {
        let c = Connection::open_in_memory().unwrap();
        crate::collection::unicase::register(&c).unwrap();
        c.execute_batch(include_str!("../../../schema.sql")).unwrap();
        c.execute_batch("INSERT INTO col VALUES(1,1700000000,1,1,18,0,0,0,'','','','','')").unwrap();
        c.execute("INSERT INTO notetypes VALUES(10,'Generated audit type',0,0,?1)", [ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned()]).unwrap();
        for (ord, name) in [(0, "Front"), (1, "Back"), (2, "Other")] {
            c.execute("INSERT INTO fields VALUES(10,?1,?2,?3)", params![ord, name, ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();
        }
        for (ord, name) in [(0, "Forward"), (1, "Sibling")] {
            let mut t = TemplateConfig::default();
            t.q_format = "{{Front}}".into();
            t.a_format = "{{FrontSide}}<hr>{{Back}}".into();
            c.execute("INSERT INTO templates VALUES(10,?1,?2,0,0,?3)", params![ord, name, ProtoBlob::new(t).to_bytes().into_owned()]).unwrap();
        }
        for (id, name) in [(1, "Generated"), (2, "Generated\u{1f}Child"), (3, "Outside")] {
            c.execute("INSERT INTO decks VALUES(?1,?2,0,0,?3,?4)", params![id, name, ProtoBlob::new(DeckCommon::default()).to_bytes().into_owned(), ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(NormalDeck::default()))).to_bytes().into_owned()]).unwrap();
        }
        let tx = c.unchecked_transaction().unwrap();
        for id in 1 ..= count {
            tx.execute("INSERT INTO notes VALUES(?1,?2,10,0,0,'',?3,'',0,0,'')", params![id, format!("generated-{id}"), format!("Choose {id}: Mars / <b>Vénus</b>\u{1f}Ve\u{301}nus\u{1f}")]).unwrap();
            for (base, ord) in [(10_000, 0), (100_000, 1)] {
                tx.execute("INSERT INTO cards VALUES(?1,?2,?3,?4,0,0,0,0,1,0,0,0,0,0,0,0,0,'{}')", params![base + id, id, if id % 2 == 0 {
                    2
                } else {
                    1
                }, ord]).unwrap();
            }
        }
        tx.commit().unwrap();
        Self {
            c, backend: Backend::new([42; 32]), ctx: Context {
                account: "generated".into(), publication: "generated".into()
            }
        }
    }
    pub(super) fn run(&self, name: &str, args: Value) -> Result<Value> {
        Backend::validate_read(name, &args)?;
        match name {
            "search_notes" => search(&self.backend, &self.c, &self.ctx, &args), "audit_cards" => audit(&self.backend, &self.c, &self.ctx, &args), _ => unreachable!()
        }
    }
    pub(super) fn fields(&self, id: i64, front: &str, back: &str, other: &str) {
        self.c.execute("UPDATE notes SET flds=?1 WHERE id=?2", params![format!("{front}\u{1f}{back}\u{1f}{other}"), id]).unwrap();
    }
    pub(super) fn template(&self, question: &str, answer: &str) {
        let mut t = TemplateConfig::default();
        t.q_format = question.into();
        t.a_format = answer.into();
        self.c.execute("UPDATE templates SET config=?1", [ProtoBlob::new(t).to_bytes().into_owned()]).unwrap();
    }
}

#[test]
fn one_request_projects_2240_distinct_notes_despite_siblings() {
    let f = Fixture::new(2240);
    let result = f.run("search_notes", json!({
        "search": "deck:Generated", "deck_id": "1", "template_name": "Sibling", "note_type_id": "10", "fields": ["Back"], "limit": 5000
    })).unwrap();
    assert_eq!(result["matching_count"], 2240);
    assert_eq!(result["notes"].as_array().unwrap().len(), 2240);
    assert!(result["next_cursor"].is_null());
    assert_eq!(result["notes"][0], json!({
        "note_id": "1", "note_type_id": "10", "fields": {
            "Back": "Vénus"
        }
    }));
    assert!(Backend::result_json(&result).unwrap().len() < MAX_RESULT_BYTES);
    assert!(result["collection_revision"].as_str().is_some());
    assert_eq!(f.run("search_notes", json!({
        "deck_id": "1", "include_descendants": false
    })).unwrap()["matching_count"], 1120);
    assert_eq!(f.run("search_notes", json!({
        "deck_id": "1", "note_id_after": "10", "note_id_before": "21"
    })).unwrap()["matching_count"], 10);
}

#[test]
fn read_only_field_regex_comparisons_normalization_and_missing_values_are_anded() {
    let f = Fixture::new(4);
    f.fields(1, "A <b>Σ</b> &amp; Vénus", "ς &amp; Ve\u{301}nus", "");
    f.fields(2, "same", "SAME", "");
    f.fields(3, "", "", "");
    f.fields(4, "Σ &amp; Vénus", "different", "");
    let args = json!({
        "field_regex": [{
            "field": "Front", "pattern": "σ.*vénus"
        }], "field_comparisons": [{
            "left": "Front", "operator": "contains", "right": "Back"
        }], "fields": ["Front", "absent"]
    });
    let result = f.run("search_notes", args).unwrap();
    assert_eq!(result["matching_count"], 1);
    assert_eq!(result["notes"][0]["note_id"], "1");
    assert!(result["notes"][0]["fields"]["absent"].is_null());
    let equal = f.run("search_notes", json!({
        "field_comparisons": [{
            "left": "Front", "operator": "equals", "right": "Back"
        }]
    })).unwrap();
    assert_eq!(equal["matching_count"], 1);
    assert_eq!(equal["notes"][0]["note_id"], "2");
    assert_eq!(f.run("search_notes", json!({
        "field_regex": [{
            "field": "absent", "pattern": ".*"
        }]
    })).unwrap()["matching_count"], 0);
    assert_eq!(f.run("search_notes", json!({
        "field_regex": [{
            "field": "Front", "pattern": "["
        }]
    })).unwrap_err().code, "invalid_input");
    assert!(Backend::validate_read("search_cards", &json!({
        "search": "", "field_comparisons": [{
            "left": "Front", "operator": "equals", "right": "Back"
        }]
    })).is_err());
    let selector = super::super::super::card_search::selector_schema();
    assert!(selector["properties"].get("field_comparisons").is_none());
}

#[test]
fn byte_pages_progress_without_losing_matches_and_bind_filters_revision_context() {
    let f = Fixture::new(100);
    for id in 1 ..= 100 {
        f.fields(id, &"é\"".repeat(2000), "Answer", "");
    }
    let args = json!({
        "fields": ["Front"], "limit": 5000
    });
    let first = f.run("search_notes", args.clone()).unwrap();
    let n = first["notes"].as_array().unwrap().len();
    assert!(n > 0 && n<100);
    assert_eq!(first["matching_count"], 100);
    Backend::result_json(&first).unwrap();
    let mut page = args.clone();
    page["cursor"] = first["next_cursor"].clone();
    let next = f.run("search_notes", page.clone()).unwrap();
    assert_eq!(next["notes"][0]["note_id"], (n + 1).to_string());
    let mut changed = page.clone();
    changed["fields"] = json!(["Back"]);
    assert!(f.run("search_notes", changed).is_err());
    f.c.execute_batch("UPDATE col SET mod=mod+1").unwrap();
    assert!(f.run("search_notes", page).is_err());
}

#[test]
fn bulk_audit_examines_thousands_and_infers_multiple_choice_answers_without_echo() {
    let f = Fixture::new(2240);
    let args = json!({
        "deck_id": "1", "template_name": "Forward", "checks": ["answer_visible_on_front"], "limit": 5000
    });
    let result = f.run("audit_cards", args.clone()).unwrap();
    for key in ["examined_count", "matched_count", "reliable_count"] {
        assert_eq!(result[key], 2240, "{key}");
    }
    assert_eq!(result["skipped_count"], 0);
    assert_eq!(result["unreliable_count"], 0);
    assert_eq!(result["matching_card_ids"].as_array().unwrap().len(), 2240);
    assert!(result["next_cursor"].is_null());
    assert_eq!(result["examples"].as_array().unwrap().len(), 5);
    Backend::result_json(&result).unwrap();
    f.fields(1, "Question only", "Separate answer", "");
    let result = f.run("audit_cards", args).unwrap();
    assert_eq!(result["matched_count"], 2239);
    let result = f.run("audit_cards", json!({
        "note_id_before": "2", "answer_field": "Back", "checks": ["answer_visible_on_front"]
    })).unwrap();
    assert_eq!(result["matched_count"], 0);
}

#[test]
fn audit_checks_queries_empty_markup_missing_fields_and_partition_counts() {
    let f = Fixture::new(5);
    f.fields(1, "<b></b>", "Back", "");
    f.fields(2, "Question", "<br>", "");
    f.fields(3, "<script>untrusted()</script>Answer", "Answer", "");
    f.fields(4, "<img src=secret.png>", "Back", "");
    f.fields(5, "Question", "Answer", "present");
    let result = f.run("audit_cards", json!({
        "template_name": "Forward", "checks": ["empty_front", "empty_back"]
    })).unwrap();
    assert_eq!(result["examined_count"], 5);
    assert_eq!(result["matched_count"], 2);
    assert_eq!(result["unreliable_count"], 1);
    assert_eq!(result["reliable_count"], 4);
    assert_eq!(result["reason_counts"]["dynamic_or_visual_visibility"], 1);
    assert!(result["reason_counts"]["media_not_rendered"].is_null());
    // Back includes the question via FrontSide; answer_only explicitly excludes it.
    let result = f.run("audit_cards", json!({
        "template_name": "Forward", "rendered_queries": [{
            "side": "answer_only", "pattern": "^answer$", "regex": true
        }]
    })).unwrap();
    assert_eq!(result["matched_count"], 1);
    let missing = f.run("audit_cards", json!({
        "template_name": "Forward", "checks": ["missing_fields"], "missing_fields": ["Other"]
    })).unwrap();
    assert_eq!(missing["matched_count"], 3);
    f.template("{{Unknown}}", "{{Back}}");
    let uncertain = f.run("audit_cards", json!({
        "template_name": "Forward", "checks": ["empty_front"]
    })).unwrap();
    assert_eq!(uncertain["matched_count"], 0);
    assert_eq!(uncertain["unreliable_count"], 5);
}

#[test]
fn audit_cursor_is_bounded_and_preserves_exact_totals() {
    let f = Fixture::new(12);
    let mut args = json!({
        "template_name": "Forward", "limit": 5
    });
    let first = f.run("audit_cards", args.clone()).unwrap();
    assert_eq!(first["matched_count"], 12);
    assert_eq!(first["matching_card_ids"].as_array().unwrap().len(), 5);
    args["cursor"] = first["next_cursor"].clone();
    let next = f.run("audit_cards", args).unwrap();
    assert_eq!(next["matching_card_ids"][0], "10006");
}

#[test]
fn jsonl_and_csv_exports_share_distinct_projection_and_escape_formulas() {
    let f = Fixture::new(2240);
    let mut bytes = vec![];
    let args = json!({
        "format": "jsonl", "fields": ["Back"], "deck_id": "1"
    });
    let (count, revision) = f.backend.projected_download(&f.c, &f.ctx, &args, &mut bytes).unwrap();
    assert_eq!(count, 2240);
    assert!(!revision.is_empty());
    let rows = std::str::from_utf8(&bytes).unwrap().lines().map(|line| serde_json::from_str::<Value>(line).unwrap()).collect::<Vec<_>>();
    assert_eq!(rows.len(), 2240);
    assert_eq!(rows[0]["fields"]["Back"], "Vénus");
    assert!(!bytes.starts_with(b"SQLite"));
    f.fields(1, " =SUM(1,2)", "a,\"quoted\"\nline", "");
    let mut csv = vec![];
    f.backend.projected_download(&f.c, &f.ctx, &json!({
        "format": "csv", "fields": ["Front", "Back"], "include_html": true, "note_id_before": "2"
    }), &mut csv).unwrap();
    let csv = String::from_utf8(csv).unwrap();
    assert!(csv.starts_with("\"note_id\",\"note_type_id\",\"Front\",\"Back\"\r\n"));
    assert!(csv.contains("\"' =SUM(1,2)\""));
    assert!(csv.contains("\"a,\"\"quoted\"\"\nline\""));
    let mut used = FILE_BYTES-1;
    assert_eq!(write_file(&mut vec![], "xx", &mut used).unwrap_err().code, "result_too_large");
}

#[test]
fn schemas_reject_unbounded_or_ambiguous_inputs_and_write_extensions() {
    for args in [json!({
        "limit": 5001
    }), json!({
        "limit": 0
    }), json!({
        "deck_id": "01"
    }), json!({
        "include_descendants": true
    }), json!({
        "note_id_after": "9", "note_id_before": "8"
    }), json!({
        "fields": ["Front", "Front"]
    }), json!({
        "field_regex": [{
            "field": "Front", "pattern": "x".repeat(4097)
        }]
    }), json!({
        "sql": "raw SQL"
    })] {
        assert!(Backend::validate_read("search_notes", &args).is_err(), "{args}");
    }
    for args in [json!({
    }), json!({
        "format": "sqlite", "fields": []
    }), json!({
        "format": "jsonl", "fields": [], "limit": 5000
    }), json!({
        "format": "csv", "fields": [], "cursor": "x"
    })] {
        assert!(validate_download(&args).is_err());
    }
    assert!(Backend::parse_read(br#"{"field_regex":[{"field":"Front","field":"Back","pattern":"x"}]}"#).is_err());
    let f = Fixture::new(1);
    let mut work = Work::new();
    assert!(work.charge(WORK_BYTES + 1).is_err());
    work = Work::new();
    work.started = Instant::now()-Duration::from_millis(SCAN_MILLIS + 1);
    let error = work.charge(0).unwrap_err();
    assert_eq!(error.mcp_size.unwrap().2,"milliseconds");
    f.c.execute("UPDATE notes SET flds=zeroblob(?1)", [(MAX_OBJECT_BYTES + 1) as i64]).unwrap();
    assert_eq!(f.run("search_notes", json!({
    })).unwrap_err().code, "result_too_large");
}

#[test]
fn descendant_options_require_a_deck_except_simple_card_false() {
    for name in ["search_notes", "search_cards", "audit_cards"] {
        for descendants in [false, true] {
            let mut args = json!({"search": "", "include_descendants": descendants});
            assert_eq!(Backend::validate_read(name, &args).unwrap_err().code, "invalid_input", "{name}: {args}");
            args["deck_id"] = json!("1");
            Backend::validate_read(name, &args).unwrap();
        }
        assert_eq!(Backend::validate_read(name, &json!({"include_descendants": true})).unwrap_err().code, "invalid_input");
    }
    Backend::validate_read("search_cards", &json!({"include_descendants": false})).unwrap();
    for name in ["search_notes", "audit_cards"] {
        assert_eq!(Backend::validate_read(name, &json!({"include_descendants": false})).unwrap_err().code, "invalid_input");
    }
    for descendants in [false, true] {
        let mut args = json!({"format": "jsonl", "fields": [], "include_descendants": descendants});
        assert_eq!(validate_download(&args).unwrap_err().code, "invalid_input");
        args["deck_id"] = json!("1");
        validate_download(&args).unwrap();
    }
}

#[test]
fn download_admission_rejects_non_objects_and_oversized_valid_schema() {
    for args in [Value::Null, json!([]), json!("jsonl"), json!(1), json!(false)] {
        assert_eq!(validate_download(&args).unwrap_err().code, "invalid_input");
    }
    let args = json!({
        "format": "jsonl", "fields": [],
        "field_regex": vec![json!({"field": "Front", "pattern": "\u{1}".repeat(4096)}); 16]
    });
    read_registry::validate(&download_schema(), &args).unwrap();
    assert!(size(&args).unwrap() > MAX_REQUEST_BYTES);
    assert_eq!(validate_download(&args).unwrap_err().code, "invalid_input");
}

#[test]
fn audit_options_require_their_enabled_checks() {
    for args in [
        json!({"checks": ["empty_front"], "answer_field": "Back"}),
        json!({"rendered_queries": [{"side": "front", "pattern": "x"}], "answer_field": "Back"}),
        json!({"missing_fields": ["Other"]}),
        json!({"checks": ["answer_visible_on_front"], "missing_fields": ["Other"]}),
        json!({"checks": ["empty_back"], "missing_fields": ["Other"]}),
        json!({"checks": ["empty_front"], "rendered_queries": [], "answer_field": "Back"}),
    ] {
        assert_eq!(Backend::validate_read("audit_cards", &args).unwrap_err().code, "invalid_input", "{args}");
    }
    for args in [
        json!({"answer_field": "Back"}),
        json!({"rendered_queries": [], "answer_field": "Back"}),
        json!({"checks": ["answer_visible_on_front"], "rendered_queries": [{"side": "front", "pattern": "x"}], "answer_field": "Back"}),
        json!({"checks": ["missing_fields"], "missing_fields": ["Other"]}),
    ] {
        Backend::validate_read("audit_cards", &args).unwrap();
    }
}

#[test]
fn candidate_overflow_is_an_error_not_an_inexact_total() {
    let f = Fixture::new(1);
    f.c.execute_batch("WITH RECURSIVE seq(id) AS (SELECT 2 UNION ALL SELECT id+1 FROM seq WHERE id<50001) INSERT INTO notes SELECT id,'generated',10,0,0,'','front'||char(31)||'back'||char(31),'',0,0,'' FROM seq").unwrap();
    assert_eq!(f.run("search_notes", json!({
    })).unwrap_err().code, "result_too_large");
}

#[test]
fn cloze_template_name_uses_the_single_template_for_all_card_ordinals() {
    let f = Fixture::new(1);
    let mut config = NotetypeConfig::default();
    config.kind = 1;
    f.c.execute("UPDATE notetypes SET config=?1", [ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
    f.c.execute_batch("DELETE FROM cards WHERE ord=0; DELETE FROM templates WHERE ord=1").unwrap();
    f.template("{{cloze:Front}}", "{{FrontSide}}<hr>{{cloze:Front}}");
    f.fields(1, "Pick {{c2::Vénus}}", "", "");
    assert_eq!(f.run("search_notes", json!({
        "template_name": "Forward"
    })).unwrap()["matching_count"], 1);
    let result = f.run("audit_cards", json!({
        "template_name": "Forward", "rendered_queries": [{
            "side": "answer_only", "pattern": "Vénus"
        }]
    })).unwrap();
    assert_eq!(result["matched_count"], 1);
    assert_eq!(result["unreliable_count"], 0);
    assert_eq!(result["matching_card_ids"][0], "100001");
}

#[test]
fn audit_partitions_unrenderable_cards_and_rejects_oversized_regex_programs() {
    let f = Fixture::new(4);
    f.c.execute_batch("UPDATE cards SET ord=-1 WHERE nid=1; UPDATE cards SET did=999 WHERE nid=2; DELETE FROM notes WHERE id=3").unwrap();
    let result = f.run("audit_cards", json!({
        "checks": ["missing_fields"], "missing_fields": ["Other"]
    })).unwrap();
    assert_eq!(result["examined_count"], 8);
    assert_eq!(result["skipped_count"], 6);
    assert_eq!(result["reliable_count"], 2);
    assert_eq!(result["matched_count"], 2);
    assert_eq!(result["reason_counts"]["invalid_template_ordinal"], 2);
    assert_eq!(result["reason_counts"]["missing_or_oversized_deck"], 2);
    assert_eq!(result["reason_counts"]["invalid_note_or_type"], 2);
    assert_eq!(f.run("search_notes", json!({
        "field_regex": [{
            "field": "Front", "pattern": "(?:a{1000}){1000}"
        }]
    })).unwrap_err().code, "invalid_input");
}

#[test]
fn inferred_answers_do_not_treat_an_explicitly_repeated_question_as_the_answer() {
    let f = Fixture::new(1);
    f.fields(1, "Question", "Answer", "");
    f.template("{{Front}}", "{{FrontSide}}<div>{{Front}}</div>{{Back}}");
    let result = f.run("audit_cards", json!({
        "checks": ["answer_visible_on_front"]
    })).unwrap();
    assert_eq!(result["matched_count"], 0);
}

#[test]
fn inferred_answers_use_active_answer_elements_or_complete_text_and_allow_explicit_override() {
    let f = Fixture::new(1);
    f.fields(1, "Pick Mars or Venus", "Venus", "");
    let args = json!({"template_name":"Forward","checks":["answer_visible_on_front"]});
    // Complete text includes the explanation; no stored fragment is inferred.
    f.template("{{#Other}}{{Back}}{{/Other}}{{Front}}", "{{FrontSide}}<hr>{{Back}}<p>Explanation</p>");
    let result = f.run("audit_cards", args.clone()).unwrap();
    assert_eq!(result["matched_count"], 0);
    assert_eq!(result["reliable_count"], 1);
    let mut explicit = args.clone(); explicit["answer_field"] = json!("Back");
    assert_eq!(f.run("audit_cards", explicit).unwrap()["matched_count"], 1);

    // A rendered answer element supplies the answer regardless of whether its
    // stored field was also referenced on the front.
    for question in ["{{#Other}}{{Back}}{{/Other}}{{Front}}", "{{^Other}}{{text:Back}}{{/Other}}{{Front}}"] {
        f.template(question, "{{FrontSide}}<hr><span class=answer>{{Back}}</span><p>Explanation</p>");
        let result = f.run("audit_cards", args.clone()).unwrap();
        assert_eq!(result["matched_count"], 1);
        assert_eq!(result["reliable_count"], 1);
    }
    // Inactive elements cannot supply an answer; use complete text instead.
    f.template("{{Front}}", "{{FrontSide}}<hr>{{#Other}}<span class=answer>{{Back}}</span>{{/Other}}<p>Venus Explanation</p>");
    let result = f.run("audit_cards", args.clone()).unwrap();
    assert_eq!(result["matched_count"], 0);
    assert_eq!(result["reliable_count"], 1);

    f.template("{{Front}}{{type:Back}}", "{{FrontSide}}<hr>{{Back}}");
    let result = f.run("audit_cards", args).unwrap();
    assert_eq!(result["unreliable_count"], 1);
    assert_eq!(result["matched_count"], 0);
    assert_eq!(result["reason_counts"]["type_answer_static"], 1);
}

#[test]
fn compact_notes_combine_literal_dates_order_projection_and_native_predicates() {
    let f = Fixture::new(4);
    f.fields(1, "Case<b>Preserved</b>", "Answer", "<script>unused()</script>");
    f.fields(2, "Other", "Answer", "");
    let args = json!({
        "search": "deck:Generated", "deck_id": "1", "query": "Case", "tag": "", "fields": ["Front"], "added_since": "1970-01-01T00:00:00Z", "added_before": "1970-01-01T00:00:00.003Z", "edited_before": "1970-01-01T00:00:01Z", "order": "newest_first", "limit": 5000
    });
    // No tag exists: the literal/tag predicate must not be dropped.
    assert_eq!(f.run("search_notes", args.clone()).unwrap()["matching_count"], 0);
    let mut args = args;
    args.as_object_mut().unwrap().remove("tag");
    let result = f.run("search_notes", args.clone()).unwrap();
    assert_eq!(result["matching_count"], 1);
    assert_eq!(result["notes"][0]["fields"]["Front"], "CasePreserved");
    args.as_object_mut().unwrap().remove("query");
    let result = f.run("search_notes", args.clone()).unwrap();
    assert_eq!(result["matching_count"], 2);
    assert_eq!(result["notes"][0]["note_id"], "2");
    let mut download = args.clone();
    download.as_object_mut().unwrap().remove("limit");
    download["format"] = json!("jsonl");
    validate_download(&download).unwrap();
    let mut bytes = vec![];
    assert_eq!(f.backend.projected_download(&f.c, &f.ctx, &download, &mut bytes).unwrap().0, 2);
    let rows = String::from_utf8(bytes).unwrap();
    let first: Value = serde_json::from_str(rows.lines().next().unwrap()).unwrap();
    assert_eq!(first["note_id"], "2");

    for input in [json!({
        "deck_id": "1", "fields": ["Front"], "limit": 5000
    }), json!({
        "search": "deck:Generated", "fields": ["Front", "Back"]
    }), json!({
        "deck_id": "1", "limit": 5000
    })] {
        let result = f.run("search_notes", input).unwrap();
        assert_eq!(result["matching_count"], 4);
    }
}

#[test]
fn audit_uses_rendered_dependencies_and_ignores_incidental_shared_fields() {
    let f = Fixture::new(1);
    let mut config = NotetypeConfig::default();
    config.css = ".card {display:flex; opacity:1} div {display:block}".into();
    f.c.execute("UPDATE notetypes SET config=?1", [ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
    f.template("{{Front}}", "{{FrontSide}}<hr>{{Back}}");
    f.fields(1, "What is the hidden capital?", "Paris", "a<script>unused()</script><div hidden>lesson</div>");
    let result = f.run("audit_cards", json!({
    })).unwrap();
    assert_eq!(result["unreliable_count"], 0);
    assert_eq!(result["matched_count"], 0);
    f.fields(1, "What is the capital?", "Paris", "a");
    assert_eq!(f.run("audit_cards", json!({
    })).unwrap()["matched_count"], 0);
    f.fields(1, "Pick Mars or Venus", "Venus", "A long explanation");
    f.template("{{Front}}", "{{FrontSide}}<hr>{{Back}}<p>{{Other}}</p>");
    assert_eq!(f.run("audit_cards", json!({"answer_field":"Back"})).unwrap()["matched_count"], 2);
    let fallback = f.run("audit_cards", json!({})).unwrap();
    assert_eq!(fallback["matched_count"], 0);
    assert_eq!(fallback["unreliable_count"], 0);
    assert_eq!(fallback["answer_source_counts"], json!({"complete_answer_only_text":2}));
    assert!(fallback["answer_guidance"].as_str().unwrap().contains("answer_field"));
    f.template("{{Front}}", "{{FrontSide}}<hr><span class=answer>{{Back}}</span><p>{{Other}}</p>");
    let marked = f.run("audit_cards", json!({})).unwrap();
    assert_eq!(marked["matched_count"], 2);
    assert_eq!(marked["answer_source_counts"], json!({"inferred_answer_element":2}));
    f.template("{{Front}}", "{{FrontSide}}<hr>{{Back}}");
    f.fields(1, "Ve<b>nu</b>s", "Venus", "");
    assert_eq!(f.run("audit_cards", json!({
    })).unwrap()["matched_count"], 2);
}

#[test]
fn audit_or_checks_survive_missing_answer_and_media_does_not_hide_text() {
    let f = Fixture::new(1);
    f.fields(1, "Question", "<br>", "");
    let result = f.run("audit_cards", json!({
        "checks": ["answer_visible_on_front", "empty_back"]
    })).unwrap();
    assert_eq!(result["matched_count"], 2);
    assert_eq!(result["unreliable_count"], 0);
    let result = f.run("audit_cards", json!({
        "checks": ["answer_visible_on_front"]
    })).unwrap();
    assert_eq!(result["matched_count"], 0);
    assert_eq!(result["unreliable_count"], 2);
    f.fields(1, "Useful text [sound:generated.mp3]", "[sound:answer.mp3]", "");
    assert_eq!(f.run("audit_cards", json!({
        "checks": ["empty_front", "empty_back"]
    })).unwrap()["matched_count"], 0);
    let result = f.run("audit_cards", json!({
        "rendered_queries": [{
            "side": "front", "pattern": "Useful text"
        }]
    })).unwrap();
    assert_eq!(result["matched_count"], 2);
    assert_eq!(result["unreliable_count"], 0);
    f.fields(1, "<img src=generated.png>", "[sound:answer.mp3]", "");
    assert_eq!(f.run("audit_cards", json!({
        "checks": ["empty_front", "empty_back"]
    })).unwrap()["matched_count"], 0);
    for pattern in [" ", "<b></b>", "[sound:x.mp3]"] {
        assert_eq!(f.run("audit_cards", json!({
            "rendered_queries": [{
                "side": "front", "pattern": pattern
            }]
        })).unwrap_err().code, "invalid_input");
    }
}

#[test]
fn template_scope_excludes_cardless_cloze_notes() {
    let f = Fixture::new(2);
    let mut config = NotetypeConfig::default();
    config.kind = 1;
    f.c.execute("UPDATE notetypes SET config=?1", [ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
    f.c.execute_batch("DELETE FROM cards WHERE nid=2").unwrap();
    assert_eq!(f.run("search_notes", json!({
        "template_name": "Forward"
    })).unwrap()["matching_count"], 1);
}

#[test]
fn bulk_rendered_comparisons_use_answer_only_without_echo_or_inference() {
    let f = Fixture::new(2240);
    let mut args = json!({
        "template_name": "Forward", "rendered_comparisons": [{
            "left": "front", "operator": "contains", "right": "answer_only"
        }]
    });
    let result = f.run("audit_cards", args.clone()).unwrap();
    assert_eq!(result["examined_count"], 2240);
    assert_eq!(result["matched_count"], 2240);
    assert_eq!(result["reliable_count"], 2240);
    assert_eq!(result["matching_card_ids"].as_array().unwrap().len(), 2240);
    assert_eq!(result["examples"][0]["answer_only_text"], "VÉNUS");
    args["rendered_comparisons"][0]["right"] = json!("back");
    assert_eq!(f.run("audit_cards", args.clone()).unwrap()["matched_count"], 0);
    // Complete answer-only comparisons include explanations, without inferring fragments.
    f.template("{{Front}}", "{{FrontSide}}<hr>{{Back}}<p>Explanation</p>");
    args["rendered_comparisons"][0]["right"] = json!("answer_only");
    assert_eq!(f.run("audit_cards", args).unwrap()["matched_count"], 0);
}

#[test]
fn rendered_comparisons_support_equality_prefix_suffix_and_negation() {
    let f = Fixture::new(4);
    f.template("{{Front}}", "{{Back}}");
    f.fields(1, "<b>VÉNUS</b> et Mars", "Ve\u{301}nus", "");
    f.fields(2, "Mars et Vénus", "Vénus", "");
    f.fields(3, "Other", "Vénus", "");
    f.fields(4, "same", "SAME", "");
    for (left, op, right, negate, ids) in [
        ("front", "equals", "back", false, vec!["10004"]),
        ("front", "starts_with", "answer_only", false, vec!["10001", "10004"]),
        ("front", "ends_with", "back", false, vec!["10002", "10004"]),
        ("front", "contains", "answer_only", true, vec!["10003"]),
        ("front", "equals", "back", true, vec!["10001", "10002", "10003"]),
        ("front", "starts_with", "back", true, vec!["10002", "10003"]),
        ("front", "ends_with", "answer_only", true, vec!["10001", "10003"]),
        ("answer_only", "equals", "back", false, vec!["10001", "10002", "10003", "10004"]),
        ("back", "contains", "front", false, vec!["10004"]),
    ] {
        let result = f.run("audit_cards", json!({
            "template_name": "Forward", "rendered_comparisons": [{
                "left": left, "operator": op, "right": right, "negate": negate
            }]
        })).unwrap();
        assert_eq!(result["matching_card_ids"], json!(ids), "{left} {op} {right}, negate={negate}");
        assert_eq!(result["unreliable_count"], 0);
    }
}

#[test]
fn rendered_comparisons_require_both_operands_even_when_negated() {
    let f = Fixture::new(4);
    f.fields(1, "<b></b>", "<br>", "");
    f.fields(2, "front", "", "");
    f.fields(3, "", "answer", "");
    f.fields(4, "text", "text", "");
    for op in ["contains", "equals", "starts_with", "ends_with"] {
        for (left, right) in [("front", "answer_only"), ("answer_only", "front")] {
            for negate in [false, true] {
                let result = f.run("audit_cards", json!({
                    "template_name": "Forward", "rendered_comparisons": [{
                        "left": left, "operator": op, "right": right, "negate": negate
                    }]
                })).unwrap();
                assert_eq!(result["matching_card_ids"], if negate { json!([]) } else { json!(["10004"]) });
                assert_eq!(result["reliable_count"], 4);
                assert_eq!(result["unreliable_count"], 0);
            }
        }
    }
    let result = f.run("audit_cards", json!({
        "template_name": "Forward", "rendered_comparisons": [{
            "left": "back", "operator": "contains", "right": "front"
        }]
    })).unwrap();
    assert_eq!(result["matching_card_ids"], json!(["10002", "10004"]));
}

#[test]
fn rendered_lengths_count_normalized_unicode_scalars_and_include_zero() {
    let f = Fixture::new(5);
    for (id, length) in [(1, 499), (2, 500), (3, 501)] {
        f.fields(id, &"x".repeat(length), "終", "");
    }
    f.fields(4, " <b>E\u{301}😀x\u{301}</b> ", "終", "");
    f.fields(5, "<br>", "終", "");
    for (op, value, ids) in [
        ("=", 500, vec!["10002"]),
        ("!=", 500, vec!["10001", "10003", "10004", "10005"]),
        ("<", 500, vec!["10001", "10004", "10005"]),
        ("<=", 500, vec!["10001", "10002", "10004", "10005"]),
        (">", 500, vec!["10003"]),
        (">=", 500, vec!["10002", "10003"]),
        ("=", 4, vec!["10004"]),
        ("=", 0, vec!["10005"]),
    ] {
        let result = f.run("audit_cards", json!({
            "template_name": "Forward", "rendered_lengths": [{"side": "front", "operator": op, "value": value}]
        })).unwrap();
        assert_eq!(result["matching_card_ids"], json!(ids), "{op} {value}");
        assert_eq!(result["reliable_count"], 5);
    }
    let result = f.run("audit_cards", json!({
        "template_name": "Forward", "rendered_lengths": [
            {"side": "front", "operator": ">=", "value": 499},
            {"side": "front", "operator": "<=", "value": 501},
            {"side": "front", "operator": "!=", "value": 500}
        ]
    })).unwrap();
    assert_eq!(result["matching_card_ids"], json!(["10001", "10003"]));
    let result = f.run("audit_cards", json!({
        "template_name": "Forward", "rendered_lengths": [
            {"side": "front", "operator": "=", "value": 4},
            {"side": "back", "operator": "=", "value": 6},
            {"side": "answer_only", "operator": "=", "value": 1}
        ]
    })).unwrap();
    assert_eq!(result["matching_card_ids"], json!(["10004"]));
    f.fields(5, "", "<br>", "");
    let result = f.run("audit_cards", json!({
        "template_name": "Forward", "rendered_lengths": [
            {"side": "front", "operator": "=", "value": 0},
            {"side": "back", "operator": "=", "value": 0},
            {"side": "answer_only", "operator": "=", "value": 0}
        ]
    })).unwrap();
    assert_eq!(result["matching_card_ids"], json!(["10005"]));
    assert_eq!(result["unreliable_count"], 0);
}

#[test]
fn media_only_front_has_zero_text_length_without_matching_empty_or_negated_comparison() {
    let f = Fixture::new(1);
    f.fields(1, "<img src=generated.png>", "", "");
    // A rendered filter disables the default answer check despite the blank answer.
    let args = json!({
        "template_name": "Forward",
        "rendered_lengths": [{"side": "front", "operator": "=", "value": 0}]
    });
    let result = f.run("audit_cards", args.clone()).unwrap();
    assert_eq!(result["matching_card_ids"], json!(["10001"]));
    assert_eq!(result["examples"][0]["front_text"], "");
    assert_eq!(result["examples"][0]["checks"], json!([]));
    assert_eq!(result["reliable_count"], 1);
    assert_eq!(result["unreliable_count"], 0);

    let mut empty = args.clone();
    empty["checks"] = json!(["empty_front"]);
    assert_eq!(f.run("audit_cards", empty).unwrap()["matched_count"], 0);

    let mut negated = args;
    negated["rendered_comparisons"] = json!([{
        "left": "front", "operator": "contains", "right": "answer_only", "negate": true
    }]);
    let result = f.run("audit_cards", negated).unwrap();
    assert_eq!(result["matched_count"], 0);
    assert_eq!(result["reliable_count"], 1);
}

#[test]
fn rendered_predicates_share_default_checks_and_answer_field_admission() {
    let f = Fixture::new(1);
    f.fields(1, "Question", "Answer", "");
    for mut args in [json!({}), json!({
        "rendered_queries": [], "rendered_comparisons": [], "rendered_lengths": []
    })] {
        assert_eq!(f.run("audit_cards", args.clone()).unwrap()["matched_count"], 0);
        args["answer_field"] = json!("Back");
        assert_eq!(f.run("audit_cards", args).unwrap()["matched_count"], 0);
    }
    for mut args in [json!({
        "rendered_queries": [{"side": "front", "pattern": "Question"}]
    }), json!({
        "rendered_comparisons": [{"left": "front", "operator": "equals", "right": "front"}]
    }), json!({
        "rendered_lengths": [{"side": "front", "operator": ">", "value": 0}]
    })] {
        assert_eq!(f.run("audit_cards", args.clone()).unwrap()["matched_count"], 2);
        args["answer_field"] = json!("Back");
        assert_eq!(f.run("audit_cards", args.clone()).unwrap_err().code, "invalid_input");
        args["checks"] = json!(["answer_visible_on_front"]);
        assert_eq!(f.run("audit_cards", args.clone()).unwrap()["matched_count"], 0);
        args["checks"] = json!(["empty_front"]);
        assert_eq!(f.run("audit_cards", args).unwrap_err().code, "invalid_input");
    }
}

#[test]
fn rendered_predicate_groups_are_anded_with_each_other_and_ored_checks() {
    let f = Fixture::new(3);
    f.fields(1, "Pick Venus", "Venus", "");
    f.fields(2, "Pick Mars", "Mars", "present");
    f.fields(3, "Other", "Venus", "");
    let args = json!({
        "rendered_queries": [{"side": "front", "pattern": "Pick"}],
        "rendered_comparisons": [{"left": "front", "operator": "contains", "right": "answer_only"}],
        "rendered_lengths": [{"side": "answer_only", "operator": "=", "value": 5}],
        "checks": ["empty_front", "missing_fields"], "missing_fields": ["Other"]
    });
    let result = f.run("audit_cards", args.clone()).unwrap();
    assert_eq!(result["matching_card_ids"], json!(["10001", "100001"]));
    assert_eq!(result["examined_count"], 6);
    assert_eq!(result["reliable_count"], 6);
    assert_eq!(result["unreliable_count"], 0);
    for (key, value) in [
        ("rendered_queries", json!([{"side": "front", "pattern": "absent"}])),
        ("rendered_comparisons", json!([{"left": "front", "operator": "equals", "right": "answer_only"}])),
        ("rendered_lengths", json!([{"side": "answer_only", "operator": "=", "value": 4}])),
        ("checks", json!(["empty_front", "empty_back"])),
    ] {
        let mut changed = args.clone();
        changed[key] = value;
        if key == "checks" { changed.as_object_mut().unwrap().remove("missing_fields"); }
        assert_eq!(f.run("audit_cards", changed).unwrap()["matched_count"], 0, "{key}");
    }
}

#[test]
fn audit_cursor_binds_all_rendered_predicates_and_limit() {
    let f = Fixture::new(12);
    let mut args = json!({
        "template_name": "Forward", "limit": 5,
        "rendered_queries": [{"side": "front", "pattern": "Vénus"}],
        "rendered_comparisons": [{"left": "front", "operator": "contains", "right": "answer_only"}],
        "rendered_lengths": [{"side": "answer_only", "operator": "=", "value": 5}]
    });
    let first = f.run("audit_cards", args.clone()).unwrap();
    assert_eq!(first["matched_count"], 12);
    args["cursor"] = first["next_cursor"].clone();
    let next = f.run("audit_cards", args.clone()).unwrap();
    assert_eq!(next["matched_count"], 12);
    assert_eq!(next["matching_card_ids"][0], "10006");
    for (group, key, value) in [
        ("rendered_queries", "pattern", json!("Mars")),
        ("rendered_comparisons", "left", json!("back")),
        ("rendered_comparisons", "right", json!("back")),
        ("rendered_comparisons", "operator", json!("starts_with")),
        ("rendered_comparisons", "negate", json!(true)),
        ("rendered_lengths", "side", json!("front")),
        ("rendered_lengths", "operator", json!(">=")),
        ("rendered_lengths", "value", json!(4)),
    ] {
        let mut changed = args.clone();
        changed[group][0][key] = value;
        assert_eq!(f.run("audit_cards", changed).unwrap_err().code, "invalid_input");
    }
    args["limit"] = json!(4);
    assert_eq!(f.run("audit_cards", args).unwrap_err().code, "invalid_input");
}

#[test]
fn rendered_predicate_schemas_are_strict_and_bounded() {
    for (group, predicate) in [
        ("rendered_comparisons", json!({"left": "front", "operator": "contains", "right": "answer_only"})),
        ("rendered_lengths", json!({"side": "front", "operator": "=", "value": 0})),
    ] {
        let mut args = json!({});
        args[group] = json!(vec![predicate.clone(); 16]);
        Backend::validate_read("audit_cards", &args).unwrap();
        for bad in [Value::Null, json!({}), json!(true), json!([null]), json!(vec![predicate.clone(); 17])] {
            args[group] = bad;
            assert_eq!(Backend::validate_read("audit_cards", &args).unwrap_err().code, "invalid_input");
        }
        for required in predicate.as_object().unwrap().keys() {
            let mut missing = predicate.clone();
            missing.as_object_mut().unwrap().remove(required);
            args[group] = json!([missing]);
            assert!(Backend::validate_read("audit_cards", &args).is_err());
        }
        let mut extra = predicate.clone();
        extra["unknown"] = json!(false);
        args[group] = json!([extra]);
        assert!(Backend::validate_read("audit_cards", &args).is_err());
        let bad_members = if group == "rendered_comparisons" {
            vec![("left", json!("Front")), ("right", json!("field")), ("operator", json!("!=")),
                ("operator", json!("regex")), ("negate", json!(1)), ("negate", Value::Null)]
        } else {
            vec![("side", json!("answer")), ("operator", json!("==")), ("operator", json!("contains")),
                ("value", json!(-1)), ("value", json!(1_000_001)), ("value", json!(1.0)),
                ("value", json!("1")), ("value", Value::Null), ("value", json!(true)),
                ("value", json!(u64::MAX))]
        };
        for (key, value) in bad_members {
            let mut bad = predicate.clone();
            bad[key] = value;
            args[group] = json!([bad]);
            assert_eq!(Backend::validate_read("audit_cards", &args).unwrap_err().code, "invalid_input", "{args}");
        }
        args[group] = json!([predicate]);
        for tool in ["search_notes", "search_cards", "get_cards"] {
            assert!(Backend::validate_read(tool, &args).is_err());
        }
    }
    Backend::validate_read("audit_cards", &json!({
        "rendered_lengths": [{"side": "back", "operator": "<=", "value": 1_000_000}]
    })).unwrap();
    assert!(Backend::parse_read(br#"{"rendered_comparisons":[{"left":"front","left":"back","operator":"equals","right":"answer_only"}]}"#).is_err());
}
