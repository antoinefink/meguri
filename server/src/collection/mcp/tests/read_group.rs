// SPDX-License-Identifier: MIT
use super::*;
use serde_json::{Value,json};
fn call(f:&Fixture,name:&str,args:Value)->Result<Value> {f.backend.read_tool(&f.path,&f.access,name,args)}

#[test]
fn compact_inputs_are_strict_booleans_before_authority_admission() {
    let f=Fixture::new();
    for (name,base) in [("get_capabilities",json!({})),("get_note_type",json!({"note_type_id":"10"}))] {
        let (_,_,schema)=Backend::read_descriptors().into_iter().find(|(n,_,_)|*n==name).unwrap();
        assert_eq!(schema["properties"]["compact"]["type"],"boolean");
        assert_eq!(schema["properties"]["compact"]["default"],false);
        assert!(!schema["properties"]["compact"]["description"].as_str().unwrap().is_empty());
        for value in [json!(null),json!(0),json!(1),json!("true"),json!("false"),json!([]),json!({})] {
            let mut args=base.clone();args["compact"]=value;
            assert_eq!(call(&f,name,args).unwrap_err().code,"invalid_input");
        }
        for value in [false,true] {
            let mut args=base.clone();args["compact"]=json!(value);
            Backend::validate_read(name,&args).unwrap();
        }
    }
    assert_eq!(f.access.admissions.get(),0);
    assert!(Backend::parse_read(br#"{"compact":true,"compact":false}"#).is_err());
}

#[test]
fn compact_capabilities_only_remove_schemas_and_preserve_catalog_identity() {
    let f=Fixture::new();
    let full=call(&f,"get_capabilities",json!({})).unwrap();
    assert_eq!(full,call(&f,"get_capabilities",json!({"compact":false})).unwrap());
    let compact=call(&f,"get_capabilities",json!({"compact":true})).unwrap();
    let mut expected=full.clone();
    for tool in expected["tools"].as_array_mut().unwrap() {tool.as_object_mut().unwrap().remove("input_schema");}
    assert_eq!(compact,expected);
    assert!(Backend::result_json(&compact).unwrap().len()<Backend::result_json(&full).unwrap().len()/2);
    f.access.fail.set(true);
    assert_eq!(call(&f,"get_capabilities",json!({"compact":true})).unwrap_err().code,"permission_denied");
}

#[test]
fn compact_note_types_preserve_order_bodies_ids_and_revision_without_options() {
    let f=Fixture::new();
    preview_type(&f,0,".card { color: teal; }");
    let mut field=FieldConfig::default();field.id=Some(9007199254740993);field.description="generated verbose options".into();
    f.db.execute("UPDATE fields SET config=?1 WHERE ntid=10 AND ord=0",[ProtoBlob::new(field).to_bytes().into_owned()]).unwrap();
    let mut template=TemplateConfig::default();template.id=Some(9007199254740994);template.target_deck_id=1;
    template.q_format="<b>{{Front}}</b>".into();template.a_format="{{FrontSide}}<hr>{{Back}}".into();
    template.q_format_browser="browser {{Front}}".into();template.a_format_browser="browser {{Back}}".into();
    f.db.execute("UPDATE templates SET config=?1 WHERE ntid=10 AND ord=0",[ProtoBlob::new(template).to_bytes().into_owned()]).unwrap();
    let full=call(&f,"get_note_type",json!({"note_type_id":"10"})).unwrap();
    assert_eq!(full,call(&f,"get_note_type",json!({"note_type_id":"10","compact":false})).unwrap());
    let compact=call(&f,"get_note_type",json!({"note_type_id":"10","compact":true})).unwrap();
    let mut expected=full.clone();
    for field in expected["fields"].as_array_mut().unwrap() {
        let options=field.as_object_mut().unwrap().remove("options").unwrap();field["id"]=options["id"].clone();
    }
    for template in expected["templates"].as_array_mut().unwrap() {
        let options=template.as_object_mut().unwrap().remove("options").unwrap();
        for key in ["id","target_deck_id","browser_front","browser_back"] {template[key]=options[key].clone();}
    }
    assert_eq!(compact,expected);
    assert_eq!(compact["fields"][0]["id"],"9007199254740993");
    assert_eq!(compact["templates"][0]["id"],"9007199254740994");
    assert_eq!(compact["templates"][0]["target_deck_id"],"1");
    assert!(Backend::result_json(&compact).unwrap().len()<Backend::result_json(&full).unwrap().len());
    let mut changed=FieldConfig::default();changed.id=Some(9007199254740993);changed.description="changed omitted option".into();
    f.db.execute("UPDATE fields SET config=?1 WHERE ntid=10 AND ord=0",[ProtoBlob::new(changed).to_bytes().into_owned()]).unwrap();
    let after=call(&f,"get_note_type",json!({"note_type_id":"10","compact":true})).unwrap();
    assert_ne!(compact["revision"],after["revision"]);
    assert_eq!(compact["fields"],after["fields"]);
    assert_eq!(after["revision"],call(&f,"get_note_type",json!({"note_type_id":"10"})).unwrap()["revision"]);
    f.access.fail.set(true);
    assert_eq!(call(&f,"get_note_type",json!({"note_type_id":"10","compact":true})).unwrap_err().code,"permission_denied");
}

#[test]
fn compact_note_types_apply_the_same_record_ceiling_after_projection() {
    let f=Fixture::new();
    let mut field=FieldConfig::default();field.description="x".repeat(1500);
    let bytes=ProtoBlob::new(field).to_bytes().into_owned();
    f.db.execute("DELETE FROM fields WHERE ntid=10",[]).unwrap();
    for ord in 0..100 {
        f.db.execute("INSERT INTO fields VALUES(10,?1,?2,?3)",params![ord,format!("Generated {ord}"),bytes]).unwrap();
    }
    assert_eq!(call(&f,"get_note_type",json!({"note_type_id":"10"})).unwrap_err().code,"result_too_large");
    let compact=call(&f,"get_note_type",json!({"note_type_id":"10","compact":true})).unwrap();
    assert_eq!(compact["fields"].as_array().unwrap().len(),100);
    assert!(Backend::result_json(&compact).unwrap().len()<MAX_RECORD_BYTES);
    let mut config=NotetypeConfig::default();config.css="x".repeat(MAX_RECORD_BYTES);
    f.db.execute("UPDATE notetypes SET config=?1 WHERE id=10",[ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
    assert_eq!(call(&f,"get_note_type",json!({"note_type_id":"10","compact":true})).unwrap_err().code,"result_too_large");
}

fn preview_template(f:&Fixture,ordinal:i64,front:&str,back:&str) {
    let mut config=TemplateConfig::default();config.q_format=front.into();config.a_format=back.into();
    f.db.execute("UPDATE templates SET config=?1 WHERE ntid=10 AND ord=?2",
        params![ProtoBlob::new(config).to_bytes().into_owned(),ordinal]).unwrap();
}
fn preview_type(f:&Fixture,kind:i32,css:&str) {
    let mut config=NotetypeConfig::default();config.kind=kind;config.css=css.into();
    f.db.execute("UPDATE notetypes SET config=?1 WHERE id=10",[ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
}

#[test]
fn latest_cards_use_descending_stored_ids_and_the_same_previews_and_css() {
    let f=Fixture::new();
    for i in 1..=7 {f.create(&format!("Generated {i}"),vec![],i*1000).unwrap();}
    // Older notes can have newer cards; IDs also exceed JSON's exact range.
    f.db.execute("UPDATE cards SET id=9007199254740993 WHERE nid=1000",[]).unwrap();
    f.db.execute("UPDATE cards SET id=9007199254740994 WHERE nid=2000",[]).unwrap();
    f.db.execute("UPDATE cards SET id=9999 WHERE nid=3000",[]).unwrap();
    f.db.execute("UPDATE notes SET flds=?1 WHERE id=2000",
        ["<img src=\"generated.png\">\u{1f}[sound:generated.mp3]\u{1f}"]).unwrap();
    preview_template(&f,0,"{{Front}}","{{FrontSide}}|{{Back}}");
    preview_type(&f,0,".card { color: teal; }");
    let ids=["9007199254740994","9007199254740993","9999","7000","6000"];
    let stamp=f.stamp();let note=f.exact("2000");
    for count in 1..=5 {
        let selected=&ids[..count];
        let latest=call(&f,"get_cards",json!({"latest_count":count})).unwrap();
        let explicit=call(&f,"get_cards",json!({"card_ids":selected})).unwrap();
        assert_eq!(latest,explicit);
        let returned:Vec<_>=latest["cards"].as_array().unwrap().iter().map(|card|card["card_id"].as_str().unwrap()).collect();
        assert_eq!(returned,selected);assert_eq!(latest["missing_card_ids"],json!([]));
        assert_eq!(latest["card_previews"].as_array().unwrap().len(),count);
        assert_eq!(latest["card_previews"][0]["front"],"<img src=\"generated.png\">");
        assert_eq!(latest["card_previews"][0]["back"],"<img src=\"generated.png\">|[sound:generated.mp3]");
        assert_eq!(latest["card_previews"][0]["css"],".card { color: teal; }");
        for css in ["",".card { font-size: 19px; }"] {
            let styled=call(&f,"get_cards",json!({"latest_count":count,"preview_css":css})).unwrap();
            assert_eq!(styled,call(&f,"get_cards",json!({"card_ids":selected,"preview_css":css})).unwrap());
            assert_eq!(styled["cards"],latest["cards"]);
            for preview in styled["card_previews"].as_array().unwrap() {assert_eq!(preview["css"],css);}
        }
    }
    assert_eq!(f.stamp(),stamp);assert_eq!(f.exact("2000"),note);
}

#[test]
fn latest_cards_allow_empty_and_short_collections_and_ignore_nonpositive_ids() {
    let f=Fixture::new();
    for args in [json!({"latest_count":1}),json!({"latest_count":5,"preview_css":""})] {
        let empty=call(&f,"get_cards",args).unwrap();
        assert_eq!(empty,json!({"cards":[],"missing_card_ids":[],"card_previews":[]}));
    }
    f.create("Generated",vec![],1000).unwrap();
    f.db.execute("INSERT INTO cards SELECT 0,nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM cards WHERE id=1000",[]).unwrap();
    f.db.execute("INSERT INTO cards SELECT -1,nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM cards WHERE id=1000",[]).unwrap();
    assert_eq!(call(&f,"get_cards",json!({"latest_count":5})).unwrap(),
        call(&f,"get_cards",json!({"card_ids":["1000"]})).unwrap());
    f.db.execute("DELETE FROM cards WHERE id>0",[]).unwrap();
    assert_eq!(call(&f,"get_cards",json!({"latest_count":5})).unwrap(),
        json!({"cards":[],"missing_card_ids":[],"card_previews":[]}));
}

#[test]
fn get_cards_selectors_are_exclusive_and_strict_before_authority_admission() {
    let f=Fixture::new();
    for count in 1..=5 {
        Backend::validate_read("get_cards",&json!({"latest_count":count,"preview_css":"é".repeat(8192)})).unwrap();
    }
    for args in [json!({}),json!({"preview_css":""}),json!({"latest_count":1,"card_ids":["1"]}),
        json!({"latest_count":1,"card_ids":null}),json!({"latest_count":0}),json!({"latest_count":-1}),
        json!({"latest_count":6}),json!({"latest_count":1.0}),json!({"latest_count":"1"}),
        json!({"latest_count":null}),json!({"latest_count":true}),json!({"latest_count":[]}),
        json!({"latest_count":{}}),json!({"latest_count":18446744073709551615u64}),
        json!({"latest_count":1,"preview_css":null}),json!({"latest_count":1,"preview_css":"é".repeat(8193)}),
        json!({"latest_count":1,"note_id":"1"}),json!({"card_ids":["1"],"latest_count":null})] {
        assert_eq!(Backend::validate_read("get_cards",&args).unwrap_err().code,"invalid_input");
        assert_eq!(call(&f,"get_cards",args).unwrap_err().code,"invalid_input");
    }
    assert_eq!(f.access.admissions.get(),0);
    assert!(Backend::parse_read(br#"{"latest_count":1,"latest_count":2}"#).is_err());
    let (_,_,schema)=Backend::read_descriptors().into_iter().find(|(name,_,_)|*name=="get_cards").unwrap();
    assert_eq!(schema["type"],"object");assert_eq!(schema["required"],json!([]));
    for key in ["oneOf","anyOf","allOf","not"] {assert!(schema.get(key).is_none());}
}

#[test]
fn note_card_lookup_skips_older_unrelated_cards_and_pages_filtered_siblings() {
    let f=Fixture::deck_search();
    // More than two global candidate pages precede this note's distinct card ID.
    f.db.execute("UPDATE cards SET id=8000 WHERE nid=2000",[]).unwrap();
    assert!(f.db.query_row("SELECT count(*) FROM cards WHERE id<8000 AND nid<>2000",[],|r|r.get::<_,i64>(0)).unwrap()>400);
    let found=call(&f,"search_cards",json!({"note_id":"2000"})).unwrap();
    assert_eq!(found["cards"].as_array().unwrap().len(),1);assert_eq!(found["cards"][0]["card_id"],"8000");
    assert_eq!(found["cards"][0]["note_id"],"2000");assert!(found["next_cursor"].is_null());
    assert!(found.get("scan_incomplete").is_none());
    let preview=call(&f,"get_cards",json!({"card_ids":[found["cards"][0]["card_id"]]})).unwrap();
    assert_eq!(preview["cards"],found["cards"]);assert_eq!(preview["card_previews"][0]["card_id"],"8000");
    f.db.execute_batch("WITH RECURSIVE n(id) AS (VALUES(8001) UNION ALL SELECT id+1 FROM n WHERE id<8004)
        INSERT INTO cards SELECT n.id,c.nid,c.did,c.ord,c.mod,c.usn,c.type,c.queue,c.due,c.ivl,c.factor,c.reps,c.lapses,c.left,c.odue,c.odid,c.flags,c.data FROM n CROSS JOIN cards c WHERE c.id=8000").unwrap();
    f.db.execute("UPDATE cards SET flags=5,type=2,queue=2,due=125,ivl=7,lapses=2 WHERE nid=2000",[]).unwrap();
    f.db.execute("UPDATE cards SET flags=0 WHERE id=8001",[]).unwrap();
    f.db.execute("UPDATE cards SET due=126 WHERE id=8003",[]).unwrap();
    let args=json!({"note_id":"2000","home_deck_id":"2","current_deck_id":"3","note_type_id":"10",
        "template_ordinal":0,"query":"[a.b]","tag":"chosen","state":"review","flag":5,
        "due_min":125,"due_max":125,"interval_min":7,"interval_max":7,"lapses_min":2,"lapses_max":2,"limit":2});
    let first=call(&f,"search_cards",args.clone()).unwrap();
    let ids:Vec<_>=first["cards"].as_array().unwrap().iter().map(|card|card["card_id"].clone()).collect();
    assert_eq!(ids,vec![json!("8000"),json!("8002")]);assert!(first.get("scan_incomplete").is_none());
    let mut next=args.clone();next["cursor"]=first["next_cursor"].clone();assert!(next["cursor"].is_string());
    let second=call(&f,"search_cards",next.clone()).unwrap();
    assert_eq!(second["cards"].as_array().unwrap().len(),1);assert_eq!(second["cards"][0]["card_id"],"8004");
    assert!(second["next_cursor"].is_null());assert!(second.get("scan_incomplete").is_none());
    for (key,value) in [("note_id",json!("2001")),("flag",json!(4)),("limit",json!(1))] {
        let mut changed=next.clone();changed[key]=value;
        assert_eq!(call(&f,"search_cards",changed).unwrap_err().code,"invalid_input");
    }
    for (key,value) in [("query",json!("absent")),("tag",json!("ChosenExtra")),("note_type_id",json!("99")),("note_id",json!("99999"))] {
        let mut absent=args.clone();absent[key]=value;
        let empty=call(&f,"search_cards",absent).unwrap();
        assert_eq!(empty["cards"],json!([]));assert!(empty["next_cursor"].is_null());assert!(empty.get("scan_incomplete").is_none());
    }
}

#[test]
fn note_card_lookup_filters_before_limit_and_finds_sparse_match() {
    let f=Fixture::new();f.create("Generated",vec![],1000).unwrap();
    f.db.execute_batch("WITH RECURSIVE n(id) AS (VALUES(1001) UNION ALL SELECT id+1 FROM n WHERE id<1201)
        INSERT INTO cards SELECT n.id,c.nid,c.did,c.ord,c.mod,c.usn,c.type,c.queue,c.due,c.ivl,c.factor,c.reps,c.lapses,c.left,c.odue,c.odid,CASE WHEN n.id=1201 THEN 7 ELSE 0 END,c.data FROM n CROSS JOIN cards c WHERE c.id=1000").unwrap();
    let first=call(&f,"search_cards",json!({"note_id":"1000","flag":7,"limit":1})).unwrap();
    assert_eq!(first["cards"].as_array().unwrap().len(),1);assert_eq!(first["cards"][0]["card_id"],"1201");
    assert!(first["next_cursor"].is_null());assert!(first.get("scan_incomplete").is_none());
}

#[test]
fn stored_previews_are_top_level_ordered_and_css_override_never_writes() {
    let f=Fixture::new();let created=f.create("<b>Question</b>",vec!["Topic".into()],1000).unwrap();
    f.edit(&created.note_id,&created.revision,&[("Reverse","yes")]).unwrap();
    preview_template(&f,0,"<main>{{#Front}}{{Front}}{{/Front}}{{^Reverse}}hidden{{/Reverse}}</main>",
        "{{FrontSide}}<hr>{{Back}}");
    preview_template(&f,1,"{{text:Back}}","{{FrontSide}}|{{Card}}|{{Type}}|{{Tags}}|{{CardID}}|{{CardFlag}}|{{Deck}}|{{Subdeck}}|{{#c2}}second{{/c2}}{{#c1}}first{{/c1}}");
    preview_type(&f,0,".card { color: teal; }");
    f.db.execute("UPDATE decks SET name=?1 WHERE id=1",["Root\u{1f}Child"]).unwrap();
    f.db.execute("INSERT INTO decks SELECT 2,'Temporary',mtime_secs,usn,common,kind FROM decks WHERE id=1",[]).unwrap();
    f.db.execute("UPDATE cards SET did=2,odid=1,flags=13 WHERE ord=1",[]).unwrap();
    let reverse:String=f.db.query_row("SELECT CAST(id AS TEXT) FROM cards WHERE ord=1",[],|r|r.get(0)).unwrap();
    let args=json!({"card_ids":[reverse,"77","1000"]});
    let before=call(&f,"get_cards",args.clone()).unwrap();let note=f.exact(&created.note_id);let stamp=f.stamp();
    let mut styled=args;styled["preview_css"]=json!(".card { font-size: 19px; }");
    let result=call(&f,"get_cards",styled).unwrap();
    assert_eq!(result["cards"],before["cards"]);assert_eq!(result["missing_card_ids"],json!(["77"]));
    assert!(result["cards"][0].get("card_previews").is_none());
    let previews=result["card_previews"].as_array().unwrap();assert_eq!(previews.len(),2);
    assert_eq!(previews[0]["card_id"],reverse);assert_eq!(previews[0]["template_ordinal"],1);
    assert_eq!(previews[0]["template_name"],"Generated 1");
    assert_eq!(previews[0]["back"],format!("generated answer|Generated 1|Generated type|Topic|{reverse}|flag13|Root::Child|Child|second"));
    assert_eq!(previews[1]["front"],"<main><b>Question</b></main>");
    assert_eq!(previews[1]["back"],"<main><b>Question</b></main><hr>generated answer");
    for preview in previews {assert_eq!(preview["css"],".card { font-size: 19px; }");assert!(preview.get("note_index").is_none());}
    assert_eq!(before["card_previews"][0]["css"],".card { color: teal; }");
    assert_eq!(f.exact(&created.note_id),note);assert_eq!(f.stamp(),stamp);
    assert_eq!(call(&f,"get_cards",json!({"card_ids":["1000"]})).unwrap()["card_previews"][0]["css"],".card { color: teal; }");
    let search=call(&f,"search_cards",json!({})).unwrap();assert!(search.get("card_previews").is_none());
}

#[test]
fn draft_previews_use_normalized_proposals_and_generated_ordinals_without_allocating() {
    let f=Fixture::new();preview_template(&f,0,"<div>{{Front}}</div>","{{FrontSide}}|{{Back}}|{{CardID}}|{{Deck}}|{{CardFlag}}");
    preview_type(&f,0,".card { text-align: left; }");
    let stamp=f.stamp();let counter=write::config(&f.db,"nextPos").unwrap();
    let result=call(&f,"validate_notes",json!({"notes":[
        {"note_type_id":"10","deck_id":"1","fields":{"Front":"cafe\u{301}\r\n","Back":"<i>Answer</i>","Reverse":"yes"},"tags":["A::B"]},
        {"note_type_id":"10","deck_id":"1","fields":{"Front":"Next"}}
    ]})).unwrap();
    assert_eq!(result["writes"],false);assert_eq!(result["notes"][0]["generated_template_ordinals"],json!([0,1]));
    assert!(result["notes"][0].get("card_previews").is_none());
    let p=result["card_previews"].as_array().unwrap();assert_eq!(p.len(),3);
    assert_eq!(p[0]["front"],"<div>café\n</div>");
    assert_eq!(p[0]["back"],"<div>café\n</div>|<i>Answer</i>|0|(Deck)|flag0");
    assert_eq!(p[0]["css"],".card { text-align: left; }");
    assert_eq!((p[0]["note_index"].clone(),p[1]["note_index"].clone(),p[2]["note_index"].clone()),(json!(0),json!(0),json!(1)));
    for preview in p {assert!(preview.get("card_id").is_none());}
    assert_eq!(f.db.query_row("SELECT count(*) FROM notes",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(f.db.query_row("SELECT count(*) FROM cards",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(f.stamp(),stamp);assert_eq!(write::config(&f.db,"nextPos").unwrap(),counter);
}

#[test]
fn cloze_previews_select_each_ordinal_and_render_nested_hints_and_frontside() {
    let f=Fixture::new();preview_type(&f,1,".cloze { font-weight: bold; }");
    preview_template(&f,0,"{{cloze:Front}}","{{FrontSide}}<hr>{{cloze:Front}}");
    let result=call(&f,"validate_notes",json!({"notes":[{"note_type_id":"10","deck_id":"1", "fields":{
        "Front":"{{c1::Alpha::first}} / {{c2::Beta {{c3::Gamma}}}}"}}]})).unwrap();
    assert_eq!(result["notes"][0]["generated_template_ordinals"],json!([0,1,2]));
    let p=result["card_previews"].as_array().unwrap();assert_eq!(p.len(),3);
    assert_eq!(p[0]["front"],"<span class=\"cloze\">[first]</span> / <span class=\"cloze-inactive\">Beta <span class=\"cloze-inactive\">Gamma</span></span>");
    assert!(p[1]["front"].as_str().unwrap().ends_with(" / <span class=\"cloze\">[...]</span>"));
    assert!(p[2]["front"].as_str().unwrap().contains("Beta <span class=\"cloze\">[...]</span>"));
    for preview in p {
        let front=preview["front"].as_str().unwrap();let back=preview["back"].as_str().unwrap();
        assert!(back.starts_with(&format!("{front}<hr>")));assert!(back.contains("Alpha"));assert!(back.contains("Gamma"));
        assert_eq!(preview["template_name"],"Generated 0");
    }
    let saved=f.create("{{c1,2::Together}}",vec![],2000).unwrap();
    let ids=f.db.prepare("SELECT CAST(id AS TEXT) FROM cards WHERE nid=?1 ORDER BY ord").unwrap()
        .query_map([saved.note_id],|r|r.get::<_,String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    let stored=call(&f,"get_cards",json!({"card_ids":ids})).unwrap();
    assert_eq!(stored["card_previews"].as_array().unwrap().len(),2);
    assert_eq!(stored["card_previews"][1]["front"],"<span class=\"cloze\">[...]</span>");
}

#[test]
fn preview_filters_are_static_and_untrusted_markup_is_only_returned_as_data() {
    let f=Fixture::new();f.create("<b>A&amp;B</b>",vec![],1000).unwrap();
    f.db.execute("UPDATE notes SET flds=?1",["<b>A&amp;B</b>\u{1f} 日本[にほん]\u{1f}{{Back}}"]).unwrap();
    preview_template(&f,0,"{{text:Front}}|{{furigana:Back}}|{{kana:Back}}|{{kanji:Back}}|{{hint:Front}}|{{type:Front}}",
        "{{unknown:Front}}|{{tts en_US:Front}}|{{Reverse}}|{{NoSuchField}}<script>throw 'never run'</script><img src=\"https://example.invalid/no-fetch\" onerror=\"never()\">");
    let result=call(&f,"get_cards",json!({"card_ids":["1000"]})).unwrap();let p=&result["card_previews"][0];
    assert_eq!(p["front"],"A&amp;B|<ruby><rb>日本</rb><rt>にほん</rt></ruby>|にほん|日本|<span class=\"hint\"><b>A&amp;B</b></span>|<span class=\"type-answer\">[...]</span>");
    let back=p["back"].as_str().unwrap();assert!(back.starts_with("<b>A&amp;B</b>|<b>A&amp;B</b>|{{Back}}|"));
    assert!(back.contains("<script>throw 'never run'</script>"));assert!(back.contains("https://example.invalid/no-fetch"));
    let warnings=p["warnings"].as_array().unwrap();
    for warning in ["unsupported_filter","tts_not_played","hint_shown","type_answer_static","unknown_field","untrusted_html_css_requires_sandbox"] {
        assert!(warnings.contains(&json!(warning)),"{warning}");
    }
}

#[test]
fn preview_empty_hints_stay_unchanged_and_mixed_entities_escape_once() {
    let f=Fixture::new();f.create("generated",vec![],1000).unwrap();
    let whitespace=" \t\u{a0}\u{3000}\n";
    f.db.execute("UPDATE notes SET flds=?1",[format!("\u{1f}{whitespace}\u{1f}<b>A&amp;B</b> & C &lt;script&gt;visible&lt;/script&gt; &bogus;")]).unwrap();
    preview_template(&f,0,"{{hint:Front}}|{{hint:Back}}|{{text:Reverse}}","{{text:FrontSide}}");
    let result=call(&f,"get_cards",json!({"card_ids":["1000"]})).unwrap();let p=&result["card_previews"][0];
    assert_eq!(p["front"],format!("|{whitespace}|A&amp;B &amp; C &lt;script&gt;visible&lt;/script&gt; &amp;bogus;"));
    assert_eq!(p["back"],p["front"]);
    assert_eq!(p["warnings"],json!(["untrusted_html_css_requires_sandbox"]));
    preview_template(&f,0,"{{hint:Reverse}}","");
    let shown=call(&f,"get_cards",json!({"card_ids":["1000"]})).unwrap();
    assert!(shown["card_previews"][0]["front"].as_str().unwrap().starts_with("<span class=\"hint\">"));
    assert_eq!(shown["card_previews"][0]["warnings"],json!(["hint_shown","untrusted_html_css_requires_sandbox"]));
}

#[test]
fn preview_type_cloze_answers_extract_only_active_content_for_stored_and_draft_cards() {
    let f=Fixture::new();f.create("generated",vec![],1000).unwrap();
    let text="before {{c1::<b>A&amp;B</b>::first hint}} / {{c2::Other::second hint}} {{c1::Tail}} after";
    f.db.execute("UPDATE notes SET flds=?1",[format!("{text}\u{1f}\u{1f}")]).unwrap();
    preview_type(&f,1,"");
    preview_template(&f,0,"{{type:cloze:Front}}","{{type:cloze:Front}}|{{type-cloze:Front}}");
    let stored=call(&f,"get_cards",json!({"card_ids":["1000"]})).unwrap();
    assert_eq!(stored["card_previews"][0]["back"],"A&amp;B, Tail|A&amp;B, Tail");
    let draft=call(&f,"validate_notes",json!({"notes":[{"note_type_id":"10","deck_id":"1","fields":{"Front":text}}]})).unwrap();
    let p=draft["card_previews"].as_array().unwrap();assert_eq!(p.len(),2);
    assert_eq!(p[0]["back"],"A&amp;B, Tail|A&amp;B, Tail");assert_eq!(p[1]["back"],"Other|Other");
    for preview in p.iter().chain(stored["card_previews"].as_array().unwrap()) {
        assert_eq!(preview["front"],"<span class=\"type-answer\">[...]</span>");
        assert!(!preview["back"].as_str().unwrap().contains("{{c"));
        assert_eq!(preview["warnings"],json!(["type_answer_static","untrusted_html_css_requires_sandbox"]));
    }
}

#[test]
fn preview_deck_lookup_is_optional_and_bounded_without_decoding_deck_config() {
    let f=Fixture::new();f.create("Question",vec![],1000).unwrap();
    f.db.execute("UPDATE decks SET name=?1,common=x'ff',kind=x'ff'",["x".repeat(16*1024+1)]).unwrap();
    preview_template(&f,0,"{{Front}}","");
    let args=json!({"card_ids":["1000"]});let ordinary=call(&f,"get_cards",args.clone()).unwrap();
    assert_eq!(ordinary["card_previews"][0]["front"],"Question");
    // Both names are authored fields: neither special needs a deck lookup.
    f.db.execute("UPDATE fields SET name='Deck' WHERE ord=0",[]).unwrap();
    f.db.execute("UPDATE fields SET name='Subdeck' WHERE ord=1",[]).unwrap();
    preview_template(&f,0,"{{Deck}}|{{Subdeck}}","");
    let shadowed=call(&f,"get_cards",args.clone()).unwrap();
    assert_eq!(shadowed["card_previews"][0]["front"],"Question|generated answer");
    f.db.execute("UPDATE fields SET name='Front' WHERE ord=0",[]).unwrap();
    preview_template(&f,0,"{{Deck}}","");
    let omitted=call(&f,"get_cards",args).unwrap();
    assert_eq!(omitted["card_previews"],json!([]));assert_eq!(omitted["card_previews_incomplete"],true);
    // Field/template edits change revisions, but ordinary records still fit.
    assert_eq!(omitted["cards"][0]["card_id"],ordinary["cards"][0]["card_id"]);
    assert_eq!(omitted["cards"].as_array().unwrap().len(),1);
}

#[test]
fn preview_reads_keep_the_original_guard_through_the_final_authority_check() {
    use std::rc::Rc;
    struct Held(Rc<std::cell::Cell<bool>>);
    impl Drop for Held {fn drop(&mut self) {self.0.set(false);}}
    struct ReadAccess {inner:Access,held:Rc<std::cell::Cell<bool>>}
    impl Authority for ReadAccess {
        type Guard=Held;
        fn context(&self)->&Context {self.inner.context()}
        fn admit(&self,write:bool)->Result<Held> {
            assert!(!write);self.inner.admit(write)?;assert!(!self.held.replace(true));Ok(Held(self.held.clone()))
        }
        fn recheck(&self,guard:&Held)->Result<()> {
            assert!(Rc::ptr_eq(&self.held,&guard.0));assert!(self.held.get());
            self.inner.recheck(&())?;
            if self.inner.checks.get()==2 {Err(Error::new("permission_denied"))} else {Ok(())}
        }
    }
    let f=Fixture::new();f.create("Question",vec![],1000).unwrap();
    for (name,args) in [("get_cards",json!({"card_ids":["1000"]})),
        ("get_cards",json!({"latest_count":1})),
        ("validate_notes",json!({"notes":[{"note_type_id":"10","deck_id":"1","fields":{"Front":"Draft"}}]}))] {
        let access=ReadAccess {inner:Access::new(),held:Rc::new(std::cell::Cell::new(false))};
        assert_eq!(f.backend.read_tool(&f.path,&access,name,args).unwrap_err().code,"permission_denied");
        assert_eq!(access.inner.admissions.get(),1);assert_eq!(access.inner.checks.get(),2);assert!(!access.held.get());
    }
}

#[test]
fn preview_sections_comments_alternate_delimiters_and_shadowing_are_bounded_data() {
    let f=Fixture::new();f.create("<br>",vec![],1000).unwrap();
    preview_template(&f,0,"{{=<% %>=}}<%#Front%>hidden<%/Front%><%^Front%>empty<%/Front%><!--<%Missing%>--><%Back%>",
        "{{text:FrontSide}}|{{^c2}}not second{{/c2}}");
    let p=call(&f,"get_cards",json!({"card_ids":["1000"]})).unwrap()["card_previews"][0].clone();
    assert_eq!(p["front"],"empty<!--<%Missing%>-->generated answer");
    assert_eq!(p["back"],"empty<!--<%Missing%>-->generated answer|not second");
    // A user field shadows metadata; FrontSide replacement remains reserved.
    f.db.execute("UPDATE fields SET name='Tags' WHERE ord=0",[]).unwrap();
    preview_template(&f,0,"{{#Tags}}tag{{/Tags}}{{^Tags}}empty{{/Tags}}","{{Tags}}|{{FrontSide}}");
    assert_eq!(call(&f,"get_cards",json!({"card_ids":["1000"]})).unwrap()["card_previews"][0]["front"],"empty");
    preview_template(&f,0,"{{#Tags}}{{/Back}}","back");
    let malformed=call(&f,"get_cards",json!({"card_ids":["1000"]})).unwrap();
    assert_eq!(malformed["cards"].as_array().unwrap().len(),1);assert_eq!(malformed["card_previews"][0]["front"],"");
    assert!(malformed["card_previews"][0]["warnings"].as_array().unwrap().contains(&json!("malformed_template")));
}

#[test]
fn previews_cap_attempts_and_expansion_without_changing_normal_results() {
    let f=Fixture::new();let mut ids=Vec::new();
    for i in 0..7 {f.create(&format!("Generated {i}"),vec![],1000+i*1000).unwrap();ids.push((1000+i*1000).to_string());}
    let result=call(&f,"get_cards",json!({"card_ids":ids})).unwrap();
    assert_eq!(result["cards"].as_array().unwrap().len(),7);assert_eq!(result["card_previews"].as_array().unwrap().len(),5);
    assert_eq!(result["card_previews_incomplete"],true);
    preview_template(&f,0,&"{{Front}}".repeat(2048),"{{FrontSide}}{{FrontSide}}{{FrontSide}}");
    let limited=call(&f,"get_cards",json!({"card_ids":ids})).unwrap();
    // Revisions change with the template, so compare every ordinary field
    // except the revision to its original projection.
    for (before,after) in result["cards"].as_array().unwrap().iter().zip(limited["cards"].as_array().unwrap()) {
        let mut before=before.clone();let mut after=after.clone();
        before.as_object_mut().unwrap().remove("revision");after.as_object_mut().unwrap().remove("revision");assert_eq!(before,after);
    }
    assert_eq!(limited["card_previews_incomplete"],true);assert_eq!(limited["card_previews"],json!([]));
    let proposals=(0..7).map(|i|json!({"note_type_id":"10","deck_id":"1","fields":{"Front":format!("Draft {i}")}})).collect::<Vec<_>>();
    preview_template(&f,0,"{{Front}}","");
    let drafts=call(&f,"validate_notes",json!({"notes":proposals})).unwrap();
    assert_eq!(drafts["notes"].as_array().unwrap().len(),7);assert_eq!(drafts["card_previews"].as_array().unwrap().len(),5);
    assert_eq!(drafts["card_previews_incomplete"],true);
}

#[test]
fn oversized_css_and_malicious_preview_work_never_reject_existing_reads() {
    let f=Fixture::new();f.create("x",vec![],1000).unwrap();
    let before=call(&f,"get_cards",json!({"card_ids":["1000"]})).unwrap();
    preview_type(&f,0,&"x".repeat(16*1024+1));
    let large_css=call(&f,"get_cards",json!({"card_ids":["1000"]})).unwrap();
    assert_eq!(large_css["cards"].as_array().unwrap().len(),1);assert_eq!(large_css["card_previews_incomplete"],true);
    let override_result=call(&f,"get_cards",json!({"card_ids":["1000"],"preview_css":""})).unwrap();
    assert_eq!(override_result["cards"],large_css["cards"]);assert_eq!(override_result["card_previews"][0]["css"],"");
    preview_type(&f,0,"");
    for front in ["{{#Front}}".repeat(65)+&"{{/Front}}".repeat(65),"{{Front}}".repeat(8192),"{{#Front}}".repeat(8192),"{{Front}}".repeat(16)] {
        preview_template(&f,0,&front,"");
        f.db.execute("UPDATE notes SET flds=?1",[format!("{}\u{1f}answer\u{1f}","x".repeat(2048))]).unwrap();
        let result=call(&f,"get_cards",json!({"card_ids":["1000"]})).unwrap();
        assert_eq!(result["cards"].as_array().unwrap().len(),before["cards"].as_array().unwrap().len());
        assert_eq!(result["card_previews_incomplete"],true);assert_eq!(result["card_previews"],json!([]));
        assert!(Backend::result_json(&result).unwrap().len()<=MAX_RESULT_BYTES);
    }
}

#[test]
fn oversized_later_preview_keeps_valid_examples_despite_unrelated_blobs() {
    let f=Fixture::new();f.create("Earlier",vec![],1000).unwrap();
    let later=f.create("Later",vec![],2000).unwrap();f.create("After",vec![],3000).unwrap();
    preview_template(&f,0,"{{Front}}","");
    // Both blobs count toward ordinary card work, but neither is preview input.
    preview_template(&f,1,&"x".repeat(192*1024),"");
    preview_type(&f,0,&"x".repeat(192*1024));
    f.db.execute("UPDATE notes SET flds=?1 WHERE id=?2",
        params![format!("{}\u{1f}answer\u{1f}","x".repeat(64*1024+1)),later.note_id]).unwrap();
    let result=call(&f,"get_cards",json!({"card_ids":["1000","2000","3000"],"preview_css":""})).unwrap();
    assert_eq!(result["cards"].as_array().unwrap().len(),3);
    assert_eq!(result["card_previews_incomplete"],true);
    let previews=result["card_previews"].as_array().unwrap();assert_eq!(previews.len(),2);
    assert_eq!(previews[0]["card_id"],"1000");assert_eq!(previews[0]["front"],"Earlier");
    assert_eq!(previews[1]["card_id"],"3000");assert_eq!(previews[1]["front"],"After");
    for preview in previews {assert_eq!(preview["css"],"");}
}

#[test]
fn preview_css_admission_is_strict_bounded_and_available_only_on_get_cards() {
    Backend::validate_read("get_cards",&json!({"card_ids":["1"],"preview_css":"é".repeat(8192)})).unwrap();
    for css in [Value::Null,json!(4),json!(false),json!([]),json!("x".repeat(16385)),json!("é".repeat(8193))] {
        assert_eq!(Backend::validate_read("get_cards",&json!({"card_ids":["1"],"preview_css":css})).unwrap_err().code,"invalid_input");
    }
    for (name,args) in [("search_cards",json!({"preview_css":""})),("validate_notes",json!({"notes":[{"note_type_id":"10","deck_id":"1","fields":{}}],"preview_css":""}))] {
        assert_eq!(Backend::validate_read(name,&args).unwrap_err().code,"invalid_input");
    }
    assert!(Backend::parse_read(br#"{"card_ids":["1"],"preview_css":"a","preview_css":"b"}"#).is_err());
}

#[test]
fn real_inspection_orders_siblings_keeps_template_text_inert_and_binds_revisions() {
    let f=Fixture::new();let first=f.create("front",vec!["Canonical::Child".into()],9007199254740993).unwrap();
    let changed=f.edit(&first.note_id,&first.revision,&[("Back","back"),("Reverse","yes")]).unwrap();
    let mut filtered=meguri_model::proto::deck::FilteredDeck::default();filtered.reschedule=true;
    f.db.execute("INSERT INTO decks VALUES(2,'Filtered',0,0,?1,?2)",params![ProtoBlob::new(DeckCommon::default()).to_bytes().into_owned(),ProtoBlob::new(DeckKindMessage::new(DeckKind::Filtered(filtered))).to_bytes().into_owned()]).unwrap();
    f.db.execute("UPDATE cards SET did=2,odid=1,type=2,queue=-1,due=125,ivl=7,reps=8,lapses=2,flags=13,data='{\"s\":2.5,\"d\":4}' WHERE ord=1",[]).unwrap();
    let card_id=|ord:i64| f.db.query_row("SELECT id FROM cards WHERE nid=?1 AND ord=?2",params![first.note_id,ord],|r|r.get::<_,i64>(0)).unwrap().to_string();
    let forward=card_id(0);let reverse=card_id(1);
    let result=call(&f,"get_cards",json!({"card_ids":[reverse,"77",forward]})).unwrap();
    let returned:Vec<_>=result["cards"].as_array().unwrap().iter().map(|card|card["card_id"].clone()).collect();
    assert_eq!(returned,vec![json!(reverse),json!(forward)]);assert_eq!(result["missing_card_ids"],json!(["77"]));
    assert_eq!(result["cards"][0]["template_ordinal"],1);assert_eq!(result["cards"][1]["template_ordinal"],0);
    assert_eq!(result["cards"][0]["home_deck_id"],"1");assert_eq!(result["cards"][0]["current_deck_id"],"2");
    assert_eq!(result["cards"][0]["flag"],5);assert_eq!(result["cards"][0]["memory_state"],json!({"stability":2.5,"difficulty":4.0}));
    assert_eq!(result["cards"][0]["due"],json!({"value":125,"unit":"collection_day"}));
    let home=call(&f,"search_cards",json!({"home_deck_id":"1","template_ordinal":1,"tag":"canonical::child","flag":5})).unwrap();
    assert_eq!(home["cards"].as_array().unwrap().len(),1);assert_eq!(home["cards"][0]["card_id"],reverse);
    let before=call(&f,"get_note_type",json!({"note_type_id":"10"})).unwrap();
    let mut template=TemplateConfig::default();template.q_format="<script>opaque()</script>{{Front}}".into();template.a_format="{{Back}}".into();
    let config=ProtoBlob::new(template).to_bytes().into_owned();
    f.db.execute("UPDATE templates SET config=?1 WHERE ntid=10 AND ord=0",[config]).unwrap();
    let after=call(&f,"get_note_type",json!({"note_type_id":"10"})).unwrap();
    assert_ne!(before["revision"],after["revision"]);assert_eq!(after["templates"][0]["front"],"<script>opaque()</script>{{Front}}");
    assert_eq!(after["fields"][0]["name"],"Front");assert_eq!(after["note_count"],1);assert_eq!(after["card_count"],2);
    let cards=call(&f,"get_cards",json!({"card_ids":[reverse]})).unwrap();assert_ne!(cards["cards"][0]["revision"],result["cards"][0]["revision"]);
    assert_eq!(f.exact(&first.note_id).revision,changed.revision); // existing M5 revision behavior stays intact
}

#[test]
fn read_inputs_reject_wrong_types_duplicates_nulls_unknowns_and_overflow_before_admission() {
    let f=Fixture::new();
    for args in [json!({"card_ids":[1]}),json!({"card_ids":["1","1"]}),json!({"card_ids":[]}),json!({"card_ids":["01"]}),
        json!({"card_ids":["9223372036854775808"]}),json!({"card_ids":["1"],"account":"other"}),json!({"card_ids":null})] {
        assert_eq!(call(&f,"get_cards",args).unwrap_err().code,"invalid_input");
    }
    for args in [json!({"include_descendants":true}),json!({"limit":1.0}),json!({"flag":"1"}),json!({"due_min":9,"due_max":1}),json!({"limit":if cfg!(meguri_native_server) {1001} else {51}}),json!({"query":null})] {
        assert_eq!(call(&f,"search_cards",args).unwrap_err().code,"invalid_input");
    }
    for raw in [br#"{"card_ids":["1"],"card_ids":["2"]}"#.as_slice(),br#"{"notes":[{"fields":{"Front":"a","Front":"b"}}]}"#] {
        assert_eq!(Backend::parse_read(raw).unwrap_err().code,"invalid_input");
    }
    assert_eq!(f.access.admissions.get(),0);
}

#[test]
fn sparse_card_paging_progresses_and_cursors_bind_tool_filters_limit_and_publication() {
    let mut f=Fixture::new();f.create("generated",vec![],1000).unwrap();
    f.db.execute_batch("WITH RECURSIVE n(id) AS (VALUES(1001) UNION ALL SELECT id+1 FROM n WHERE id<1201)
        INSERT INTO cards SELECT n.id,c.nid,c.did,c.ord,c.mod,c.usn,c.type,c.queue,c.due,c.ivl,c.factor,c.reps,c.lapses,c.left,c.odue,c.odid,CASE WHEN n.id IN (1200,1201) THEN 7 ELSE 0 END,c.data FROM n CROSS JOIN cards c WHERE c.id=1000").unwrap();
    let first=call(&f,"search_cards",json!({"flag":7,"limit":1})).unwrap();
    assert_eq!(first["cards"][0]["card_id"],"1200");assert!(first.get("scan_incomplete").is_none());
    let cursor=first["next_cursor"].as_str().unwrap();
    let second=call(&f,"search_cards",json!({"flag":7,"limit":1,"cursor":cursor})).unwrap();
    assert_eq!(second["cards"][0]["card_id"],"1201");assert!(second["next_cursor"].is_null());
    assert_eq!(call(&f,"search_cards",json!({"flag":6,"limit":1,"cursor":cursor})).unwrap_err().code,"invalid_input");
    assert_eq!(call(&f,"search_cards",json!({"flag":7,"limit":2,"cursor":cursor})).unwrap_err().code,"invalid_input");
    assert_eq!(call(&f,"export_notes",json!({"cursor":cursor})).unwrap_err().code,"invalid_input");
    f.access.context.publication="replacement".into();
    assert_eq!(call(&f,"search_cards",json!({"flag":7,"limit":1,"cursor":cursor})).unwrap_err().code,"conflict");
}

#[test]
fn proposals_and_duplicate_groups_are_real_read_only_and_refuse_incomplete_scopes() {
    let f=Fixture::new();let a=f.create("&lt;b&gt;Cat",vec![],1000).unwrap();
    f.create("<b>Σ</b>   sample",vec![],2000).unwrap();f.create("ς sample",vec![],3000).unwrap();
    let stamp=f.stamp();let counter=write::config(&f.db,"nextPos").unwrap();
    let validated=call(&f,"validate_notes",json!({"notes":[{"deck_id":"1","note_type_id":"10","fields":{"Front":"&lt;b&gt;Cat","Back":"answer","Reverse":"yes"},"tags":["New::Tag"]}]})).unwrap();
    assert_eq!(validated["notes"][0]["duplicate_note_ids"],json!([a.note_id]));
    assert_eq!(validated["notes"][0]["generated_template_ordinals"],json!([0,1]));
    assert_eq!(f.stamp(),stamp);assert_eq!(write::config(&f.db,"nextPos").unwrap(),counter);
    assert_eq!(f.db.query_row::<i64,_,_>("SELECT count(*) FROM tags WHERE tag='New::Tag'",[],|r|r.get(0)).unwrap(),0);
    let groups=call(&f,"find_duplicates",json!({"field":"Front"})).unwrap();
    assert_eq!(groups["groups"].as_array().unwrap().len(),1);assert_eq!(groups["groups"][0]["note_ids"],json!(["2000","3000"]));
    f.db.execute("UPDATE notes SET csum=0 WHERE id=1000",[]).unwrap();
    let checked=call(&f,"validate_notes",json!({"notes":[{"deck_id":"1","note_type_id":"10","fields":{"Front":"&lt;b&gt;Cat"}}]})).unwrap();
    assert_eq!(checked["notes"][0]["duplicate_note_ids"],json!([]));
    let end=5000+if cfg!(meguri_native_server) {100_000}else{200};
    f.db.execute_batch(&format!("WITH RECURSIVE n(id) AS (VALUES(5000) UNION ALL SELECT id+1 FROM n WHERE id<{end}) INSERT INTO notes SELECT n.id,guid,mid,mod,usn,tags,flds,sfld,csum,flags,data FROM n CROSS JOIN notes WHERE notes.id=1000")).unwrap();
    assert_eq!(call(&f,"find_duplicates",json!({"field":"Missing"})).unwrap_err().code,"result_too_large");
}

#[test]
fn tags_options_exports_and_final_authority_checks_have_no_write_effects() {
    let f=Fixture::new();let first=f.create("front",vec!["Canonical::Child".into()],1000).unwrap();
    f.db.execute("INSERT INTO tags VALUES('Unused',0,0,NULL)",[]).unwrap();let stamp=f.stamp();
    let first_page=call(&f,"list_tags",json!({"limit":1})).unwrap();assert_eq!(first_page["tags"][0]["parent_name"],"Canonical");assert_eq!(first_page["tags"][0]["note_count"],1);
    let next=call(&f,"list_tags",json!({"limit":1,"cursor":first_page["next_cursor"]})).unwrap();assert_eq!(next["tags"][0]["name"],"Unused");assert_eq!(next["tags"][0]["note_count"],0);
    let presets=call(&f,"list_presets",json!({})).unwrap();assert_eq!(presets["presets"][0]["deck_count"],1);
    assert_eq!(presets["presets"][0]["settings"]["initial_ease"],2.5);
    let options=call(&f,"get_deck_options",json!({"deck_id":"1"})).unwrap();assert_eq!(options["values"]["initial_ease"]["source"],"default");
    let exported=call(&f,"export_notes",json!({"note_type_id":"10"})).unwrap();assert_eq!(exported["notes"][0]["note_id"],first.note_id);
    let prefs=call(&f,"get_scheduling_preferences",json!({})).unwrap();assert_eq!(prefs["settings"]["rollover"]["value"],4);assert_eq!(prefs["settings"]["rollover"]["source"],"default");
    f.access.fail.set(true);assert_eq!(call(&f,"get_deck",json!({"deck_id":"1"})).unwrap_err().code,"permission_denied");
    assert_eq!(f.stamp(),stamp);
}

#[test]
fn name_cursors_hide_long_escaped_names_and_keep_empty_registry_names() {
    use base64::{Engine as _,engine::general_purpose::URL_SAFE_NO_PAD};
    let f=Fixture::new();let long="\"\\".repeat(512);
    for tag in ["",long.as_str(),"z"] {f.db.execute("INSERT INTO tags VALUES(?1,0,0,NULL)",[tag]).unwrap();}
    let first=call(&f,"list_tags",json!({"limit":1})).unwrap();assert_eq!(first["tags"][0]["name"],"");
    let second=call(&f,"list_tags",json!({"limit":1,"cursor":first["next_cursor"]})).unwrap();
    assert_eq!(second["tags"][0]["name"],long);
    let token=second["next_cursor"].as_str().unwrap();assert!(token.len()<=TOKEN_RESERVE);
    let payload:Value=serde_json::from_slice(&URL_SAFE_NO_PAD.decode(token.split_once('.').unwrap().0).unwrap()).unwrap();
    assert_ne!(payload["after"],long);assert_eq!(payload["after"].as_str().unwrap().len(),43);
    let last=call(&f,"list_tags",json!({"limit":1,"cursor":token})).unwrap();assert_eq!(last["tags"][0]["name"],"z");assert!(last["next_cursor"].is_null());
}

#[test]
fn tag_counts_reject_non_text_and_bound_even_empty_note_rows() {
    let f=Fixture::new();f.create("generated",vec!["tag".into()],1000).unwrap();
    f.db.execute("UPDATE notes SET tags=x'00'",[]).unwrap();
    assert_eq!(call(&f,"list_tags",json!({})).unwrap_err().code,"unsupported_collection");
    f.db.execute_batch("ALTER TABLE notes RENAME TO generated_notes; CREATE TABLE notes AS SELECT * FROM generated_notes; UPDATE notes SET tags=NULL").unwrap();
    assert_eq!(call(&f,"list_tags",json!({})).unwrap_err().code,"unsupported_collection");
    f.db.execute("UPDATE notes SET tags=''",[]).unwrap();
    f.db.execute_batch("WITH RECURSIVE n(id) AS (VALUES(2000) UNION ALL SELECT id+1 FROM n WHERE id<67536)
        INSERT INTO notes SELECT n.id,guid,mid,mod,usn,'',flds,sfld,csum,flags,data FROM n CROSS JOIN generated_notes").unwrap();
    assert_eq!(call(&f,"list_tags",json!({})).unwrap_err().code,"result_too_large");
}

#[test]
fn preset_usage_accepts_more_than_two_hundred_small_decks_but_shares_byte_budget() {
    let f=Fixture::new();
    f.db.execute_batch("WITH RECURSIVE n(id) AS (VALUES(2) UNION ALL SELECT id+1 FROM n WHERE id<251)
        INSERT INTO decks SELECT n.id,'Generated '||n.id,mtime_secs,usn,common,kind FROM n CROSS JOIN decks WHERE decks.id=1").unwrap();
    assert_eq!(call(&f,"list_presets",json!({})).unwrap()["presets"][0]["deck_count"],251);
    let mut normal=NormalDeck::default();normal.config_id=1;normal.description="x".repeat(400_000);
    let kind=ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned();
    f.db.execute("UPDATE decks SET kind=?1 WHERE id<8",[kind]).unwrap();
    assert_eq!(call(&f,"list_presets",json!({})).unwrap_err().code,"result_too_large");
}

#[test]
fn non_finite_unbounded_settings_are_refused_and_clamped_sources_are_explicit() {
    let f=Fixture::new();
    for which in 0..5 {
        let mut p=DeckConfigMessage::builtin_defaults();
        match which {0=>p.learn_steps=vec![f32::NAN],1=>p.relearn_steps=vec![f32::INFINITY],
            2=>p.easy_days_percentages=vec![f32::NEG_INFINITY],3=>p.seconds_to_show_question=f32::NAN,
            _=>p.set_fsrs_params_6(vec![f32::INFINITY])}
        f.db.execute("UPDATE deck_config SET config=?1",[ProtoBlob::new(p).to_bytes().into_owned()]).unwrap();
        assert_eq!(call(&f,"list_presets",json!({})).unwrap_err().code,"unsupported_collection");
    }
    let mut p=DeckConfigMessage::builtin_defaults();p.initial_ease=f32::NAN;p.review_order=99;
    f.db.execute("UPDATE deck_config SET config=?1",[ProtoBlob::new(p).to_bytes().into_owned()]).unwrap();
    let values=call(&f,"get_deck_options",json!({"deck_id":"1"})).unwrap()["values"].clone();
    assert_eq!(values["initial_ease"]["value"],2.5);assert_eq!(values["initial_ease"]["source"],"default");
    assert_eq!(values["review_order"]["value"],0);assert_eq!(values["review_order"]["source"],"default");
    let mut normal=NormalDeck::default();normal.config_id=1;normal.desired_retention=Some(f32::INFINITY);
    let kind=ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned();
    f.db.execute("UPDATE decks SET kind=?1",[kind]).unwrap();
    assert_eq!(call(&f,"get_deck_options",json!({"deck_id":"1"})).unwrap_err().code,"unsupported_collection");
}

#[test]
fn scheduling_preferences_use_blob_shapes_clock_ranges_and_full_config_cap() {
    let f=Fixture::new();
    for (key,value) in [("rollover","255"),("creationOffset","1440"),("localOffset","-1440"),("collapseTime"," 1201 ")] {
        f.db.execute("INSERT INTO config VALUES(?1,0,0,?2)",params![key,value.as_bytes()]).unwrap();
    }
    let settings=call(&f,"get_scheduling_preferences",json!({})).unwrap()["settings"].clone();
    assert_eq!(settings["rollover"],json!({"value":23,"source":"clamped"}));
    assert_eq!(settings["creationOffset"]["value"],Value::Null);assert_eq!(settings["localOffset"]["value"],0);
    f.db.execute("UPDATE config SET val='23' WHERE key='rollover'",[]).unwrap();
    let padded=format!("{}1202", " ".repeat(2048));
    f.db.execute("UPDATE config SET val=?1 WHERE key='collapseTime'",[padded.as_bytes()]).unwrap();
    let settings=call(&f,"get_scheduling_preferences",json!({})).unwrap()["settings"].clone();
    assert_eq!(settings["rollover"],json!({"value":4,"source":"default"}));assert_eq!(settings["collapseTime"]["value"],1202);
    f.db.execute_batch("ALTER TABLE config RENAME TO generated_config; CREATE TABLE config AS SELECT * FROM generated_config; UPDATE config SET val=NULL WHERE key='rollover'").unwrap();
    assert_eq!(call(&f,"get_scheduling_preferences",json!({})).unwrap()["settings"]["rollover"]["value"],4);
}

#[test]
fn deck_option_fallback_reports_distinct_editor_and_scheduling_defaults() {
    let f=Fixture::new();let mut p=DeckConfigMessage::builtin_defaults();p.initial_ease=3.0;
    f.db.execute("UPDATE deck_config SET config=?1",[ProtoBlob::new(p).to_bytes().into_owned()]).unwrap();
    let mut normal=NormalDeck::default();normal.config_id=999;normal.desired_retention=Some(0.87);normal.new_limit=Some(7);
    f.db.execute("UPDATE decks SET kind=?1",[ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned()]).unwrap();
    let fallback=call(&f,"get_deck_options",json!({"deck_id":"1"})).unwrap();
    assert_eq!(fallback["effective_preset_id"],"1");assert_eq!(fallback["values"]["initial_ease"]["source"],"fallback_preset");
    assert_eq!(fallback["values"]["initial_ease"]["value"],3.0);assert_eq!(fallback["scheduling_values"]["initial_ease"]["value"],2.5);
    for view in ["values","scheduling_values"] {
        assert_eq!(fallback[view]["desired_retention"]["value"],json!(0.87));
        assert_eq!(fallback[view]["desired_retention"]["source"],"deck");
        assert_eq!(fallback[view]["new_per_day"]["value"],7);
    }
    assert_eq!(fallback["scheduling_preset_source"],"builtin_default");
    f.db.execute("DELETE FROM deck_config",[]).unwrap();
    let defaults=call(&f,"get_deck_options",json!({"deck_id":"1"})).unwrap();
    assert!(defaults["effective_preset_id"].is_null());assert_eq!(defaults["values"]["initial_ease"]["source"],"builtin_default");
    let filtered=ProtoBlob::new(DeckKindMessage::new(DeckKind::Filtered(Default::default()))).to_bytes().into_owned();
    f.db.execute("UPDATE decks SET kind=?1",[filtered]).unwrap();
    assert_eq!(call(&f,"get_deck_options",json!({"deck_id":"1"})).unwrap_err().code,"invalid_input");
}

#[test]
fn card_storage_tolerances_preserve_raw_revision_and_filtered_units() {
    let f=Fixture::new();f.create("generated",vec![],1000).unwrap();
    f.db.execute("UPDATE cards SET type=258,queue=258,due=4.5,odue='unreadable',ivl=7.5,mod=1.5,data=x'00'",[]).unwrap();
    let first=call(&f,"get_cards",json!({"card_ids":["1000"]})).unwrap()["cards"][0].clone();
    assert_eq!(first["due"],json!({"value":0,"unit":"collection_day"}));assert_eq!(first["interval"],7);
    assert!(first["memory_state"].is_null());assert!(first["original_due"].is_null());
    f.db.execute("UPDATE cards SET ivl=7.9,did=2,odid=1,due=-5,odue=120",[]).unwrap();
    let second=call(&f,"get_cards",json!({"card_ids":["1000"]})).unwrap()["cards"][0].clone();
    assert_ne!(first["revision"],second["revision"]);assert_eq!(second["due"]["unit"],"filtered_position");
    assert_eq!(second["original_due"],json!({"value":120,"unit":"collection_day"}));
    let mut config=TemplateConfig::default();config.target_deck_id = -5;
    let template=ProtoBlob::new(config).to_bytes().into_owned();
    f.db.execute("UPDATE templates SET config=?1 WHERE ord=0",[template]).unwrap();
    assert!(call(&f,"get_note_type",json!({"note_type_id":"10"})).unwrap()["templates"][0]["options"]["target_deck_id"].is_null());
}

#[test]
fn cheap_card_filters_skip_unneeded_layouts_and_normalized_defaults_keep_cursors() {
    let f=Fixture::new();f.create("generated",vec![],1000).unwrap();
    f.db.execute("UPDATE templates SET config=x'ff'",[]).unwrap();
    let result=call(&f,"search_cards",json!({"flag":7})).unwrap();assert_eq!(result["cards"],json!([]));
    let g=Fixture::new();g.create("generated",vec!["e\u{301}".into()],1000).unwrap();
    g.db.execute_batch("WITH RECURSIVE n(id) AS (VALUES(1001) UNION ALL SELECT id+1 FROM n WHERE id<1021)
        INSERT INTO cards SELECT n.id,c.nid,c.did,c.ord,c.mod,c.usn,c.type,c.queue,c.due,c.ivl,c.factor,c.reps,c.lapses,c.left,c.odue,c.odid,c.flags,c.data FROM n CROSS JOIN cards c WHERE c.id=1000").unwrap();
    let first=call(&g,"search_cards",json!({"tag":"e\u{301}"})).unwrap();assert_eq!(first["cards"].as_array().unwrap().len(),20);
    let second=call(&g,"search_cards",json!({"tag":"é","limit":20,"include_descendants":false,"cursor":first["next_cursor"]})).unwrap();
    assert_eq!(second["cards"].as_array().unwrap().len(),2);
    for args in [json!({"query":""}),json!({"tag":""}),json!({"cursor":"x".repeat(2049)})] {
        assert_eq!(call(&g,"search_cards",args).unwrap_err().code,"invalid_input");
    }
    assert_eq!(input::id("01").unwrap_err().code,"invalid_input");
}

#[test]
fn work_stop_is_incomplete_but_full_pages_and_result_fit_stops_are_not() {
    let f=Fixture::new();f.create("generated",vec![],1000).unwrap();
    let mut nt=NotetypeConfig::default();nt.css="x".repeat(120_000);
    let config=ProtoBlob::new(nt).to_bytes().into_owned();
    f.db.execute("UPDATE notetypes SET config=?1",[config]).unwrap();
    f.db.execute_batch("WITH RECURSIVE n(id) AS (VALUES(1001) UNION ALL SELECT id+1 FROM n WHERE id<1049)
        INSERT INTO cards SELECT n.id,c.nid,c.did,c.ord,c.mod,c.usn,c.type,c.queue,c.due,c.ivl,c.factor,c.reps,c.lapses,c.left,c.odue,c.odid,c.flags,c.data FROM n CROSS JOIN cards c WHERE c.id=1000").unwrap();
    let page=call(&f,"search_cards",json!({"limit":50})).unwrap();
    assert_eq!(page["scan_incomplete"],true);assert!(page["cards"].as_array().unwrap().len()<50);assert!(page["next_cursor"].is_string());
    let full=call(&f,"search_cards",json!({"limit":1})).unwrap();assert!(full.get("scan_incomplete").is_none());
    f.db.execute_batch("WITH RECURSIVE n(id) AS (VALUES(2000) UNION ALL SELECT id+1 FROM n WHERE id<2049)
        INSERT INTO notes SELECT n.id,guid,mid,mod,usn,tags,flds,sfld,csum,flags,data FROM n CROSS JOIN notes WHERE notes.id=1000").unwrap();
    let export=call(&f,"export_notes",json!({"limit":50})).unwrap();assert_eq!(export["scan_incomplete"],true);
    let h=Fixture::new();h.create("generated",vec![],1000).unwrap();
    h.db.execute_batch("WITH RECURSIVE n(id) AS (VALUES(1001) UNION ALL SELECT id+1 FROM n WHERE id<1200)
        INSERT INTO cards SELECT n.id,c.nid,c.did,c.ord,c.mod,c.usn,c.type,c.queue,c.due,c.ivl,c.factor,c.reps,c.lapses,c.left,c.odue,c.odid,CASE WHEN n.id=1199 THEN 7 ELSE 0 END,c.data FROM n CROSS JOIN cards c WHERE c.id=1000").unwrap();
    let full=call(&h,"search_cards",json!({"flag":7,"limit":1})).unwrap();assert_eq!(full["cards"][0]["card_id"],"1199");
    assert!(full["next_cursor"].is_null());assert!(full.get("scan_incomplete").is_none());
    let g=Fixture::new();g.create("generated",vec![],1000).unwrap();
    g.db.execute("UPDATE notes SET flds=?1",[format!("{}\u{1f}\u{1f}","x".repeat(110_000))]).unwrap();
    g.db.execute_batch("WITH RECURSIVE n(id) AS (VALUES(2000) UNION ALL SELECT id+1 FROM n WHERE id<2005)
        INSERT INTO notes SELECT n.id,guid,mid,mod,usn,tags,flds,sfld,csum,flags,data FROM n CROSS JOIN notes WHERE notes.id=1000").unwrap();
    let page=call(&g,"export_notes",json!({"limit":50})).unwrap();
    assert!(page.get("scan_incomplete").is_none());assert!(page["next_cursor"].is_string());
    let next=call(&g,"export_notes",json!({"limit":50,"cursor":page["next_cursor"]})).unwrap();
    let seen=page["notes"].as_array().unwrap().len()+next["notes"].as_array().unwrap().len();assert_eq!(seen,7);
}

#[test]
fn proposal_missing_types_blob_config_and_batch_duplicate_work_are_checked() {
    let f=Fixture::new();
    let proposal=json!({"deck_id":"1","note_type_id":"10","fields":{"Front":"e\u{301}"}});
    let mut missing=proposal.clone();missing["note_type_id"]=json!("99");
    assert_eq!(call(&f,"validate_notes",json!({"notes":[missing]})).unwrap_err().code,"not_found");
    let original=f.create("é",vec![],1000).unwrap();
    f.db.execute("INSERT INTO config VALUES('normalize_note_text',0,0,'false')",[]).unwrap();
    assert_eq!(call(&f,"validate_notes",json!({"notes":[proposal.clone()]})).unwrap()["notes"][0]["duplicate_note_ids"],json!([original.note_id]));
    f.db.execute_batch("WITH RECURSIVE n(id) AS (VALUES(2000) UNION ALL SELECT id+1 FROM n WHERE id<2010)
        INSERT INTO notes SELECT n.id,guid,mid,mod,usn,tags,flds,sfld,csum,flags,data FROM n CROSS JOIN notes WHERE notes.id=1000").unwrap();
    assert_eq!(call(&f,"validate_notes",json!({"notes":vec![proposal;20]})).unwrap_err().code,"result_too_large");
}

#[test]
fn duplicate_name_paging_caches_large_layouts_and_object_reads_ignore_extra_columns() {
    let f=Fixture::new();
    for id in 1000..1020 {f.create(if id<1010 {"a"}else{"b"},vec![],id).unwrap();}
    let mut nt=NotetypeConfig::default();nt.css="x".repeat(150_000);
    let config=ProtoBlob::new(nt).to_bytes().into_owned();
    f.db.execute("UPDATE notetypes SET config=?1",[config]).unwrap();
    let first=call(&f,"find_duplicates",json!({"field":"Front","limit":1})).unwrap();
    let second=call(&f,"find_duplicates",json!({"field":"Front","limit":1,"cursor":first["next_cursor"]})).unwrap();
    assert_ne!(first["groups"][0]["key"],second["groups"][0]["key"]);assert_eq!(second["groups"][0]["note_ids"].as_array().unwrap().len(),10);
    let before=call(&f,"get_deck",json!({"deck_id":"1"})).unwrap();
    f.db.execute_batch("ALTER TABLE decks ADD COLUMN extra BLOB; UPDATE decks SET extra=zeroblob(1048576)").unwrap();
    assert_eq!(call(&f,"get_deck",json!({"deck_id":"1"})).unwrap(),before);
}

#[test]
fn capability_discovery_needs_live_authority_but_no_sqlite_collection() {
    let f=Fixture::new();let path=f.path.with_file_name("absent.anki2");
    let value=f.backend.read_tool(&path,&f.access,"get_capabilities",json!({})).unwrap();
    assert!(value["tools"].as_array().unwrap().iter().all(|t|t["input_schema"].is_object()));
    f.access.fail.set(true);
    assert_eq!(f.backend.read_tool(&path,&f.access,"get_capabilities",json!({})).unwrap_err().code,"permission_denied");
    assert!(!path.exists());
}


#[test]
fn first_large_card_and_note_fail_instead_of_returning_a_nonprogressing_cursor() {
    let f=Fixture::new();f.create("generated",vec![],1000).unwrap();
    // Each provisional card charge fits, and the combined dependency work
    // fits 2 MiB. The old double charge stopped before examining this first
    // card, concealing the oversized note and returning the same cursor.
    f.db.execute("UPDATE cards SET data=?1",[" ".repeat(400_000)]).unwrap();
    f.db.execute("UPDATE notes SET data=?1",["x".repeat(1_500_000)]).unwrap();
    assert_eq!(call(&f,"search_cards",json!({})).unwrap_err().code,"result_too_large");
    // Even larger dependencies must fail before loading note/layout content.
    f.db.execute("UPDATE notes SET data=?1",["x".repeat(MAX_PAGE_WORK_BYTES)]).unwrap();
    assert_eq!(call(&f,"search_cards",json!({})).unwrap_err().code,"result_too_large");
}

#[test]
fn integrity_reads_use_the_registry_strict_inputs_and_live_final_authority() {
    let f=Fixture::new();f.create("generated",vec![],1000).unwrap();
    let draft=json!({"draft":{"name":"Generated validation draft","kind":"normal",
        "fields":["Front","Back"],"sort_field":0,
        "templates":[{"name":"Generated card","front":"{{Front}}","back":"{{Back}}"}]}});
    let names=Backend::read_descriptors().into_iter().map(|(name,_,_)|name).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(names.len(),if cfg!(meguri_native_server) {25}else{21});
    for name in ["check_collection","validate_note_type"] {assert!(names.contains(name));}
    for (name,args) in [("check_collection",json!({"limit":null})),("check_collection",json!({"limit":1.0})),
        ("check_collection",json!({"account":"other"})),("validate_note_type",json!({"draft":null}))] {
        assert_eq!(call(&f,name,args).unwrap_err().code,"invalid_input");
    }
    let mut bad=draft.clone();bad["draft"]["templates"][0]["unknown"]=json!(true);
    assert_eq!(call(&f,"validate_note_type",bad).unwrap_err().code,"invalid_input");
    assert_eq!(f.access.admissions.get(),1); // only the fixture's create
    assert!(Backend::parse_read(br#"{"draft":{"fields":["A"],"fields":["B"]}}"#).is_err());
    let stamp=f.stamp();let checks=f.access.checks.get();
    assert_eq!(call(&f,"check_collection",json!({})).unwrap()["findings"],json!([]));
    assert_eq!(call(&f,"validate_note_type",draft.clone()).unwrap()["valid"],true);
    assert_eq!(f.access.checks.get(),checks+2);assert_eq!(f.stamp(),stamp);
    f.access.fail.set(true);
    for (name,args) in [("check_collection",json!({})),("validate_note_type",draft)] {
        assert_eq!(call(&f,name,args).unwrap_err().code,"permission_denied");
    }
    assert_eq!(f.stamp(),stamp);
}

#[test]
fn original_due_zero_is_absent_only_outside_filtered_membership() {
    let f=Fixture::new();f.create("generated",vec![],1000).unwrap();
    for (home,original,expected) in [
        (0,0,Value::Null),(0,17,json!({"value":17,"unit":"position"})),
        (1,0,json!({"value":0,"unit":"position"})),(1,17,json!({"value":17,"unit":"position"})),
    ] {
        f.db.execute("UPDATE cards SET odid=?1,odue=?2",params![home,original]).unwrap();
        let card=call(&f,"get_cards",json!({"card_ids":["1000"]})).unwrap()["cards"][0].clone();
        assert_eq!(card["original_due"],expected);
        assert_eq!(call(&f,"search_cards",json!({})).unwrap()["cards"][0]["original_due"],expected);
    }
}

#[test]
fn retention_decimals_roundtrip_stored_f32_and_raw_fsrs_slots_keep_compatible_lengths() {
    let f=Fixture::new();
    for retention in [0.9_f32,0.8765432_f32,f32::from_bits(0.9_f32.to_bits()+1)] {
        let mut p=DeckConfigMessage::builtin_defaults();p.desired_retention=retention;p.historical_retention=retention;
        // Slot names do not constrain list length (sched/presets V6).
        p.set_fsrs_params_6(vec![0.5;19]);
        let mut blob=ProtoBlob::new(p).to_bytes().into_owned();
        // Packed f32 fields 3 and 5 are read-only through the typed API.
        for (tag,len) in [(0x1a_u8,21),(0x2a_u8,17)] {
            blob.extend_from_slice(&[tag,(len*4) as u8]);
            for _ in 0..len {blob.extend_from_slice(&0.5_f32.to_le_bytes());}
        }
        f.db.execute("UPDATE deck_config SET config=?1",[&blob]).unwrap();
        let mut normal=NormalDeck::default();normal.config_id=1;normal.desired_retention=Some(retention);
        f.db.execute("UPDATE decks SET kind=?1",[ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned()]).unwrap();
        let settings=call(&f,"list_presets",json!({})).unwrap()["presets"][0]["settings"].clone();
        for key in ["desired_retention","historical_retention"] {
            assert_eq!(settings[key].to_string(),retention.to_string());
            assert_eq!((settings[key].as_f64().unwrap() as f32).to_bits(),retention.to_bits());
        }
        for (key,len) in [("fsrs_params_4",21),("fsrs_params_5",17),("fsrs_params_6",19)] {
            assert_eq!(settings[key],json!(vec![0.5;len]));
        }
        let options=call(&f,"get_deck_options",json!({"deck_id":"1"})).unwrap();
        for view in ["values","scheduling_values"] {
            assert_eq!(options[view]["desired_retention"]["value"].to_string(),retention.to_string());
            assert_eq!(options[view]["desired_retention"]["source"],"deck");
        }
        let after:Vec<u8>=f.db.query_row("SELECT config FROM deck_config WHERE id=1",[],|r|r.get(0)).unwrap();
        assert_eq!(after,blob);
    }
}


// Generated native scale fixtures exercise the real request transaction and
// its instruction/deadline hook, not just the grouping helper in isolation.
#[test]
#[cfg(meguri_native_server)]
fn duplicate_stream_finds_distant_pairs_in_fifty_thousand_notes_and_pages_exactly() {
    let mut f=Fixture::new(); f.create("<b>A</b>   shared",vec![],1000).unwrap();
    f.db.execute_batch("WITH RECURSIVE n(id) AS (VALUES(1001) UNION ALL SELECT id+1 FROM n WHERE id<50999)
        INSERT INTO notes SELECT n.id,guid,mid,mod,usn,tags,
            (CASE n.id WHEN 1001 THEN '<b>Σ</b> second' WHEN 50998 THEN 'ς   second'
             WHEN 50999 THEN 'a shared' ELSE printf('unique-%d',n.id) END)||char(31)||'answer'||char(31),
            sfld,csum,flags,data FROM n CROSS JOIN notes WHERE notes.id=1000").unwrap();
    let stamp=f.stamp(); let publication=f.access.context.publication.clone();
    for scope in [json!({}),json!({"note_type_id":"10"})] {
        let mut args=json!({"field":"Front","limit":1});
        for (k,v) in scope.as_object().unwrap() {args[k]=v.clone();}
        let first=call(&f,"find_duplicates",args.clone()).unwrap();
        assert_eq!(first["groups"],json!([{"key":"A SHARED","note_ids":["1000","50999"]}]));
        assert!(first["next_cursor"].is_string());
        let cursor=first["next_cursor"].clone(); args["cursor"]=cursor.clone();
        let second=call(&f,"find_duplicates",args.clone()).unwrap();
        assert_eq!(second["groups"],json!([{"key":"Σ SECOND","note_ids":["1001","50998"]}]));
        assert!(second["next_cursor"].is_null());
        assert!(Backend::result_json(&second).unwrap().len()<=MAX_RESULT_BYTES);
        args["limit"]=json!(2);
        assert_eq!(call(&f,"find_duplicates",args.clone()).unwrap_err().code,"invalid_input");
        args["limit"]=json!(1); args["field"]=json!("Back");
        assert_eq!(call(&f,"find_duplicates",args.clone()).unwrap_err().code,"invalid_input");
        args["field"]=json!("Front");
        f.access.context.publication="replacement".into();
        assert_eq!(call(&f,"find_duplicates",args).unwrap_err().code,"conflict");
        f.access.context.publication=publication.clone();
    }
    assert_eq!(f.stamp(),stamp);
}

#[test]
#[cfg(meguri_native_server)]
fn duplicate_stream_refuses_oversized_groups_and_retained_grouping_memory() {
    for large_keys in [false,true] {
        let f=Fixture::new(); f.create("seed",vec![],1000).unwrap();
        let stem=if large_keys {"x".repeat(600)}else{"same".into()};
        f.db.execute("UPDATE notes SET flds=?1 WHERE id=1000",[format!("{stem}\u{1f}answer\u{1f}")]).unwrap();
        f.db.execute_batch(&format!("WITH RECURSIVE n(id) AS (VALUES(1001) UNION ALL SELECT id+1 FROM n WHERE id<30999)
            INSERT INTO notes SELECT n.id,guid,mid,mod,usn,tags,
                {}||char(31)||'answer'||char(31),sfld,csum,flags,data FROM n CROSS JOIN notes WHERE notes.id=1000",
            if large_keys {"substr(flds,1,600)||n.id"}else{"'same'"})).unwrap();
        // Both cases fit row/input limits. Refuse the entire result rather
        // than returning the prefix of a huge group or dropping later keys.
        let stamp=f.stamp();
        assert_eq!(call(&f,"find_duplicates",json!({"field":"Front","limit":1})).unwrap_err().code,"result_too_large");
        assert_eq!(f.stamp(),stamp);
    }
}

#[test]
fn duplicate_stream_checks_single_note_bytes_and_layout_before_grouping() {
    for (column,bytes) in [("flds",MAX_RECORD_BYTES+1),("tags",MAX_RECORD_BYTES+1),
        ("sfld",MAX_OBJECT_BYTES),("data",MAX_OBJECT_BYTES)] {
        let f=Fixture::new(); f.create("seed",vec![],1000).unwrap();
        // Include embedded NULs so character/strlen checks cannot hide bytes.
        let value=format!("\0{}","x".repeat(bytes));
        f.db.execute(&format!("UPDATE notes SET {column}=?1"),[value]).unwrap();
        assert_eq!(call(&f,"find_duplicates",json!({"field":"Front"})).unwrap_err().code,"result_too_large","{column}");
    }
    let f=Fixture::new(); f.create("seed",vec![],1000).unwrap();
    f.db.execute("UPDATE notes SET flds='only one field'",[]).unwrap();
    for field in ["Front","Missing"] {
        assert_eq!(call(&f,"find_duplicates",json!({"field":field})).unwrap_err().code,"unsupported_collection");
    }
}

#[test]
#[cfg(meguri_native_server)]
fn duplicate_group_response_byte_fit_keeps_whole_groups_and_cursor_position() {
    let f=Fixture::new(); f.create("seed",vec![],1000).unwrap();
    let suffix="\u{1}".repeat(18_000);
    for group in 0..6 {
        for member in 0..2 {
            let id=2000+group*2+member;
            f.db.execute("INSERT INTO notes SELECT ?1,guid,mid,mod,usn,tags,?2,sfld,csum,flags,data FROM notes WHERE id=1000",
                params![id,format!("{group}{suffix}\u{1f}answer\u{1f}")]).unwrap();
        }
    }
    // Escaping controls expands each group to about 108 KiB, so result fit
    // stops the first page before the group-count limit.
    let mut args=json!({"field":"Front","limit":50}); let mut seen=Vec::new();
    let first=call(&f,"find_duplicates",args.clone()).unwrap();
    assert!(first["next_cursor"].is_string());
    assert!(first["groups"].as_array().unwrap().len()<6);
    for page in [first.clone(),{
        args["cursor"]=first["next_cursor"].clone(); call(&f,"find_duplicates",args).unwrap()
    }] {
        assert!(Backend::result_json(&page).unwrap().len()<=MAX_RESULT_BYTES);
        for group in page["groups"].as_array().unwrap() {
            assert_eq!(group["note_ids"].as_array().unwrap().len(),2);
            seen.extend(group["note_ids"].as_array().unwrap().iter().cloned());
        }
    }
    assert_eq!(seen,(2000..2012).map(|id|json!(id.to_string())).collect::<Vec<_>>());
}


#[test]
fn duplicate_cursors_survive_ordinary_edits_and_refuse_missing_group_anchors() {
    let f=Fixture::new();
    for (id,front) in [(1000,"alpha"),(2000,"alpha"),(3000,"beta"),(4000,"beta")] {
        f.create(front,vec![],id).unwrap();
    }
    let first=call(&f,"find_duplicates",json!({"field":"Front","limit":1})).unwrap();
    let args=json!({"field":"Front","limit":1,"cursor":first["next_cursor"]});
    f.db.execute("UPDATE notes SET mod=mod+1 WHERE id=4000",[]).unwrap();
    assert_eq!(call(&f,"find_duplicates",args.clone()).unwrap()["groups"][0]["note_ids"],json!(["3000","4000"]));
    f.db.execute("DELETE FROM notes WHERE id=1000",[]).unwrap();
    assert_eq!(call(&f,"find_duplicates",args).unwrap_err().code,"conflict");
}

#[test]
#[cfg(meguri_native_server)]
fn audit_rendered_predicates_are_discovered_and_dispatched_without_writes() {
    let f=Fixture::new();
    f.create("Pick generated answer",vec![],1000).unwrap();
    preview_template(&f,0,"{{Front}}","{{FrontSide}}<hr>{{Back}}");
    let stamp=f.stamp();let note=f.exact("1000");
    let catalog=call(&f,"get_capabilities",json!({})).unwrap();
    let tool=catalog["tools"].as_array().unwrap().iter().find(|t|t["name"]=="audit_cards").unwrap();
    let properties=&tool["input_schema"]["properties"];
    for group in ["rendered_comparisons","rendered_lengths"] {
        assert_eq!(properties[group]["maxItems"],16);
        assert_eq!(properties[group]["items"]["additionalProperties"],false);
    }
    assert_eq!(properties["rendered_comparisons"]["items"]["properties"]["negate"]["default"],false);
    assert_eq!(properties["rendered_lengths"]["items"]["properties"]["value"]["maximum"],1_000_000);
    let args=json!({
        "rendered_queries":[{"side":"back","pattern":"Pick"}],
        "rendered_comparisons":[{"left":"front","operator":"contains","right":"answer_only"}],
        "rendered_lengths":[{"side":"answer_only","operator":"=","value":16}]
    });
    let result=call(&f,"audit_cards",args.clone()).unwrap();
    assert_eq!(result["matching_card_ids"],json!(["1000"]));
    for key in ["examined_count","matched_count","reliable_count"] {assert_eq!(result[key],1);}
    assert_eq!(result["unreliable_count"],0);
    let mut changed=args.clone();changed["rendered_comparisons"][0]["right"]=json!("back");
    assert_eq!(call(&f,"audit_cards",changed).unwrap()["matched_count"],0);
    let admissions=f.access.admissions.get();
    for (group,key,value) in [
        ("rendered_comparisons","operator",json!("regex")),
        ("rendered_comparisons","negate",json!("false")),
        ("rendered_lengths","value",json!(-1)),
    ] {
        let mut bad=args.clone();bad[group][0][key]=value;
        assert_eq!(call(&f,"audit_cards",bad).unwrap_err().code,"invalid_input");
    }
    let mut bad=args;bad["answer_field"]=json!("Back");
    assert_eq!(call(&f,"audit_cards",bad).unwrap_err().code,"invalid_input");
    assert_eq!(f.access.admissions.get(),admissions);
    assert_eq!(f.stamp(),stamp);assert_eq!(f.exact("1000"),note);
}
