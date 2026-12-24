// SPDX-License-Identifier: MIT
use super::*;
use std::{fs::OpenOptions,os::unix::fs::OpenOptionsExt};
fn collection()->(tempfile::TempDir,std::path::PathBuf) {
    let t=tempfile::tempdir().unwrap();let p=t.path().join("collection.anki2");
    OpenOptions::new().write(true).create_new(true).mode(0o600).open(&p).unwrap();
    crate::collection::schema::create_blank(&p,1_800_000_000,1_800_000_000_000).unwrap();
    let c=crate::collection::schema::open(&p,true).unwrap();
    c.execute_batch("INSERT INTO cards VALUES(101,11,1,0,100,0,0,0,1,0,2500,0,0,0,0,0,0,'{}'); CREATE TRIGGER hostile_uploaded AFTER UPDATE ON cards BEGIN SELECT RAISE(FAIL,'uploaded program executed'); END;").unwrap();
    (t,p)
}
#[test]
fn point_capture_keeps_uploaded_programs_disabled_and_preserves_opaque_bytes() {
    let (_t,p)=collection();let mut c=crate::collection::schema::open_mcp(&p,true).unwrap();
    let capture=Capture::install(&c).unwrap();let tx=c.transaction().unwrap();
    tx.execute("UPDATE cards SET flags=3,data=?1 WHERE id=101",["{\"future\":\"opaque\",\"s\":2}"]).unwrap();
    let changes=capture.changes(&tx).unwrap();assert_eq!(changes.len(),1);assert_eq!(changes[0].layout.table,"cards");
    assert!(matches!(&changes[0].after.as_ref().unwrap()[17],history::Atom::Text(b) if b==b"{\"future\":\"opaque\",\"s\":2}"));
    assert!(c_is_exact(&tx,&changes));tx.commit().unwrap();
    assert_eq!(c.query_row("SELECT count(*) FROM sqlite_schema WHERE name='hostile_uploaded'",[],|r|r.get::<_,i64>(0)).unwrap(),1);
}
fn c_is_exact(c:&Connection,changes:&[history::Change])->bool {history::check(c,changes,true).is_ok() && history::check(c,changes,false).is_err()}
#[test]
fn durable_intent_reconciles_both_commit_boundaries_and_fences_ambiguity() {
    for committed in [false,true] {
        let (t,p)=collection();let journal_path=t.path().join("study.sqlite");let journal=recovery::Journal::open(&journal_path).unwrap();
        let mut c=crate::collection::schema::open_mcp(&p,true).unwrap();let capture=Capture::install(&c).unwrap();let tx=c.transaction().unwrap();
        tx.execute("UPDATE cards SET flags=4 WHERE id=101",[]).unwrap();
        super::super::write::Stamps::read(&tx,1_800_000_000_010).unwrap().save(&tx).unwrap();
        let changes=capture.changes(&tx).unwrap();let digest=crate::crypto::digest(b"request");
        journal.prepare("generated-account","generation","answer",&digest,1_800_000_000_010,changes,json!({"result":"accepted"})).unwrap();
        assert_eq!(recovery::check(&journal_path,"generated-account").unwrap_err().code,"storage_unavailable");
        if committed {tx.commit().unwrap();}else{tx.rollback().unwrap();}drop(c);drop(journal);
        let journal=recovery::Journal::open(&journal_path).unwrap();let c=crate::collection::schema::open_mcp(&p,false).unwrap();
        journal.reconcile(&c,"generated-account","generation").unwrap();
        assert!(recovery::check(&journal_path,"generated-account").is_ok());
        let replay=journal.replay("generated-account","generation","answer",&digest).unwrap();
        assert_eq!(replay.is_some(),committed);
        if committed {
            assert_eq!(replay.unwrap()["result"],"accepted");
            assert_eq!(journal.replay("generated-account","generation","answer",&crate::crypto::digest(b"different")).unwrap_err().code,"invalid_request");
            assert_eq!(journal.replay("generated-account","replacement","answer",&digest).unwrap_err().code,"generation_changed");
        }
    }
    let (t,p)=collection();let journal_path=t.path().join("study.sqlite");let journal=recovery::Journal::open(&journal_path).unwrap();
    let mut c=crate::collection::schema::open_mcp(&p,true).unwrap();let capture=Capture::install(&c).unwrap();let tx=c.transaction().unwrap();
    tx.execute("UPDATE cards SET flags=4 WHERE id=101",[]).unwrap();let changes=capture.changes(&tx).unwrap();
    journal.prepare("generated-account","generation","answer",&crate::crypto::digest(b"request"),1_800_000_000_010,changes,json!({"result":"accepted"})).unwrap();tx.commit().unwrap();
    // Synthetic corruption after a simulated crash must remain fenced, never replay.
    c.execute("UPDATE cards SET flags=5 WHERE id=101",[]).unwrap();
    assert!(journal.reconcile(&c,"generated-account","generation").is_err());
    assert!(recovery::check(&journal_path,"generated-account").is_err());
}
#[test]
fn receipt_capacity_does_not_evict_unexpired_outcomes_and_account_purge_is_private() {
    let t=tempfile::tempdir().unwrap();let p=t.path().join("study.sqlite");let journal=recovery::Journal::open(&p).unwrap();
    let c=Connection::open(&p).unwrap();let now=1_800_000_000_000;
    c.execute("INSERT INTO study_receipts VALUES('full','generation','held',X'00',?1,0,?2)",rusqlite::params![now," ".repeat(16*1024*1024)]).unwrap();
    assert_eq!(journal.prepare("full","generation","new",b"digest",now,vec![],Value::Null).unwrap_err().code,"storage_unavailable");
    assert_eq!(c.query_row("SELECT count(*) FROM study_receipts WHERE id='held'",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    journal.prepare("other","generation","kept",b"digest",now,vec![],Value::Null).unwrap();journal.complete("other","generation","kept",&Value::Null).unwrap();
    drop(c);drop(journal);recovery::purge(&p,"full").unwrap();
    assert_eq!(recovery::Journal::open(&p).unwrap().replay("other","generation","kept",b"digest").unwrap(),Some(Value::Null));
}
#[test]
fn raw_schemas_refuse_duplicate_nested_members_and_wire_drift() {
    for (name,bytes) in [
        ("answer",br#"{"session_id":"s","minutes_west":0,"answer_id":"a","card_id":"c","state_token":"t","render_key":"r","rating":"good","rating":"easy","answered_at":1,"taken_milliseconds":1}"#.as_slice()),
        ("action",br#"{"session_id":"s","action_id":"a","action":{"kind":"flag","card_id":"c","flag":1,"flag":2}}"#.as_slice()),
        ("custom",br#"{"deck_id":"1","custom":{"kind":"practice"},"minutes_west":0}"#.as_slice()),
        ("refresh",br#"{"session_id":"s","shown_card_id":null}"#.as_slice()),
        ("settings",br#"{"changes":{"show_play_buttons":null}}"#.as_slice()),
    ] {assert_eq!(Request::parse(name,bytes).err().unwrap().code,"invalid_request");}
}
