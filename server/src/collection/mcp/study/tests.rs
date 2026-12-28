// SPDX-License-Identifier: MIT
use super::*;
use std::{fs::OpenOptions, os::unix::fs::OpenOptionsExt};
fn collection() -> (tempfile::TempDir, std::path::PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("collection.anki2");
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&p)
        .unwrap();
    crate::collection::schema::create_blank(&p, 1_800_000_000, 1_800_000_000_000).unwrap();
    let c = crate::collection::schema::open(&p, true).unwrap();
    c.execute_batch("INSERT INTO cards VALUES(101,11,1,0,100,0,0,0,1,0,2500,0,0,0,0,0,0,'{}'); CREATE TRIGGER hostile_uploaded AFTER UPDATE ON cards BEGIN SELECT RAISE(FAIL,'uploaded program executed'); END;").unwrap();
    (t, p)
}
#[test]
fn point_capture_keeps_uploaded_programs_disabled_and_preserves_opaque_bytes() {
    let (_t, p) = collection();
    let mut c = crate::collection::schema::open_mcp(&p, true).unwrap();
    let capture = Capture::install(&c).unwrap();
    let tx = c.transaction().unwrap();
    tx.execute(
        "UPDATE cards SET flags=3,data=?1 WHERE id=101",
        ["{\"future\":\"opaque\",\"s\":2}"],
    )
    .unwrap();
    let changes = capture.changes(&tx).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].layout.table, "cards");
    assert!(
        matches!(&changes[0].after.as_ref().unwrap()[17],history::Atom::Text(b) if b==b"{\"future\":\"opaque\",\"s\":2}")
    );
    assert!(c_is_exact(&tx, &changes));
    tx.commit().unwrap();
    assert_eq!(
        c.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name='hostile_uploaded'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
}
fn c_is_exact(c: &Connection, changes: &[history::Change]) -> bool {
    history::check(c, changes, true).is_ok() && history::check(c, changes, false).is_err()
}
#[test]
fn durable_intent_reconciles_both_commit_boundaries_and_fences_ambiguity() {
    for committed in [false, true] {
        let (t, p) = collection();
        let journal_path = t.path().join("study.sqlite");
        let journal = recovery::Journal::open(&journal_path).unwrap();
        let mut c = crate::collection::schema::open_mcp(&p, true).unwrap();
        let capture = Capture::install(&c).unwrap();
        let tx = c.transaction().unwrap();
        tx.execute("UPDATE cards SET flags=4 WHERE id=101", [])
            .unwrap();
        super::super::write::Stamps::read(&tx, 1_800_000_000_010)
            .unwrap()
            .save(&tx)
            .unwrap();
        let changes = capture.changes(&tx).unwrap();
        let digest = crate::crypto::digest(b"request");
        journal
            .prepare(
                "generated-account",
                "generation",
                "answer",
                &digest,
                1_800_000_000_010,
                changes,
                json!({"result":"accepted"}),
            )
            .unwrap();
        assert_eq!(
            recovery::check(&journal_path, "generated-account")
                .unwrap_err()
                .code,
            "storage_unavailable"
        );
        if committed {
            tx.commit().unwrap();
        } else {
            tx.rollback().unwrap();
        }
        drop(c);
        drop(journal);
        let journal = recovery::Journal::open(&journal_path).unwrap();
        let c = crate::collection::schema::open_mcp(&p, false).unwrap();
        journal
            .reconcile(&c, "generated-account", "generation")
            .unwrap();
        assert!(recovery::check(&journal_path, "generated-account").is_ok());
        let replay = journal
            .replay("generated-account", "generation", "answer", &digest)
            .unwrap();
        assert_eq!(replay.is_some(), committed);
        if committed {
            assert_eq!(replay.unwrap()["result"], "accepted");
            assert_eq!(
                journal
                    .replay(
                        "generated-account",
                        "generation",
                        "answer",
                        &crate::crypto::digest(b"different")
                    )
                    .unwrap_err()
                    .code,
                "invalid_request"
            );
            assert_eq!(
                journal
                    .replay("generated-account", "replacement", "answer", &digest)
                    .unwrap_err()
                    .code,
                "generation_changed"
            );
        }
    }
    let (t, p) = collection();
    let journal_path = t.path().join("study.sqlite");
    let journal = recovery::Journal::open(&journal_path).unwrap();
    let mut c = crate::collection::schema::open_mcp(&p, true).unwrap();
    let capture = Capture::install(&c).unwrap();
    let tx = c.transaction().unwrap();
    tx.execute("UPDATE cards SET flags=4 WHERE id=101", [])
        .unwrap();
    let changes = capture.changes(&tx).unwrap();
    journal
        .prepare(
            "generated-account",
            "generation",
            "answer",
            &crate::crypto::digest(b"request"),
            1_800_000_000_010,
            changes,
            json!({"result":"accepted"}),
        )
        .unwrap();
    tx.commit().unwrap();
    // Synthetic corruption after a simulated crash must remain fenced, never replay.
    c.execute("UPDATE cards SET flags=5 WHERE id=101", [])
        .unwrap();
    assert!(
        journal
            .reconcile(&c, "generated-account", "generation")
            .is_err()
    );
    assert!(recovery::check(&journal_path, "generated-account").is_err());
}
#[test]
fn receipt_capacity_does_not_evict_unexpired_outcomes_and_account_purge_is_private() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("study.sqlite");
    let journal = recovery::Journal::open(&p).unwrap();
    let c = Connection::open(&p).unwrap();
    let now = 1_800_000_000_000;
    c.execute(
        "INSERT INTO study_receipts VALUES('full','generation','held',X'00',?1,0,?2)",
        rusqlite::params![now, " ".repeat(16 * 1024 * 1024)],
    )
    .unwrap();
    assert_eq!(
        journal
            .prepare(
                "full",
                "generation",
                "new",
                b"digest",
                now,
                vec![],
                Value::Null
            )
            .unwrap_err()
            .code,
        "storage_unavailable"
    );
    assert_eq!(
        c.query_row(
            "SELECT count(*) FROM study_receipts WHERE id='held'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
    journal
        .prepare(
            "other",
            "generation",
            "kept",
            b"digest",
            now,
            vec![],
            Value::Null,
        )
        .unwrap();
    journal
        .complete("other", "generation", "kept", &Value::Null)
        .unwrap();
    drop(c);
    drop(journal);
    recovery::purge(&p, "full").unwrap();
    assert_eq!(
        recovery::Journal::open(&p)
            .unwrap()
            .replay("other", "generation", "kept", b"digest")
            .unwrap(),
        Some(Value::Null)
    );
    let c = Connection::open(&p).unwrap();
    assert_eq!(
        c.query_row(
            "SELECT count(*) FROM study_receipts WHERE account='full'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}
#[test]
fn idle_checkpoints_reclaim_expired_receipt_wal_and_preserve_pending_intents() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("study.sqlite");
    let wal = p.with_file_name("study.sqlite-wal");
    let payload = "generated receipt bytes ".repeat(4096);
    let mut stamp = 1_800_000_000_000;
    let journal = recovery::Journal::open(&p).unwrap();
    journal
        .prepare(
            "pending",
            "generation",
            "unresolved",
            b"pending digest",
            stamp,
            vec![],
            json!(payload),
        )
        .unwrap();
    let c = Connection::open(&p).unwrap();
    let pending: String = c
        .query_row("SELECT body FROM study_receipts WHERE pending=1", [], |r| {
            r.get(0)
        })
        .unwrap();
    drop(c);
    drop(journal);
    for cycle in 0..3 {
        let journal = recovery::Journal::open(&p).unwrap();
        let mut last = String::new();
        for n in 0..8 {
            stamp += 86_400_001;
            last = format!("generated-{cycle}-{n}");
            journal
                .prepare(
                    "completed",
                    "generation",
                    &last,
                    b"digest",
                    stamp,
                    vec![],
                    json!(payload),
                )
                .unwrap();
            journal
                .complete(
                    "completed",
                    "generation",
                    &last,
                    &json!({"result":"accepted"}),
                )
                .unwrap();
        }
        let c = Connection::open(&p).unwrap();
        assert_eq!(
            c.query_row("SELECT count(*) FROM study_receipts", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            2
        );
        drop(c);
        drop(journal);
        // Request opens, expiry, and even the last request close leave WAL work
        // for maintenance; a small logical receipt set alone cannot bound it.
        assert!(std::fs::metadata(&wal).unwrap().len() > payload.len() as u64);
        recovery::maintain(&p).unwrap();
        assert_eq!(std::fs::metadata(&wal).unwrap().len(), 0);
        let journal = recovery::Journal::open(&p).unwrap();
        assert_eq!(
            journal
                .replay("completed", "generation", &last, b"digest")
                .unwrap(),
            Some(json!({"result":"accepted"}))
        );
        assert_eq!(
            recovery::check(&p, "pending").unwrap_err().code,
            "storage_unavailable"
        );
        let c = Connection::open(&p).unwrap();
        assert_eq!(
            c.query_row("SELECT body FROM study_receipts WHERE pending=1", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            pending
        );
        drop(c);
        drop(journal);
    }
}
#[test]
fn idle_checkpoint_defers_to_readers_and_writers_without_resolving_receipts() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("study.sqlite");
    recovery::maintain(&p).unwrap();
    assert!(!p.exists());
    let journal = recovery::Journal::open(&p).unwrap();
    let c = Connection::open(&p).unwrap();
    c.busy_timeout(std::time::Duration::ZERO).unwrap();
    c.execute_batch("BEGIN").unwrap();
    assert_eq!(
        c.query_row("SELECT count(*) FROM study_receipts", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    journal
        .prepare(
            "pending",
            "generation",
            "unresolved",
            b"digest",
            1_800_000_000_000,
            vec![],
            Value::Null,
        )
        .unwrap();
    assert!(recovery::maintain(&p).is_err());
    c.execute_batch("ROLLBACK; BEGIN IMMEDIATE").unwrap();
    assert!(recovery::maintain(&p).is_err());
    c.execute_batch("ROLLBACK").unwrap();
    recovery::maintain(&p).unwrap();
    assert_eq!(
        c.query_row(
            "SELECT count(*) FROM study_receipts WHERE pending=1",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
    assert_eq!(
        journal
            .replay("pending", "generation", "unresolved", b"digest")
            .unwrap_err()
            .code,
        "storage_unavailable"
    );
    assert_eq!(
        recovery::check(&p, "pending").unwrap_err().code,
        "storage_unavailable"
    );
}
#[test]
fn raw_schemas_refuse_duplicate_nested_members_and_wire_drift() {
    for (name,bytes) in [
        ("answer",br#"{"session_id":"s","minutes_west":0,"answer_id":"a","card_id":"c","state_token":"t","render_key":"r","rating":"good","rating":"easy","answered_at":1,"taken_milliseconds":1}"#.as_slice()),
        ("action",br#"{"session_id":"s","action_id":"a","action":{"kind":"flag","card_id":"c","flag":1,"flag":2}}"#.as_slice()),
        ("custom",br#"{"generation":"g","deck_id":"1","custom":{"kind":"practice"},"minutes_west":0}"#.as_slice()),
        ("custom",br#"{"generation":"g","action_id":"a","deck_id":"1","custom":{"kind":"practice","extra":true},"minutes_west":0}"#.as_slice()),
        ("custom",br#"{"generation":"g","action_id":"a","deck_id":"1","custom":{"kind":"practice","kind":"practice"},"minutes_west":0}"#.as_slice()),
        ("refresh",br#"{"session_id":"s","shown_card_id":null}"#.as_slice()),
        ("settings",br#"{"changes":{"show_play_buttons":null}}"#.as_slice()),
    ] {assert_eq!(Request::parse(name,bytes).err().unwrap().code,"invalid_request");}
}

// Exercise the real metadata/collection adapter with generated accounts and
// schema-18 rows. No caller-supplied recovery scope is used for pending grades.
struct StudyAccount {
    service: std::sync::Arc<crate::Service>,
    actor: crate::accounts::BrowserAuthority,
    _temp: tempfile::TempDir,
}
impl StudyAccount {
    async fn new() -> Self {
        use meguri_model::proto::{
            ProtoBlob,
            deck::{DeckCommon, DeckKind, DeckKindMessage, NormalDeck},
            deck_config::DeckConfigMessage,
            notetype::{FieldConfig, NotetypeConfig, TemplateConfig},
        };
        use rusqlite::params;
        let temp = tempfile::tempdir().unwrap();
        let mut root = crate::DataRoot::acquire(&temp.path().join("owner"), true).unwrap();
        root.init().unwrap();
        let setup = std::fs::read_to_string(root.setup_file()).unwrap();
        let service = crate::Service::open(
            root,
            crate::Config::new("https://example.test", "127.0.0.1:0".parse().unwrap()).unwrap(),
        ).await.unwrap();
        let account = service.claim(
            "127.0.0.1".parse().unwrap(), "setup", setup.trim().into(),
            "study.member", "synthetic study password".into(),
        ).await.unwrap();
        let root = service.metadata.owner();
        let c = crate::collection::schema::open(&root.collection_path(&account.id).unwrap(), true).unwrap();
        let mut normal = NormalDeck::default();
        normal.config_id = 1;
        c.execute("INSERT INTO decks VALUES(1,'Generated deck',0,0,?1,?2)", params![
            ProtoBlob::new(DeckCommon::default()).to_bytes().into_owned(),
            ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned(),
        ]).unwrap();
        c.execute("INSERT INTO deck_config VALUES(1,'Generated preset',0,0,?1)", [
            ProtoBlob::new(DeckConfigMessage::builtin_defaults()).to_bytes().into_owned(),
        ]).unwrap();
        c.execute("INSERT INTO notetypes VALUES(10,'Generated type',0,0,?1)", [
            ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned(),
        ]).unwrap();
        c.execute("INSERT INTO fields VALUES(10,0,'Prompt',?1)", [
            ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned(),
        ]).unwrap();
        let mut template = TemplateConfig::default();
        template.q_format = "{{Prompt}}".into();
        template.a_format = "{{FrontSide}}".into();
        c.execute("INSERT INTO templates VALUES(10,0,'Generated card',0,0,?1)", [
            ProtoBlob::new(template).to_bytes().into_owned(),
        ]).unwrap();
        for (card, note) in [(101, 11), (102, 12)] {
            c.execute("INSERT INTO notes VALUES(?1,?2,10,0,0,'','Generated prompt','Generated prompt',0,0,'')", params![note, format!("generated-{note}")]).unwrap();
            c.execute("INSERT INTO cards VALUES(?1,?2,1,0,0,0,0,0,?1,0,2500,0,0,0,0,0,0,'{}')", params![card, note]).unwrap();
        }
        for (key, value) in [("fsrs", json!(true)), ("loadBalancerEnabled", json!(false)), ("creationOffset", json!(0))] {
            c.execute("INSERT INTO config VALUES(?1,0,0,?2) ON CONFLICT(key) DO UPDATE SET val=excluded.val", params![key, serde_json::to_vec(&value).unwrap()]).unwrap();
        }
        drop(c);
        let (_, token) = service.browser_login(
            "127.0.0.1".parse().unwrap(), "study.member", "synthetic study password".into(),
        ).await.unwrap();
        let actor = service.browser_authority(&token).await.unwrap();
        Self { service, actor, _temp: temp }
    }
    async fn sign_in(&self) -> crate::accounts::BrowserAuthority {
        let (_, token) = self.service.browser_login(
            "127.0.0.1".parse().unwrap(), "study.member", "synthetic study password".into(),
        ).await.unwrap();
        self.service.browser_authority(&token).await.unwrap()
    }
    async fn call(&self, actor: &crate::accounts::BrowserAuthority, name: &str, body: Value) -> Result<Value> {
        let request = Request::parse(name, &serde_json::to_vec(&body).unwrap())?;
        match self.service.study(actor.clone(), actor.identity().id.clone(), request).await? {
            crate::accounts::study::Output::Json(value) => Ok(value),
            _ => panic!("expected study JSON"),
        }
    }
    async fn start(&self) -> Value {
        let overview = self.call(&self.actor, "overview", json!({"minutes_west":0})).await.unwrap();
        self.call(&self.actor, "start", json!({"generation":overview["generation"],"scope":{"deck_id":"1"},"minutes_west":0})).await.unwrap()
    }
    async fn expire(&self) {
        let hash = self.actor.hash;
        self.service.metadata.run(move |c| {
            c.execute("UPDATE credentials SET expires_at=unixepoch()-1 WHERE hash=?1", [hash.as_slice()])?;
            Ok(())
        }).await.unwrap();
    }
    fn retained(&self) -> Session {
        self.service.study_sessions.lock().unwrap().get(&self.actor.identity().id).unwrap().clone()
    }
    fn rows(&self) -> Vec<Vec<Vec<rusqlite::types::Value>>> {
        let root = self.service.metadata.owner();
        let c = crate::collection::schema::open_mcp(&root.collection_path(&self.actor.identity().id).unwrap(), false).unwrap();
        ["col", "config", "cards", "revlog", "decks", "notes", "tags"]
            .into_iter().map(|table| {
                let mut q = c.prepare(&format!("SELECT * FROM {table} ORDER BY 1")).unwrap();
                let columns = q.column_count();
                q.query_map([], |r| (0..columns).map(|i| r.get(i)).collect::<rusqlite::Result<Vec<_>>>())
                    .unwrap().map(|r| r.unwrap()).collect()
            }).collect()
    }
}
fn pending_answer(started: &Value, id: &str) -> Value {
    let card = &started["head"]["cards"][0];
    assert!(card["card_id"].is_string());
    json!({"session_id":started["session_id"],"minutes_west":0,"answer_id":id,
        "card_id":card["card_id"],"state_token":card["state_token"],"render_key":card["render_key"],
        "rating":"good","answered_at":started["head"]["server_now"],"taken_milliseconds":1000})
}

#[tokio::test]
async fn expired_same_account_pending_grade_rebuilds_binding_queue_and_history_then_replays() {
    let h = StudyAccount::new().await;
    let started = h.start().await;
    let first = h.call(&h.actor, "answer", pending_answer(&started, "first-grade")).await.unwrap();
    assert_eq!(first["result"], "accepted");
    let old = h.retained();
    assert_eq!(old.undo.len(), 1);
    assert_eq!(old.totals.answers, 1);
    assert!(old.queue.is_some());
    let pending = pending_answer(&first, "pending-grade");
    h.expire().await;
    let actor = h.sign_in().await;
    let recovered = h.call(&actor, "answer", pending.clone()).await.unwrap();
    assert_eq!(recovered["result"], "accepted");
    let fresh = h.retained();
    assert_ne!(fresh.id, old.id);
    assert_eq!(fresh.sign_in, actor.hash);
    assert_eq!(fresh.scope, old.scope);
    assert!(fresh.queue.is_some());
    assert_eq!(fresh.totals.answers, 1);
    assert_eq!(fresh.undo.len(), 1);
    assert!(fresh.redo.is_empty());
    assert_ne!(fresh.undo[0].id, old.undo[0].id);
    assert_eq!(fresh.undo[0].totals.answers, 0);
    let before = h.rows();
    let replay = h.call(&actor, "answer", pending.clone()).await.unwrap();
    assert_eq!(compact(&replay), compact(&recovered));
    assert_eq!(h.rows(), before);
    assert_eq!(h.retained().undo.len(), 1);
    // A third sign-in can acknowledge a durable result, but cannot obtain the
    // recovered binding's head or displace it through replay.
    let competitor = h.sign_in().await;
    let replay = h.call(&competitor, "answer", pending).await.unwrap();
    assert_eq!(replay["result"], "accepted");
    assert!(replay["head"].is_null());
    assert_eq!(h.retained().id, fresh.id);
    assert_eq!(h.retained().sign_in, actor.hash);
    assert_eq!(h.rows(), before);
}

#[tokio::test]
async fn live_competing_sign_in_cannot_recover_or_refresh_another_binding() {
    let h = StudyAccount::new().await;
    let started = h.start().await;
    let actor = h.sign_in().await;
    let old = h.retained();
    let before = h.rows();
    assert_eq!(h.call(&actor, "answer", pending_answer(&started, "competing-grade")).await.unwrap_err().code, "session_gone");
    assert_eq!(h.call(&actor, "resume", json!({"session_id":old.id,"generation":null,"recovery":null,"minutes_west":0})).await.unwrap()["result"], "displaced");
    assert_eq!(h.retained().id, old.id);
    assert_eq!(h.retained().sign_in, old.sign_in);
    assert_eq!(h.retained().head, old.head);
    assert_eq!(h.retained().touched, old.touched);
    assert_eq!(h.rows(), before);
    h.expire().await;
    let hash = h.actor.hash;
    h.service.metadata.run(move |c| {
        c.execute("UPDATE credentials SET revoked=1 WHERE hash=?1", [hash.as_slice()])?;
        Ok(())
    }).await.unwrap();
    assert_eq!(h.call(&actor, "answer", pending_answer(&started, "revoked-grade")).await.unwrap_err().code, "session_gone");
    assert_eq!(h.retained().id, old.id);
    assert_eq!(h.retained().touched, old.touched);
    let overview = h.call(&actor, "overview", json!({"minutes_west":0})).await.unwrap();
    let replacement = h.call(&actor, "start", json!({"generation":overview["generation"],"scope":{"deck_id":"1"},"minutes_west":0})).await.unwrap();
    assert_ne!(replacement["session_id"], old.id);
    assert_eq!(h.call(&actor, "answer", pending_answer(&started, "displaced-grade")).await.unwrap_err().code, "session_gone");
    assert_eq!(h.retained().id, replacement["session_id"].as_str().unwrap());
    assert_eq!(h.retained().sign_in, actor.hash);
}

#[tokio::test]
async fn stale_offered_labels_reject_normal_and_reauthenticated_grades_without_writes() {
    for reauth in [false, true] {
        let h = StudyAccount::new().await;
        let started = h.start().await;
        let pending = pending_answer(&started, "stale-label-grade");
        // Keep both submitted tokens valid while the retained offer's labels
        // differ from the scheduler's recomputation, including a fresh cache.
        h.service.study_sessions.lock().unwrap().get_mut(&h.actor.identity().id).unwrap()
            .head["cards"][0]["labels"] = json!({"stale":true});
        let old = h.retained();
        let before = h.rows();
        let actor = if reauth {
            h.expire().await;
            h.sign_in().await
        } else {
            h.actor.clone()
        };
        let rejected = h.call(&actor, "answer", pending).await.unwrap();
        assert_eq!(rejected["result"], "changed");
        assert_eq!(h.rows(), before);
        assert_eq!(h.retained().id, old.id);
        assert_eq!(h.retained().sign_in, old.sign_in);
        assert!(h.retained().undo.is_empty());
        if reauth {
            assert!(rejected["head"].is_null());
            assert!(rejected["session_id"].is_null());
            assert_eq!(h.retained().head, old.head);
            assert_eq!(h.retained().touched, old.touched);
        } else {
            assert_ne!(rejected["head"]["cards"][0]["labels"], old.head["cards"][0]["labels"]);
        }
    }
}

#[tokio::test]
async fn expired_pending_recovery_rechecks_clock_boundary_tokens_rendering_and_eligibility() {
    for changed in ["clock", "boundary", "token", "render", "eligibility"] {
        let h = StudyAccount::new().await;
        let started = h.start().await;
        let mut pending = pending_answer(&started, "invalid-pending-grade");
        match changed {
            "clock" => {
                h.service.study_sessions.lock().unwrap().get_mut(&h.actor.identity().id).unwrap().issued = i64::MAX;
            }
            "boundary" => {
                h.service.study_sessions.lock().unwrap().get_mut(&h.actor.identity().id).unwrap().day_boundary = 0;
            }
            "token" | "render" => {
                let key = if changed == "token" { "state_token" } else { "render_key" };
                let original = pending[key].as_str().unwrap();
                let first = if original.starts_with('0') { '1' } else { '0' };
                pending[key] = json!(format!("{first}{}", &original[1..]));
            }
            "eligibility" => {
                let root = h.service.metadata.owner();
                let c = crate::collection::schema::open_mcp(&root.collection_path(&h.actor.identity().id).unwrap(), true).unwrap();
                c.execute("UPDATE cards SET queue=-1 WHERE id=?1", [pending["card_id"].as_str().unwrap()]).unwrap();
            }
            _ => unreachable!(),
        }
        let old = h.retained();
        let before = h.rows();
        h.expire().await;
        let actor = h.sign_in().await;
        let result = h.call(&actor, "answer", pending).await;
        if changed == "clock" {
            assert_eq!(result.unwrap_err().code, "clock_inconsistent");
        } else {
            let rejected = result.unwrap();
            assert_eq!(rejected["result"], if changed == "eligibility" { "not_current" } else { "changed" });
            assert!(rejected["head"].is_null());
            assert!(rejected["session_id"].is_null());
        }
        assert_eq!(h.rows(), before, "{changed}");
        assert_eq!(h.retained().id, old.id, "{changed}");
        assert_eq!(h.retained().sign_in, old.sign_in, "{changed}");
        assert_eq!(h.retained().head, old.head, "{changed}");
        assert_eq!(h.retained().touched, old.touched, "{changed}");
    }
}

#[tokio::test]
async fn unrelated_requests_do_not_extend_idle_but_live_resume_does_and_expiry_rebuilds() {
    use std::time::{Duration, Instant};
    let h = StudyAccount::new().await;
    let started = h.start().await;
    let actor = h.sign_in().await;
    let idle = Instant::now() - Duration::from_secs(1790);
    h.service.study_sessions.lock().unwrap().get_mut(&h.actor.identity().id).unwrap().touched = idle;
    for signer in [&h.actor, &actor] {
        h.call(signer, "overview", json!({"minutes_west":0})).await.unwrap();
        h.call(signer, "settings", json!({"changes":{}})).await.unwrap();
        assert_eq!(h.retained().touched, idle);
    }
    assert_eq!(h.call(&h.actor, "refresh", json!({"session_id":"wrong-session","minutes_west":0,"shown_card_id":null})).await.unwrap_err().code, "session_gone");
    assert_eq!(h.retained().touched, idle);
    let resumed = h.call(&h.actor, "resume", json!({"session_id":started["session_id"],"generation":null,"recovery":null,"minutes_west":0})).await.unwrap();
    assert_eq!(resumed["result"], "resumed");
    assert_eq!(resumed["started"]["session_id"], started["session_id"]);
    assert!(h.retained().touched > idle);
    h.service.study_sessions.lock().unwrap().get_mut(&h.actor.identity().id).unwrap().touched = Instant::now() - Duration::from_secs(1801);
    h.call(&actor, "overview", json!({"minutes_west":0})).await.unwrap();
    assert!(h.service.study_sessions.lock().unwrap().get(&h.actor.identity().id).is_none());
    let resumed = h.call(&h.actor, "resume", json!({"session_id":started["session_id"],"generation":started["generation"],"recovery":started["recovery"],"minutes_west":0})).await.unwrap();
    assert_eq!(resumed["result"], "resumed");
    assert_ne!(resumed["started"]["session_id"], started["session_id"]);
    assert_eq!(resumed["started"]["head"]["cards"][0]["card_id"], started["head"]["cards"][0]["card_id"]);
    assert!(h.retained().undo.is_empty());
}

#[test]
fn overview_operations_require_generation_and_bind_it_to_retry_contents() {
    for (name, mut body) in [
        ("start", json!({"scope":{"all":true},"minutes_west":0})),
        ("custom", json!({"action_id":"custom","deck_id":"1","custom":{"kind":"more_new","count":10},"minutes_west":0})),
        ("deck-action", json!({"action_id":"deck","action":{"kind":"unbury","deck_id":"1"},"minutes_west":0})),
    ] {
        assert_eq!(
            Request::parse(name, &serde_json::to_vec(&body).unwrap())
                .err().unwrap().code,
            "invalid_request"
        );
        for generation in [Value::Null, json!(1), json!(""), json!("g".repeat(257))] {
            body["generation"] = generation;
            assert_eq!(
                Request::parse(name, &serde_json::to_vec(&body).unwrap())
                    .err().unwrap().code,
                "invalid_request"
            );
        }
        body["generation"] = json!("displayed-generation");
        let bytes = serde_json::to_vec(&body).unwrap();
        let request = Request::parse(name, &bytes).unwrap();
        assert_eq!(request.value, body);
        let mut duplicate = bytes.clone();
        duplicate.pop();
        duplicate.extend_from_slice(br#", "generation":"duplicate"}"#);
        assert_eq!(Request::parse(name, &duplicate).err().unwrap().code, "invalid_request");
        if request.durable() {
            let original = request.receipt().unwrap();
            assert_eq!(original, Request::parse(name, &bytes).unwrap().receipt().unwrap());
            body["generation"] = json!("replacement-generation");
            let changed = Request::parse(name, &serde_json::to_vec(&body).unwrap())
                .unwrap().receipt().unwrap();
            assert_eq!(original.0, changed.0);
            assert_ne!(original.1, changed.1);
        }
    }
}

#[test]
fn settings_writes_require_browser_offset_and_generation_but_reads_keep_their_shape() {
    let read = Request::parse("settings", br#"{"changes":{}}"#).unwrap();
    assert_eq!(read.value, json!({"changes":{}}));
    assert!(!read.writes());
    for west in [-1439, 0, 1439] {
        let body = json!({"changes":{"rollover_hour":0},"minutes_west":west,"generation":"original"});
        assert!(Request::parse("settings", &serde_json::to_vec(&body).unwrap()).unwrap().writes());
    }
    for body in [
        json!({"changes":{"rollover_hour":0}}),
        json!({"changes":{"rollover_hour":0},"generation":"original"}),
        json!({"changes":{"rollover_hour":0},"minutes_west":0}),
        json!({"changes":{"rollover_hour":0},"minutes_west":null,"generation":"original"}),
        json!({"changes":{"rollover_hour":0},"minutes_west":0,"generation":null}),
        json!({"changes":{"rollover_hour":0},"minutes_west":0,"generation":""}),
        json!({"changes":{"rollover_hour":0},"minutes_west":0,"generation":"g".repeat(257)}),
        json!({"changes":{"rollover_hour":0},"minutes_west":-1440,"generation":"original"}),
        json!({"changes":{"rollover_hour":0},"minutes_west":1440,"generation":"original"}),
        json!({"changes":{"rollover_hour":0},"minutes_west":1.5,"generation":"original"}),
        json!({"changes":{"rollover_hour":null},"minutes_west":0,"generation":"original"}),
    ] {
        assert_eq!(Request::parse("settings", &serde_json::to_vec(&body).unwrap()).err().unwrap().code, "invalid_request");
    }
    for bytes in [
        br#"{"changes":{"rollover_hour":0},"minutes_west":0,"minutes_west":60,"generation":"original"}"#.as_slice(),
        br#"{"changes":{"rollover_hour":0},"minutes_west":0,"generation":"original","generation":"replacement"}"#.as_slice(),
    ] {
        assert_eq!(Request::parse("settings", bytes).err().unwrap().code, "invalid_request");
    }
}
