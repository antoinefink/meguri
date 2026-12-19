// SPDX-License-Identifier: MIT
use super::*;

fn fixture()->Connection {
    let c=Connection::open_in_memory().unwrap();
    crate::collection::unicase::register(&c).unwrap();
    c.execute_batch(include_str!("../../schema.sql")).unwrap();c
}

#[test]
fn temporal_tag_identity_follows_unicase_across_delete_and_reinsert() {
    for present in [false,true] {
        let c=fixture();
        if present {c.execute_batch("INSERT INTO tags VALUES('Generated',1,1,NULL)").unwrap();}
        let tracking=Tracking::install(&c).unwrap();
        c.execute_batch("BEGIN IMMEDIATE").unwrap();tracking.isolate(&c).unwrap();
        if !present {c.execute_batch("INSERT INTO tags VALUES('Generated',1,1,NULL)").unwrap();}
        c.execute_batch("DELETE FROM tags WHERE tag='generated'; INSERT INTO tags VALUES('GENERATED',2,1,NULL)").unwrap();
        let changes=tracking.changes(&c).unwrap();
        assert_eq!(changes.len(),1);
        assert_eq!(changes[0].before.is_some(),present);
        assert_eq!(changes[0].after.as_ref().unwrap()[0],images::Atom::Text(b"GENERATED".to_vec()));
        assert!(c.execute_batch("UPDATE tags SET tag='generated'").is_err(),"raw key changes must fail before losing their new identity");
        tracking.deactivate(&c).unwrap();c.execute_batch("ROLLBACK").unwrap();tracking.remove(&c).unwrap();
        images::check(&c,&changes,false).unwrap();
    }
}

#[test]
fn budget_diagnostics_use_checked_signed_sqlite_counters() {
    let c=fixture();let tracking=Tracking::install(&c).unwrap();
    c.execute("UPDATE temp.__mg_budget SET n=?1",[MAX_CHANGES as i64+1]).unwrap();
    let e=tracking.error(&c,Error::new("storage_unavailable"));
    assert_eq!(e.mcp_size,Some((MAX_CHANGES as u64+1,MAX_CHANGES as u64,"rows")));
    c.execute("UPDATE temp.__mg_budget SET n=0,bytes=?1",[MAX_IMAGE_BYTES as i64+1]).unwrap();
    let e=tracking.error(&c,Error::new("storage_unavailable"));
    assert_eq!(e.mcp_size,Some((MAX_IMAGE_BYTES as u64+1,MAX_IMAGE_BYTES as u64,"bytes")));
    c.execute_batch("UPDATE temp.__mg_budget SET bytes=-1").unwrap();
    assert_eq!(tracking.error(&c,Error::new("storage_unavailable")).code,"unsupported_collection");
    tracking.remove(&c).unwrap();
}

#[test]
fn isolation_requires_rollback_scope_and_preserves_live_schema() {
    let c=fixture();c.execute_batch("CREATE TABLE generated_effect(n); CREATE TRIGGER generated_uploaded AFTER INSERT ON tags BEGIN INSERT INTO generated_effect VALUES(1); END").unwrap();
    let ddl:String=c.query_row("SELECT sql FROM sqlite_schema WHERE name='generated_uploaded'",[],|r|r.get(0)).unwrap();
    let tracking=Tracking::install(&c).unwrap();
    assert!(tracking.isolate(&c).is_err());
    assert_eq!(c.query_row("SELECT sql FROM sqlite_schema WHERE name='generated_uploaded'",[],|r|r.get::<_,String>(0)).unwrap(),ddl);
    c.execute_batch("BEGIN IMMEDIATE").unwrap();tracking.isolate(&c).unwrap();
    c.execute_batch("INSERT INTO tags VALUES('Generated',1,1,NULL)").unwrap();
    assert_eq!(c.query_row("SELECT count(*) FROM generated_effect",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    tracking.deactivate(&c).unwrap();c.execute_batch("ROLLBACK").unwrap();tracking.remove(&c).unwrap();
    assert_eq!(c.query_row("SELECT sql FROM sqlite_schema WHERE name='generated_uploaded'",[],|r|r.get::<_,String>(0)).unwrap(),ddl);
}

#[test]
fn foreign_tag_key_collation_fails_before_tracking_changes_source_schema() {
    let c=fixture();
    c.execute_batch("DROP TABLE tags; CREATE TABLE tags(tag TEXT PRIMARY KEY COLLATE BINARY,usn INTEGER NOT NULL,collapsed BOOLEAN NOT NULL,config BLOB) WITHOUT ROWID;").unwrap();
    assert!(Tracking::install(&c).is_err());
    assert!(!c.prepare("SELECT 1 FROM temp.sqlite_schema WHERE name='__mg_budget'").unwrap().exists([]).unwrap());
    assert_eq!(c.query_row("SELECT count(*) FROM tags",[],|r|r.get::<_,i64>(0)).unwrap(),0);
}
