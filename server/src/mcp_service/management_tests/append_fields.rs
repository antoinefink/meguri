// SPDX-License-Identifier: MIT
//! Generated append-only schema changes through disposable OAuth collections.
use super::*;
use rusqlite::{Connection, params, types::Value as SqlValue};

const FIELD_NAMES: [&str; 9] = [
    "Country", "Capital", "Flag", "Continent", "Code", "Details", "Source", "Hint", "Extra",
];

fn formats(ordinal: usize, localized: bool) -> (String, String) {
    let country = if localized {
        r#"<div>{{Country}}</div>{{#Country (FR)}}<div style="font-size:small;color:grey">{{Country (FR)}}</div>{{/Country (FR)}}"#
    } else {
        "<div>{{Country}}</div>"
    };
    let capital = if localized {
        r#"<div>{{Capital}}</div>{{#Capital (FR)}}<div style="font-size:small;color:grey">{{Capital (FR)}}</div>{{/Capital (FR)}}"#
    } else {
        "<div>{{Capital}}</div>"
    };
    let (front, answer) = match ordinal {
        0 => (format!("{country}<div>Capital?</div>"), capital.to_owned()),
        1 => (format!("{capital}<div>Country?</div>"), country.to_owned()),
        2 => ("<div>{{Flag}}</div><div>Country and capital?</div>".into(), format!("{country}{capital}")),
        3 => (format!("{country}<div>Continent?</div>"), "<div>{{Continent}}</div>".into()),
        4 => ("<div>{{Code}}</div><div>Country?</div>".into(), country.to_owned()),
        _ => unreachable!("the generated fixture has five templates"),
    };
    let required = FIELD_NAMES[ordinal];
    (format!("{{{{#{required}}}}}{front}{{{{/{required}}}}}"), format!("{{{{FrontSide}}}}<hr>{answer}<div>{{{{Details}}}}</div>"))
}

async fn generated_fixture() -> Fixture {
    let f = Fixture::new(true).await;
    let c = crate::collection::schema::open(&f.path, true).unwrap();
    c.execute_batch("BEGIN IMMEDIATE;
        DELETE FROM revlog; DELETE FROM cards; DELETE FROM notes;
        DELETE FROM fields; DELETE FROM templates;
        UPDATE col SET scm=10,mod=20;").unwrap();
    for (ordinal, name) in FIELD_NAMES.iter().enumerate() {
        let mut config = FieldConfig::default();
        config.id = Some(4000 + ordinal as i64);
        config.font_name = "Helvetica".into();
        config.font_size = 19 + ordinal as u32;
        config.description = format!("Generated original field {ordinal}");
        c.execute("INSERT INTO fields VALUES(10,?1,?2,?3)",
            params![ordinal as i64,name,ProtoBlob::new(config).to_bytes().as_ref()]).unwrap();
    }
    for ordinal in 0..5 {
        let mut config = TemplateConfig::default();
        config.id = Some(5000 + ordinal as i64);
        (config.q_format, config.a_format) = formats(ordinal, false);
        config.q_format_browser = "{{Country}}".into();
        config.a_format_browser = "{{Capital}}".into();
        config.browser_font_name = "Helvetica".into();
        config.browser_font_size = 17;
        c.execute("INSERT INTO templates VALUES(10,?1,?2,42,7,?3)",
            params![ordinal as i64,format!("Generated geography {ordinal}"),ProtoBlob::new(config).to_bytes().as_ref()]).unwrap();
    }
    for note in 1..=323_i64 {
        // 100 five-card, 81 three-card and 142 two-card notes total 1027 cards.
        // Empty optional fields must keep their fronts empty after localization.
        let template_count = if note <= 100 { 5 } else if note <= 181 { 3 } else { 2 };
        let mut values = vec![format!("Generated country {note}"), format!("Generated capital {note}")];
        values.extend((2..9).map(|ordinal| {
            if ordinal >= 7 || (ordinal < 5 && ordinal >= template_count) { String::new() }
            else { format!("Generated value {note}/{ordinal}") }
        }));
        c.execute("INSERT INTO notes VALUES(?1,?2,10,31,7,' generated::geography ',?3,?4,0,3,'generated-note-data')",
            params![note,format!("generated-geography-{note}"),values.join("\u{1f}"),values[0]]).unwrap();
        for ordinal in 0..template_count {
            let id = (note - 1) * 5 + ordinal + 1;
            let scheduled = id % 3 == 0;
            c.execute("INSERT INTO cards(id,nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data)
                VALUES(?1,?2,1,?3,32,7,?4,?4,?5,?6,2500,?7,1,0,0,0,4,'{\"cd\":\"generated-card-data\"}')",
                params![id,note,ordinal,if scheduled {2} else {0},100+id,
                    if scheduled {21} else {0},if scheduled {8} else {0}]).unwrap();
            if scheduled {
                c.execute("INSERT INTO revlog VALUES(?1,?2,7,3,21,14,2500,1200,1)", params![900000+id,id]).unwrap();
            }
        }
    }
    c.execute("UPDATE config SET val=?1 WHERE key='nextPos'", [b"2000".as_slice()]).unwrap();
    c.execute_batch("COMMIT").unwrap();
    assert_eq!(rows(&c, "SELECT count(*) FROM cards"), vec![vec![SqlValue::Integer(1027)]]);
    assert_eq!(rows(&c, "SELECT count(*) FROM notes"), vec![vec![SqlValue::Integer(323)]]);
    assert_eq!(rows(&c, "SELECT total,count(*) FROM (SELECT count(*) AS total FROM cards GROUP BY nid) GROUP BY total ORDER BY total"),
        vec![vec![SqlValue::Integer(2), SqlValue::Integer(142)],
            vec![SqlValue::Integer(3), SqlValue::Integer(81)],
            vec![SqlValue::Integer(5), SqlValue::Integer(100)]]);
    assert!(!rows(&c, "SELECT * FROM revlog").is_empty());
    drop(c);
    f
}

fn rows(c: &Connection, sql: &str) -> Vec<Vec<SqlValue>> {
    let mut query = c.prepare(sql).unwrap();
    let columns = query.column_count();
    let result = query.query_map([], |row| (0..columns).map(|i| row.get(i)).collect())
        .unwrap().collect::<rusqlite::Result<_>>().unwrap();
    result
}

async fn current_path(f: &Fixture) -> PathBuf {
    let authority = f.service.mcp_authority(&f.token, false).await.unwrap();
    f.service.metadata.owner().collection_path(authority.account_id()).unwrap()
}

async fn current_connection(f: &Fixture) -> Connection {
    let path = current_path(f).await;
    assert!(path.is_file(), "inspect the existing current collection, never create a database at an obsolete path");
    crate::collection::schema::open(&path, false).unwrap()
}

async fn current_state(f: &Fixture) -> String {
    let c = current_connection(f).await;
    mcp::tokens::shape(&mg::images::capture(&c).unwrap()).unwrap()
}

async fn assert_localized_previews(f: &Fixture, note: i64, country: &str, capital: &str) {
    let ids = (1..=5).map(|offset| ((note - 1) * 5 + offset).to_string()).collect::<Vec<_>>();
    let result = f.read("get_cards", json!({"card_ids":ids})).await;
    assert_eq!(result["cards"].as_array().unwrap().len(), 5);
    assert_eq!(result["missing_card_ids"], json!([]));
    assert_ne!(result["card_previews_incomplete"], true);
    let previews = result["card_previews"].as_array().unwrap();
    assert_eq!(previews.len(), 5);
    let localized = |english: String, french: &str| {
        let mut html = format!("<div>{english}</div>");
        if !french.is_empty() {
            html.push_str(&format!(r#"<div style="font-size:small;color:grey">{french}</div>"#));
        }
        html
    };
    let country = localized(format!("Generated country {note}"), country);
    let capital = localized(format!("Generated capital {note}"), capital);
    let fronts = [format!("{country}<div>Capital?</div>"), format!("{capital}<div>Country?</div>"),
        format!("<div>Generated value {note}/2</div><div>Country and capital?</div>"),
        format!("{country}<div>Continent?</div>"), format!("<div>Generated value {note}/4</div><div>Country?</div>")];
    let answers = [capital.clone(), country.clone(), format!("{country}{capital}"),
        format!("<div>Generated value {note}/3</div>"), country];
    for (ordinal, preview) in previews.iter().enumerate() {
        assert_eq!(preview["card_id"], ids[ordinal]);
        assert_eq!(preview["template_ordinal"], ordinal);
        assert_eq!(preview["front"], fronts[ordinal]);
        assert_eq!(preview["back"], format!("{}<hr>{}<div>Generated value {note}/5</div>", fronts[ordinal], answers[ordinal]));
    }
}

async fn apply_and_replay(f: &Fixture, preview: &Value, request: &str) -> Value {
    let args = json!({"plan_id":preview["plan_id"],"request_id":request});
    let receipt = f.call("apply_changes", args.clone()).await.ok().expect("generated append/edit apply");
    assert_eq!(receipt["status"], "committed");
    assert_eq!(receipt["committed"], true);
    let mut expected_effects = preview["effects"].clone();
    let mut committed_effects = receipt["effects"].clone();
    // A structural publication can rebind the note type's entity revision.
    // Keep every data check while checking revisions within their own generation.
    if expected_effects["readback"].is_object() {
        for effects in [&mut expected_effects, &mut committed_effects] {
            let revision = effects["readback"].as_object_mut().unwrap().remove("revision").unwrap();
            assert!(revision.is_string());
        }
    }
    assert_eq!(committed_effects, expected_effects);
    assert_eq!(receipt["expected_revision"], f.revision().await);
    let state = current_state(f).await;
    assert_eq!(f.call("apply_changes", args).await.ok().unwrap(), receipt);
    assert_eq!(f.call("get_operation", json!({"operation_id":receipt["operation_id"]})).await.ok().unwrap(), receipt);
    assert_eq!(current_state(f).await, state, "replay preserves every row and stamp");
    receipt
}

#[tokio::test]
async fn append_localization_fields_and_templates_preserves_1027_cards_and_allows_existing_note_edits() {
    for wrapped in [false, true] {
        let f = generated_fixture().await;
        let generation = current_path(&f).await.parent().unwrap().to_path_buf();
        let c = current_connection(&f).await;
        let cards = rows(&c, "SELECT * FROM cards ORDER BY id");
        let history = rows(&c, "SELECT * FROM revlog ORDER BY id");
        let fields = rows(&c, "SELECT * FROM fields ORDER BY ntid,ord");
        let identities = rows(&c, "SELECT id,guid,mid,tags,sfld,csum,flags,data FROM notes ORDER BY id");
        let note_identity = rows(&c, "SELECT id,guid,mid,tags,flags,data FROM notes ORDER BY id");
        let old_values: Vec<(i64, String)> = c.prepare("SELECT id,flds FROM notes ORDER BY id").unwrap()
            .query_map([], |r| Ok((r.get(0)?,r.get(1)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        let (scm, modified): (i64, i64) = c.query_row("SELECT scm,mod FROM col", [], |r| Ok((r.get(0)?,r.get(1)?))).unwrap();
        let template_info = f.read("get_note_type", json!({"note_type_id":"10"})).await;
        drop(c);
        let before = current_state(&f).await;
        let revision = f.revision().await;
        let templates = (0..5).map(|ordinal| {
            let (front, back) = formats(ordinal, true);
            json!({"ordinal":ordinal,"front":front,"back":back})
        }).collect::<Vec<_>>();
        let arguments = json!({"note_type_id":"10","append_fields":[
            {"name":"Country (FR)"},
            {"name":"Capital (FR)","sticky":true,"rtl":true,"font_name":"Helvetica","font_size":23,
                "description":"Generated French capital","plain_text":true,"collapsed":true,"exclude_from_search":true}
        ],"templates":templates,"full_sync_ok":true});
        // Approval may be rejected by parsing or by domain validation, but
        // neither entry point may prepare an applicable plan without it.
        for approval in [None, Some(false)] {
            let mut denied = arguments.clone();
            denied.as_object_mut().unwrap().remove("full_sync_ok");
            if let Some(value) = approval { denied["full_sync_ok"] = json!(value); }
            let (name, args) = if wrapped {
                ("preview_changes", json!({"action":"update_note_type","arguments":denied}))
            } else { ("update_note_type", denied) };
            if let Ok(call) = transport::inputs::parse(name, args.as_object().unwrap().clone()) {
                let authority = f.service.mcp_authority(&f.token, false).await.unwrap();
                assert!(McpService::new(f.service.clone()).dispatch(authority, call).await.is_err());
            }
            assert_eq!(current_state(&f).await, before);
            assert_eq!(f.revision().await, revision);
        }
        let (name, mut args) = if wrapped {
            ("preview_changes", json!({"action":"update_note_type","arguments":arguments}))
        } else { ("update_note_type", arguments) };
        args["expected_revision"] = json!(revision);
        let old_note = f.read("search_notes", json!({"note_id":"323"})).await;
        let stale = f.call("edit_notes", json!({"notes":[{"note_id":"323","revision":old_note["notes"][0]["revision"],
            "fields":{"Hint":"Generated pending hint"}}]})).await.ok().unwrap();
        assert_eq!(stale["status"], "preview");
        assert_eq!(stale["apply_allowed"], true);
        let preview = f.call(name, args).await.ok().expect("approved append plus ordinal template patches");
        assert_ne!(stale["plan_id"], preview["plan_id"]);
        assert_eq!(preview["status"], "preview");
        assert_eq!(preview["expected_revision"], revision);
        assert_eq!(preview["apply_allowed"], true);
        assert_eq!(preview["full_sync_required"], true);
        assert_eq!(preview["backup_required"], true);
        assert_eq!(preview["safety_capture_required"], true);
        assert_eq!(preview["backup_retained"], true);
        assert_eq!(preview["recovery_source"], "safety_point");
        assert_eq!(preview["undo_supported"], false);
        assert_eq!(preview["requires_full_sync"], true);
        assert_eq!(preview["warning"], "This is a one-way full-sync change with no undo. Sync all devices before applying. After apply, download the server collection on every device. Unsynced device edits risk loss.");
        assert_eq!(preview["effects"]["changed"], 1);
        assert_eq!(preview["effects"]["unchanged"], 0);
        assert_eq!(preview["effects"]["counts"], json!({"note_types_changed":1,"fields_appended":2,
            "notes_examined":323,"notes_changed":323,"cards_created":0,"cards_changed":0,"cards_removed":0}));
        assert_eq!(current_state(&f).await, before);
        let receipt = apply_and_replay(&f, &preview, &format!("generated-append-localization-{wrapped}")).await;
        let current_generation = current_path(&f).await.parent().unwrap().to_path_buf();
        assert_ne!(current_generation, generation, "structural apply publishes a new storage generation");
        let after = current_state(&f).await;
        let current_revision = f.revision().await;
        let result = f.call("apply_changes", json!({"plan_id":stale["plan_id"],
            "request_id":format!("generated-old-preview-{wrapped}")})).await;
        // Unclaimed previews from an earlier publication are hidden by plan lookup.
        assert!(matches!(result, Err(DispatchFailure::Tool(ToolFailure::NotFound))));
        assert_eq!(current_state(&f).await, after);
        assert_eq!(f.revision().await, current_revision);
        assert_eq!(current_path(&f).await.parent().unwrap(), current_generation.as_path());
        assert_eq!(receipt["backup_retained"], true);
        assert_eq!(receipt["warning"], preview["warning"]);
        let readback = &receipt["effects"]["readback"];
        assert_eq!(readback["fields"].as_array().unwrap().len(), 11);
        assert_eq!(readback["templates"].as_array().unwrap().len(), 5);
        let info = f.read("get_note_type", json!({"note_type_id":"10"})).await;
        assert_eq!(info["note_count"], 323);
        assert_eq!(info["card_count"], 1027);
        let mut ids = std::collections::BTreeSet::new();
        for (ordinal, field) in readback["fields"].as_array().unwrap().iter().enumerate() {
            assert_eq!(field["ordinal"], ordinal);
            let id = field["field_id"].as_str().expect("all appended fields have stable IDs");
            assert!(ids.insert(id));
            assert_eq!(info["fields"][ordinal]["ordinal"], ordinal);
            assert_eq!(info["fields"][ordinal]["name"], field["name"]);
            assert_eq!(info["fields"][ordinal]["options"]["id"], id);
            if ordinal < 9 { assert_eq!(id, (4000 + ordinal).to_string()); }
        }
        for (ordinal, name) in [(9, "Country (FR)"), (10, "Capital (FR)")] {
            assert_eq!(readback["fields"][ordinal]["name"], name);
            for key in ["sticky", "rtl", "font_name", "font_size", "description", "plain_text", "collapsed", "exclude_from_search"] {
                assert_eq!(info["fields"][ordinal]["options"][key], readback["fields"][ordinal][key]);
            }
        }
        for (key, value) in [
            ("sticky", json!(true)), ("rtl", json!(true)), ("font_name", json!("Helvetica")), ("font_size", json!(23)),
            ("description", json!("Generated French capital")), ("plain_text", json!(true)),
            ("collapsed", json!(true)), ("exclude_from_search", json!(true)),
        ] { assert_eq!(readback["fields"][10][key], value); }
        for (key, value) in [
            ("sticky", json!(false)), ("rtl", json!(false)), ("font_name", json!("Arial")), ("font_size", json!(20)),
            ("description", json!("")), ("plain_text", json!(false)),
            ("collapsed", json!(false)), ("exclude_from_search", json!(false)),
        ] { assert_eq!(readback["fields"][9][key], value); }
        for ordinal in 0..5 {
            let (front, back) = formats(ordinal, true);
            assert_eq!(readback["templates"][ordinal]["front"], front);
            assert_eq!(readback["templates"][ordinal]["back"], back);
            let mut expected = template_info["templates"][ordinal].clone();
            expected["front"] = json!(front);
            expected["back"] = json!(back);
            assert_eq!(info["templates"][ordinal], expected);
        }
        let c = current_connection(&f).await;
        assert_eq!(rows(&c, "SELECT * FROM cards ORDER BY id"), cards);
        assert_eq!(rows(&c, "SELECT * FROM revlog ORDER BY id"), history);
        assert_eq!(rows(&c, "SELECT * FROM fields WHERE ord<9 ORDER BY ntid,ord"), fields);
        assert_eq!(rows(&c, "SELECT id,guid,mid,tags,sfld,csum,flags,data FROM notes ORDER BY id"), identities);
        let stamps: (i64, i64) = c.query_row("SELECT scm,mod FROM col", [], |r| Ok((r.get(0)?,r.get(1)?))).unwrap();
        assert!(stamps.0 > scm && stamps.1 > modified);
        for (id, value) in &old_values {
            let saved: String = c.query_row("SELECT flds FROM notes WHERE id=?1", [id], |r| r.get(0)).unwrap();
            assert_eq!(saved, format!("{value}\u{1f}\u{1f}"));
            assert_eq!(saved.split('\u{1f}').count(), 11, "trailing empty values retain their ordinals");
        }
        for ordinal in 0..5 {
            let (mtime, usn, raw): (i64, i64, Vec<u8>) = c.query_row(
                "SELECT mtime_secs,usn,config FROM templates WHERE ntid=10 AND ord=?1", [ordinal],
                |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
            assert_eq!((mtime, usn), (42, 7));
            let config = ProtoBlob::<TemplateConfig>::decode(&raw).unwrap();
            assert_eq!(config.id, Some(5000 + ordinal));
            let (front, back) = formats(ordinal as usize, true);
            assert_eq!((config.q_format.as_str(), config.a_format.as_str()), (front.as_str(), back.as_str()));
        }
        let other_notes = rows(&c, "SELECT * FROM notes WHERE id NOT IN (1,2) ORDER BY id");
        drop(c);
        let note = f.read("search_notes", json!({"note_id":"1"})).await;
        assert_eq!(note["notes"][0]["fields"]["Country (FR)"], "");
        assert_eq!(note["notes"][0]["fields"]["Capital (FR)"], "");
        let second_note = f.read("search_notes", json!({"note_id":"2"})).await;
        assert_eq!(second_note["notes"][0]["fields"]["Country (FR)"], "");
        assert_eq!(second_note["notes"][0]["fields"]["Capital (FR)"], "");
        assert_localized_previews(&f, 1, "", "").await;
        assert_localized_previews(&f, 2, "", "").await;
        let before_edit = current_state(&f).await;
        let edit = f.call("edit_notes", json!({"notes":[{"note_id":"1","revision":note["notes"][0]["revision"],
            "fields":{"Country (FR)":"Pays synthétique","Capital (FR)":"Capitale synthétique"}},
            {"note_id":"2","revision":second_note["notes"][0]["revision"],
                "fields":{"Country (FR)":"Autre pays synthétique"}}]})).await.ok().unwrap();
        assert_eq!(edit["status"], "preview");
        assert_eq!(edit["apply_allowed"], true);
        assert_eq!(edit["effects"]["changed"], 2);
        assert_eq!(edit["effects"]["unchanged"], 0);
        assert_eq!(edit["effects"]["counts"], json!({"notes_created":0,"notes_changed":2,"notes_unchanged":0,
            "cards_generated":0,"notes_deleted":0,"cards_deleted":0,"tags_registered":0}));
        assert_eq!(current_state(&f).await, before_edit);
        let edit_receipt = apply_and_replay(&f, &edit, &format!("generated-edit-localization-{wrapped}")).await;
        let edited = f.read("search_notes", json!({"note_id":"1"})).await;
        let mut expected = note["notes"][0]["fields"].clone();
        expected["Country (FR)"] = json!("Pays synthétique");
        expected["Capital (FR)"] = json!("Capitale synthétique");
        assert_eq!(edited["notes"][0]["fields"], expected);
        assert_ne!(edited["notes"][0]["revision"], note["notes"][0]["revision"]);
        let second_edited = f.read("search_notes", json!({"note_id":"2"})).await;
        let mut expected = second_note["notes"][0]["fields"].clone();
        expected["Country (FR)"] = json!("Autre pays synthétique");
        assert_eq!(second_edited["notes"][0]["fields"], expected);
        assert_ne!(second_edited["notes"][0]["revision"], second_note["notes"][0]["revision"]);
        assert_localized_previews(&f, 1, "Pays synthétique", "Capitale synthétique").await;
        assert_localized_previews(&f, 2, "Autre pays synthétique", "").await;
        let info = f.read("get_note_type", json!({"note_type_id":"10"})).await;
        assert_eq!(info["note_count"], 323);
        assert_eq!(info["card_count"], 1027);
        let c = current_connection(&f).await;
        assert_eq!(rows(&c, "SELECT * FROM cards ORDER BY id"), cards);
        assert_eq!(rows(&c, "SELECT * FROM revlog ORDER BY id"), history);
        assert_eq!(rows(&c, "SELECT * FROM notes WHERE id NOT IN (1,2) ORDER BY id"), other_notes);
        assert_eq!(rows(&c, "SELECT id,guid,mid,tags,flags,data FROM notes ORDER BY id"), note_identity);
        let saved: String = c.query_row("SELECT flds FROM notes WHERE id=1", [], |r| r.get(0)).unwrap();
        assert_eq!(saved, format!("{}\u{1f}Pays synthétique\u{1f}Capitale synthétique", old_values[0].1));
        let saved: String = c.query_row("SELECT flds FROM notes WHERE id=2", [], |r| r.get(0)).unwrap();
        assert_eq!(saved, format!("{}\u{1f}Autre pays synthétique\u{1f}", old_values[1].1));
        assert_eq!(rows(&c, "SELECT scm FROM col"), vec![vec![SqlValue::Integer(stamps.0)]]);
        let edited_mod: i64 = c.query_row("SELECT mod FROM col", [], |r| r.get(0)).unwrap();
        assert!(edited_mod > stamps.1);
        drop(c);
        let after = current_state(&f).await;
        let revision = f.revision().await;
        assert_eq!(f.service.temp.used(), 0);
        let Fixture { _dir, service, browser, token, path } = f;
        drop(service);
        let root = DataRoot::acquire(&_dir.path().join("owner"), false).unwrap();
        let service = Service::open(root, crate::Config::new(ORIGIN, "127.0.0.1:0".parse().unwrap()).unwrap()).await.unwrap();
        let f = Fixture { _dir, service, browser, token, path };
        assert_eq!(current_state(&f).await, after);
        for (plan, receipt, request) in [(&preview, &receipt, format!("generated-append-localization-{wrapped}")),
            (&edit, &edit_receipt, format!("generated-edit-localization-{wrapped}"))] {
            assert_eq!(f.call("apply_changes", json!({"plan_id":plan["plan_id"],"request_id":request})).await.ok().unwrap(), *receipt);
            assert_eq!(f.call("get_operation", json!({"operation_id":receipt["operation_id"]})).await.ok().unwrap(), *receipt);
        }
        assert_eq!(current_state(&f).await, after);
        assert_eq!(f.revision().await, revision);
        assert_eq!(current_path(&f).await.parent().unwrap(), current_generation.as_path());
        assert_eq!(f.service.temp.used(), 0);
    }
}
