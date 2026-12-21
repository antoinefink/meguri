// SPDX-License-Identifier: MIT
//! Generated timestamp identities through native creation and real management
//! staging, safety capture, domain dispatch, persistence and receipt replay.
use super::*;
use rusqlite::params;
use std::os::unix::fs::OpenOptionsExt;

const GENERATED_ID: i64 = 1_850_000_123_000;

struct GeneratedClock(u64);
impl mcp::WriteRuntime for GeneratedClock {
    fn now_millis(&self) -> Result<i64> { Ok(GENERATED_ID) }
    fn guid_random_u64(&self) -> Result<u64> { Ok(12_345_678 + self.0) }
    fn random_position(&self, _: u32) -> Result<u32> { Ok(1) }
}

async fn created_notes(f: &Fixture, count: usize) -> Vec<Value> {
    let bridge = McpService::new(f.service.clone());
    let mut targets = Vec::new();
    for index in 0..count {
        let a = f.service.mcp_authority(&f.token, true).await.unwrap();
        let input = mcp::CreateInput {
            deck_id: "1".into(), note_type_id: "10".into(),
            fields: mcp::Fields(BTreeMap::from([("action".into(), format!("Generated deletion {index}"))])),
            tags: Some(vec!["Generated::Deletion".into()]),
        };
        // Same native transaction/authority path as create_note, with only its
        // runtime substituted. Do not hand-author the saved note/card/config.
        let created = bridge.execute(a, true, move |backend, path, authority| {
            backend.create_note(path, authority, input, &GeneratedClock(index as u64))
        }).await.unwrap();
        assert_eq!(created.note_id, (GENERATED_ID + index as i64).to_string());
        let read = f.read("search_notes", json!({"note_id":created.note_id})).await;
        assert_eq!(read["notes"][0]["revision"], created.revision);
        let c = crate::collection::schema::open(&f.path, false).unwrap();
        let cards = c.prepare("SELECT id FROM cards WHERE nid=?1 ORDER BY id").unwrap()
            .query_map([GENERATED_ID + index as i64], |r| r.get::<_,i64>(0)).unwrap()
            .collect::<rusqlite::Result<Vec<_>>>().unwrap();
        assert_eq!(cards, vec![GENERATED_ID + index as i64]);
        assert_eq!(c.query_row("SELECT val FROM config WHERE key='nextPos'", [], |r| r.get::<_,Vec<u8>>(0)).unwrap(),
            (3 + index).to_string().into_bytes());
        targets.push(json!({"note_id":created.note_id,"revision":created.revision,"card_ids":[created.note_id]}));
    }
    targets
}

async fn binding(f: &Fixture) -> Binding {
    let a = f.service.mcp_authority(&f.token, false).await.unwrap();
    Binding { context: Context { account: a.account_id().into(),
        publication: a.publication_context(f.path.parent().unwrap().file_name().unwrap().to_str().unwrap()) },
        grant: a.grant_id().into() }
}

fn journal(f: &Fixture) -> Journal {
    Journal::open(&f.service.metadata.owner().state().join("mcp-operations.sqlite")).unwrap()
}

fn state_at(path: &Path) -> String {
    let c = crate::collection::schema::open(path, false).unwrap();
    mcp::tokens::shape(&mg::images::capture(&c).unwrap()).unwrap()
}

async fn preview(f: &Fixture, targets: &[Value], wrapped: bool) -> Value {
    let before = f.state();
    let arguments = json!({"notes":targets});
    let result = if wrapped {
        f.call("preview_changes", json!({"action":"delete_notes","arguments":arguments})).await
    } else { f.call("delete_notes", arguments).await };
    let result = result.ok().expect("generated equal-ID deletion preview");
    assert_eq!(result["status"], "preview");
    assert_eq!(result["apply_allowed"], true);
    assert_eq!(result["safety_capture_required"], true);
    assert_eq!(result["backup_retained"], true);
    assert_eq!(result["recovery_source"], "safety_point");
    assert_eq!(result["undo_supported"], false);
    assert_eq!(result["full_sync_required"], false);
    assert_eq!(f.state(), before);
    result
}

#[tokio::test]
async fn equal_timestamp_note_card_deletion_captures_typed_graves_and_survives_restart() {
    for (count, prior_graves) in [(1, false), (1, true), (2, false), (2, true)] {
        let f = Fixture::new(true).await;
        let targets = created_notes(&f, count).await;
        if prior_graves {
            let c = crate::collection::schema::open(&f.path, true).unwrap();
            for index in 0..count {
                let id = GENERATED_ID + index as i64;
                for kind in [0, 1, 2] {
                    c.execute("INSERT INTO graves VALUES(?1,?2,-1)", params![id,kind]).unwrap();
                }
                c.execute("INSERT INTO revlog VALUES(?1,?2,0,3,7,3,2500,100,1)", params![id+100,id]).unwrap();
            }
        }
        let before = f.state();
        let wrapped = preview(&f, &targets, true).await;
        let named = preview(&f, &targets, false).await;
        assert_eq!(wrapped["effects"], named["effects"]);
        let ids = targets.iter().map(|n| n["note_id"].clone()).collect::<Vec<_>>();
        let effects = &wrapped["effects"];
        assert_eq!(effects["changed"], count);
        assert_eq!(effects["unchanged"], 0);
        assert_eq!(effects["deleted_note_ids"], json!(ids));
        assert_eq!(effects["deleted_card_ids"], json!(ids));
        assert_eq!(effects["affected"]["note_ids"], json!(ids));
        assert_eq!(effects["affected"]["card_ids"], json!(ids));
        assert_eq!(effects["losses"]["review_history_deleted"], 0);
        assert_eq!(effects["losses"]["scheduling_card_ids"], json!(ids));
        for (index, target) in targets.iter().enumerate() {
            assert_eq!(effects["readback"][index], json!({"note_id":target["note_id"],"deleted":true,"card_ids":target["card_ids"]}));
        }
        let b = binding(&f).await;
        let plan = journal(&f).plan(&b, wrapped["plan_id"].as_str().unwrap()).unwrap();
        assert_eq!(plan.changes.iter().filter(|ch| ch.layout.table == "graves").count(), count*2);
        assert!(!plan.changes.iter().any(|ch| ch.layout.table == "revlog"));
        let usn: i64 = crate::collection::schema::open(&f.path, false).unwrap()
            .query_row("SELECT usn FROM col", [], |r| r.get(0)).unwrap();
        for index in 0..count {
            for kind in [0, 1] {
                let key = vec![mg::images::Atom::Integer(GENERATED_ID + index as i64), mg::images::Atom::Integer(kind)];
                let change = plan.changes.iter().find(|ch| ch.layout.table == "graves" && ch.key == key).unwrap();
                assert_eq!(change.before.is_some(), prior_graves);
                assert_eq!(change.after.as_ref().unwrap(), &vec![key[0].clone(),key[1].clone(),mg::images::Atom::Integer(usn)]);
            }
        }
        // Inspect the actual retained full collection, including native-created
        // metadata, rather than a manually attached safety witness.
        let (safety_path, _) = f.safety_path().await;
        let safety = rusqlite::Connection::open(safety_path).unwrap();
        let bytes: Vec<u8> = safety.query_row("SELECT collection FROM points WHERE id=?1",
            [wrapped["recovery"]["point_id"].as_str().unwrap()], |r| r.get(0)).unwrap();
        drop(safety);
        let captured = f._dir.path().join("generated-deletion-safety.anki2");
        let mut file = std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&captured).unwrap();
        std::io::Write::write_all(&mut file, &bytes).unwrap();
        drop(file);
        assert_eq!(state_at(&captured), before);
        let receipt = f.commit(&wrapped, "generated-equal-id-delete").await;
        assert_eq!(receipt["recovery_source"], "safety_point");
        let after = f.state();
        let c = crate::collection::schema::open(&f.path, false).unwrap();
        for index in 0..count {
            let id = GENERATED_ID + index as i64;
            assert!(!c.prepare("SELECT 1 FROM notes WHERE id=?1").unwrap().exists([id]).unwrap());
            assert!(!c.prepare("SELECT 1 FROM cards WHERE id=?1").unwrap().exists([id]).unwrap());
            let graves = c.prepare("SELECT type,usn FROM graves WHERE oid=?1 ORDER BY type").unwrap()
                .query_map([id], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).unwrap()
                .collect::<rusqlite::Result<Vec<_>>>().unwrap();
            let mut expected = vec![(0,usn),(1,usn)];
            if prior_graves { expected.push((2,-1)); }
            assert_eq!(graves, expected);
            assert_eq!(c.query_row("SELECT count(*) FROM revlog WHERE cid=?1", [id], |r| r.get::<_,i64>(0)).unwrap(), i64::from(prior_graves));
        }
        assert_eq!(c.query_row("SELECT count(*) FROM notes WHERE id=1", [], |r| r.get::<_,i64>(0)).unwrap(), 1);
        drop(c);
        // Release all owners, then reopen the real service/journal and replay.
        let Fixture { _dir, service, browser, token, path } = f;
        drop(service);
        let root = DataRoot::acquire(&_dir.path().join("owner"), false).unwrap();
        let service = Service::open(root, crate::Config::new(ORIGIN, "127.0.0.1:0".parse().unwrap()).unwrap()).await.unwrap();
        let f = Fixture { _dir, service, browser, token, path };
        assert_eq!(f.state(), after);
        assert_eq!(f.call("apply_changes", json!({"plan_id":wrapped["plan_id"],"request_id":"generated-equal-id-delete"})).await.ok().expect("generated deletion replay after restart"), receipt);
        assert_eq!(f.call("get_operation", json!({"operation_id":receipt["operation_id"]})).await.ok().expect("generated deletion receipt after restart"), receipt);
        assert_eq!(f.state(), after);
        assert_eq!(f.service.temp.used(), 0);
    }
}

#[tokio::test]
async fn equal_timestamp_deletion_failed_target_leaves_preview_and_apply_unchanged() {
    for count in [1, 2] {
        let f = Fixture::new(true).await;
        let targets = created_notes(&f, count).await;
        let before = f.state();
        let revision = f.revision().await;
        for failure in ["revision", "card_ids", "note_id"] {
            let mut bad = targets.clone();
            let last = bad.last_mut().unwrap();
            match failure {
                "revision" => last["revision"] = json!("generated-stale-revision"),
                "card_ids" => last["card_ids"] = json!(["1850000999999"]),
                _ => last["note_id"] = json!("1850000999999"),
            }
            let result = f.call("preview_changes", json!({"action":"delete_notes","arguments":{"notes":bad}})).await;
            assert!(matches!(result, Err(DispatchFailure::Tool(ToolFailure::Conflict))), "{failure}: expected conflict");
            assert_eq!(f.state(), before);
            assert_eq!(f.revision().await, revision);
        }
        assert_eq!(f.call("list_operations", json!({})).await.ok().expect("operations after refused previews")["operations"], json!([]));
        let p = preview(&f, &targets, true).await;
        // Simulate a changed target without advancing collection stamps: the
        // exact preimage check must protect the first target of a two-note batch.
        let c = crate::collection::schema::open(&f.path, true).unwrap();
        let edited = crate::collection::notes::derive_values("Generated intervening edit", 0);
        c.execute("UPDATE notes SET flds=?2,sfld=?3,csum=?4 WHERE id=?1",
            params![GENERATED_ID + count as i64 - 1,edited.fields,edited.sort_field,edited.checksum]).unwrap();
        drop(c);
        assert_eq!(f.revision().await, revision);
        let changed = f.state();
        let result = f.call("apply_changes", json!({"plan_id":p["plan_id"],"request_id":"generated-stale-delete"})).await;
        assert!(matches!(result, Err(DispatchFailure::Tool(ToolFailure::Conflict))), "stale deletion apply must conflict");
        assert_eq!(f.state(), changed);
        assert_eq!(f.revision().await, revision);
        let j = journal(&f);
        let b = binding(&f).await;
        assert!(j.replay(&b, "generated-stale-delete").unwrap().is_none());
        assert!(j.plan(&b, p["plan_id"].as_str().unwrap()).is_ok());
        assert_eq!(f.call("list_operations", json!({})).await.ok().expect("operations after refused apply")["operations"], json!([]));
        assert_eq!(f.service.temp.used(), 0);
    }
}
