// SPDX-License-Identifier: MIT
use super::*;
use meguri_model::proto::{ProtoBlob,notetype::{NotetypeConfig,FieldConfig,TemplateConfig}};
use std::os::unix::fs::OpenOptionsExt;

struct Fixed;
impl WriteRuntime for Fixed {
    fn now_millis(&self)->Result<i64> {Ok(1_800_000_000_000)}
    fn guid_random_u64(&self)->Result<u64> {panic!("a bounded patch cannot generate identities")}
    fn random_position(&self,_:u32)->Result<u32> {panic!("a bounded patch cannot generate cards")}
}
fn source()->Connection {
    let c=Connection::open_in_memory().unwrap();
    crate::collection::unicase::register(&c).unwrap();
    c.execute_batch(include_str!("../../../schema.sql")).unwrap();
    c.execute_batch("INSERT INTO col VALUES(1,0,1,0,18,0,0,0,'','','','','')").unwrap();
    // Unknown protobuf bytes and unknown SQL columns must survive CSS updates.
    let mut config=ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned();
    config.extend_from_slice(&[0xa0,0x06,0x07]);
    c.execute("INSERT INTO notetypes VALUES(10,'Generated type',0,0,?1)",[config]).unwrap();
    c.execute("INSERT INTO fields VALUES(10,0,'Generated',?1)",[ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();
    let mut template=TemplateConfig::default();template.q_format="{{Generated}}".into();template.a_format="{{FrontSide}}".into();
    c.execute("INSERT INTO templates VALUES(10,0,'Generated card',12,34,?1)",[ProtoBlob::new(template).to_bytes().into_owned()]).unwrap();
    c
}
fn plan(c:&mut Connection,args:Value)->Result<journal::Plan> {
    let dir=tempfile::tempdir().unwrap();let path=dir.path().join("trusted.anki2");
    std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();
    stage(c,&path,&args)?;
    let mut scratch=crate::collection::schema::open_mcp(&path,true)?;
    assert!(!scratch.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name IN ('generated_effect','generated_uploaded_effect'))",[],|r|r.get::<_,bool>(0)).unwrap());
    prepare(&Backend::new([7;32]),&mut scratch,journal::Binding {context:Context {account:"generated".into(),publication:"1:0:generated".into()},grant:"generated".into()},"update_note_type".into(),args,&Fixed)
}

#[test]
fn safe_incremental_options_use_the_same_executor_and_exact_dependency_fence() {
    let mut c=source();
    let args=json!({"note_type_id":"10","css":".card { color: blue; }",
        "fields":[{"ordinal":0,"rtl":true,"description":"generated"}],
        "templates":[{"ordinal":0,"back":"{{Generated}}","browser_font_size":21}]});
    assert!(eligible("update_note_type",&args));
    let before=tokens::shape(&images::capture(&c).unwrap()).unwrap();
    let plan=plan(&mut c,args).unwrap();
    assert_eq!(tokens::shape(&images::capture(&c).unwrap()).unwrap(),before);
    assert_eq!(plan.result["counts"]["cards_created"],0);assert_eq!(plan.result["counts"]["notes_examined"],0);
    assert_eq!(plan.result["readback"]["fields"][0]["rtl"],true);
    assert_eq!(plan.result["readback"]["templates"][0]["back"],"{{Generated}}");
    check_plan(&c,&plan).unwrap();
    c.execute_batch("UPDATE templates SET usn=usn+1 WHERE ntid=10 AND ord=0").unwrap();
    assert_eq!(check_plan(&c,&plan).unwrap_err().code,"conflict");
    c.execute_batch("UPDATE templates SET usn=usn-1 WHERE ntid=10 AND ord=0; DELETE FROM fields WHERE ntid=10").unwrap();
    assert_eq!(check_plan(&c,&plan).unwrap_err().code,"conflict");
}

#[test]
fn css_preserves_opaque_dependencies_but_row_replacement_of_them_is_refused() {
    let mut c=source();
    c.execute_batch("ALTER TABLE notetypes ADD COLUMN future BLOB DEFAULT X'00FF';
        ALTER TABLE fields ADD COLUMN future BLOB DEFAULT X'FF00';
        ALTER TABLE templates ADD COLUMN future BLOB DEFAULT X'0100';
        CREATE TABLE generated_effect(value INTEGER);
        CREATE TRIGGER generated_uploaded_effect AFTER UPDATE ON notetypes BEGIN INSERT INTO generated_effect VALUES(1); END;").unwrap();
    let p=plan(&mut c,json!({"note_type_id":"10","css":"generated exact CSS\r\n"})).unwrap();
    assert!(p.changes.iter().all(|ch|matches!(ch.layout.table.as_str(),"col"|"notetypes")));
    assert_eq!(c.query_row("SELECT count(*) FROM generated_effect",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    let ch=p.changes.iter().find(|ch|ch.layout.table=="notetypes").unwrap();
    let config=ch.layout.columns.iter().position(|s|s=="config").unwrap();
    let images::Atom::Blob(raw)=&ch.after.as_ref().unwrap()[config] else {panic!("config must remain a blob")};
    assert!(raw.windows(3).any(|b|b==[0xa0,0x06,0x07]));
    assert_eq!(plan(&mut c,json!({"note_type_id":"10","fields":[{"ordinal":0,"rtl":true}]})).err().unwrap().code,"unsupported_collection");
}

#[test]
fn implicit_normalization_missing_dependencies_and_untrusted_collision_indexes_fail_safely() {
    for sql in [
        "UPDATE fields SET name=' Generated ' WHERE ntid=10",
        "UPDATE templates SET name='Generated\"card' WHERE ntid=10",
        "UPDATE notetypes SET name='Generated\"type' WHERE id=10; INSERT INTO notetypes SELECT 20,'Generatedtype',0,0,config FROM notetypes WHERE id=10",
        "DELETE FROM fields WHERE ntid=10",
        "DELETE FROM templates WHERE ntid=10",
        "DROP INDEX idx_notetypes_name; CREATE UNIQUE INDEX idx_notetypes_name ON notetypes(id)",
    ] {
        let mut c=source();c.execute_batch(sql).unwrap();
        let before=tokens::shape(&images::capture(&c).unwrap()).unwrap();
        assert!(plan(&mut c,json!({"note_type_id":"10","css":"generated"})).is_err(),"{sql}");
        assert_eq!(tokens::shape(&images::capture(&c).unwrap()).unwrap(),before,"{sql}");
    }
    for args in [json!({"note_type_id":"10","name":"renamed"}),
        json!({"note_type_id":"10","fields":[{"ordinal":0,"name":"renamed"}]}),
        json!({"note_type_id":"10","templates":[{"ordinal":0,"front":"generated"}]}),
        json!({"note_type_id":"10","templates":[{"ordinal":0,"deck_id":"1"}]})] {
        assert!(!eligible("update_note_type",&args));
    }
}

#[test]
fn admission_rejects_empty_patches_and_projection_requires_valid_bounded_edits() {
    for args in [json!({"note_type_id":"10"}),
        json!({"note_type_id":"10","expected_revision":"r".repeat(43)}),
        json!({"css":"generated"}),json!({"note_type_id":"10","css":null}),
        json!({"note_type_id":"10","fields":[]}),
        json!({"note_type_id":"10","fields":[{"ordinal":0}]}),
        json!({"note_type_id":"10","templates":[]}),
        json!({"note_type_id":"10","templates":[{"ordinal":0}]}),
        json!({"note_type_id":"10","templates":[{"ordinal":0,"unknown":true}]})] {
        assert_eq!(super::super::validate("update_note_type",&args).unwrap_err().code,"invalid_input","{args}");
        assert!(!eligible("update_note_type",&args),"{args}");
        let mut inner=args.clone();inner.as_object_mut().unwrap().remove("expected_revision");
        assert_eq!(super::super::validate("preview_changes",&json!({"action":"update_note_type","arguments":inner,"expected_revision":"r".repeat(43)})).unwrap_err().code,"invalid_input");
    }
    for args in [json!({"note_type_id":"10","css":""}),
        json!({"note_type_id":"10","fields":[{"ordinal":0,"rtl":false}]}),
        json!({"note_type_id":"10","templates":[{"ordinal":0,"back":""}]})] {
        assert!(eligible("update_note_type",&args),"{args}");
        assert!(!eligible("create_note_type",&args));
        let mut direct=args.clone();direct["expected_revision"]=json!("r".repeat(43));
        super::super::validate("update_note_type",&direct).unwrap();
        super::super::validate("preview_changes",&json!({"action":"update_note_type","arguments":args})).unwrap();
    }
}

#[test]
fn dependency_growth_beyond_byte_or_child_row_caps_conflicts_with_an_existing_plan() {
    for growth in [
        format!("UPDATE notetypes SET future=zeroblob({MAX_BYTES}) WHERE id=10"),
        format!("WITH RECURSIVE ids(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM ids WHERE n<{MAX_FIELDS}) INSERT INTO fields SELECT 10,n,'Generated '||n,X'' FROM ids"),
        format!("WITH RECURSIVE ids(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM ids WHERE n<{MAX_TEMPLATES}) INSERT INTO templates SELECT 10,n,'Generated '||n,0,0,X'' FROM ids"),
    ] {
        let mut c=source();c.execute_batch("ALTER TABLE notetypes ADD COLUMN future BLOB").unwrap();
        let args=json!({"note_type_id":"10","css":"generated"});
        let p=plan(&mut c,args.clone()).unwrap();
        check_plan(&c,&p).unwrap();
        c.execute_batch(&growth).unwrap();
        assert_eq!(capture(&c,&args).err().unwrap().code,"result_too_large","{growth}");
        assert_eq!(check_plan(&c,&p).unwrap_err().code,"conflict","{growth}");
    }
}

#[test]
fn dependencies_keep_their_own_byte_and_row_caps() {
    let mut c=source();c.execute_batch("ALTER TABLE notetypes ADD COLUMN future BLOB").unwrap();
    c.execute("UPDATE notetypes SET future=zeroblob(?1)",[MAX_BYTES as i64]).unwrap();
    assert_eq!(plan(&mut c,json!({"note_type_id":"10","css":"generated"})).err().unwrap().code,"result_too_large");
    let mut c=source();
    c.execute_batch(&format!("WITH RECURSIVE ids(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM ids WHERE n<{MAX_FIELDS})
        INSERT INTO fields SELECT 10,n,'Generated '||n,X'' FROM ids")).unwrap();
    assert_eq!(plan(&mut c,json!({"note_type_id":"10","css":"generated"})).err().unwrap().code,"result_too_large");
}

#[test]
fn dependency_sqlite_failures_keep_their_diagnostic_instead_of_becoming_conflicts() {
    let mut c=source();let args=json!({"note_type_id":"10","css":"generated"});
    let p=plan(&mut c,args.clone()).unwrap();
    c.execute_batch("DROP TABLE fields; CREATE VIEW fields AS SELECT * FROM generated_missing_table").unwrap();
    let observed=capture(&c,&args).err().unwrap();
    assert_eq!(observed.code,"unsupported_collection");assert!(observed.mcp_detail.is_some());
    assert_eq!(check_plan(&c,&p).unwrap_err(),observed);
}

#[test]
fn indexed_unicase_metadata_accepts_case_insensitive_collation_spelling() {
    let mut c=source();
    c.execute_batch("DROP INDEX idx_notetypes_name; CREATE UNIQUE INDEX idx_notetypes_name ON notetypes(name COLLATE UniCaSe)").unwrap();
    let p=plan(&mut c,json!({"note_type_id":"10","css":"generated"})).unwrap();
    check_plan(&c,&p).unwrap();
}

#[test]
fn trusted_scratch_checks_memory_and_page_limits_and_classifies_full_inserts() {
    let c=scratch().unwrap();
    assert_eq!(c.pragma_query_value(None,"temp_store",|r|r.get::<_,i64>(0)).unwrap(),2);
    assert_eq!(c.pragma_query_value(None,"page_size",|r|r.get::<_,i64>(0)).unwrap(),4096);
    assert_eq!(c.pragma_query_value(None,"max_page_count",|r|r.get::<_,i64>(0)).unwrap(),(MAX_SNAPSHOT_BYTES/4096) as i64);
    c.execute_batch("CREATE TABLE generated_payload(value BLOB)").unwrap();
    let pages:i64=c.pragma_query_value(None,"page_count",|r|r.get(0)).unwrap();
    c.pragma_update(None,"max_page_count",pages).unwrap();
    let error=c.execute("INSERT INTO generated_payload VALUES(zeroblob(8192))",[]).unwrap_err();
    assert!(matches!(&error,rusqlite::Error::SqliteFailure(detail,_) if detail.extended_code & 0xff == rusqlite::ffi::SQLITE_FULL));
    assert_eq!(scratch_sql_error(error).code,"result_too_large");
    assert_eq!(c.query_row("SELECT count(*) FROM generated_payload",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    let error=c.execute("INSERT INTO generated_absent VALUES(1)",[]).unwrap_err();
    let error=scratch_sql_error(error);
    assert_eq!(error.code,"unsupported_collection");assert!(error.mcp_detail.is_some());
}

#[test]
fn child_row_overflow_reports_the_table_count_and_cap() {
    for (table,cap,columns) in [("fields",MAX_FIELDS,"10,n,'Generated '||n,X''"),
        ("templates",MAX_TEMPLATES,"10,n,'Generated '||n,0,0,X''")] {
        let c=source();
        c.execute_batch(&format!("WITH RECURSIVE ids(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM ids WHERE n<{cap}) INSERT INTO {table} SELECT {columns} FROM ids")).unwrap();
        let error=capture(&c,&json!({"note_type_id":"10","css":"generated"})).err().unwrap();
        assert_eq!(error.code,"result_too_large");
        assert_eq!(error.mcp_size,Some(((cap+1) as u64,cap as u64,"rows")),"{table}");
    }
}
