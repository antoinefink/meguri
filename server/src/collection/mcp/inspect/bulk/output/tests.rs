// SPDX-License-Identifier: MIT
use super::*;
use meguri_model::proto::{ProtoBlob, notetype::{NotetypeConfig, FieldConfig, TemplateConfig},
    deck::{DeckCommon, DeckKindMessage, DeckKind, NormalDeck}};
use std::{cell::Cell, os::unix::fs::OpenOptionsExt, path::PathBuf};
use crate::collection::mcp::{Authority, card_search};

// Dedicated synthetic fixture: no shared bulk test file or private collections.
struct Fixture {
    _temp: tempfile::TempDir,
    path: PathBuf,
    c: Connection,
    backend: Backend,
    access: Access,
}
struct Access { ctx: Context, deny: Cell<bool>, checks: Cell<usize> }
impl Authority for Access {
    type Guard = ();
    fn context(&self) -> &Context { &self.ctx }
    fn admit(&self, write: bool) -> Result<()> { assert!(!write); Ok(()) }
    fn recheck(&self, _: &()) -> Result<()> {
        self.checks.set(self.checks.get() + 1);
        if self.deny.get() { Err(Error::new("permission_denied")) } else { Ok(()) }
    }
}
impl Fixture {
    fn new(count: i64) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("generated.anki2");
        std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();
        crate::collection::schema::create_blank(&path, 123, 456).unwrap();
        let c = crate::collection::schema::open(&path, true).unwrap();
        c.execute("INSERT INTO notetypes VALUES(10,'Generated output type',0,0,?1)",
            [ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned()]).unwrap();
        for (ord, name) in [(0, "Front"), (1, "Back"), (2, "card_id")] {
            c.execute("INSERT INTO fields VALUES(10,?1,?2,?3)", params![ord, name,
                ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();
        }
        let mut t = TemplateConfig::default(); t.q_format = "{{Front}}".into(); t.a_format = "{{Back}}".into();
        c.execute("INSERT INTO templates VALUES(10,0,'Generated',0,0,?1)",
            [ProtoBlob::new(t).to_bytes().into_owned()]).unwrap();
        c.execute("INSERT INTO decks VALUES(1,'Generated',0,0,?1,?2)", params![
            ProtoBlob::new(DeckCommon::default()).to_bytes().into_owned(),
            ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(NormalDeck::default()))).to_bytes().into_owned()]).unwrap();
        let tx = c.unchecked_transaction().unwrap();
        for id in 1..=count {
            tx.execute("INSERT INTO notes VALUES(?1,?2,10,0,0,' generated ',?3,'',0,0,'')",
                params![id, format!("generated-{id}"), format!("<b>Front {id}</b>\u{1f}{}\u{1f}field identity", count-id)]).unwrap();
            // Two siblings exercise distinct-note totals and full card totals.
            for base in [0, 100_000] {
                tx.execute("INSERT INTO cards VALUES(?1,?2,1,0,0,0,0,0,1,0,0,0,0,0,0,0,0,'{}')", params![base+id, id]).unwrap();
            }
        }
        tx.commit().unwrap();
        Self { _temp: temp, path, c, backend: Backend::new([47;32]),
            access: Access { ctx: Context { account: "generated".into(), publication: "generated".into() },
                deny: Cell::new(false), checks: Cell::new(0) } }
    }
    fn run(&self, name: &str, args: Value) -> Result<Value> {
        self.backend.read_tool(&self.path, &self.access, name, args)
    }
    fn fields(&self, id: i64, front: &str, back: &str) {
        self.c.execute("UPDATE notes SET flds=?1 WHERE id=?2",
            params![format!("{front}\u{1f}{back}\u{1f}field identity"), id]).unwrap();
    }
    fn file(&self, args: &Value, format: &str) -> Vec<u8> {
        let mut args = args.clone(); let object = args.as_object_mut().unwrap();
        for key in ["output", "limit", "cursor"] { object.remove(key); }
        args["format"] = json!(format);
        super::super::validate_download(&args).unwrap();
        let mut bytes = vec![];
        self.backend.projected_download(&self.c, self.access.context(), &args, &mut bytes).unwrap();
        bytes
    }
}

#[test]
fn paged_text_is_byte_identical_to_files_with_formula_safe_csv_and_literal_html() {
    let f = Fixture::new(7);
    f.c.execute("UPDATE fields SET name=?1 WHERE ntid=10 AND ord=2", [" \t=header,\"\n"] ).unwrap();
    let header = " \t=header,\"\n";
    for (id, value) in [(1,"=SUM(1,2)"), (2," \t+1"), (3,"-2"), (4,"@cmd"),
        (5,"\tvalue"), (6,"line\r\n\"quoted\",\\end"), (7,"<b>Vénus</b>")] {
        f.fields(id, value, "");
    }
    for include_html in [false, true] {
        for format in ["csv", "jsonl"] {
            let mut args = json!({"fields":[header,"Front","Missing","Back"],"include_html":include_html,
                "output":format,"limit":2,"order":"newest_first"});
            let expected = f.file(&args, format);
            let mut actual = vec![]; let mut returned = 0; let mut pages = 0; let mut revision = None;
            loop {
                let page = f.run("search_notes", args.clone()).unwrap();
                assert_eq!(page["format"], format); assert_eq!(page["matching_count"], 7);
                assert!(page["row_count"].as_u64().unwrap() > 0);
                assert!(page["row_count"].as_u64().unwrap() <= 2);
                assert!(page.get("notes").is_none());
                if let Some(revision) = &revision { assert_eq!(&page["collection_revision"], revision); }
                else { revision = Some(page["collection_revision"].clone()); }
                let data = page["data"].as_str().unwrap();
                if format == "csv" {
                    let safe_header = "\"note_id\",\"note_type_id\",\"' \t=header,\"\"\n\",\"Front\",\"Missing\",\"Back\"\r\n";
                    if pages == 0 { assert!(data.starts_with(safe_header), "{data}"); }
                    else { assert!(!data.contains(safe_header)); }
                } else {
                    assert_eq!(data.lines().count(), page["row_count"].as_u64().unwrap() as usize);
                    for line in data.lines() {
                        let row: Value = serde_json::from_str(line).unwrap();
                        assert!(row["fields"]["Missing"].is_null()); assert_eq!(row["fields"]["Back"], "");
                    }
                }
                actual.extend_from_slice(data.as_bytes()); returned += page["row_count"].as_u64().unwrap(); pages += 1;
                if page["next_cursor"].is_null() { break; }
                args["cursor"] = page["next_cursor"].clone();
                assert!(pages < 10);
            }
            assert_eq!(pages, 4); assert_eq!(returned, 7); assert_eq!(actual, expected);
            if format == "csv" {
                let data = String::from_utf8(actual).unwrap();
                for safe in ["'=SUM(1,2)", "'+1", "'-2", "'@cmd"] {
                    // Whitespace is preserved by include_html, normalized otherwise.
                    if safe == "'+1" && include_html { assert!(data.contains("' \t+1")); }
                    else { assert!(data.contains(safe), "{data}"); }
                }
                if include_html { assert!(data.contains("'\tvalue")); assert!(data.contains("line\r\n\"\"quoted\"\",\\end")); }
            }
        }
    }
}

#[test]
fn empty_text_pages_include_only_the_first_csv_header_and_explicit_empty_projection_is_valid() {
    let f = Fixture::new(0);
    for format in ["csv", "jsonl"] {
        let args = json!({"output":format,"fields":[]});
        let page = f.run("search_notes", args.clone()).unwrap();
        assert_eq!(page["matching_count"], 0); assert_eq!(page["row_count"], 0); assert!(page["next_cursor"].is_null());
        let expected = if format == "csv" { "\"note_id\",\"note_type_id\"\r\n" } else { "" };
        assert_eq!(page["data"], expected); assert_eq!(f.file(&args, format), expected.as_bytes());
    }
}

#[test]
fn note_tables_preserve_selected_order_nulls_html_ids_and_large_pages() {
    let f = Fixture::new(5001);
    let args = json!({"output":"table","fields":["Back","Missing","Front"],"limit":5000});
    let first = f.run("search_notes", args.clone()).unwrap();
    assert_eq!(first["columns"], json!(["note_id","note_type_id","fields.Back","fields.Missing","fields.Front"]));
    assert_eq!(first["matching_count"], 5001); assert_eq!(first["row_count"], 5000);
    assert_eq!(first["rows"][0], json!(["1","10","5000",null,"Front 1"]));
    assert_eq!(first["rows"][4999][0], "5000");
    let mut next = args; next["cursor"] = first["next_cursor"].clone();
    let last = f.run("search_notes", next).unwrap();
    assert_eq!(last["rows"], json!([["5001","10","0",null,"Front 5001"]])); assert!(last["next_cursor"].is_null());
    assert_eq!(last["collection_revision"], first["collection_revision"]);
    assert_eq!(f.run("search_notes", json!({"output":"table","fields":["Front"],"include_html":true,"limit":1})).unwrap()["rows"][0][2], "<b>Front 1</b>");
    let objects = f.run("search_notes", json!({"fields":["Front"],"limit":1})).unwrap();
    assert_eq!(objects["notes"][0]["fields"]["Front"], "Front 1"); assert!(objects.get("columns").is_none());
    let simple = f.run("search_notes", json!({"limit":1})).unwrap();
    assert!(simple["notes"][0]["revision"].is_string()); assert!(simple.get("matching_count").is_none());
    assert_eq!(f.run("search_notes", json!({"output":"table","limit":1})).unwrap()["rows"][0], json!(["1","10"]));
    assert!(f.access.checks.get() > 0);
}

#[test]
fn card_tables_preserve_every_compact_column_numeric_sort_siblings_and_reserved_fields() {
    let f = Fixture::new(650);
    for descending in [false, true] {
        let mut args = json!({"output":"table","fields":["card_id","Missing","Back","Front"],
            "numeric_sort_field":"Back","descending":descending,"limit":1000});
        let first = f.run("search_cards", args.clone()).unwrap();
        let columns = first["columns"].as_array().unwrap();
        assert_eq!(columns[0], "card_id"); assert_eq!(columns[19], "retrievability"); assert_eq!(columns[20], "template_ordinal"); assert_eq!(&columns[columns.len()-4..],
            &[json!("fields.card_id"),json!("fields.Missing"),json!("fields.Back"),json!("fields.Front")]);
        let unique = columns.iter().map(|v|v.as_str().unwrap()).collect::<std::collections::BTreeSet<_>>();
        assert_eq!(unique.len(), columns.len()); assert_eq!(first["matching_count"], 1300); assert_eq!(first["row_count"], 1000);
        let first_id = if descending { "1" } else { "650" };
        assert_eq!(first["rows"][0][0], first_id);
        let mut object_args = args.clone(); object_args.as_object_mut().unwrap().remove("output"); object_args["limit"] = json!(1);
        let objects = f.run("search_cards", object_args).unwrap();
        let object = &objects["cards"][0]; let row = first["rows"][0].as_array().unwrap();
        for (column, value) in columns.iter().zip(row) {
            let column = column.as_str().unwrap();
            let expected = if let Some(field) = column.strip_prefix("fields.") { &object["fields"][field] } else { &object[column] };
            assert_eq!(value, expected, "{column}");
        }
        assert_eq!(row[columns.len()-4], "field identity"); assert!(row[columns.len()-3].is_null());
        args["cursor"] = first["next_cursor"].clone();
        let last = f.run("search_cards", args).unwrap();
        assert_eq!(last["row_count"], 300); assert!(last["next_cursor"].is_null()); assert_eq!(last["columns"], first["columns"]);
        assert_eq!(last["collection_revision"], first["collection_revision"]);
        assert!(Backend::result_json(&first).unwrap().len() <= MAX_RESULT_BYTES);
    }
}

#[test]
fn text_pages_account_for_escaped_wire_bytes_and_never_split_records_or_skip_matches() {
    let f = Fixture::new(35);
    // Raw CSV is small, but its enclosing MCP data string must escape each quote.
    let text = "\"\\\r\n".repeat(5000);
    for id in 1..=35 { f.fields(id, &text, ""); }
    for format in ["csv", "jsonl"] {
        let mut args = json!({"output":format,"fields":["Front","Missing"],"include_html":true,"limit":5000});
        let expected = f.file(&args, format);
        let mut actual = vec![]; let mut total = 0; let mut pages = 0;
        loop {
            let page = f.run("search_notes", args.clone()).unwrap();
            assert!(Backend::result_json(&page).unwrap().len() <= MAX_RESULT_BYTES);
            assert_eq!(page["matching_count"], 35);
            let count = page["row_count"].as_u64().unwrap(); assert!(count > 0); assert!(count < 35);
            total += count; pages += 1;
            let data = page["data"].as_str().unwrap(); actual.extend_from_slice(data.as_bytes());
            if format == "jsonl" { assert_eq!(data.lines().count() as u64, count); }
            if page["next_cursor"].is_null() { break; }
            args["cursor"] = page["next_cursor"].clone(); assert!(pages <= 35);
        }
        assert!(pages > 1); assert_eq!(total, 35); assert_eq!(actual, expected);
    }
}

#[test]
fn oversized_records_fail_and_table_column_headers_are_in_the_byte_budget() {
    let f = Fixture::new(3);
    let big = "x".repeat(MAX_RECORD_BYTES);
    f.fields(1, &big, "");
    for output in ["table", "csv", "jsonl"] {
        assert_eq!(f.run("search_notes", json!({"output":output,"fields":["Front"],"include_html":true})).unwrap_err().code, "result_too_large");
    }
    // Request/output columns are long and quote-heavy, but still legal inputs.
    let names = (0..16).map(|i|format!("{i}{}", "\"".repeat(990))).collect::<Vec<_>>();
    f.fields(1, "small", "");
    let page = f.run("search_cards", json!({"output":"table","fields":names,"limit":1000})).unwrap();
    assert_eq!(page["row_count"], 6); assert!(Backend::result_json(&page).unwrap().len() <= MAX_RESULT_BYTES);
    for row in page["rows"].as_array().unwrap() { assert!(row.as_array().unwrap().iter().skip(21).all(Value::is_null)); }
}

#[test]
fn all_output_cursors_bind_projection_format_limit_selection_authority_and_revision() {
    let f = Fixture::new(4);
    for (tool, output) in [("search_notes","table"),("search_notes","csv"),("search_notes","jsonl"),("search_cards","table")] {
        let args = json!({"output":output,"fields":["Front","Back"],"limit":1});
        let page = f.run(tool, args.clone()).unwrap(); let mut next = args; next["cursor"] = page["next_cursor"].clone();
        assert!(f.run(tool, next.clone()).is_ok());
        for extra in [json!({"fields":["Back","Front"]}),json!({"fields":["Front"]}),json!({"limit":2}),
            json!({"query":"Front"}),json!({"search":"nid:1"}),json!({"include_html":true}),json!({"output":"jsonl"})] {
            if (tool == "search_cards" && extra.get("include_html").is_some()) || extra["output"] == output { continue; }
            let mut valid = next.clone(); valid.as_object_mut().unwrap().remove("cursor");
            valid.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            if tool != "search_cards" || extra.get("output").is_none() {
                assert!(f.run(tool, valid).is_ok(), "valid changed arguments: {tool}: {extra}");
            }
            let mut changed = next.clone(); changed.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            assert!(f.run(tool, changed).is_err(), "{tool}: {extra}");
        }
        let mut changed = next.clone(); changed.as_object_mut().unwrap().remove("output");
        assert!(f.run(tool, changed).is_err());
        f.access.deny.set(true); assert_eq!(f.run(tool, next.clone()).unwrap_err().code,"permission_denied"); f.access.deny.set(false);
        f.c.execute_batch("UPDATE col SET mod=mod+1").unwrap(); assert!(f.run(tool, next).is_err());
    }
}

#[test]
fn deployed_discovery_and_transport_admit_only_the_native_search_output_modes() {
    use crate::mcp_transport::{descriptors, inputs::{self, ToolCall}};
    let tools = descriptors::descriptors();
    for (tool, outputs) in [("search_notes",vec!["table","csv","jsonl"]),("search_cards",vec!["table"])] {
        let descriptor = tools.iter().find(|t|t["name"]==tool).unwrap();
        assert_eq!(descriptor["inputSchema"]["properties"]["output"]["enum"], json!(outputs));
        for output in outputs {
            let args = json!({"output":output,"fields":["Front"]});
            assert!(matches!(inputs::parse(tool,args.as_object().unwrap().clone()).unwrap(),ToolCall::Read { name, .. } if name==tool));
        }
    }
    for descriptor in &tools {
        if !matches!(descriptor["name"].as_str(), Some("search_notes" | "search_cards")) {
            assert!(descriptor["inputSchema"]["properties"].get("output").is_none(), "{}", descriptor["name"]);
        }
    }
    for (tool, args) in [("create_note",json!({"deck_id":"1","note_type_id":"10","fields":{"Front":"generated"}})),
        ("edit_note",json!({"note_id":"1","revision":"generated","fields":{"Front":"generated"}}))] {
        assert!(inputs::parse(tool,args.as_object().unwrap().clone()).is_ok());
        let mut changed = args; changed["output"] = json!("table");
        assert!(inputs::parse(tool,changed.as_object().unwrap().clone()).is_err());
    }
    for (tool, args) in [("search_notes",json!({"output":"csv"})),("search_notes",json!({"output":"jsonl"})),
        ("search_notes",json!({"output":"other"})),("search_cards",json!({"output":"csv"})),
        ("search_cards",json!({"output":"jsonl"})),("search_notes",json!({"note_id":"1","output":"table"})),
        ("download_notes",json!({"output":"table","format":"csv","fields":[]})),
        ("audit_cards",json!({"output":"table"})),("count_cards",json!({"search":"","output":"table"})),
        ("simulate_workload",json!({"search":"","desired_retention":0.9,"new_per_day":0,"output":"table"})),
        ("create_note",json!({"output":"table"})),("edit_note",json!({"output":"table"})),
        ("get_cards",json!({"card_ids":["1"],"output":"table"}))] {
        assert!(inputs::parse(tool,args.as_object().unwrap().clone()).is_err(),"{tool}: {args}");
    }
    // Selector schemas used by writes must not grow an output property.
    assert!(card_search::selector_schema()["properties"].get("output").is_none());
}

#[test]
fn tables_page_by_escaped_bytes_including_large_column_names() {
    let f = Fixture::new(24);
    let text = "\"".repeat(12_000);
    for id in 1..=24 { f.fields(id, &text, ""); }
    for tool in ["search_notes", "search_cards"] {
        let count = if tool == "search_notes" { 24 } else { 48 };
        let width = if tool == "search_notes" { 32 } else { 16 };
        let mut names = vec!["Front".to_owned()];
        names.extend((1..width).map(|i|format!("{i}{}", "\"".repeat(990))));
        let mut args = json!({"output":"table","fields":names,"limit":1000});
        let mut ids = vec![]; let mut pages = 0;
        loop {
            let page = f.run(tool, args.clone()).unwrap();
            assert_eq!(page["matching_count"], count);
            let rows = page["rows"].as_array().unwrap(); assert!(!rows.is_empty()); assert!(rows.len() < 24);
            assert!(Backend::result_json(&page).unwrap().len() <= MAX_RESULT_BYTES);
            let offset = if tool == "search_notes" {
                assert_eq!(page["columns"][0], "note_id"); assert_eq!(page["columns"][1], "note_type_id");
                2
            } else {
                assert_eq!(page["columns"][20], "template_ordinal");
                21
            };
            assert_eq!(page["columns"].as_array().unwrap().len(), offset+width);
            assert_eq!(page["columns"][offset], "fields.Front");
            for row in rows {
                ids.push(row[0].as_str().unwrap().parse::<i64>().unwrap());
                if tool == "search_cards" { assert_eq!(row[20], 0); }
                assert_eq!(row[offset], text); assert!(row[offset+1].is_null());
            }
            pages += 1;
            if page["next_cursor"].is_null() { break; }
            args["cursor"] = page["next_cursor"].clone(); assert!(pages < 10);
        }
        let expected = if tool == "search_notes" { (1..=24).collect::<Vec<i64>>() }
            else { (1..=24).chain(100_001..=100_024).collect::<Vec<i64>>() };
        assert_eq!(ids, expected); assert!(pages > 1);
    }
}

#[test]
fn outputs_keep_large_decimal_identities_as_strings() {
    let f = Fixture::new(1); let id = "9007199254740993";
    f.c.execute("UPDATE notes SET id=?1", [id.parse::<i64>().unwrap()]).unwrap();
    f.c.execute("UPDATE cards SET nid=?1", [id.parse::<i64>().unwrap()]).unwrap();
    f.c.execute("UPDATE cards SET id=?1 WHERE id=1", [id.parse::<i64>().unwrap()]).unwrap();
    let notes = f.run("search_notes", json!({"output":"table","fields":[]})).unwrap();
    assert_eq!(notes["rows"][0], json!([id,"10"]));
    let cards = f.run("search_cards", json!({"output":"table","fields":[],"search":format!("cid:{id}")})).unwrap();
    assert_eq!(cards["rows"][0][0], id); assert_eq!(cards["rows"][0][1], id);
    let page = f.run("search_notes", json!({"output":"jsonl","fields":[]})).unwrap();
    let row: Value = serde_json::from_str(page["data"].as_str().unwrap().trim_end()).unwrap();
    assert_eq!(row["note_id"], id);
    let page = f.run("search_notes", json!({"output":"csv","fields":[]})).unwrap();
    assert!(page["data"].as_str().unwrap().contains(&format!("\"{id}\",\"10\"\r\n")));
}

#[test]
fn output_continuations_reject_other_authorities_tampering_and_expired_observations() {
    let f = Fixture::new(3);
    for (tool, output) in [("search_notes","table"),("search_notes","csv"),("search_notes","jsonl"),("search_cards","table")] {
        let mut args = json!({"output":output,"fields":["Front"],"limit":1});
        args["cursor"] = f.run(tool, args.clone()).unwrap()["next_cursor"].clone();
        for (account, publication) in [("other", "generated"), ("generated", "other")] {
            let access = Access { ctx: Context { account: account.into(), publication: publication.into() },
                deny: Cell::new(false), checks: Cell::new(0) };
            assert!(f.backend.read_tool(&f.path, &access, tool, args.clone()).is_err());
        }
        let mut tampered = args.clone(); let token = tampered["cursor"].as_str().unwrap();
        tampered["cursor"] = json!(format!("{}{}", if token.starts_with('A') { "B" } else { "A" }, &token[1..]));
        assert!(f.run(tool, tampered).is_err());
        if tool == "search_notes" {
            args.as_object_mut().unwrap().remove("cursor");
            let observation = super::super::observe(&f.backend, &f.c, f.access.context(), tool, &args).unwrap();
            args["cursor"] = json!(f.backend.page_token(f.access.context(), tool, &observation.shape, 0,
                (observation.now-601)*65536+1).unwrap());
            assert_eq!(f.run(tool, args).unwrap_err().code, "conflict");
        }
    }
}

#[test]
fn note_table_fields_namespace_reserved_names_without_changing_csv_headers() {
    let f = Fixture::new(1);
    for (ord, name) in [(0, "note_id"), (1, "note_type_id"), (2, "fields.note_id")] {
        f.c.execute("UPDATE fields SET name=?1 WHERE ntid=10 AND ord=?2", params![name, ord]).unwrap();
    }
    let args = json!({"output":"table","fields":["note_id","note_type_id","fields.note_id"]});
    let page = f.run("search_notes", args.clone()).unwrap();
    assert_eq!(page["columns"], json!(["note_id","note_type_id","fields.note_id","fields.note_type_id","fields.fields.note_id"]));
    assert_eq!(page["rows"], json!([["1","10","Front 1","0","field identity"]]));
    let csv = String::from_utf8(f.file(&args, "csv")).unwrap();
    assert!(csv.starts_with("\"note_id\",\"note_type_id\",\"note_id\",\"note_type_id\",\"fields.note_id\"\r\n"));
}

#[test]
fn card_table_without_projected_fields_covers_exactly_all_compact_metadata() {
    let f = Fixture::new(1);
    let page = f.run("search_cards", json!({"output":"table"})).unwrap();
    let objects = f.run("search_cards", json!({"search":""})).unwrap();
    let columns = page["columns"].as_array().unwrap();
    assert_eq!(columns.len(), 21);
    assert_eq!(page["rows"].as_array().unwrap().len(), 2);
    for (row, card) in page["rows"].as_array().unwrap().iter().zip(objects["cards"].as_array().unwrap()) {
        let metadata = card.as_object().unwrap().keys().filter(|key| key.as_str() != "fields").map(String::as_str).collect::<std::collections::BTreeSet<_>>();
        assert_eq!(columns.iter().map(|column| column.as_str().unwrap()).collect::<std::collections::BTreeSet<_>>(), metadata);
        assert_eq!(row.as_array().unwrap().len(), columns.len());
        for (column, value) in columns.iter().zip(row.as_array().unwrap()) { assert_eq!(value, &card[column.as_str().unwrap()]); }
        assert_eq!(card["fields"], json!({}));
    }
}

#[test]
fn template_ordinals_agree_with_simple_reads_and_precede_literal_projected_fields() {
    let f = Fixture::new(1);
    f.c.execute_batch("INSERT INTO templates SELECT ntid,1,'Flag',mtime_secs,usn,config FROM templates WHERE ord=0;
        UPDATE cards SET ord=1 WHERE id=100001;
        UPDATE fields SET name='template_ordinal' WHERE ord=2;").unwrap();
    let simple = f.run("search_cards", json!({"template_ordinal":1})).unwrap();
    let compact = f.run("search_cards", json!({"search":"card:Flag"})).unwrap();
    assert_eq!(simple["cards"][0]["card_id"], "100001");
    assert_eq!(compact["matching_count"], 1);
    assert_eq!(compact["cards"][0]["template_ordinal"], simple["cards"][0]["template_ordinal"]);
    assert_eq!(compact["cards"][0]["template_ordinal"], 1);
    let args = json!({"output":"table","fields":["template_ordinal","Front"]});
    let table = f.run("search_cards", args).unwrap();
    assert_eq!(&table["columns"].as_array().unwrap()[19..],
        &[json!("retrievability"),json!("template_ordinal"),json!("fields.template_ordinal"),json!("fields.Front")]);
    assert_eq!(table["rows"][0][20], 0); assert_eq!(table["rows"][1][20], 1);
    for row in table["rows"].as_array().unwrap() { assert_eq!(row[21], "field identity"); assert_eq!(row[22], "<b>Front 1</b>"); }
}

#[test]
fn one_production_request_audits_7800_realistic_sibling_cards_with_lesson_html() {
    let f = Fixture::new(3900);
    let mut config = NotetypeConfig::default(); config.css = ".wrapper.variant .hint {display:none}".into();
    f.c.execute("UPDATE notetypes SET config=?1", [ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
    for (ord, name, class) in [(0, "Generated", "wrapper variant"), (1, "Sibling", "wrapper")] {
        let mut t = TemplateConfig::default();
        t.q_format = format!("<div class='{class}'><section class=prompt>{{{{Front}}}}</section><details><summary>Lesson</summary>{{{{card_id}}}}</details></div>");
        t.a_format = "<div class=answer>{{Back}}</div><details><summary>Lesson</summary>{{card_id}}</details>".into();
        if ord == 0 {
            f.c.execute("UPDATE templates SET config=?1 WHERE ntid=10 AND ord=0", [ProtoBlob::new(t).to_bytes().into_owned()]).unwrap();
        } else {
            f.c.execute("INSERT INTO templates VALUES(10,?1,?2,0,0,?3)", params![ord, name, ProtoBlob::new(t).to_bytes().into_owned()]).unwrap();
        }
    }
    let front = "<p>Choose the planet: Mars / <span class=hint>Venus</span>.</p>";
    let lesson = format!("<table>{}</table><details><summary>Extra</summary>Repeated lesson example.</details>",
        "<tr><td>Generated lesson</td><td>Compare the example and review the explanation.</td></tr>".repeat(18));
    let stored = format!("{front}\u{1f}Venus\u{1f}{lesson}");
    assert!((1500..=2000).contains(&stored.len()), "{}", stored.len());
    f.c.execute("UPDATE notes SET flds=?1", [&stored]).unwrap();
    f.c.execute("UPDATE cards SET ord=1 WHERE id>100000", []).unwrap();
    // Real read_tool admission, production byte/work limits and the 60s budget.
    let result = f.run("audit_cards", json!({"answer_fields":{"Generated":"Back","Sibling":"Back"},
        "whole_word":true,"front_selector":".prompt","group_by":"template","limit":5000})).unwrap();
    assert_eq!(result["examined_count"], 7800); assert_eq!(result["reliable_count"], 7800);
    assert_eq!(result["unreliable_count"], 0); assert_eq!(result["skipped_count"], 0);
    assert_eq!(result["matched_count"], 3900); assert_eq!(result["returned_count"], 3900);
    assert!(result["next_cursor"].is_null());
    assert_eq!(result["matching_card_ids"], json!((100001..=103900).map(|id| id.to_string()).collect::<Vec<_>>()));
    let groups = result["groups"].as_array().unwrap(); assert_eq!(groups.len(), 2);
    assert!(groups.iter().any(|g| g["template_name"] == "Generated" && g["examined_count"] == 3900 && g["matched_count"] == 0));
    assert!(groups.iter().any(|g| g["template_name"] == "Sibling" && g["examined_count"] == 3900 && g["matched_count"] == 3900));
    assert!(Backend::result_json(&result).unwrap().len() <= MAX_RESULT_BYTES);
}

mod scan_limits;
