// SPDX-License-Identifier: MIT
//! Shared generated read fixture: no imported collection or stock note content.
use rusqlite::{Connection,params};
use serde_json::{Value,json};
pub const BIG_ID:&str="9007199254740993";
pub const EXPECTED_TOOLS:&[&str]=&[
    #[cfg(meguri_native_server)] "audit_cards",
    #[cfg(meguri_native_server)] "download_notes",
    #[cfg(meguri_native_server)] "store_media",
    #[cfg(meguri_native_server)] "send_feedback",
    #[cfg(meguri_native_server)] "submit_reviews",
    #[cfg(meguri_native_server)] "count_cards",
    #[cfg(meguri_native_server)] "simulate_workload",
    "search_notes","list_decks_and_note_types","create_note","edit_note","prepare_media_upload","download_collection",
    "get_capabilities","search_cards","get_cards","get_deck_tree","get_deck","get_note_type","list_tags","list_presets",
    "get_deck_options","get_scheduling_preferences","validate_notes","find_duplicates","export_notes",
    "get_review_history","get_card_history","get_collection_stats","get_study_activity","get_due_forecast","get_sync_status","check_collection","validate_note_type",
];
pub fn populate(db:&Connection) {
    use meguri_model::proto::{ProtoBlob,deck::{DeckCommon,DeckKind,DeckKindMessage,NormalDeck,FilteredDeck},
        deck_config::DeckConfigMessage,notetype::{NotetypeConfig,FieldConfig,TemplateConfig}};
    let mut normal=NormalDeck::default();normal.config_id=1;
    let mut child=NormalDeck::default();child.config_id=1;child.description="<b>inert deck text</b>".into();
    for (id,name,kind) in [(1,"Generated",DeckKind::Normal(normal)),
        (2,"Generated\u{1f}Child",DeckKind::Normal(child)),
        (3,"Filtered",DeckKind::Filtered(FilteredDeck::default()))] {
        db.execute("INSERT INTO decks VALUES(?1,?2,0,0,?3,?4)",params![id,name,ProtoBlob::new(DeckCommon::default()).to_bytes().into_owned(),ProtoBlob::new(DeckKindMessage::new(kind)).to_bytes().into_owned()]).unwrap();
    }
    let mut preset=DeckConfigMessage::builtin_defaults();preset.initial_ease=0.0;
    db.execute("INSERT INTO deck_config VALUES(1,'Generated preset',0,0,?1)",[ProtoBlob::new(preset).to_bytes().into_owned()]).unwrap();
    let mut nt=NotetypeConfig::default();nt.css=".card { color: teal; }".into();
    db.execute("INSERT INTO notetypes VALUES(10,'Generated type',0,0,?1)",[ProtoBlob::new(nt).to_bytes().into_owned()]).unwrap();
    for (ord,name) in [(0,"Front"),(1,"Back")] {
        db.execute("INSERT INTO fields VALUES(10,?1,?2,?3)",params![ord,name,ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();
        let mut t=TemplateConfig::default();t.q_format=format!("{{{{{name}}}}}");t.a_format="<script>inert()</script>{{Back}}".into();
        db.execute("INSERT INTO templates VALUES(10,?1,?2,0,0,?3)",params![ord,format!("Generated {ord}"),ProtoBlob::new(t).to_bytes().into_owned()]).unwrap();
    }
    // These are independently generated rows, including a filtered sibling.
    for (id,front) in [(9007199254740993i64,"Σ"),(9007199254740994,"<b>ς</b>")] {
        db.execute("INSERT INTO notes VALUES(?1,'generated',10,1,0,' Canonical::Child ',?2,?3,?4,0,'{}')",params![id,format!("{front}\u{1f}answer"),front,if id==9007199254740993i64 {0i64}else{1}]).unwrap();
    }
    db.execute("INSERT INTO tags VALUES('Canonical::Child',0,0,NULL)",[]).unwrap();
    db.execute("INSERT INTO tags VALUES('Unused',0,0,NULL)",[]).unwrap();
    for (id,ord,did,home,queue,due) in [(9007199254740993i64,0,1,0,2,123),(9007199254740994,1,3,2,-1,125)] {
        db.execute("INSERT INTO cards VALUES(?1,9007199254740993,?2,?3,1,0,2,?4,?5,7,2500,8,2,0,120,?6,5,'{\"s\":2.5,\"d\":4}')",params![id,did,ord,queue,due,home]).unwrap();
    }
    db.execute("INSERT INTO config VALUES('rollover',0,0,?1)",[b"4".as_slice()]).unwrap();
    db.execute("INSERT INTO config VALUES('schedVer',0,0,?1)",[b"2".as_slice()]).unwrap();
    db.execute("INSERT INTO revlog VALUES(1700000000000,9007199254740993,0,3,7,5,2500,1200,1)",[]).unwrap();
}
pub fn calls()->Vec<(&'static str,Value)> {
    let mut calls=vec![("get_capabilities",json!({})),("search_cards",json!({})),("get_cards",json!({"card_ids":[BIG_ID,"77"]})),
        ("get_deck_tree",json!({})),("get_deck",json!({"deck_id":"2"})),("get_note_type",json!({"note_type_id":"10"})),
        ("list_tags",json!({})),("list_presets",json!({})),("get_deck_options",json!({"deck_id":"2"})),
        ("get_scheduling_preferences",json!({})),("validate_notes",json!({"notes":[{"deck_id":"1","note_type_id":"10","fields":{"Front":"sample"}}]})),
        ("find_duplicates",json!({"field":"Front"})),("export_notes",json!({})),
        ("check_collection",json!({})),("validate_note_type",json!({"draft":{
            "name":"Generated validation draft","kind":"normal","fields":["Front","Back"],"sort_field":0,
            "templates":[{"name":"Generated card","front":"{{Front}}","back":"{{Back}}"}]}}))];
    #[cfg(meguri_native_server)]
    calls.extend([
        ("search_notes",json!({"deck_id":"1","fields":["Front"],"limit":5000})),
        ("audit_cards",json!({"deck_id":"1","checks":["empty_front"]})),
        ("search_cards",json!({"search":"deck:Generated","fields":["Front"],"limit":1000})),
        ("count_cards",json!({"search":"is:review","group_by":"state"})),
        ("simulate_workload",json!({"search":"is:review","desired_retention":0.9,"new_per_day":20,"days":30,"backlog_spread_days":10})),
    ]);
    calls
}
/// History owns those schemas. Supply each required typed input from discovery;
/// its own fixture suite checks detailed history semantics.
pub fn required_args(schema:&Value)->Value {
    match schema["type"].as_str() {
        Some("object")=>{
            let mut out=serde_json::Map::new();
            if let Some(keys)=schema["required"].as_array() {for key in keys {let key=key.as_str().unwrap();out.insert(key.into(),required_args(&schema["properties"][key]));}}
            Value::Object(out)
        },
        Some("array")=>json!([required_args(&schema["items"])]),
        Some("integer")=>schema.get("minimum").cloned().unwrap_or(json!(1)),
        Some("number")=>json!(1),Some("boolean")=>json!(false),
        _=>schema.get("enum").and_then(Value::as_array).and_then(|v|v.first()).cloned().unwrap_or_else(||
            if schema["format"]=="date-time" {json!("2026-01-01T00:00:00Z")}else{json!(BIG_ID)}),
    }
}
