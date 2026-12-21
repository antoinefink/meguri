// SPDX-License-Identifier: MIT
use super::*;

fn append(mid: &str) -> Value {
    json!({"note_type_id":mid,"append_fields":[{"name":"Extra"}],"full_sync_ok":true})
}
fn table(c: &Connection,name: &str) -> Vec<Vec<rusqlite::types::Value>> {
    c.prepare(&format!("SELECT * FROM {name} ORDER BY 1,2")).unwrap()
        .query_map([],row_values).unwrap().collect::<rusqlite::Result<_>>().unwrap()
}

#[test]
fn append_with_css_and_template_edits_preserves_raw_fields_notes_and_all_review_rows() {
    let f=Fixture::new();let mid=f.create_type();let id=mid.parse().unwrap();
    f.note(id,1,true);f.note(id,2,false);f.note(id,3,true);f.note(77,4,true);
    f.c.execute("INSERT INTO revlog VALUES(11,9001,0,3,10,9,2500,123,1)",[]).unwrap();
    f.c.execute("INSERT INTO graves VALUES(91,0,0)",[]).unwrap();
    let fields="e\u{301}\0front\u{1f}answer\u{1f}";
    f.c.execute("UPDATE notes SET flds=?1,csum=987654321,flags=7,data=X'FF0080',sfld=X'FE0081' WHERE id=1",[fields]).unwrap();
    f.c.execute("UPDATE notes SET guid=?1,tags=?2 WHERE id=1",params!["legacy\0guid"," legacy\0tag "]).unwrap();
    // This unrelated malformed note must never enter append's indexed work.
    f.c.execute("UPDATE notes SET flds='unrelated' WHERE id=4",[]).unwrap();
    let source=read::notetype(&f.c,id).unwrap();
    for field in &source.fields {
        let mut raw=unknown(&field.config);raw.extend_from_slice(&[0x08,0]);
        f.c.execute("UPDATE fields SET config=?1 WHERE ntid=?2 AND ord=?3",params![raw,id,field.ord]).unwrap();
    }
    f.c.execute("UPDATE fields SET name=?1 WHERE ntid=?2 AND ord=2",params![" e\u{301}:\" legacy ",id]).unwrap();
    f.c.execute("UPDATE notetypes SET name=?1,config=?2 WHERE id=?3",params!["Legacy \"e\u{301}",unknown(&source.config),id]).unwrap();
    for template in &source.templates {
        f.c.execute("UPDATE templates SET name=?1,config=?2,mtime_secs=12,usn=8 WHERE ntid=?3 AND ord=?4",
            params![format!("Legacy \"e\u{301} {}",template.ord),unknown(&template.config),id,template.ord]).unwrap();
    }
    f.c.execute_batch("ALTER TABLE templates ADD COLUMN imported BLOB NOT NULL DEFAULT X'AA'; UPDATE templates SET imported=CASE ord WHEN 0 THEN X'FF0080' ELSE X'FE0081' END;").unwrap();
    let old=read::notetype(&f.c,id).unwrap();
    let old_fields=table(&f.c,"fields");let notes=table(&f.c,"notes");
    let templates=table(&f.c,"templates");
    let cards=table(&f.c,"cards");let review=table(&f.c,"revlog");let graves=table(&f.c,"graves");
    let next_pos=table(&f.c,"config");let before=f.snapshot();let usn=f.stamp().1;
    let args=json!({"note_type_id":mid,"full_sync_ok":true,"css":".card { color: green; }",
        "append_fields":[{"name":"Extra","sticky":true,"rtl":true,"font_name":"Generated font","font_size":27,
            "description":"Generated description","plain_text":true,"collapsed":true,"exclude_from_search":true},
            {"name":"Cafe\u{301}"}],
        "templates":[{"ordinal":0,"front":"{{Extra}}","back":"{{Café}}"},{"ordinal":1,"front":"{{Back}}"}]});
    let preview=f.call_with("update_note_type",args.clone(),false,&Runtime::new(200_000)).unwrap();
    assert_eq!(f.snapshot(),before);
    let result=f.call_with("update_note_type",args,true,&Runtime::new(200_000)).unwrap();
    assert_eq!(preview,result);assert_eq!(result["requires_full_sync"],true);
    assert_eq!(result["counts"],json!({"note_types_changed":1,"fields_appended":2,"notes_examined":3,
        "notes_changed":3,"cards_created":0,"cards_changed":0,"cards_removed":0}));
    assert_eq!(result["affected"]["card_ids"],json!([]));
    let after=read::notetype(&f.c,id).unwrap();
    assert_eq!(after.name,old.name);assert_eq!(after.fields.len(),5);
    assert_eq!(&table(&f.c,"fields")[..3],old_fields.as_slice());
    let ids=after.fields.iter().filter_map(|field|field.config.id).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(ids.len(),5);assert!(after.fields[3].config.id.is_some());assert!(after.fields[4].config.id.is_some());
    let field=&after.fields[3].config;
    assert!(field.sticky && field.rtl && field.plain_text && field.collapsed && field.exclude_from_search);
    assert_eq!((&field.font_name,field.font_size,&field.description),(&"Generated font".to_owned(),27,&"Generated description".to_owned()));
    assert_eq!(after.fields[4].name,"Café");
    assert_eq!((after.fields[4].config.font_name.as_str(),after.fields[4].config.font_size),("Arial",20));
    assert_eq!((after.config.other(),after.config.unknown_fields()),(old.config.other(),old.config.unknown_fields()));
    assert_eq!(after.config.reqs[0].field_ords,vec![3]);
    for (a,b) in after.templates.iter().zip(&old.templates) {
        assert_eq!((&a.name,a.mtime.0,a.usn.0),(&b.name,b.mtime.0,b.usn.0));
        assert_eq!((a.config.id,a.config.other(),a.config.unknown_fields()),(b.config.id,b.config.other(),b.config.unknown_fields()));
    }
    for (mut a,b) in table(&f.c,"templates").into_iter().zip(&templates) {
        a[5]=b[5].clone();assert_eq!(&a,b);
    }
    for (mut a,b) in table(&f.c,"notes").into_iter().zip(&notes) {
        if a[2]==rusqlite::types::Value::Integer(id) {
            let rusqlite::types::Value::Text(original)=&b[6] else {panic!("generated text")};
            assert_eq!(a[6],rusqlite::types::Value::Text(format!("{original}\u{1f}\u{1f}")));
            assert_eq!(a[3],rusqlite::types::Value::Integer(200));assert_eq!(a[4],rusqlite::types::Value::Integer(usn));
            for index in [3,4,6] {a[index]=b[index].clone();}
        }
        assert_eq!(&a,b);
    }
    assert_eq!(table(&f.c,"cards"),cards);assert_eq!(table(&f.c,"revlog"),review);
    assert_eq!(table(&f.c,"graves"),graves);assert_eq!(table(&f.c,"config"),next_pos);
    assert_eq!(f.stamp(),(200_000,usn+1,200_000));
}

#[test]
fn append_allows_thousands_and_more_than_incremental_generation_text_budget() {
    let f=Fixture::new();let mid=f.create_type();let id:i64=mid.parse().unwrap();
    let fields=format!("{}\u{1f}answer\u{1f}","x".repeat(1024));
    {
        let tx=f.c.unchecked_transaction().unwrap();
        for nid in 1..=2501 {
            tx.execute("INSERT INTO notes VALUES(?1,'generated-guid',?2,9,0,'',?3,'sort',42,0,'opaque')",params![nid,id,fields]).unwrap();
        }
        tx.commit().unwrap();
    }
    let result=f.call("update_note_type",append(&mid)).unwrap();
    assert_eq!(result["counts"]["notes_changed"],2501);
    assert_eq!(f.c.query_row("SELECT count(*) FROM notes WHERE flds=?1",[format!("{fields}\u{1f}")],|r|r.get::<_,i64>(0)).unwrap(),2501);
    assert_eq!(f.c.query_row("SELECT count(*) FROM cards",[],|r|r.get::<_,i64>(0)).unwrap(),0);
}

#[test]
fn append_to_unused_type_preserves_absent_legacy_ids_and_unchanged_config_bytes() {
    let f=Fixture::new();let mid=f.create_type();let id=mid.parse().unwrap();
    let mut old=read::notetype(&f.c,id).unwrap();
    old.fields[0].config.id=None;
    f.c.execute("UPDATE fields SET config=?1 WHERE ntid=?2 AND ord=0",params![unknown(&old.fields[0].config),id]).unwrap();
    let raw=unknown(&old.config);
    f.c.execute("UPDATE notetypes SET config=?1 WHERE id=?2",params![raw,id]).unwrap();
    let fields=table(&f.c,"fields");let templates=table(&f.c,"templates");
    let result=f.call("update_note_type",append(&mid)).unwrap();
    assert_eq!(result["counts"]["notes_changed"],0);assert_eq!(result["requires_full_sync"],true);
    assert_eq!(&table(&f.c,"fields")[..3],fields.as_slice());
    assert_eq!(table(&f.c,"templates"),templates);
    assert_eq!(f.c.query_row("SELECT config FROM notetypes WHERE id=?1",[id],|r|r.get::<_,Vec<u8>>(0)).unwrap(),raw);
    assert!(read::notetype(&f.c,id).unwrap().fields[0].config.id.is_none());
}

#[test]
fn cloze_append_and_template_patch_do_not_generate_new_cloze_cards() {
    let f=Fixture::new();let mut draft=draft();draft["kind"]=json!("cloze");
    draft["templates"]=json!([{"name":"Generated cloze","front":"{{cloze:Front}}","back":"{{cloze:Front}}"}]);
    let result=f.call("create_note_type",draft).unwrap();let mid=result["readback"]["note_type_id"].as_str().unwrap();
    let id=mid.parse().unwrap();f.note(id,1,true);f.note(id,2,false);
    f.c.execute("UPDATE notes SET flds=?1",["{{c1::a}} {{c2::b}}\u{1f}answer\u{1f}"]).unwrap();
    let cards=table(&f.c,"cards");let mut args=append(mid);
    args["templates"]=json!([{"ordinal":0,"front":"{{cloze:Front}} {{Extra}}","back":"{{cloze:Front}} {{Extra}}"}]);
    let result=f.call("update_note_type",args).unwrap();
    assert_eq!(result["counts"]["notes_changed"],2);assert_eq!(result["counts"]["cards_created"],0);
    assert_eq!(table(&f.c,"cards"),cards);
}

#[test]
fn append_rejects_special_and_generated_names_but_preserves_existing_legacy_fields() {
    for name in ["Tags","Card","Deck","Type","Subdeck","CardFlag","CardID","FrontSide",
        "c0","c1","c+1","c0001","c4294967295"] {
        let f=Fixture::new();let mut draft=draft();
        draft["templates"][1]["front"]=json!("{{Back}}");
        let created=f.call("create_note_type",draft).unwrap();
        let mid=created["readback"]["note_type_id"].as_str().unwrap().to_owned();let id:i64=mid.parse().unwrap();
        let mut args=append(&mid);args["append_fields"]=json!([{"name":name}]);
        let before=f.snapshot();let writes=f.c.total_changes();
        assert_eq!(f.call("update_note_type",args).unwrap_err().code,"invalid_input","{name}");
        assert_eq!(f.snapshot(),before,"{name}");assert_eq!(f.c.total_changes(),writes,"{name}");
        f.c.execute("UPDATE fields SET name=?1 WHERE ntid=?2 AND ord=2",params![name,id]).unwrap();
        let fields=table(&f.c,"fields");
        f.call("update_note_type",append(&mid)).unwrap();
        assert_eq!(&table(&f.c,"fields")[..3],fields.as_slice(),"{name}");
    }
}

#[test]
fn append_approval_combinations_names_options_and_template_shape_fail_closed() {
    let f=Fixture::new();let mid=f.create_type();f.note(mid.parse().unwrap(),1,true);
    let base=append(&mid);let mut cases=Vec::new();
    let mut missing=base.clone();missing.as_object_mut().unwrap().remove("full_sync_ok");cases.push(missing);
    for approval in [json!(false),json!("true"),json!(1),json!(null)] {
        let mut args=base.clone();args["full_sync_ok"]=approval;cases.push(args);
    }
    for additions in [json!([]),json!([{"name":""}]),json!([{"name":" "}]),json!([{"name":"Front"}]),
        json!([{"name":"back"}]),json!([{"name":"Extra"},{"name":"EXTRA"}]),
        json!([{"name":"Café"},{"name":"Cafe\u{301}"}]),json!([{"name":"Straße"},{"name":"STRASSE"}]),
        json!([{"name":"A:B"}]),json!([{"name":"#Name"}]),json!([{"name":"/Name"}]),json!([{"name":"^Name"}]),
        json!([{"name":"{Name}"}]),json!([{"name":"\"Name"}]),json!([{"name":" Name"}]),json!([{"name":"Name\n"}]),
        json!([{"name":"Extra","ordinal":3}]),json!([{"name":"Extra","field_id":"7"}]),
        json!([{"name":"Extra","font_size":0}]),json!([{"name":"Extra","sticky":"true"}])] {
        let mut args=base.clone();args["append_fields"]=additions;cases.push(args);
    }
    for (key,value) in [("name",json!("Renamed")),("fields",json!([{"ordinal":0,"sticky":true}])),
        ("kind",json!("cloze")),("sort_field_ordinal",json!(1)),("remove_fields",json!([0]))] {
        let mut args=base.clone();args[key]=value;cases.push(args);
    }
    for templates in [json!([]),json!([{"ordinal":2,"front":"{{Extra}}"}]),
        json!([{"ordinal":0,"front":"{{Missing}}"}]),json!([{"ordinal":0,"front":"plain text"}]),
        json!([{"ordinal":0,"front":"{{Extra}}"},{"ordinal":0,"back":"{{Extra}}"}]),
        json!([{"ordinal":0,"name":"Reverse"}]),json!([{"ordinal":0,"name":"Renamed template"}]),
        json!([{"ordinal":0,"name":"Forward","front":"{{Extra}}"}])] {
        let mut args=base.clone();args["templates"]=templates;cases.push(args);
    }
    cases.push(json!({"note_type_id":mid,"css":"","full_sync_ok":true}));
    let before=f.snapshot();
    for args in cases {
        assert_eq!(f.call("update_note_type",args.clone()).unwrap_err().code,"invalid_input","{args}");
        assert_eq!(f.snapshot(),before,"{args}");
    }
}

#[test]
fn append_refuses_collisions_with_legacy_nfc_names_and_unstable_shapes_without_writes() {
    for damage in ["nfc_collision","casefold_collision","field_gap","template_gap","sort","kind","identity","duplicate_names"] {
        let f=Fixture::new();let mid=f.create_type();let id=mid.parse().unwrap();
        let mut args=append(&mid);
        match damage {
            "nfc_collision"=>{f.c.execute("UPDATE fields SET name=?1 WHERE ntid=?2 AND ord=2",params!["Cafe\u{301}",id]).unwrap();args["append_fields"]=json!([{"name":"CAFÉ"}]);},
            "casefold_collision"=>{f.c.execute("UPDATE fields SET name='Straße' WHERE ntid=?1 AND ord=2",[id]).unwrap();args["append_fields"]=json!([{"name":"STRASSE"}]);},
            "field_gap"=>{f.c.execute("UPDATE fields SET ord=5 WHERE ntid=?1 AND ord=2",[id]).unwrap();},
            "template_gap"=>{f.c.execute("UPDATE templates SET ord=5 WHERE ntid=?1 AND ord=1",[id]).unwrap();},
            "sort"|"kind"=>{
                let mut nt=read::notetype(&f.c,id).unwrap();
                if damage=="sort" {nt.config.sort_field_idx=3;} else {nt.config.kind=2;}
                f.c.execute("UPDATE notetypes SET config=?1 WHERE id=?2",params![nt.config.to_bytes().as_ref(),id]).unwrap();
            },
            "identity"=>{f.c.execute("UPDATE fields SET config=(SELECT config FROM fields WHERE ntid=?1 AND ord=0) WHERE ntid=?1 AND ord=1",[id]).unwrap();},
            "duplicate_names"=>{
                f.c.execute("DROP INDEX idx_fields_name_ntid",[]).unwrap();
                f.c.execute("UPDATE fields SET name=?1 WHERE ntid=?2 AND ord=0",params!["Cafe\u{301}",id]).unwrap();
                f.c.execute("UPDATE fields SET name='CAFÉ' WHERE ntid=?1 AND ord=1",[id]).unwrap();
            },
            _=>unreachable!(),
        }
        let before=f.snapshot();let writes=f.c.total_changes();
        assert!(f.call("update_note_type",args).is_err(),"{damage}");
        assert_eq!(f.snapshot(),before,"{damage}");assert_eq!(f.c.total_changes(),writes,"{damage}");
    }
}

#[test]
fn append_checks_every_old_note_shape_and_index_before_any_write() {
    for damage in ["short","long","blob","oversized","zero_id","negative_id","tags_blob","guid_blob",
        "missing_index","composite_index","partial_index"] {
        let f=Fixture::new();let mid=f.create_type();let id=mid.parse().unwrap();
        f.note(id,1,true);f.note(id,2,false);
        match damage {
            "short"=>{f.c.execute("UPDATE notes SET flds='one' WHERE id=2",[]).unwrap();},
            "long"=>{f.c.execute("UPDATE notes SET flds='a'||char(31)||'b'||char(31)||'c'||char(31)||'d' WHERE id=2",[]).unwrap();},
            "blob"=>{f.c.execute("UPDATE notes SET flds=X'611F621F63' WHERE id=2",[]).unwrap();},
            "oversized"=>{f.c.execute("UPDATE notes SET flds=?1 WHERE id=2",[format!("{}\u{1f}\u{1f}","x".repeat(super::super::super::MAX_RECORD_BYTES-2))]).unwrap();},
            "zero_id"=>{f.c.execute("UPDATE notes SET id=0 WHERE id=2",[]).unwrap();},
            "negative_id"=>{f.c.execute("UPDATE notes SET id=-2 WHERE id=2",[]).unwrap();},
            "tags_blob"=>{f.c.execute("UPDATE notes SET tags=X'FF0080' WHERE id=2",[]).unwrap();},
            "guid_blob"=>{f.c.execute("UPDATE notes SET guid=X'FF0080' WHERE id=2",[]).unwrap();},
            _=>{
                f.c.execute("DROP INDEX idx_notes_mid",[]).unwrap();
                if damage=="composite_index" {f.c.execute("CREATE INDEX idx_notes_mid ON notes(mid,flds)",[]).unwrap();}
                if damage=="partial_index" {f.c.execute("CREATE INDEX idx_notes_mid ON notes(mid) WHERE id>0",[]).unwrap();}
            },
        }
        let before=f.snapshot();let writes=f.c.total_changes();
        assert!(f.call("update_note_type",append(&mid)).is_err(),"{damage}");
        assert_eq!(f.snapshot(),before,"{damage}");assert_eq!(f.c.total_changes(),writes,"{damage}");
    }
}

#[test]
fn append_requires_an_integer_rowid_alias_before_any_write() {
    for (definition,suffix) in [("id INT PRIMARY KEY",""),("id integer PRIMARY KEY DESC",""),
        ("id integer PRIMARY KEY"," WITHOUT ROWID")] {
        let f=Fixture::new();let mid=f.create_type();
        let ddl:String=f.c.query_row("SELECT sql FROM sqlite_schema WHERE name='notes'",[],|r|r.get(0)).unwrap();
        f.c.execute_batch("DROP TABLE notes").unwrap();
        f.c.execute_batch(&format!("{}{suffix}",ddl.replace("id integer PRIMARY KEY",definition))).unwrap();
        f.c.execute_batch("CREATE INDEX idx_notes_mid ON notes(mid)").unwrap();
        f.note(mid.parse().unwrap(),1,false);
        let before=f.snapshot();let writes=f.c.total_changes();
        assert_eq!(f.call("update_note_type",append(&mid)).unwrap_err().code,"unsupported_collection","{definition}{suffix}");
        assert_eq!(f.snapshot(),before);assert_eq!(f.c.total_changes(),writes);
    }
}

#[test]
fn append_reports_measured_content_and_object_limits_before_any_write() {
    for content in [true,false] {
        let f=Fixture::new();let mid=f.create_type();f.note(mid.parse().unwrap(),1,false);
        let limit=if content {super::super::super::MAX_RECORD_BYTES} else {super::super::super::MAX_OBJECT_BYTES};
        let actual=if content {
            f.c.execute("UPDATE notes SET flds=?1 WHERE id=1",[format!("{}\u{1f}\u{1f}","x".repeat(limit-2))]).unwrap();
            limit+1
        } else {
            f.c.execute("UPDATE notes SET data=?1 WHERE id=1",[format!("\0{}","x".repeat(limit-1))]).unwrap();
            let stored:i64=f.c.query_row("SELECT octet_length(guid)+octet_length(tags)+octet_length(flds)+octet_length(sfld)+octet_length(data) FROM notes WHERE id=1",[],|r|r.get(0)).unwrap();
            usize::try_from(stored).unwrap()+1
        };
        let before=f.snapshot();let writes=f.c.total_changes();
        let error=f.call("update_note_type",append(&mid)).unwrap_err();
        assert_eq!(error.code,"result_too_large");assert_eq!(error.mcp_size,Some((actual as u64,limit as u64,"bytes")));
        assert_eq!(f.snapshot(),before);assert_eq!(f.c.total_changes(),writes);
    }
}

#[test]
fn append_stamps_strictly_exceed_old_mod_schema_and_last_sync_and_refuse_overflow() {
    for (modified,schema,last_sync,expected) in [(300_000,200_000,100_000,300_001),
        (100_000,400_000,200_000,400_001),(100_000,200_000,500_000,500_001),(1,1,1,200_000),
        (i64::MAX-1,2,3,i64::MAX)] {
        let f=Fixture::new();let mid=f.create_type();
        f.c.execute("UPDATE col SET mod=?1,scm=?2,ls=?3",params![modified,schema,last_sync]).unwrap();
        let usn=f.stamp().1;
        let result=f.call_with("update_note_type",append(&mid),true,&Runtime::new(200_000)).unwrap();
        assert_eq!(result["requires_full_sync"],true);assert_eq!(f.stamp(),(expected,usn+1,expected));
        assert_eq!(f.c.query_row("SELECT ls FROM col",[],|r|r.get::<_,i64>(0)).unwrap(),last_sync);
    }
    for column in ["mod","scm","ls"] {
        let f=Fixture::new();let mid=f.create_type();
        f.c.execute(&format!("UPDATE col SET {column}=?1"),[i64::MAX]).unwrap();
        let before=f.snapshot();let writes=f.c.total_changes();
        assert_eq!(f.call("update_note_type",append(&mid)).unwrap_err().code,"unsupported_collection");
        assert_eq!(f.snapshot(),before);assert_eq!(f.c.total_changes(),writes);
    }
}

#[test]
fn append_stops_at_max_fields_and_refuses_a_repeating_random_source() {
    let f=Fixture::new();let mid=f.create_type();
    let values=(3..super::super::super::MAX_FIELDS).map(|i|json!({"name":format!("Extra {i}")})).collect::<Vec<_>>();
    let mut args=append(&mid);args["append_fields"]=json!(values);
    let result=f.call("update_note_type",args).unwrap();
    assert_eq!(result["counts"]["fields_appended"],253);assert_eq!(result["readback"]["fields"].as_array().unwrap().len(),256);
    let before=f.snapshot();assert!(f.call("update_note_type",append(&mid)).is_err());assert_eq!(f.snapshot(),before);
    struct Repeating;
    impl WriteRuntime for Repeating {
        fn now_millis(&self)->Result<i64> {Ok(200_000)}
        fn guid_random_u64(&self)->Result<u64> {Ok(u64::MAX-1)}
        fn random_position(&self,_:u32)->Result<u32> {panic!("append must not generate cards")}
    }
    let f=Fixture::new();let mid=f.create_type();let before=f.snapshot();let writes=f.c.total_changes();
    assert_eq!(f.call_with("update_note_type",append(&mid),true,&Repeating).unwrap_err().code,"unsupported_collection");
    assert_eq!(f.snapshot(),before);assert_eq!(f.c.total_changes(),writes);
}
