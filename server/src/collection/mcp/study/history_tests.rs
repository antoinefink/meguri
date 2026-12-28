// SPDX-License-Identifier: MIT
//! W14 regressions using generated schema-18 data only.
use super::super::*;
use meguri_model::proto::{
    ProtoBlob,
    deck::{DeckCommon, DeckKind, DeckKindMessage, NormalDeck},
    deck_config::DeckConfigMessage,
    notetype::{FieldConfig, NotetypeConfig, TemplateConfig},
};
use rusqlite::{params, types::Value as SqlValue};
use std::{fs::OpenOptions, os::unix::fs::OpenOptionsExt, path::PathBuf};

const CRT: i64 = 1_893_456_000;
const NOW: i64 = (CRT + 20 * 86_400 + 12 * 3600) * 1000;

struct Fixture {
    _dir: tempfile::TempDir,
    path: PathBuf,
    slot: Option<Session>,
}
impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("collection.anki2");
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .unwrap();
        crate::collection::schema::create_blank(&path, CRT, CRT * 1000).unwrap();
        let c = crate::collection::schema::open_mcp(&path, true).unwrap();
        c.execute("UPDATE col SET usn=7,mod=123", []).unwrap();
        for (id, name) in [(1, "Home"), (2, "Home\u{1f}Child"), (3, "Other")] {
            let mut normal = NormalDeck::default();
            normal.config_id = 1;
            c.execute(
                "INSERT INTO decks VALUES(?1,?2,0,0,?3,?4)",
                params![
                    id,
                    name,
                    ProtoBlob::new(DeckCommon::default()).to_bytes().as_ref(),
                    ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal)))
                        .to_bytes()
                        .as_ref()
                ],
            )
            .unwrap();
        }
        c.execute(
            "INSERT INTO deck_config VALUES(1,'Generated preset',0,0,?1)",
            [ProtoBlob::new(DeckConfigMessage::builtin_defaults()).to_bytes().as_ref()],
        )
        .unwrap();
        c.execute(
            "INSERT INTO notetypes VALUES(10,'Generated type',0,0,?1)",
            [ProtoBlob::new(NotetypeConfig::default()).to_bytes().as_ref()],
        )
        .unwrap();
        c.execute(
            "INSERT INTO fields VALUES(10,0,'Front',?1)",
            [ProtoBlob::new(FieldConfig::default()).to_bytes().as_ref()],
        )
        .unwrap();
        let mut template = TemplateConfig::default();
        template.q_format = "{{Front}}".into();
        template.a_format = "{{Front}}".into();
        c.execute(
            "INSERT INTO templates VALUES(10,0,'Generated card',0,0,?1)",
            [ProtoBlob::new(template).to_bytes().as_ref()],
        )
        .unwrap();
        for (key, value) in [
            ("creationOffset", json!(0)),
            ("rollover", json!(4)),
            ("lastUnburied", json!(20)),
            ("fsrs", json!(true)),
            ("loadBalancerEnabled", json!(false)),
        ] {
            setting(&c, key, value);
        }
        Self { _dir: dir, path, slot: None }
    }
    fn connection(&self) -> Connection {
        crate::collection::schema::open_mcp(&self.path, true).unwrap()
    }
    fn card(&self, id: i64, deck: i64, queue: i64) {
        let c = self.connection();
        c.execute(
            "INSERT INTO notes VALUES(?1,'generated-guid',10,111,3,' generated ','Synthetic card',0,0,0,'opaque')",
            [id + 1000],
        )
        .unwrap();
        c.execute(
            "INSERT INTO cards VALUES(?1,?2,?3,0,111,3,2,?4,20,10,2500,9,2,0,0,0,160,?5)",
            params![id, id + 1000, deck, queue, " {\"future\": [1, 2]} "],
        )
        .unwrap();
    }
    fn call(&mut self, name: &str, value: Value) -> Result<Value> {
        let request = Request::parse(name, &serde_json::to_vec(&value).unwrap())?;
        let mut c = self.connection();
        let capture = Capture::install(&c)?;
        let tx = c.transaction()?;
        let old = self.slot.clone();
        let mut next = old.clone();
        let mut result = run(
            &tx,
            NOW,
            "generated-generation",
            1,
            [0; 32],
            &request,
            &mut next,
            &super::super::super::Backend::new([0; 32]),
            &super::super::super::Context {
                account: "generated-account".into(),
                publication: "generated-publication".into(),
            },
        )?;
        record(&mut next, &old, name, capture.changes(&tx)?)?;
        decorate(&tx, &mut next, NOW, &mut result)?;
        tx.commit()?;
        if let Some(s) = &mut next {
            s.published(&c)?;
        }
        self.slot = next;
        Ok(result)
    }
    fn custom(&mut self, mode: Value) -> Result<Value> {
        self.call("custom", json!({
            "generation":"generated-generation", "action_id":"generated-custom", "deck_id":"1", "custom":mode, "minutes_west":0
        }))
    }
    fn travel(&mut self, direction: &str) -> Value {
        let s = self.slot.as_ref().unwrap();
        let step = if direction == "undo" { s.undo.last() } else { s.redo.last() }.unwrap();
        let consumed = step.id.clone();
        let request = json!({"session_id":s.id,"step_id":consumed});
        let result = self.call(direction, request).unwrap();
        let inverse = if direction == "undo" { "redo" } else { "undo" };
        assert_ne!(result["head"][inverse]["step_id"], consumed);
        result
    }
    fn snapshot(&self) -> Vec<(String, Vec<Vec<SqlValue>>)> {
        let c = self.connection();
        crate::collection::schema::TABLES.iter().map(|table| {
            let mut q = c.prepare(&format!("SELECT * FROM {table} ORDER BY 1,2")).unwrap();
            let columns = q.column_count();
            let rows = q.query_map([], |r| {
                (0..columns).map(|i| r.get(i)).collect::<rusqlite::Result<Vec<SqlValue>>>()
            }).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
            (table.to_string(), rows)
        }).collect()
    }
}
fn setting(c: &Connection, key: &str, value: Value) {
    c.execute(
        "INSERT OR REPLACE INTO config VALUES(?1,0,0,?2)",
        params![key, serde_json::to_vec(&value).unwrap()],
    ).unwrap();
}
fn scalar(c: &Connection, sql: &str) -> i64 {
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn first_custom_creation_undo_returns_to_source_and_redo_restores_filtered_scope() {
    for mode in [json!({"kind":"ahead","days":3}), json!({"kind":"forgotten","days":1})] {
        for reused in [false, true] {
            let mut f = Fixture::new();
            // A descendant card must still undo into the requested source tree.
            f.card(100, 2, 2);
            f.card(101, 3, -1);
            let c = f.connection();
            c.execute("INSERT INTO revlog VALUES(?1,100,0,1,1,1,0,1000,1)", [NOW - 1000]).unwrap();
            if reused {
                // Allocation is timestamp based; graves do not reserve IDs.
                for kind in [0, 1, 2] {
                    c.execute("INSERT INTO graves VALUES(?1,?2,1)", params![NOW, kind]).unwrap();
                }
            }
            drop(c);
            let started = f.custom(mode.clone()).unwrap();
            assert_eq!(started["result"], "started");
            assert_eq!(started["started"]["head"]["cards"][0]["card_id"], "100");
            let s = f.slot.as_ref().unwrap();
            let filtered_scope = s.scope.clone();
            let deck = filtered_scope["deck_id"].as_str().unwrap().parse::<i64>().unwrap();
            assert_eq!(deck, NOW);
            assert_eq!(s.undo.len(), 1);
            assert_eq!(s.undo[0].scope, json!({"deck_id":"1"}));
            let session_id = s.id.clone();
            let undo_id = s.undo[0].id.clone();
            let before_no_match = f.snapshot();
            let no_match = f.call("custom", json!({"generation":"generated-generation", "action_id":"no-match", "deck_id":"3",
                "custom":{"kind":"ahead","days":1},"minutes_west":0})).unwrap();
            assert_eq!(no_match["result"], "no_cards");
            let s = f.slot.as_ref().unwrap();
            assert_eq!(s.id, session_id);
            assert_eq!(s.scope, filtered_scope);
            assert_eq!(s.undo.len(), 1);
            assert_eq!(s.undo[0].id, undo_id);
            assert_eq!(f.snapshot(), before_no_match);
            let mut deck_mtime = scalar(&f.connection(), "SELECT max(mtime_secs) FROM decks");
            for _ in 0..2 {
                let c = f.connection();
                let usn = scalar(&c, "SELECT usn FROM col");
                let col_mod = scalar(&c, "SELECT mod FROM col");
                drop(c);
                let undone = f.travel("undo");
                assert_eq!(undone["head"]["cards"][0]["card_id"], "100");
                let s = f.slot.as_ref().unwrap();
                assert_eq!(s.scope, json!({"deck_id":"1"}));
                assert_eq!(s.redo.last().unwrap().scope, filtered_scope);
                let c = f.connection();
                assert_eq!(scalar(&c, "SELECT count(*) FROM decks"), 3);
                assert_eq!(scalar(&c, "SELECT did FROM cards WHERE id=100"), 2);
                assert_eq!(scalar(&c, "SELECT odid FROM cards WHERE id=100"), 0);
                assert_eq!(scalar(&c, "SELECT usn FROM graves WHERE type=2"), usn);
                assert_eq!(scalar(&c, "SELECT count(*) FROM graves WHERE type=2"), 1);
                assert_eq!(scalar(&c, "SELECT usn FROM col"), usn + 1);
                assert!(scalar(&c, "SELECT mod FROM col") > col_mod);
                drop(c);
                let redone = f.travel("redo");
                assert_eq!(redone["head"]["cards"][0]["card_id"], "100");
                assert_eq!(f.slot.as_ref().unwrap().scope, filtered_scope);
                let c = f.connection();
                assert_eq!(scalar(&c, "SELECT did FROM cards WHERE id=100"), deck);
                assert_eq!(scalar(&c, "SELECT count(*) FROM graves WHERE type=2"), 0);
                assert_eq!(scalar(&c, "SELECT count(*) FROM graves WHERE type IN (0,1)"), if reused { 2 } else { 0 });
                assert_eq!(scalar(&c, "SELECT usn FROM decks WHERE id>3"), usn + 1);
                let restored_mtime = scalar(&c, "SELECT mtime_secs FROM decks WHERE id>3");
                assert!(restored_mtime > deck_mtime);
                deck_mtime = restored_mtime;
            }
        }
    }
}

#[test]
fn repeated_flags_retain_virtual_preimages_through_every_undo_and_redo() {
    let mut f = Fixture::new();
    f.card(100, 1, 2);
    f.call("start", json!({"generation":"generated-generation","scope":{"deck_id":"1"},"minutes_west":0})).unwrap();
    for (index, flag) in [1, 2, 1, 2, 1].into_iter().enumerate() {
        let session = f.slot.as_ref().unwrap().id.clone();
        f.call("action", json!({"session_id":session,"action_id":format!("flag-{index}"),
            "action":{"kind":"flag","card_id":"100","flag":flag}})).unwrap();
    }
    assert_eq!(f.slot.as_ref().unwrap().undo.len(), 5);
    let preimages = f.slot.as_ref().unwrap().undo[..4].iter()
        .map(|s| s.changes.iter().map(|ch| ch.before.clone()).collect::<Vec<_>>())
        .collect::<Vec<_>>();
    for cycle in 0..2 {
        for (direction, expected) in [("undo", [2, 1, 2, 1, 0]), ("redo", [1, 2, 1, 2, 1])] {
            for (index, flag) in expected.into_iter().enumerate() {
                let c = f.connection();
                let usn = scalar(&c, "SELECT usn FROM col");
                let mtime = scalar(&c, "SELECT mod FROM cards WHERE id=100");
                drop(c);
                f.travel(direction);
                let s = f.slot.as_ref().unwrap();
                let (undo, redo) = if direction == "undo" { (4 - index, index + 1) } else { (index + 1, 4 - index) };
                assert_eq!((s.undo.len(), s.redo.len()), (undo, redo));
                if cycle == 0 && direction == "undo" && index == 0 {
                    assert_eq!(s.undo.iter().map(|s| s.changes.iter().map(|ch| ch.before.clone()).collect::<Vec<_>>()).collect::<Vec<_>>(), preimages);
                }
                let c = f.connection();
                assert_eq!(scalar(&c, "SELECT flags FROM cards WHERE id=100"), 160 | flag);
                assert_eq!(scalar(&c, "SELECT usn FROM cards WHERE id=100"), usn);
                assert_eq!(scalar(&c, "SELECT usn FROM col"), usn + 1);
                assert!(scalar(&c, "SELECT mod FROM cards WHERE id=100") > mtime);
            }
        }
    }
}

#[test]
fn rebase_stops_at_nearest_overlap_even_when_older_content_matches() {
    let change = |id, flag, stamp| history::Change {
        layout: history::Layout { table: "cards".into(), columns: vec!["id".into(), "flags".into(), "usn".into()], keys: vec![0] },
        key: vec![history::Atom::Integer(id)],
        before: None,
        after: Some(vec![history::Atom::Integer(id), history::Atom::Integer(flag), history::Atom::Integer(stamp)]),
    };
    let step = |changes| history::Step {
        id: "generated-step".into(), name: "Flag".into(), changes,
        totals: session::Totals::default(), scope: json!({"deck_id":"1"}), keep: None,
    };
    let mut stack = vec![step(vec![change(100, 1, 7), change(101, 2, 7)]), step(vec![change(100, 2, 8)]), step(vec![change(101, 2, 9)])];
    let old = serde_json::to_value(&stack[0].changes).unwrap();
    history::rebase(&mut stack, &[change(100, 1, 10), change(101, 2, 10)]);
    assert_eq!(serde_json::to_value(&stack[0].changes).unwrap(), old);
    assert_eq!(stack[1].changes[0].after, change(100, 2, 8).after);
    assert_eq!(stack[2].changes[0].after, change(101, 2, 10).after);
}

#[test]
fn practice_start_refresh_and_recovery_leave_cards_config_and_col_exact() {
    let mut f = Fixture::new();
    f.card(100, 2, 2);
    f.card(101, 1, -3);
    f.card(102, 1, -1);
    f.card(103, 3, 2);
    let c = f.connection();
    setting(&c, "lastUnburied", json!(19));
    c.execute("DELETE FROM config WHERE key='rollover'", []).unwrap();
    drop(c);
    let before = f.snapshot();
    let started = f.custom(json!({"kind":"practice"})).unwrap();
    assert_eq!(started["result"], "started");
    assert_eq!(started["started"]["head"]["cards"][0]["card_id"], "100");
    assert_eq!(f.slot.as_ref().unwrap().scope["ids"], json!(["100"]));
    assert!(f.slot.as_ref().unwrap().undo.is_empty());
    assert_eq!(f.snapshot(), before);
    let session = f.slot.as_ref().unwrap().id.clone();
    f.call("refresh", json!({"session_id":session,"minutes_west":0,"shown_card_id":"100"})).unwrap();
    assert_eq!(f.snapshot(), before);
    f.slot = None;
    let resumed = f.call("resume", json!({"session_id":session,"generation":"generated-generation",
        "recovery":started["started"]["recovery"],"minutes_west":0})).unwrap();
    assert_eq!(resumed["result"], "resumed");
    assert_eq!(resumed["started"]["head"]["cards"][0]["card_id"], "100");
    assert_eq!(f.snapshot(), before);
    // The ordinary queue must still project D7 without persisting it.
    let overview = f.call("overview", json!({"minutes_west":0})).unwrap();
    assert_eq!(overview["decks"][0]["buried"], 0);
    assert_eq!(overview["decks"][0]["counts"]["review"], 2);
    assert_eq!(f.snapshot(), before);
    let c = f.connection();
    let head = queue::head(&c, NOW, 0, &json!({"deck_id":"1"}), Some("101"), &mut None).unwrap();
    assert_eq!(head["cards"][0]["card_id"], "101");
    drop(c);
    assert_eq!(f.snapshot(), before);
}

#[test]
fn practice_admission_keeps_fsrs_and_preset_refusals_without_maintenance() {
    for refusal in ["fsrs", "parameters", "easy_days"] {
        let mut f = Fixture::new();
        // Admission also covers empty practice selections.
        f.card(100, 1, -1);
        f.card(101, 1, -2);
        let c = f.connection();
        setting(&c, "lastUnburied", json!(19));
        if refusal == "fsrs" {
            c.execute("DELETE FROM config WHERE key='fsrs'", []).unwrap();
        } else {
            let mut preset = DeckConfigMessage::builtin_defaults();
            if refusal == "parameters" {
                preset.set_fsrs_params_6(vec![0.0; 34]);
            } else {
                preset.easy_days_percentages = vec![1.0; 3];
                setting(&c, "loadBalancerEnabled", json!(true));
            }
            c.execute("UPDATE deck_config SET config=?1 WHERE id=1", [ProtoBlob::new(preset).to_bytes().as_ref()]).unwrap();
        }
        drop(c);
        let before = f.snapshot();
        assert_eq!(f.custom(json!({"kind":"practice"})).unwrap_err().code,
            if refusal == "fsrs" { "fsrs_policy_pending" } else { "preset_unsupported" });
        assert!(f.slot.is_none());
        assert_eq!(f.snapshot(), before);
    }
}
