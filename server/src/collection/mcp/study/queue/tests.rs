// SPDX-License-Identifier: MIT
//! Synthetic schema-18 rows only; no reference or private collection input.
use super::*;
use meguri_model::{
    card::{CardQueue, CardType},
    card_data::CardData,
    deck::Deck,
    deck_config::DeckConfig,
    ids::{DeckConfigId, NoteId},
    proto::{
        ProtoBlob,
        deck::{DeckCommon, DeckKind, DeckKindMessage, FilteredDeck, NormalDeck},
        deck_config::DeckConfigMessage,
    },
    time::EpochSecs,
    usn::Usn,
};
use meguri_sched::{answer, model::preset::PresetView, states::fsrs_glue::FsrsCache};
use meguri_storage::Record;
use rusqlite::params;
use std::os::unix::fs::OpenOptionsExt;

const NOW: i64 = 1_894_701_600_000;

fn insert<R: Record>(c: &Connection, row: &R) {
    let columns = R::TABLE.columns();
    let marks = (1..=columns.len())
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(",");
    c.execute(
        &format!(
            "INSERT INTO {}({}) VALUES({marks})",
            R::TABLE.name(),
            columns.join(",")
        ),
        rusqlite::params_from_iter(row.to_cells()),
    )
    .unwrap();
}

fn setting(c: &Connection, key: &str, value: Value) {
    c.execute(
        "INSERT INTO config VALUES(?1,0,0,?2) ON CONFLICT(key) DO UPDATE SET val=excluded.val",
        params![key, serde_json::to_vec(&value).unwrap()],
    )
    .unwrap();
}

fn preset(c: &Connection, mut fields: DeckConfigMessage) {
    fields.reviews_per_day = 100;
    let row = DeckConfig {
        id: DeckConfigId(1),
        name: "Synthetic preset".into(),
        mtime: EpochSecs(0),
        usn: Usn(0),
        config: ProtoBlob::new(fields),
    };
    c.execute("DELETE FROM deck_config WHERE id=1", []).unwrap();
    insert(c, &row);
}

fn deck(c: &Connection, id: i64, name: &str) {
    let mut normal = NormalDeck::default();
    normal.config_id = 1;
    insert(
        c,
        &Deck {
            id: DeckId(id),
            name: name.into(),
            mtime: EpochSecs(0),
            usn: Usn(0),
            common: ProtoBlob::new(DeckCommon::default()),
            kind: ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))),
        },
    );
}

fn fixture() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    crate::collection::unicase::register(&c).unwrap();
    for sql in meguri_storage::schema::ddl18_statements() {
        c.execute_batch(sql).unwrap();
    }
    c.execute(
        "INSERT INTO col VALUES(1,?1,10,0,18,0,7,0,'','','','','')",
        [(NOW / 1000) - 10 * 86400],
    )
    .unwrap();
    setting(&c, "creationOffset", json!(0));
    setting(&c, "fsrs", json!(true));
    setting(&c, "loadBalancerEnabled", json!(false));
    setting(&c, "collapseTime", json!(0));
    preset(&c, DeckConfigMessage::builtin_defaults());
    deck(&c, 1, "Synthetic");
    register(&c).unwrap();
    c
}

fn card(c: &Connection, id: i64, note: i64, deck: i64, queue: CardQueue) -> Card {
    let today = day::read(c, NOW, 0).unwrap().today;
    let card = Card {
        id: CardId(id),
        note_id: NoteId(note),
        deck_id: DeckId(deck),
        ord: 0,
        mtime: EpochSecs(1),
        usn: Usn(2),
        card_type: match queue {
            CardQueue::New => CardType::New,
            CardQueue::Learning | CardQueue::InterdayLearning => CardType::Learning,
            _ => CardType::Review,
        },
        queue,
        due: if queue == CardQueue::Learning {
            (NOW / 1000) as i32
        } else {
            today as i32
        },
        interval: 10,
        ease_factor: 2500,
        reps: 2,
        lapses: 0,
        remaining_steps: 1,
        original_due: 0,
        original_deck_id: DeckId(0),
        flags: 0,
        data: CardData::default(),
    };
    insert(c, &card);
    card
}

fn exact(c: &Connection) -> Vec<Vec<Vec<rusqlite::types::Value>>> {
    ["col", "config", "cards", "revlog", "decks", "notes", "tags"]
        .into_iter()
        .map(|table| {
            let mut q = c
                .prepare(&format!("SELECT * FROM {table} ORDER BY 1"))
                .unwrap();
            let columns = q.column_count();
            q.query_map([], |r| {
                (0..columns)
                    .map(|i| r.get(i))
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .unwrap()
            .map(|v| v.unwrap())
            .collect()
        })
        .collect()
}

#[test]
fn browser_offset_uses_west_sign_without_persisting_or_repairing_config() {
    let c = fixture();
    let before = exact(&c);
    assert_eq!(day::offset(-60).unwrap().seconds(), 3600);
    assert_eq!(day::offset(345).unwrap().seconds(), -20700);
    for west in [-1440, 1440, i32::MIN, i32::MAX] {
        assert_eq!(
            day::read(&c, NOW, west).unwrap_err().code,
            "invalid_request"
        );
    }
    for west in [-1439, -60, 0, 1439] {
        day::read(&c, NOW, west).unwrap();
    }
    start(&c, NOW, -60).unwrap();
    assert_eq!(exact(&c), before);
}

#[test]
fn fsrs_off_start_refuses_without_even_unburying() {
    let c = fixture();
    setting(&c, "fsrs", json!(false));
    card(&c, 10, 10, 1, CardQueue::BuriedByUser);
    let before = exact(&c);
    assert_eq!(start(&c, NOW, 0).unwrap_err().code, "fsrs_policy_pending");
    assert_eq!(exact(&c), before);
}

#[test]
fn overview_projects_day_unbury_but_start_preserves_card_stamps() {
    let c = fixture();
    card(&c, 10, 10, 1, CardQueue::BuriedByUser);
    let before = exact(&c);
    let overview = overview(&c, NOW, 0, "synthetic-generation").unwrap();
    assert_eq!(overview["server_now"], NOW);
    assert_eq!(overview["decks"][0]["counts"]["review"], 1);
    assert_eq!(overview["decks"][0]["buried"], 0);
    assert_eq!(exact(&c), before);
    start(&c, NOW, 0).unwrap();
    let row = BorrowedRows(&c).card(CardId(10)).unwrap().unwrap();
    assert_eq!(
        (row.queue, row.mtime.0, row.usn.0),
        (CardQueue::Review, 1, 2)
    );
    let after = exact(&c);
    start(&c, NOW, 0).unwrap();
    assert_eq!(exact(&c), after);
    assert!(
        BorrowedRows(&c)
            .config_value("localOffset")
            .unwrap()
            .is_none()
    );
}

#[test]
fn empty_maintenance_and_already_enabled_preparation_are_byte_preserving() {
    let c = fixture();
    let before = exact(&c);
    prepare(&c, NOW).unwrap();
    start(&c, NOW, 0).unwrap();
    assert_eq!(exact(&c), before);
}

#[test]
fn all_walk_skips_waiting_roots_and_keeps_a_still_eligible_shown_card() {
    let c = fixture();
    deck(&c, 2, "Earlier");
    deck(&c, 3, "Later");
    let mut waiting = card(&c, 10, 10, 2, CardQueue::Learning);
    waiting.due = (NOW / 1000 + 3600) as i32;
    effects::update(&c, &waiting).unwrap();
    card(&c, 11, 11, 3, CardQueue::New);
    card(&c, 12, 12, 1, CardQueue::New);
    let mut p = projection::Projection::read(&c, NOW, 0, &json!({"all":true}), None).unwrap();
    assert_eq!(
        p.entries(NOW)
            .iter()
            .map(|(_, e)| e.id.0)
            .collect::<Vec<_>>(),
        vec![11, 12]
    );
    let mut p = projection::Projection::read(&c, NOW, 0, &json!({"all":true}), Some("12")).unwrap();
    assert_eq!(p.entries(NOW)[0].1.id, CardId(12));
    c.execute("UPDATE cards SET queue=-1 WHERE id=12", [])
        .unwrap();
    let mut p = projection::Projection::read(&c, NOW, 0, &json!({"all":true}), Some("12")).unwrap();
    assert_eq!(p.entries(NOW)[0].1.id, CardId(11));
}

#[test]
fn unsupported_easy_days_refuse_without_writes_and_missing_presets_use_defaults() {
    let c = fixture();
    card(&c, 10, 10, 1, CardQueue::Suspended);
    let mut fields = DeckConfigMessage::builtin_defaults();
    fields.easy_days_percentages = vec![1.0; 3];
    preset(&c, fields);
    setting(&c, "loadBalancerEnabled", json!(true));
    let before = exact(&c);
    assert_eq!(start(&c, NOW, 0).unwrap_err().code, "preset_unsupported");
    assert_eq!(exact(&c), before);
    setting(&c, "loadBalancerEnabled", json!(false));
    // A supported missing preset falls back to factory values, independently
    // of what preset 1 contains.
    let rows = BorrowedRows(&c);
    assert!(
        FsrsCache::default()
            .model(&PresetView::for_config(&rows, DeckConfigId(999)).unwrap())
            .is_ok()
    );
}

#[test]
fn prepare_uses_history_only_and_never_reschedules_or_touches_new_cards() {
    let c = fixture();
    setting(&c, "fsrs", json!(false));
    let before = card(&c, 10, 10, 1, CardQueue::Review);
    let new = card(&c, 11, 11, 1, CardQueue::New);
    c.execute(
        "INSERT INTO revlog VALUES(?1,10,0,3,10,5,2500,1000,1)",
        [NOW - 86400_000],
    )
    .unwrap();
    c.execute(
        "INSERT INTO revlog VALUES(?1,11,0,3,10,5,2500,1000,1)",
        [NOW - 86400_000 + 1],
    )
    .unwrap();
    prepare(&c, NOW).unwrap();
    let rows = BorrowedRows(&c);
    let changed = rows.card(CardId(10)).unwrap().unwrap();
    let old = before.to_cells();
    let after = changed.to_cells();
    for index in 0..old.len() {
        if ![4, 5, 17].contains(&index) {
            assert_eq!(old[index], after[index], "column {index}");
        }
    }
    assert!(changed.data.memory_state.is_some());
    assert_eq!(changed.usn, Usn(7));
    assert_eq!(
        rows.card(new.id).unwrap().unwrap().to_cells(),
        new.to_cells()
    );
    assert!(SchedConfig::new(&rows).fsrs().unwrap());
    let after = exact(&c);
    prepare(&c, NOW + 1000).unwrap();
    assert_eq!(exact(&c), after);
}

#[test]
fn selected_rating_publishes_card_history_siblings_and_ancestor_counters() {
    let c = fixture();
    deck(&c, 2, "Synthetic\u{1f}Child");
    deck(&c, 3, "Other");
    let mut fields = DeckConfigMessage::builtin_defaults();
    fields.bury_new = true;
    fields.bury_reviews = true;
    preset(&c, fields);
    let before = card(&c, 10, 10, 2, CardQueue::Review);
    card(&c, 11, 10, 3, CardQueue::New);
    let scope = json!({"deck_id":"1"});
    let mut p = projection::Projection::read(&c, NOW, 0, &scope, Some("10")).unwrap();
    let prediction = states::Prediction::read(&c, &before, NOW, &p, 0).unwrap();
    let chosen = meguri_sched::ops::grade_now::select(&prediction.states, Rating::Good);
    let plan = answer::plan(
        &before,
        prediction.states.current,
        &chosen,
        &prediction.preset,
        prediction.retention,
        p.day.today,
        NOW,
        90000,
    )
    .unwrap();
    let tx = c.unchecked_transaction().unwrap();
    let buried = effects::answer(
        &tx,
        NOW,
        NOW,
        p.day.today,
        &before,
        &prediction,
        &chosen,
        &plan,
        Rating::Good,
    )
    .unwrap();
    tx.commit().unwrap();
    p.accept(&before, &plan.card, chosen.state, &buried, NOW)
        .unwrap();
    assert_eq!(buried, vec![CardId(11)]);
    let rows = BorrowedRows(&c);
    let written = rows.card(before.id).unwrap().unwrap();
    assert_eq!((written.reps, written.usn), (before.reps + 1, Usn(7)));
    assert_eq!(
        rows.card(CardId(11)).unwrap().unwrap().queue,
        CardQueue::BuriedByScheduler
    );
    for id in [1, 2] {
        let d = rows.deck(DeckId(id)).unwrap().unwrap();
        assert_eq!(d.common.review_studied, 1);
        assert_eq!(d.common.milliseconds_studied, 60000);
        assert_eq!(d.usn, Usn(7));
    }
    assert_eq!(
        rows.deck(DeckId(3)).unwrap().unwrap().common.review_studied,
        0
    );
    let log: (i64, i64, i64) = c
        .query_row("SELECT usn,ease,time FROM revlog", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!(log, (7, 3, 60000));
    assert_eq!(
        c.query_row("SELECT usn FROM col", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        8
    );
}

#[test]
fn stale_inputs_cover_history_and_home_options_but_ignore_usn_and_flag() {
    let c = fixture();
    let before = card(&c, 10, 10, 1, CardQueue::Review);
    let token = |c: &Connection| {
        let p =
            projection::Projection::read(c, NOW, 0, &json!({"deck_id":"1"}), Some("10")).unwrap();
        let card = BorrowedRows(c).card(CardId(10)).unwrap().unwrap();
        states::Prediction::read(c, &card, NOW, &p, 0)
            .unwrap()
            .token
    };
    let first = token(&c);
    c.execute("UPDATE cards SET usn=99,flags=7 WHERE id=10", [])
        .unwrap();
    assert_eq!(token(&c), first);
    c.execute(
        "INSERT INTO revlog VALUES(?1,10,0,3,10,5,2500,1000,1)",
        [NOW - 1000],
    )
    .unwrap();
    assert_ne!(token(&c), first);
    let with_history = token(&c);
    let mut fields = DeckConfigMessage::builtin_defaults();
    fields.cap_answer_time_to_secs = 20;
    preset(&c, fields);
    assert_ne!(token(&c), with_history);
    assert_eq!(
        BorrowedRows(&c).card(before.id).unwrap().unwrap().mtime,
        before.mtime
    );
}

#[test]
fn ephemeral_practice_respects_selection_done_and_current_database_eligibility() {
    let c = fixture();
    card(&c, 10, 10, 1, CardQueue::Review);
    card(&c, 11, 11, 1, CardQueue::Suspended);
    card(&c, 12, 12, 1, CardQueue::New);
    let before = exact(&c);
    let scope =
        json!({"deck_id":"1","custom":{"kind":"practice"},"ids":["12","11","10"],"done":["12"]});
    let mut p = projection::Projection::read(&c, NOW, 0, &scope, None).unwrap();
    assert!(p.practice);
    assert_eq!(
        p.entries(NOW)
            .iter()
            .map(|(_, e)| e.id.0)
            .collect::<Vec<_>>(),
        vec![10]
    );
    assert_eq!(exact(&c), before);
}

#[test]
fn filtered_preview_effects_record_type_three_without_changing_home_schedule() {
    let c = fixture();
    let mut definition = FilteredDeck::default();
    definition.preview_again_secs = 60;
    definition.preview_hard_secs = 600;
    insert(
        &c,
        &Deck {
            id: DeckId(2),
            name: "Preview".into(),
            mtime: EpochSecs(0),
            usn: Usn(0),
            common: ProtoBlob::new(DeckCommon::default()),
            kind: ProtoBlob::new(DeckKindMessage::new(DeckKind::Filtered(definition))),
        },
    );
    let mut before = card(&c, 10, 10, 2, CardQueue::Review);
    before.original_deck_id = DeckId(1);
    before.original_due = before.due;
    before.due = -100000;
    effects::update(&c, &before).unwrap();
    let p = projection::Projection::read(&c, NOW, 0, &json!({"deck_id":"2"}), None).unwrap();
    let prediction = states::Prediction::read(&c, &before, NOW, &p, 0).unwrap();
    let chosen = meguri_sched::ops::grade_now::select(&prediction.states, Rating::Easy);
    let plan = answer::plan(
        &before,
        prediction.states.current,
        &chosen,
        &prediction.preset,
        prediction.retention,
        p.day.today,
        NOW,
        100,
    )
    .unwrap();
    effects::answer(
        &c,
        NOW,
        NOW,
        p.day.today,
        &before,
        &prediction,
        &chosen,
        &plan,
        Rating::Easy,
    )
    .unwrap();
    let after = BorrowedRows(&c).card(before.id).unwrap().unwrap();
    assert_eq!(
        (after.deck_id, after.original_deck_id, after.due),
        (DeckId(1), DeckId(0), before.original_due)
    );
    assert_eq!(
        (after.interval, after.reps, after.lapses),
        (before.interval, before.reps, before.lapses)
    );
    assert_eq!(
        c.query_row("SELECT type FROM revlog", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        3
    );
}

#[test]
fn leech_suspension_tag_and_grade_are_one_rollback_unit() {
    let c = fixture();
    let mut fields = DeckConfigMessage::builtin_defaults();
    fields.leech_action = 0;
    preset(&c, fields);
    let mut before = card(&c, 10, 10, 1, CardQueue::Review);
    before.lapses = 7;
    effects::update(&c, &before).unwrap();
    c.execute(
        "INSERT INTO notes VALUES(10,'synthetic',1,0,0,'','front','front',0,0,'')",
        [],
    )
    .unwrap();
    c.execute("INSERT INTO tags VALUES('LEECH',0,1,NULL)", [])
        .unwrap();
    let p = projection::Projection::read(&c, NOW, 0, &json!({"deck_id":"1"}), None).unwrap();
    let prediction = states::Prediction::read(&c, &before, NOW, &p, 0).unwrap();
    let chosen = meguri_sched::ops::grade_now::select(&prediction.states, Rating::Again);
    let plan = answer::plan(
        &before,
        prediction.states.current,
        &chosen,
        &prediction.preset,
        prediction.retention,
        p.day.today,
        NOW,
        100,
    )
    .unwrap();
    assert!(plan.leech && plan.suspended);
    let original = exact(&c);
    {
        let tx = c.unchecked_transaction().unwrap();
        effects::answer(
            &tx,
            NOW,
            NOW,
            p.day.today,
            &before,
            &prediction,
            &chosen,
            &plan,
            Rating::Again,
        )
        .unwrap();
        let row = BorrowedRows(&tx).card(before.id).unwrap().unwrap();
        assert_eq!(row.queue, CardQueue::Suspended);
        assert_eq!(
            c.query_row("SELECT tags FROM notes WHERE id=10", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            " LEECH "
        );
        // An outer publication failure rolls back every effect together.
        tx.rollback().unwrap();
    }
    assert_eq!(exact(&c), original);
}

#[test]
fn overview_activity_and_today_keep_the_shared_boundary_and_distinct_card_rules() {
    let c = fixture();
    let boundary = day::read(&c, NOW, 0).unwrap().next_day_at;
    let start = (boundary - 86400) * 1000;
    for (time, card, kind, rating) in [
        (start, 10, 0, 3),
        (start + 1000, 10, 0, 3),
        (start + 2000, 11, 1, 3),
        (start + 3000, 12, 4, 0),
    ] {
        c.execute(
            "INSERT INTO revlog VALUES(?1,?2,0,?3,1,1,2500,1000,?4)",
            params![time, card, rating, kind],
        )
        .unwrap();
    }
    let before = exact(&c);
    let v = overview(&c, NOW, 0, "g").unwrap();
    assert_eq!(v["studied_today"], json!({"cards":2,"milliseconds":2000}));
    assert_eq!(
        v["activity"],
        json!([
            {"day":0,"new":1,"learning":1,"review":0},
            {"day":-1,"new":1,"learning":0,"review":0}
        ])
    );
    assert_eq!(exact(&c), before);
}

#[test]
fn parent_limits_apply_to_tree_counts_and_the_actual_queue() {
    let c = fixture();
    deck(&c, 2, "Synthetic\u{1f}Child");
    let mut fields = DeckConfigMessage::builtin_defaults();
    fields.new_per_day = 1;
    preset(&c, fields);
    card(&c, 10, 10, 1, CardQueue::New);
    card(&c, 11, 11, 2, CardQueue::New);
    card(&c, 12, 12, 2, CardQueue::New);
    let before = exact(&c);
    let v = overview(&c, NOW, 0, "g").unwrap();
    assert_eq!(v["waiting"]["new"], 1);
    assert_eq!(v["decks"][0]["counts"]["new"], 1);
    let p = projection::Projection::read(&c, NOW, 0, &json!({"deck_id":"1"}), None).unwrap();
    assert_eq!(p.queues[0].value().counts.new, 1);
    assert!(p.queues[0].value().new_limit_reached);
    assert_eq!(exact(&c), before);
}

fn rendering(c: &Connection, ids: &[i64]) {
    use meguri_model::proto::notetype::{FieldConfig, NotetypeConfig, TemplateConfig};
    c.execute(
        "INSERT INTO notetypes VALUES(1,'Synthetic type',0,0,?1)",
        [ProtoBlob::new(NotetypeConfig::default())
            .to_bytes()
            .into_owned()],
    )
    .unwrap();
    c.execute(
        "INSERT INTO fields VALUES(1,0,'Prompt',?1)",
        [ProtoBlob::new(FieldConfig::default())
            .to_bytes()
            .into_owned()],
    )
    .unwrap();
    let mut template = TemplateConfig::default();
    template.q_format = "{{Prompt}}".into();
    template.a_format = "{{FrontSide}}".into();
    c.execute(
        "INSERT INTO templates VALUES(1,0,'Synthetic card',0,0,?1)",
        [ProtoBlob::new(template).to_bytes().into_owned()],
    )
    .unwrap();
    for id in ids {
        c.execute(
            "INSERT INTO notes VALUES(?1,?2,1,0,0,'','Synthetic prompt','',0,0,'')",
            params![id, format!("synthetic-{id}")],
        )
        .unwrap();
    }
}

fn offered(head: &Value) -> Value {
    let card = &head["cards"][0];
    json!({"card_id":card["card_id"],"state_token":card["state_token"],"render_key":card["render_key"],
        "rating":"good","answered_at":NOW,"taken_milliseconds":1000})
}

#[test]
fn small_deck_in_large_collection_keeps_balancing_and_session_after_answer() {
    // Both a distributed cache and a large copy-on-write bucket must fit.
    for spread in [false, true] {
        let c = fixture();
        setting(&c, "loadBalancerEnabled", json!(true));
        let mut fields = DeckConfigMessage::builtin_defaults();
        fields.learn_steps.clear();
        let mut parameters = vec![0.5; 21];
        parameters[2] = 2.0;
        fields.set_fsrs_params_6(parameters);
        preset(&c, fields);
        deck(&c, 2, "Unrelated reviews");
        let today = day::read(&c, NOW, 0).unwrap().today;
        card(&c, 1000, 1000, 2, CardQueue::Review);
        c.execute(
            "WITH RECURSIVE n(i) AS (SELECT 1001 UNION ALL SELECT i+1 FROM n WHERE i<26000)
             INSERT INTO cards
             SELECT n.i,n.i,did,ord,mod,usn,type,queue,?1+CASE WHEN ?2 THEN n.i%99 ELSE 2 END,
                    ivl,factor,reps,lapses,\"left\",odue,odid,flags,data
             FROM n CROSS JOIN cards WHERE cards.id=1000",
            params![today, spread],
        )
        .unwrap();
        for id in [10, 11] {
            let mut new = card(&c, id, id, 1, CardQueue::New);
            new.due = (today + 50) as i32;
            new.interval = 0;
            new.reps = 0;
            new.remaining_steps = 0;
            effects::update(&c, &new).unwrap();
        }
        rendering(&c, &[10, 11]);
        c.execute(
            "INSERT INTO notes
             SELECT id,'synthetic-review-'||id,1,0,0,'','Synthetic review','',0,0,''
             FROM cards WHERE did=2",
            [],
        )
        .unwrap();
        // Use the production commit observer: the in-memory total_changes
        // fallback also advances for rolled-back writes and invalidates reuse.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("synthetic.anki2");
        std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&path)
            .unwrap();
        c.execute("VACUUM INTO ?1", [path.to_str().unwrap()])
            .unwrap();
        drop(c);
        let c = crate::collection::schema::open_mcp(&path, true).unwrap();
        let scope = json!({"deck_id":"1"});
        let mut slot = None;
        let started = run_request(
            &c,
            NOW,
            &mut slot,
            "start",
            json!({"scope":scope,"minutes_west":0}),
        );
        assert_eq!(started["head"]["cards"][0]["card_id"], "10");
        assert_eq!(started["head"]["counts"]["review"], 0);
        assert_eq!(started["head"]["counts"]["new"], 2);
        let state = slot.as_ref().unwrap().queue.as_ref().unwrap();
        let build = state.projection.queues[0].build();
        assert!(state.bytes() < 4 * 1024 * 1024);
        let cache = state.projection.balancer.as_ref().unwrap();
        assert_eq!(
            (0..99)
                .map(|d| cache.entries(DeckConfigId(1), d).len())
                .sum::<usize>(),
            25_003,
            "the unrelated root still contributes to collection-wide balancing"
        );
        // Selecting a root must not narrow the balancer's scheduling inputs.
        let all = projection::Projection::read(&c, NOW, 0, &json!({"all":true}), None).unwrap();
        assert_eq!(all.balancer, state.projection.balancer);
        let first = BorrowedRows(&c).card(CardId(10)).unwrap().unwrap();
        let expected = states::Prediction::read(&c, &first, NOW, &all, 0).unwrap();
        for (rating, answer) in ["again", "hard", "good", "easy"]
            .into_iter()
            .zip(expected.answers())
        {
            assert_eq!(
                started["head"]["cards"][0]["labels"][rating],
                answer.label.text()
            );
        }

        // Mirror transport staging: the stored session and old offer survive a
        // failed publication, including a copy-on-write append to a large day.
        let mut sessions = std::collections::BTreeMap::new();
        super::super::session::Sessions::insert(&mut sessions, "large", slot.take().unwrap());
        let old = sessions["large"].clone();
        let mut request = offered(&old.head);
        request["session_id"] = json!(old.id);
        request["answer_id"] = json!("synthetic-large-answer");
        let tx = c.unchecked_transaction().unwrap();
        let mut failed = Some(old.clone());
        assert_eq!(
            run_request(&tx, NOW, &mut failed, "answer", request.clone())["result"],
            "accepted"
        );
        tx.rollback().unwrap();
        assert_eq!(BorrowedRows(&c).card(CardId(10)).unwrap().unwrap().reps, 0);
        assert_eq!(
            sessions["large"].queue.as_ref().unwrap().projection.balancer,
            old.queue.as_ref().unwrap().projection.balancer
        );
        drop(failed);

        let tx = c.unchecked_transaction().unwrap();
        let before_changes = tx.total_changes();
        slot = Some(old.clone());
        let accepted = run_request(&tx, NOW, &mut slot, "answer", request);
        assert_eq!(accepted["result"], "accepted");
        tx.commit().unwrap();
        crate::accounts::study::published(&c, before_changes, &mut slot).unwrap();
        super::super::session::Sessions::insert(&mut sessions, "large", slot.take().unwrap());
        let session = &sessions["large"];
        assert_eq!(session.id, old.id);
        assert_eq!(session.totals.answers, 1);
        assert_eq!(session.head["cards"][0]["card_id"], "11");
        let state = session.queue.as_ref().unwrap();
        assert_eq!(state.projection.queues[0].build(), build);
        assert!(state.bytes() < 4 * 1024 * 1024);
        let written = BorrowedRows(&c).card(CardId(10)).unwrap().unwrap();
        assert_eq!(
            written.interval, 2,
            "the large day-2 bucket is copied on write"
        );
        assert_eq!(
            started["head"]["cards"][0]["labels"]["good"],
            meguri_sched::states::labels::format_seconds(written.interval * 86400, 0).text()
        );
        assert_eq!(
            (0..99)
                .map(|d| {
                    state.projection.balancer.as_ref().unwrap().entries(DeckConfigId(1), d).len()
                })
                .sum::<usize>(),
            25_004,
            "W8 appends without removing the original contribution"
        );
    }
}

#[test]
fn unused_home_presets_do_not_reserve_day_buckets() {
    let c = fixture();
    setting(&c, "loadBalancerEnabled", json!(true));
    for id in 2..602 {
        let mut normal = NormalDeck::default();
        normal.config_id = id;
        insert(
            &c,
            &Deck {
                id: DeckId(id),
                name: format!("Empty root {id}"),
                mtime: EpochSecs(0),
                usn: Usn(0),
                common: ProtoBlob::new(DeckCommon::default()),
                kind: ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))),
            },
        );
    }
    let mut held = None;
    let scope = json!({"deck_id":"1"});
    let state = retained(&c, NOW, 0, &scope, None, &mut held).unwrap();
    assert!(state.bytes() < 256 * 1024);
    let cache = state.projection.balancer.as_ref().unwrap();
    assert!(cache.entries(DeckConfigId(1), 0).is_empty());
}

#[test]
fn large_balancer_refuses_capacity_without_changing_the_retained_queue() {
    let c = fixture();
    setting(&c, "loadBalancerEnabled", json!(true));
    card(&c, 10, 10, 1, CardQueue::Review);
    let scope = json!({"deck_id":"1"});
    let mut held = None;
    retained(&c, NOW, 0, &scope, None, &mut held).unwrap();
    let original = held.as_ref().unwrap().projection.balancer.clone();
    c.execute_batch(
        "WITH RECURSIVE n(i) AS (SELECT 1000 UNION ALL SELECT i+1 FROM n WHERE i<100000)
         INSERT INTO cards
         SELECT n.i,n.i,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,\"left\",odue,odid,flags,data
         FROM n CROSS JOIN cards WHERE cards.id=10",
    )
    .unwrap();
    assert!(matches!(
        retained(&c, NOW, 0, &scope, None, &mut held),
        Err(error) if error.code == "storage_unavailable"
    ));
    assert_eq!(held.as_ref().unwrap().projection.balancer, original);
}

#[test]
fn returned_interval_survives_next_answer_refresh_and_failed_publication() {
    for (refresh, read) in [
        (false, None),
        (true, None),
        (false, Some("card-info")),
        (true, Some("card-info")),
        (false, Some("settings")),
        (true, Some("settings")),
    ] {
        let next_id = 2;
        // Default Good rounds to two days: Z3 gives it no fuzz range, so no
        // seed can expose a cache difference. Use a three-day initial Good
        // target (candidates 2..=4). Minimum Easy Days suppress occupied days:
        // seed 2 picks empty day 2 after a rebuild, while W8 keeps it occupied
        // in the retained cache, which picks the remaining empty day instead.
        let c = fixture();
        setting(&c, "loadBalancerEnabled", json!(true));
        let mut fields = DeckConfigMessage::builtin_defaults();
        fields.learn_steps.clear();
        let mut parameters = vec![0.5; 21];
        parameters[2] = 3.0;
        fields.set_fsrs_params_6(parameters);
        fields.easy_days_percentages = vec![0.0; 7];
        preset(&c, fields);
        let today = day::read(&c, NOW, 0).unwrap().today;
        for (id, position) in [(10, today + 2), (next_id, today + 50)] {
            let mut new = card(&c, id, id, 1, CardQueue::New);
            new.due = position as i32;
            new.interval = 0;
            new.reps = 0;
            new.remaining_steps = 0;
            effects::update(&c, &new).unwrap();
        }
        rendering(&c, &[10, next_id]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("synthetic.anki2");
        std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&path)
            .unwrap();
        c.execute("VACUUM INTO ?1", [path.to_str().unwrap()])
            .unwrap();
        drop(c);
        let c = crate::collection::schema::open_mcp(&path, true).unwrap();
        start(&c, NOW, 0).unwrap();
        let scope = json!({"deck_id":"1"});
        let mut held = None;
        let initial = head(&c, NOW, 0, &scope, None, &mut held).unwrap();
        assert_eq!(initial["cards"][0]["card_id"], "10");
        let build = held.as_ref().unwrap().projection.queues[0].build();
        let before = exact(&c);
        let cache = held.as_ref().unwrap().projection.balancer.clone();
        let mut stale = offered(&initial);
        stale["state_token"] = json!("stale");
        assert_eq!(
            super::answer(&c, NOW, 0, &scope, &stale, &mut held).unwrap()["result"],
            "changed"
        );
        assert_eq!(exact(&c), before);
        assert_eq!(held.as_ref().unwrap().projection.balancer, cache);
        let tx = c.unchecked_transaction().unwrap();
        let mut staged = held.clone();
        let first = super::answer(&tx, NOW, 0, &scope, &offered(&initial), &mut staged).unwrap();
        assert_eq!(first["result"], "accepted");
        tx.commit().unwrap();
        Retained::published(&mut staged, &c).unwrap();
        held = staged;
        drop(c);
        if let Some(read) = read {
            intervening_read(&path, &scope, read, &mut held);
        }
        let c = crate::collection::schema::open_mcp(&path, true).unwrap();
        register(&c).unwrap();
        assert_eq!(held.as_ref().unwrap().projection.queues[0].build(), build);
        let cache = held.as_ref().unwrap().projection.balancer.as_ref().unwrap();
        assert!(
            cache
                .entries(DeckConfigId(1), 2)
                .iter()
                .any(|e| e.card == CardId(10)),
            "W8 retains the original new-position contribution"
        );
        let next = BorrowedRows(&c).card(CardId(next_id)).unwrap().unwrap();
        let original =
            states::Prediction::read(&c, &next, NOW, &held.as_ref().unwrap().projection, 0).unwrap();
        let rebuilt = projection::Projection::read(&c, NOW, 0, &scope, None).unwrap();
        let fresh = states::Prediction::read(&c, &next, NOW, &rebuilt, 0).unwrap();
        let displayed = first["head"]["cards"][0].clone();
        assert_eq!(displayed["card_id"], next_id.to_string());
        assert_eq!(
            original.token, fresh.token,
            "C5 intentionally excludes cache contents"
        );
        assert_eq!(displayed["state_token"], original.wire_token(false));
        assert_ne!(
            displayed["state_token"],
            fresh.wire_token(false),
            "W14 binds different labels even when raw C5 is equal"
        );
        let exercised = displayed["labels"]["good"] != fresh.states.good.label.text();
        assert_eq!(fresh.states.good.label.text(), "2d");
        assert_ne!(displayed["labels"]["good"], fresh.states.good.label.text());
        reject_original_offer_after_rebuild(&c, &scope, &first["head"]);
        let mut next_head = first["head"].clone();
        if refresh {
            next_head = head(
                &c,
                NOW + 1000,
                0,
                &scope,
                Some(&next_id.to_string()),
                &mut held,
            )
            .unwrap();
            assert_eq!(next_head["cards"][0]["labels"], displayed["labels"]);
            assert_eq!(held.as_ref().unwrap().projection.queues[0].build(), build);
        }
        drop(c);
        let c = crate::collection::schema::open_mcp(&path, true).unwrap();
        register(&c).unwrap();
        let before = exact(&c);
        let original_cache = held.as_ref().unwrap().projection.balancer.clone();
        let request = offered(&next_head);
        // Mirror the transport: only the tentative session changes until
        // both the collection and publication checks succeed.
        let tx = c.unchecked_transaction().unwrap();
        let mut failed = held.clone();
        assert_eq!(
            super::answer(&tx, NOW + 1000, 0, &scope, &request, &mut failed).unwrap()["result"],
            "accepted"
        );
        tx.rollback().unwrap();
        assert_eq!(exact(&c), before);
        assert_eq!(held.as_ref().unwrap().projection.balancer, original_cache);
        let tx = c.unchecked_transaction().unwrap();
        let mut staged = held.clone();
        assert_eq!(
            super::answer(&tx, NOW + 1000, 0, &scope, &request, &mut staged).unwrap()["result"],
            "accepted"
        );
        tx.commit().unwrap();
        Retained::published(&mut staged, &c).unwrap();
        held = staged;
        let written = BorrowedRows(&c).card(next.id).unwrap().unwrap();
        assert_eq!(
            displayed["labels"]["good"],
            meguri_sched::states::labels::format_seconds(written.interval * 86400, 0).text()
        );
        assert_eq!(held.as_ref().unwrap().projection.queues[0].build(), build);
        assert!(
            exercised,
            "the fixture must expose differing retained and rebuilt intervals (refresh={refresh})"
        );
    }
}

fn reject_original_offer_after_rebuild(c: &Connection, scope: &Value, original_head: &Value) {
    use super::super::{Request, Session, issue, run};

    let before = exact(c);
    let changes = c.total_changes();
    let original = &original_head["cards"][0];
    // Direct queue callers, including recovery with a rebuilt cache, must
    // enforce the same wire token as the transport before any scheduler write.
    let direct = super::answer(c, NOW, 0, scope, &offered(original_head), &mut None).unwrap();
    assert_eq!(direct["result"], "changed");
    assert_eq!(exact(c), before);
    assert_eq!(c.total_changes(), changes);

    let backend = super::super::super::Backend::new([0; 32]);
    let context = super::super::super::Context {
        account: "generated-account".into(),
        publication: "generated-publication".into(),
    };
    for refresh_first in [false, true] {
        let mut session = Session::new(
            "generated-generation",
            1,
            [0; 32],
            scope.clone(),
            0,
            day::read(c, NOW, 0).unwrap().today,
        )
        .unwrap();
        issue(c, &mut session, NOW, 0, original_head.clone()).unwrap();
        let mut answer = offered(original_head);
        answer["session_id"] = json!(session.id);
        answer["answer_id"] = json!("original-offer");
        answer["minutes_west"] = json!(0);
        let refresh = json!({"session_id":session.id,"minutes_west":0,
            "shown_card_id":original["card_id"]});
        let mut slot = Some(session);
        // A missing retained cache rebuilds labels without changing raw C5 or
        // rendering. Refresh/Go back can replace the server's offered head.
        if refresh_first {
            let request = Request::parse("refresh", &serde_json::to_vec(&refresh).unwrap()).unwrap();
            let refreshed = run(
                c,
                NOW,
                "generated-generation",
                1,
                [0; 32],
                &request,
                &mut slot,
                &backend,
                &context,
            )
            .unwrap();
            assert_eq!(refreshed["shown"], "relabelled");
            assert_eq!(slot.as_ref().unwrap().head, refreshed["head"]);
        }
        let request = Request::parse("answer", &serde_json::to_vec(&answer).unwrap()).unwrap();
        let rejected = run(
            c,
            NOW,
            "generated-generation",
            1,
            [0; 32],
            &request,
            &mut slot,
            &backend,
            &context,
        )
        .unwrap();
        assert_eq!(rejected["result"], "changed");
        let current = &rejected["head"]["cards"][0];
        assert_eq!(current["card_id"], original["card_id"]);
        assert_eq!(current["render_key"], original["render_key"]);
        assert_ne!(current["labels"], original["labels"]);
        assert_ne!(current["state_token"], original["state_token"]);
        assert_eq!(slot.as_ref().unwrap().totals.answers, 0);
        assert!(slot.as_ref().unwrap().last_answer_id.is_none());
        assert_eq!(exact(c), before);
        assert_eq!(c.total_changes(), changes);
    }
}

#[test]
fn retained_queue_reuses_cutoff_and_invalidates_on_external_write_day_and_scope() {
    let c = fixture();
    card(&c, 10, 10, 1, CardQueue::New);
    let scope = json!({"deck_id":"1"});
    let mut held = None;
    let state = retained(&c, NOW, 0, &scope, None, &mut held).unwrap();
    let build = state.projection.queues[0].build();
    let cutoff = state.projection.queues[0].value().learning_cutoff;
    let state = retained(&c, NOW + 1000, 0, &scope, None, &mut held).unwrap();
    assert_eq!(state.projection.queues[0].build(), build);
    assert_eq!(state.projection.queues[0].value().learning_cutoff, cutoff);
    c.execute("UPDATE cards SET queue=-1 WHERE id=10", [])
        .unwrap();
    let state = retained(&c, NOW + 1000, 0, &scope, None, &mut held).unwrap();
    assert_ne!(state.projection.queues[0].build(), build);
    assert!(state.projection.entries(NOW + 1000).is_empty());
    let build = state.projection.queues[0].build();
    let state = retained(&c, NOW + 86400_000, 0, &scope, None, &mut held).unwrap();
    assert_ne!(state.projection.queues[0].build(), build);
    let build = state.projection.queues[0].build();
    let state = retained(
        &c,
        NOW + 86400_000,
        0,
        &json!({"all":true}),
        None,
        &mut held,
    )
    .unwrap();
    assert_ne!(state.projection.queues[0].build(), build);
}

#[test]
fn retained_identity_survives_request_connections_but_detects_unstamped_external_writes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("synthetic.anki2");
    let c = fixture();
    card(&c, 10, 10, 1, CardQueue::New);
    std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&path)
        .unwrap();
    c.execute("VACUUM INTO ?1", [path.to_str().unwrap()])
        .unwrap();
    drop(c);
    let scope = json!({"deck_id":"1"});
    let mut held = None;
    let c = crate::collection::schema::open_mcp(&path, true).unwrap();
    register(&c).unwrap();
    let state = retained(&c, NOW, 0, &scope, None, &mut held).unwrap();
    let build = state.projection.queues[0].build();
    Retained::published(&mut held, &c).unwrap();
    drop(c);
    let c = crate::collection::schema::open_mcp(&path, false).unwrap();
    register(&c).unwrap();
    let state = retained(&c, NOW + 1000, 0, &scope, None, &mut held).unwrap();
    assert_eq!(state.projection.queues[0].build(), build);
    drop(c);
    let c = crate::collection::schema::open_mcp(&path, true).unwrap();
    c.execute("UPDATE cards SET queue=-1 WHERE id=10", [])
        .unwrap();
    drop(c);
    let c = crate::collection::schema::open_mcp(&path, false).unwrap();
    register(&c).unwrap();
    let state = retained(&c, NOW + 1000, 0, &scope, None, &mut held).unwrap();
    assert_ne!(state.projection.queues[0].build(), build);
    assert!(state.projection.entries(NOW + 1000).is_empty());
}

fn run_request(
    c: &Connection,
    now: i64,
    slot: &mut Option<super::super::session::Session>,
    name: &str,
    value: Value,
) -> Value {
    let request = super::super::Request {
        name: name.into(),
        value,
        received: now,
    };
    let backend = super::super::super::Backend::new([0; 32]);
    let context = super::super::super::Context {
        account: "synthetic-account".into(),
        publication: "synthetic-publication".into(),
    };
    super::super::run(
        c,
        now,
        "generation",
        0,
        [1; 32],
        &request,
        slot,
        &backend,
        &context,
    )
    .unwrap()
}

fn intervening_read(
    path: &std::path::Path,
    scope: &Value,
    name: &str,
    held: &mut Option<Retained>,
) {
    let c = crate::collection::schema::open_mcp(path, false).unwrap();
    let mut session = super::super::session::Session::new(
        "generation",
        0,
        [1; 32],
        scope.clone(),
        0,
        day::read(&c, NOW, 0).unwrap().today,
    )
    .unwrap();
    session.queue = held.take();
    let mut slot = Some(session);
    let tx = c.unchecked_transaction().unwrap();
    let before_changes = tx.total_changes();
    let result = run_request(
        &tx,
        NOW,
        &mut slot,
        name,
        json!({"card_id":"10","changes":{}}),
    );
    assert!(result.is_object());
    assert_eq!(tx.total_changes(), before_changes);
    tx.commit().unwrap();
    crate::accounts::study::published(&c, before_changes, &mut slot).unwrap();
    *held = slot.unwrap().queue;
    assert!(held.is_some(), "{name} must preserve the retained queue");
}

#[test]
fn intervening_reads_do_not_acknowledge_unstamped_external_writes() {
    for name in ["card-info", "settings"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("synthetic.anki2");
        let c = fixture();
        card(&c, 10, 10, 1, CardQueue::New);
        rendering(&c, &[10]);
        std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&path)
            .unwrap();
        c.execute("VACUUM INTO ?1", [path.to_str().unwrap()])
            .unwrap();
        drop(c);
        let scope = json!({"deck_id":"1"});
        let mut held = None;
        let c = crate::collection::schema::open_mcp(&path, false).unwrap();
        register(&c).unwrap();
        let state = retained(&c, NOW, 0, &scope, None, &mut held).unwrap();
        let build = state.projection.queues[0].build();
        let version = state.database.version;
        assert_eq!(state.observed_changes, 0);
        drop(c);
        let c = crate::collection::schema::open_mcp(&path, true).unwrap();
        c.execute("UPDATE cards SET queue=-1 WHERE id=10", [])
            .unwrap();
        drop(c);
        intervening_read(&path, &scope, name, &mut held);
        assert_eq!(held.as_ref().unwrap().database.version, version);
        let c = crate::collection::schema::open_mcp(&path, false).unwrap();
        register(&c).unwrap();
        let state = retained(&c, NOW, 0, &scope, None, &mut held).unwrap();
        assert_ne!(state.projection.queues[0].build(), build);
        assert!(state.projection.entries(NOW).is_empty());
    }
}

#[test]
fn custom_answers_keep_the_queue_across_refresh_and_only_practice_tracks_done() {
    for kind in ["ahead", "forgotten", "practice"] {
        let c = fixture();
        setting(&c, "collapseTime", json!(1200));
        card(&c, 10, 10, 1, CardQueue::Review);
        card(&c, 11, 11, 1, CardQueue::Review);
        rendering(&c, &[10, 11]);
        if kind == "forgotten" {
            for id in [10, 11] {
                c.execute(
                    "INSERT INTO revlog VALUES(?1,?2,0,1,1,1,2500,1000,1)",
                    params![NOW - 1000 + id, id],
                )
                .unwrap();
            }
        }
        let custom = if kind == "practice" {
            json!({"kind":kind})
        } else {
            json!({"kind":kind,"days":7})
        };
        let mut slot = None;
        let tx = c.unchecked_transaction().unwrap();
        let before_changes = tx.total_changes();
        let started = run_request(
            &tx,
            NOW,
            &mut slot,
            "custom",
            json!({"generation":"generation","deck_id":"1","custom":custom}),
        );
        assert_eq!(started["result"], "started");
        tx.commit().unwrap();
        crate::accounts::study::published(&c, before_changes, &mut slot).unwrap();
        let session = slot.as_ref().unwrap();
        let scope = session.scope.clone();
        let build = session.queue.as_ref().unwrap().projection.queues[0].build();
        let mut request = offered(&session.head);
        request["session_id"] = json!(session.id);
        request["answer_id"] = json!("synthetic-first");
        request["rating"] = json!("again");
        let tx = c.unchecked_transaction().unwrap();
        let before_changes = tx.total_changes();
        let accepted = run_request(&tx, NOW, &mut slot, "answer", request.clone());
        assert_eq!(accepted["result"], "accepted");
        tx.commit().unwrap();
        crate::accounts::study::published(&c, before_changes, &mut slot).unwrap();
        let session = slot.as_ref().unwrap();
        if kind == "practice" {
            assert_eq!(session.scope["done"], json!([request["card_id"]]));
        } else {
            assert_eq!(session.scope, scope);
        }
        let labels = accepted["head"]["cards"][0]["labels"].clone();
        let refresh = json!({"session_id":session.id,"shown_card_id":accepted["head"]["cards"][0]["card_id"]});
        let refreshed = run_request(&c, NOW + 1000, &mut slot, "refresh", refresh);
        assert_eq!(refreshed["head"]["cards"][0]["labels"], labels);
        assert_eq!(
            slot.as_ref()
                .unwrap()
                .queue
                .as_ref()
                .unwrap()
                .projection
                .queues[0]
                .build(),
            build
        );
        let mut request = offered(&refreshed["head"]);
        request["session_id"] = json!(slot.as_ref().unwrap().id);
        request["answer_id"] = json!("synthetic-second");
        request["rating"] = json!("again");
        let tx = c.unchecked_transaction().unwrap();
        let before_changes = tx.total_changes();
        assert_eq!(
            run_request(&tx, NOW + 1000, &mut slot, "answer", request)["result"],
            "accepted"
        );
        tx.commit().unwrap();
        crate::accounts::study::published(&c, before_changes, &mut slot).unwrap();
        assert_eq!(slot.as_ref().unwrap().totals.answers, 2);
    }
}

#[test]
fn four_rating_predictions_match_full_queues_with_cross_root_siblings() {
    let c = fixture();
    setting(&c, "collapseTime", json!(1200));
    let mut fields = DeckConfigMessage::builtin_defaults();
    fields.bury_new = true;
    fields.relearn_steps = vec![1.0];
    preset(&c, fields);
    deck(&c, 2, "Z siblings");
    deck(&c, 3, "ZZ last");
    card(&c, 10, 10, 1, CardQueue::Review);
    for id in 20..25 {
        let mut sibling = card(&c, id, 10, 2, CardQueue::New);
        sibling.due = id as i32;
        effects::update(&c, &sibling).unwrap();
    }
    let mut survivor = card(&c, 29, 29, 2, CardQueue::New);
    survivor.due = 29;
    effects::update(&c, &survivor).unwrap();
    card(&c, 30, 30, 3, CardQueue::New);
    rendering(&c, &[10, 29, 30]);
    let mut projection =
        projection::Projection::read(&c, NOW, 0, &json!({"all":true}), None).unwrap();
    let entries = projection.entries(NOW);
    let head = projection.head(&c, NOW, 0).unwrap();
    assert_eq!(head["cards"][0]["card_id"], "10");
    assert_eq!(head["cards"][0]["predicted_next"]["again"], "10");
    assert_eq!(head["cards"][0]["predicted_next"]["good"], "29");
    for ((owner, entry), rendered) in entries.into_iter().zip(head["cards"].as_array().unwrap()) {
        let rows = BorrowedRows(&c);
        let card = rows.card(entry.id).unwrap().unwrap();
        let prediction = states::Prediction::read(&c, &card, NOW, &projection, 0).unwrap();
        let siblings = rows
            .cards_of_note(card.note_id)
            .unwrap()
            .into_iter()
            .filter(|s| {
                s.id != card.id
                    && answer::siblings::allowed(card.queue, s.queue, prediction.preset.fields())
            })
            .map(|s| s.id)
            .collect::<Vec<_>>();
        for (rating, chosen) in ["again", "hard", "good", "easy"]
            .into_iter()
            .zip(prediction.answers())
        {
            let plan = answer::plan(
                &card,
                prediction.states.current,
                chosen,
                &prediction.preset,
                prediction.retention,
                projection.day.today,
                NOW,
                0,
            )
            .unwrap();
            let mut queue = projection.queues[owner].clone();
            queue.set_current(Some(card.id));
            queue
                .answer(
                    card.id,
                    meguri_sched::session::Requeue::from_answer(
                        &plan.card,
                        chosen.state,
                        projection.day.next_day_at,
                    ),
                    &siblings,
                    NOW / 1000,
                )
                .unwrap();
            let expected = queue.read(NOW / 1000, 1).first().map(|e| e.id).or_else(|| {
                projection
                    .queues
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != owner)
                    .find_map(|(_, q)| {
                        let mut q = q.clone();
                        q.read(NOW / 1000, usize::MAX)
                            .iter()
                            .find(|e| !siblings.contains(&e.id))
                            .map(|e| e.id)
                    })
            });
            assert_eq!(
                rendered["predicted_next"][rating],
                expected
                    .map(|id| json!(id.0.to_string()))
                    .unwrap_or(Value::Null)
            );
        }
    }
}

#[test]
fn answer_without_burial_preserves_other_roots_storage_and_current_card() {
    let c = fixture();
    deck(&c, 2, "Z other");
    let before = card(&c, 10, 10, 1, CardQueue::Review);
    card(&c, 20, 20, 2, CardQueue::New);
    let mut projection =
        projection::Projection::read(&c, NOW, 0, &json!({"all":true}), None).unwrap();
    let other = projection
        .queues
        .iter()
        .position(|q| q.presented(CardId(20)))
        .unwrap();
    projection.queues[other].set_current(Some(CardId(20)));
    let main = projection.queues[other].value().main.as_ptr();
    let counts = projection.queues[other].value().counts;
    let prediction = states::Prediction::read(&c, &before, NOW, &projection, 0).unwrap();
    let chosen = prediction.states.good;
    let plan = answer::plan(
        &before,
        prediction.states.current,
        &chosen,
        &prediction.preset,
        prediction.retention,
        projection.day.today,
        NOW,
        0,
    )
    .unwrap();
    projection
        .accept(&before, &plan.card, chosen.state, &[], NOW)
        .unwrap();
    assert_eq!(projection.queues[other].value().main.as_ptr(), main);
    assert_eq!(projection.queues[other].value().counts, counts);
    assert_eq!(projection.queues[other].current(), Some(CardId(20)));
}

/// Yesterday's sibling burial, as a native device leaves it on the server.
fn buried_yesterday() -> (Connection, i64) {
    let c = fixture();
    let mut fields = DeckConfigMessage::builtin_defaults();
    fields.bury_reviews = true;
    preset(&c, fields);
    let mut buried = card(&c, 10, 10, 1, CardQueue::BuriedByScheduler);
    buried.mtime = EpochSecs(NOW / 1000 - 86_400);
    effects::update(&c, &buried).unwrap();
    rendering(&c, &[10]);
    let today = i64::from(day::read(&c, NOW, 0).unwrap().today);
    (c, today)
}

#[test]
fn first_answer_after_rollover_counts_the_card_and_buries_its_siblings() {
    let (c, today) = buried_yesterday();
    setting(&c, "lastUnburied", json!(today - 1));
    let scope = json!({"deck_id":"1"});
    let mut slot = None;
    let first = head(&c, NOW, 0, &scope, None, &mut slot).unwrap();
    assert_eq!(first["cards"][0]["card_id"], "10");
    card(&c, 11, 10, 1, CardQueue::Review);
    let first = head(&c, NOW, 0, &scope, Some("10"), &mut slot).unwrap();
    let request = offered(&first);
    let result = answer(&c, NOW, 0, &scope, &request, &mut slot).unwrap();
    assert_eq!(result["result"], "accepted");
    let rows = BorrowedRows(&c);
    let deck = rows.deck(DeckId(1)).unwrap().unwrap();
    assert_eq!(deck.common.review_studied, 1);
    assert_eq!(
        rows.card(CardId(11)).unwrap().unwrap().queue,
        CardQueue::BuriedByScheduler
    );
}

#[test]
fn a_native_day_marker_never_hides_cards_buried_before_today() {
    let (c, today) = buried_yesterday();
    // The device restored its own cards, then synced only the marker.
    setting(&c, "lastUnburied", json!(today));
    let mut buried_today = card(&c, 11, 11, 1, CardQueue::BuriedByUser);
    buried_today.mtime = EpochSecs(NOW / 1000);
    effects::update(&c, &buried_today).unwrap();
    let before = exact(&c);
    let value = overview(&c, NOW, 0, "synthetic-generation").unwrap();
    assert_eq!(value["decks"][0]["counts"]["review"], 1);
    assert_eq!(value["decks"][0]["buried"], 1);
    assert_eq!(exact(&c), before);
    start(&c, NOW, 0).unwrap();
    let rows = BorrowedRows(&c);
    let restored = rows.card(CardId(10)).unwrap().unwrap();
    assert_eq!(restored.queue, CardQueue::Review);
    assert_eq!(restored.mtime.0, NOW / 1000 - 86_400);
    assert_eq!(
        rows.card(CardId(11)).unwrap().unwrap().queue,
        CardQueue::BuriedByUser
    );
}

#[test]
fn a_study_tag_keeps_every_other_tag_on_a_heavily_tagged_note() {
    let c = fixture();
    let old = (0..300).map(|n| format!("Tag{n:03}")).collect::<Vec<_>>().join(" ");
    let (tags, registered) =
        crate::collection::mcp::write::append_tag(&c, &format!(" {old} "), "leech").unwrap();
    assert_eq!(tags, format!(" leech {old} "));
    assert_eq!(registered, ["leech"]);
}
