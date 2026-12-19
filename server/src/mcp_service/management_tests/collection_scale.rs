// SPDX-License-Identifier: MIT
//! M16 through generated OAuth authority and the production tool schemas.
use super::*;
use rusqlite::{Connection, types::ValueRef};
use sha2::{Digest, Sha256};

const OVERDUE: &str = "deck:\"Generated deck\" is:due prop:due<0";
const HISTORY_ROWS: i64 = 150_006;

async fn scale_fixture() -> Fixture {
    let f = Fixture::new(true).await;
    let c = crate::collection::schema::open(&f.path, true).unwrap();
    c.execute_batch(r#"BEGIN IMMEDIATE;
        DELETE FROM revlog; DELETE FROM cards; DELETE FROM notes;
        UPDATE col SET crt=1700000000;
        UPDATE fields SET name='Frequency' WHERE ntid=10 AND ord=0;
        INSERT INTO decks SELECT 2,'Generated other deck',mtime_secs,usn,common,kind FROM decks WHERE id=1;
        WITH RECURSIVE n(id) AS (VALUES(1) UNION ALL SELECT id+1 FROM n WHERE id<23000)
        INSERT INTO notes SELECT id,'generated-'||id,10,0,0,'',
            CAST(CASE WHEN id BETWEEN 20001 AND 20800 THEN id-20000 ELSE id END AS TEXT),
            id,0,0,CASE WHEN id BETWEEN 20001 AND 20800 THEN '' ELSE hex(zeroblob(512)) END
            FROM n WHERE id NOT BETWEEN 20801 AND 20900;
        WITH RECURSIVE n(id) AS (VALUES(1) UNION ALL SELECT id+1 FROM n WHERE id<23000)
        INSERT INTO cards(id,nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data)
        SELECT id,CASE WHEN id BETWEEN 20801 AND 20900 THEN id-800 ELSE id END,
            CASE WHEN id BETWEEN 10001 AND 20900 THEN 1 ELSE 2 END,
            CASE WHEN id BETWEEN 20801 AND 20900 THEN 1 ELSE 0 END,0,0,
            CASE WHEN id<=10000 OR id BETWEEN 20001 AND 20900 THEN 2 ELSE 0 END,
            CASE WHEN id<=10000 OR id BETWEEN 20001 AND 20900 THEN 2 ELSE 0 END,
            CASE WHEN id BETWEEN 20001 AND 20900 THEN 0 ELSE 1000000+id END,
            21,2500,7,1,0,0,0,0,'{"s":21,"d":5,"cd":"generated"}' FROM n;"#).unwrap();
    let mut template = TemplateConfig::default();
    template.q_format = "{{Frequency}}".into();
    template.a_format = "{{FrontSide}}".into();
    let config = ProtoBlob::new(template).to_bytes().into_owned();
    c.execute("UPDATE templates SET config=?1 WHERE ntid=10 AND ord=0", [&config]).unwrap();
    c.execute("INSERT INTO templates VALUES(10,1,'Generated sibling',0,0,?1)", [&config]).unwrap();
    for (key, value) in [("creationOffset", b"0".as_slice()), ("rollover", b"4".as_slice())] {
        c.execute("INSERT INTO config VALUES(?1,0,0,?2)", rusqlite::params![key,value]).unwrap();
    }
    c.execute("WITH RECURSIVE n(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM n WHERE i<?1-1)
        INSERT INTO revlog SELECT ?2+i*90000,(i%23000)+1,0,1+i%4,21,14,2500,10000+i%50*1000,1 FROM n",
        rusqlite::params![HISTORY_ROWS,(crate::accounts::now()-180*86400)*1000]).unwrap();
    c.execute_batch("COMMIT").unwrap();
    crate::collection::schema::checkpoint(&c).unwrap();
    assert_eq!(c.query_row("SELECT count(*) FROM cards", [], |r| r.get::<_,i64>(0)).unwrap(), 23000);
    assert_eq!(c.query_row("SELECT count(*) FROM notes", [], |r| r.get::<_,i64>(0)).unwrap(), 22900);
    assert_eq!(c.query_row("SELECT count(*) FROM cards LEFT JOIN notes ON notes.id=cards.nid WHERE notes.id IS NULL", [], |r| r.get::<_,i64>(0)).unwrap(), 0);
    assert_eq!(c.query_row("SELECT count(*) FROM cards WHERE did=1 AND type=0 AND queue=0", [], |r| r.get::<_,i64>(0)).unwrap(), 10000);
    assert_eq!(c.query_row("SELECT count(*),count(DISTINCT nid) FROM cards WHERE did=1 AND type=2 AND queue=2 AND due=0", [], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).unwrap(), (900,800));
    assert_eq!(c.query_row("SELECT count(*),count(DISTINCT nid) FROM cards JOIN notes ON notes.id=cards.nid WHERE did=1 AND queue=2 AND due=0 AND CAST(flds AS INTEGER)<=500", [], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).unwrap(), (600,500));
    assert_eq!(c.query_row("SELECT count(*) FROM revlog", [], |r| r.get::<_,i64>(0)).unwrap(), HISTORY_ROWS);
    assert!(std::fs::metadata(&f.path).unwrap().len() > 16*1024*1024);
    drop(c);
    f
}

// Stream exact logical content, including opaque columns and SQLite storage
// classes, without the legacy image capture's whole-collection row/byte cap.
fn scale_digest(c: &Connection, sql: &str) -> [u8;32] {
    let mut hash = Sha256::new();
    let mut q = c.prepare(sql).unwrap();
    let columns = q.column_count();
    let mut rows = q.query([]).unwrap();
    while let Some(row) = rows.next().unwrap() {
        hash.update([255]);
        for i in 0..columns {
            match row.get_ref(i).unwrap() {
                ValueRef::Null => hash.update([0]),
                ValueRef::Integer(v) => { hash.update([1]); hash.update(v.to_le_bytes()); }
                ValueRef::Real(v) => { hash.update([2]); hash.update(v.to_bits().to_le_bytes()); }
                ValueRef::Text(v) => { hash.update([3]); hash.update((v.len() as u64).to_le_bytes()); hash.update(v); }
                ValueRef::Blob(v) => { hash.update([4]); hash.update((v.len() as u64).to_le_bytes()); hash.update(v); }
            }
        }
    }
    hash.finalize().into()
}

fn scale_snapshot(c: &Connection) -> Vec<[u8;32]> {
    crate::collection::schema::TABLES.iter()
        .map(|table| scale_digest(c, &format!("SELECT * FROM {table} ORDER BY 1,2"))).collect()
}

fn scale_search(maximum: u64) -> Value {
    json!({"search":OVERDUE,"numeric_fields":[{"field":"Frequency","operator":"<=","value":maximum}]})
}

async fn scale_apply(f: &Fixture, preview: &Value, request: &str) -> Value {
    assert_eq!(preview["status"], "preview");
    assert_eq!(preview["apply_allowed"], true);
    let args = json!({"plan_id":preview["plan_id"],"request_id":request});
    let receipt = f.call("apply_changes", args.clone()).await.ok().expect("scale apply");
    assert_eq!(receipt["status"], "committed");
    assert_eq!(receipt["committed"], true);
    assert_eq!(receipt["effects"], preview["effects"]);
    let c = crate::collection::schema::open(&f.path, false).unwrap();
    let persisted = scale_snapshot(&c);
    assert_eq!(f.call("apply_changes", args).await.ok().unwrap(), receipt);
    assert_eq!(f.call("get_operation", json!({"operation_id":receipt["operation_id"]})).await.ok().unwrap(), receipt);
    assert_eq!(scale_snapshot(&c), persisted, "replay must preserve rows and stamps");
    receipt
}

#[tokio::test]
async fn large_collection_sparse_reads_and_search_writes_persist_and_replay() {
    let f = scale_fixture().await;
    let c = crate::collection::schema::open(&f.path, false).unwrap();
    let before = scale_snapshot(&c);
    let page = f.read("search_cards", json!({"current_deck_id":"1","state":"review","limit":20})).await;
    assert_eq!(page["cards"].as_array().unwrap().iter().map(|r| r["card_id"].clone()).collect::<Vec<_>>(),
        (20001..=20020).map(|id| json!(id.to_string())).collect::<Vec<_>>());
    assert_ne!(page["scan_incomplete"], true);

    let mut args = scale_search(500);
    args["fields"] = json!(["Frequency"]);
    args["numeric_sort_field"] = json!("Frequency");
    args["limit"] = json!(500);
    let page = f.read("search_cards_advanced", args).await;
    let rows = page["cards"].as_array().unwrap();
    let mut expected = Vec::new();
    for frequency in 1..=500 {
        expected.push((frequency, 20000+frequency));
        if frequency<=100 { expected.push((frequency, 20800+frequency)); }
    }
    expected.truncate(500);
    assert_eq!(rows.len(), 500);
    for (row, (frequency, id)) in rows.iter().zip(expected) {
        assert_eq!(row["card_id"], id.to_string());
        assert_eq!(row["note_id"], (20000+frequency).to_string());
        assert_eq!(row["fields"]["Frequency"], frequency.to_string());
    }
    assert_ne!(page["scan_incomplete"], true);
    let counts = f.read("count_cards", json!({"search":"deck:\"Generated deck\"","group_by":"state"})).await;
    assert_eq!(counts["matching_count"], 10900);
    assert_eq!(counts["groups"], json!({"new":10000,"review":900}), "exact per-state deck counts");
    assert_eq!(scale_snapshot(&c), before, "analysis must not modify collection content");

    let cards = scale_digest(&c, "SELECT * FROM cards ORDER BY id");
    let history = scale_digest(&c, "SELECT * FROM revlog ORDER BY id");
    let unrelated_notes = scale_digest(&c, "SELECT * FROM notes WHERE id NOT BETWEEN 20001 AND 20800 ORDER BY id");
    let note_content = scale_digest(&c, "SELECT id,guid,mid,flds,sfld,csum,flags,data FROM notes ORDER BY id");
    let tags = f.call("manage_tags", json!({"mode":"apply","search":scale_search(800),"tags":["scale::tagged"]}))
        .await.ok().expect("800-note search preview");
    assert_eq!(tags["effects"]["selected_targets"], 800);
    assert_eq!(scale_snapshot(&c), before, "tag preview must not apply effects");
    scale_apply(&f, &tags, "generated-scale-tags").await;
    assert_eq!(c.query_row("SELECT count(*) FROM notes WHERE tags=' scale::tagged ' AND id BETWEEN 20001 AND 20800", [], |r| r.get::<_,i64>(0)).unwrap(), 800);
    assert_eq!(scale_digest(&c, "SELECT * FROM notes WHERE id NOT BETWEEN 20001 AND 20800 ORDER BY id"), unrelated_notes);
    assert_eq!(scale_digest(&c, "SELECT id,guid,mid,flds,sfld,csum,flags,data FROM notes ORDER BY id"), note_content);
    assert_eq!(scale_digest(&c, "SELECT * FROM cards ORDER BY id"), cards);
    assert_eq!(scale_digest(&c, "SELECT * FROM revlog ORDER BY id"), history);

    let before_due = scale_snapshot(&c);
    let notes_after_tags = scale_digest(&c, "SELECT * FROM notes ORDER BY id");
    let unrelated_cards = scale_digest(&c, "SELECT * FROM cards WHERE id NOT BETWEEN 20001 AND 20900 ORDER BY id");
    let identities = scale_digest(&c, "SELECT id,nid,did,ord,factor,reps,lapses,left,odue,odid,flags,future FROM cards ORDER BY id");
    let due = f.call("set_due_date", json!({"search":scale_search(800),"days":"1-30","spread":true}))
        .await.ok().expect("900-card search preview");
    assert_eq!(due["effects"]["selected_targets"], 900);
    assert_eq!(scale_snapshot(&c), before_due, "due preview must not apply effects");
    let receipt = scale_apply(&f, &due, "generated-scale-due").await;
    let today = receipt["effects"]["day"]["today"].as_i64().unwrap();
    let distribution = c.prepare("SELECT due,count(*) FROM cards WHERE id BETWEEN 20001 AND 20900 GROUP BY due ORDER BY due").unwrap()
        .query_map([], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).unwrap()
        .collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert_eq!(distribution, (1..=30).map(|day| (today+day,30)).collect::<Vec<_>>());
    assert_eq!(c.query_row("SELECT count(*) FROM cards WHERE id BETWEEN 20001 AND 20900 AND type=2 AND queue=2 AND ivl=21+due AND factor=2500 AND reps=7 AND lapses=1 AND future=X'00FF'", [], |r| r.get::<_,i64>(0)).unwrap(), 900);
    assert_eq!(c.query_row("SELECT count(*) FROM revlog", [], |r| r.get::<_,i64>(0)).unwrap(), HISTORY_ROWS+900);
    assert_eq!(c.query_row("SELECT count(DISTINCT cid) FROM revlog JOIN cards ON cards.id=revlog.cid WHERE revlog.type=4 AND ease=0 AND time=0 AND lastIvl=21 AND revlog.ivl=cards.ivl AND revlog.factor>0 AND cid BETWEEN 20001 AND 20900", [], |r| r.get::<_,i64>(0)).unwrap(), 900);
    let data = c.prepare("SELECT data FROM cards WHERE id BETWEEN 20001 AND 20900").unwrap()
        .query_map([], |r| r.get::<_,String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert!(data.iter().all(|raw| {
        let value: Value = serde_json::from_str(raw).unwrap();
        value["s"].as_f64()==Some(21.0) && value["d"].as_f64()==Some(5.0)
            && value["cd"]=="generated" && value.as_object().unwrap().len()==3
    }));
    assert_eq!(scale_digest(&c, "SELECT * FROM revlog WHERE type=1 ORDER BY id"), history);
    assert_eq!(scale_digest(&c, "SELECT id,nid,did,ord,factor,reps,lapses,left,odue,odid,flags,future FROM cards ORDER BY id"), identities);
    assert_eq!(scale_digest(&c, "SELECT * FROM cards WHERE id NOT BETWEEN 20001 AND 20900 ORDER BY id"), unrelated_cards);
    assert_eq!(scale_digest(&c, "SELECT * FROM notes ORDER BY id"), notes_after_tags);
}

#[tokio::test]
async fn large_collection_search_plan_rejects_equal_count_membership_swap() {
    let f = scale_fixture().await;
    let c = crate::collection::schema::open(&f.path, true).unwrap();
    let before = scale_snapshot(&c);
    let preview = f.call("manage_tags", json!({"mode":"apply","search":scale_search(799),"tags":["scale::stale"]}))
        .await.ok().expect("search preview before membership swap");
    assert_eq!(preview["effects"]["selected_targets"], 799);
    assert_eq!(scale_snapshot(&c), before);
    let count = || c.query_row("SELECT count(DISTINCT nid) FROM cards JOIN notes ON notes.id=cards.nid
        WHERE cards.did=1 AND cards.queue=2 AND cards.due=0 AND CAST(flds AS INTEGER)<=799", [], |r| r.get::<_,i64>(0)).unwrap();
    assert_eq!(count(), 799);
    // Neither row count nor the collection stamp changes. One selected note
    // leaves and another enters; checking only the count cannot detect it.
    c.execute_batch("UPDATE notes SET flds=CASE id WHEN 20799 THEN '800' ELSE '799' END WHERE id IN (20799,20800)").unwrap();
    assert_eq!(count(), 799);
    let swapped = scale_snapshot(&c);
    let result = f.call("apply_changes", json!({"plan_id":preview["plan_id"],"request_id":"generated-scale-stale"})).await;
    assert!(matches!(result, Err(DispatchFailure::Tool(ToolFailure::Conflict))));
    assert_eq!(scale_snapshot(&c), swapped, "stale apply must preserve the swapped collection exactly");
    assert_eq!(c.query_row("SELECT count(*) FROM notes WHERE tags<>''", [], |r| r.get::<_,i64>(0)).unwrap(), 0);
    assert_eq!(c.query_row("SELECT count(*) FROM revlog", [], |r| r.get::<_,i64>(0)).unwrap(), HISTORY_ROWS);
}
