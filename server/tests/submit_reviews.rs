// SPDX-License-Identifier: MIT
//! M18 over real HTTP: graded reviews from another application, next to the
//! same answers given in web study.
#![cfg(feature = "test-hooks")]
use crate::support;
use crate::{api_keys::{create, fails, ok}, mcp_oauth::{grant, mcp_request}, study::{answer, data, generation, path, request, seed, start}};
use meguri_model::{clock::UtcOffset, proto::{ProtoBlob, deck_config::DeckConfigMessage}};
use meguri_sched::timing::{DayInputs, creation_offset, sched_day};
use meguri_sync_server::collection::schema;
use rusqlite::{Connection, params, types::Value as Cell};
use serde_json::{Value, json};
use support::*;

const DAY: i64 = 86_400;
const NEW: i64 = 101;
const NEW_EASY: i64 = 102;
const LEARNING: i64 = 103;
const DUE: i64 = 104;
const OVERDUE: i64 = 105;
const EARLY: i64 = 106;
const SIBLING: i64 = 107;
const LEECH: i64 = 108;

fn now() -> i64 { (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64 }
fn open(h: &Harness, id: &str) -> Connection { schema::open(&path(h, id), true).unwrap() }
fn count(c: &Connection, sql: &str) -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() }

/// Cards of every kind on top of the shared study fixture, FSRS on.
fn prepare(h: &Harness, id: &str) -> i64 {
    seed(h, id);
    let c = open(h, id);
    let second = now() / 1000;
    let created = (second / DAY - 100) * DAY + 4 * 3600;
    c.execute("UPDATE col SET crt=?1", [created]).unwrap();
    c.execute("INSERT INTO config VALUES('fsrs',0,0,?1)", [b"true".as_slice()]).unwrap();
    let mut preset = DeckConfigMessage::builtin_defaults();
    preset.learn_steps = vec![1.0, 10.0];
    preset.relearn_steps = vec![10.0];
    preset.bury_new = true;
    preset.bury_reviews = true;
    preset.leech_threshold = 8;
    preset.leech_action = 0;
    preset.reviews_per_day = 200;
    preset.cap_answer_time_to_secs = 60;
    c.execute("UPDATE deck_config SET config=?1", [ProtoBlob::new(preset).to_bytes().into_owned()]).unwrap();
    let today = i64::from(sched_day(&DayInputs { crt: created, creation_offset: creation_offset(Some(0)), rollover_hour: 4, now: second,
        offset: UtcOffset::from_seconds(3600).unwrap() }).today);
    let card = |cid: i64, nid: i64, kind: i64, due: i64, interval: i64, lapses: i64, left: i64, data: Value| {
        c.execute("INSERT OR IGNORE INTO notes VALUES(?1,?2,10,0,0,'',?3,'Generated prompt',0,0,'')",
            params![nid, format!("generated-{nid}"), format!("Generated prompt {nid}\u{1f}Generated response")]).unwrap();
        let factor = if kind == 0 { 0 } else { 2500 };
        c.execute("INSERT INTO cards VALUES(?1,?2,1,0,0,0,?3,?3,?4,?5,?6,?7,?8,?9,0,0,0,?10)",
            params![cid, nid, kind, due, interval, factor, i64::from(kind != 0) * 5, lapses, left, data.to_string()]).unwrap();
    };
    let memory = |days_ago: i64, stability: f64| json!({"s":stability,"d":5.0,"dr":0.9,"decay":0.5,"lrt":second - days_ago * DAY});
    card(LEARNING, 13, 1, second - 60, 0, 0, 1, memory(0, 2.0));
    card(DUE, 14, 2, today, 10, 0, 0, memory(10, 10.0));
    card(SIBLING, 14, 0, 7, 0, 0, 0, json!({}));
    card(OVERDUE, 15, 2, today - 20, 10, 0, 0, memory(30, 10.0));
    card(EARLY, 16, 2, today + 5, 10, 0, 0, memory(5, 10.0));
    card(LEECH, 18, 2, today, 3, 7, 0, memory(3, 3.0));
    today
}
/// The administrator studies on the web; the member uses the API.
async fn accounts() -> (Harness, String, String, String, String) {
    let h = Harness::new().await;
    let web = h.setup().await["id"].as_str().unwrap().to_owned();
    let cookie = h.login("root.admin", PASSWORD).await;
    let api = h.member(&cookie, "review.member").await["id"].as_str().unwrap().to_owned();
    let member = h.login("review.member", PASSWORD).await;
    let (key, _) = create(&h, &member, "Reader", "read_write").await;
    prepare(&h, &web);
    prepare(&h, &api);
    (h, web, cookie, api, key)
}
async fn single() -> (Harness, String, String, String) { let (h, id, cookie, key, _) = dated().await; (h, id, cookie, key) }
async fn dated() -> (Harness, String, String, String, i64) {
    let h = Harness::new().await;
    let id = h.setup().await["id"].as_str().unwrap().to_owned();
    let cookie = h.login("root.admin", PASSWORD).await;
    let (key, _) = create(&h, &cookie, "Reader", "read_write").await;
    let today = prepare(&h, &id);
    (h, id, cookie, key, today)
}
fn review(name: &str, card: i64, rating: &str) -> Value {
    json!({"review_id":name,"card_id":card.to_string(),"rating":rating,"answered_at_ms":now(),"taken_ms":3000})
}
fn batch(reviews: &[Value]) -> Value { json!({"minutes_west":-60,"reviews":reviews}) }
async fn submit(h: &Harness, key: &str, reviews: &[Value]) -> Vec<Value> {
    ok(h, key, "submit_reviews", batch(reviews)).await["results"].as_array().unwrap().clone()
}
fn statuses(results: &[Value]) -> Vec<&str> { results.iter().map(|r| r["status"].as_str().unwrap()).collect() }

/// Every stored value except IDs and times. A learning card is due relative
/// to its answer, and an answer falls anywhere within a second.
#[derive(Debug, PartialEq)]
struct Rows { cards: Vec<Vec<Cell>>, revlog: Vec<Vec<Cell>>, decks: Vec<Vec<Cell>>, notes: Vec<Vec<Cell>>, tags: Vec<Vec<Cell>>, config: Vec<Vec<Cell>> }
fn rows(c: &Connection, filter: &str) -> (Rows, Vec<(i64, i64)>) {
    let read = |sql: &str| -> Vec<Vec<Cell>> {
        let mut q = c.prepare(sql).unwrap();
        let columns = q.column_count();
        q.query_map([], |r| (0..columns).map(|i| r.get(i)).collect()).unwrap().collect::<rusqlite::Result<_>>().unwrap()
    };
    let learning = c.prepare(&format!("SELECT id,due-json_extract(data,'$.lrt') FROM cards WHERE type IN(1,3) AND {filter} ORDER BY id")).unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
    (Rows {
        cards: read(&format!("SELECT id,nid,did,ord,type,queue,CASE WHEN type IN(1,3) THEN 0 ELSE due END,ivl,factor,reps,lapses,left,odue,odid,flags,json_remove(data,'$.lrt') FROM cards WHERE {filter} ORDER BY id")),
        revlog: read("SELECT cid,ease,ivl,lastIvl,factor,time,type FROM revlog ORDER BY id"),
        decks: read("SELECT id,name,common,kind FROM decks WHERE id=1"),
        notes: read("SELECT id,tags,flds FROM notes ORDER BY id"),
        tags: read("SELECT tag FROM tags"),
        config: read("SELECT key,val FROM config WHERE key IN('lastUnburied','rollover')"),
    }, learning)
}
fn equal(h: &Harness, web: &str, api: &str, filter: &str) {
    let ((web, web_due), (api, api_due)) = (rows(&open(h, web), filter), rows(&open(h, api), filter));
    assert_eq!(web, api);
    assert_eq!(web_due.len(), api_due.len());
    for (a, b) in web_due.iter().zip(&api_due) { assert!(a.0 == b.0 && (a.1 - b.1).abs() <= 5, "{a:?} {b:?}"); }
}
/// Grade each wanted card once, in the order the session offers them.
async fn study(h: &Harness, cookie: &str, id: &str, started: &Value, ratings: &[(i64, &str)]) -> Vec<Value> {
    let mut live = started.clone();
    let mut given = Vec::new();
    while given.len() < ratings.len() {
        let card = live["head"]["cards"][0]["card_id"].as_str().unwrap_or_else(|| panic!("no card left after {given:?}")).to_owned();
        let rating = ratings.iter().find(|r| r.0.to_string() == card).unwrap_or_else(|| panic!("unexpected card {card}")).1;
        let mut body = answer(&live, &format!("generated-{card}"));
        body["rating"] = json!(rating);
        let done = data(h, cookie, id, "answer", body).await;
        assert_eq!(done["result"], "accepted", "{done}");
        given.push(review(&format!("review-{card}"), card.parse().unwrap(), rating));
        live["head"] = done["head"].clone();
    }
    given
}

#[tokio::test]
async fn new_learning_due_and_overdue_answers_store_what_web_study_stores() {
    let (h, web, cookie, api, key) = accounts().await;
    let started = start(&h, &cookie, &web).await;
    let given = study(&h, &cookie, &web, &started,
        &[(NEW, "good"), (NEW_EASY, "easy"), (LEARNING, "hard"), (DUE, "good"), (OVERDUE, "again"), (LEECH, "again")]).await;
    // The API counts steps from the request, so give the answers a fresh time.
    let given: Vec<Value> = given.into_iter().map(|mut r| { r["answered_at_ms"] = json!(now()); r }).collect();
    let results = submit(&h, &key, &given).await;
    assert_eq!(statuses(&results), vec!["accepted"; 6]);
    equal(&h, &web, &api, "1");
    let c = open(&h, &api);
    assert_eq!(count(&c, "SELECT count(*) FROM revlog"), 6);
    assert_eq!(count(&c, &format!("SELECT queue FROM cards WHERE id={SIBLING}")), -2, "the sibling is buried");
    assert_eq!(count(&c, &format!("SELECT queue FROM cards WHERE id={LEECH}")), -1, "the leech is suspended");
    // Each outcome says what the card now holds.
    for (sent, result) in given.iter().zip(&results) {
        assert_eq!(result["review_id"], sent["review_id"]);
        let card = sent["card_id"].as_str().unwrap();
        let (kind, due, interval, data): (i64, i64, i64, String) = c.query_row("SELECT type,due,ivl,data FROM cards WHERE id=?1", [card],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap();
        let logged: i64 = c.query_row("SELECT ivl FROM revlog WHERE cid=?1", [card], |r| r.get(0)).unwrap();
        assert_eq!(result["interval"], json!({"value":logged.abs(),"unit":if logged < 0 {"seconds"} else {"days"}}));
        assert_eq!(result["stability"], serde_json::from_str::<Value>(&data).unwrap()["s"]);
        assert_eq!((&result["leech"], &result["suspended"]), (&json!(card == "108"), &json!(card == "108")));
        if kind == 2 {
            assert_eq!(result["interval"]["value"], interval);
        }
        // A day number becomes the start of that study day, 04:00 at UTC+1.
        let created = count(&c, "SELECT crt FROM col");
        let day = created.div_euclid(DAY) + due;
        let expected = if logged < 0 { due } else { day * DAY + 3 * 3600 };
        assert_eq!(result["due_at_ms"], expected * 1000, "{result}");
    }
    h.stop().await;
}

/// Web study reaches a card before its day only through Review ahead. Its
/// temporary deck takes the daily count and makes the history row type 3; the
/// API records type 1 in the card's own deck, as Grade Now does.
#[tokio::test]
async fn an_early_answer_stores_what_web_review_ahead_stores_except_the_filtered_marks() {
    let (h, web, cookie, api, key) = accounts().await;
    for id in [&web, &api] { open(&h, id).execute("DELETE FROM cards WHERE id<>?1", [EARLY]).unwrap(); }
    let ahead = json!({"generation":generation(&h, &cookie, &web).await,"action_id":"generated-ahead","deck_id":"1","custom":{"kind":"ahead","days":7},"minutes_west":-60});
    let started = data(&h, &cookie, &web, "custom", ahead).await["started"].clone();
    let given = study(&h, &cookie, &web, &started, &[(EARLY, "good")]).await;
    let results = submit(&h, &key, &given).await;
    assert_eq!(statuses(&results), ["accepted"]);
    let ((mut a, _), (b, _)) = (rows(&open(&h, &web), "1"), rows(&open(&h, &api), "1"));
    assert_eq!((&a.revlog[0][6], &b.revlog[0][6]), (&Cell::Integer(3), &Cell::Integer(1)));
    a.revlog[0][6] = Cell::Integer(1);
    assert_eq!((a.cards, a.revlog), (b.cards, b.revlog));
    // The API counts the review in the card's own deck.
    let studied = |id: &str| -> i32 {
        let c = open(&h, id);
        let mut q = c.prepare("SELECT common FROM decks").unwrap();
        q.query_map([], |r| r.get::<_, Vec<u8>>(0)).unwrap()
            .map(|b| ProtoBlob::<meguri_model::proto::deck::DeckCommon>::decode(&b.unwrap()).unwrap().review_studied).sum()
    };
    assert_eq!((studied(&web), studied(&api)), (1, 1));
    h.stop().await;
}

#[tokio::test]
async fn a_repeat_counts_once_concurrently_after_a_restart_and_in_one_batch() {
    let (h, id, _, key) = single().await;
    let one = review("same", DUE, "good");
    // Eight at once: they queue on the account, and one is recorded.
    let send = || h.client.post(format!("{}/api/v1/submit_reviews", h.base)).bearer_auth(&key).json(&batch(std::slice::from_ref(&one))).send();
    let sent: Vec<_> = (0..8).map(|_| tokio::spawn(send())).collect();
    let mut results = Vec::new();
    for reply in sent { results.push(reply.await.unwrap().unwrap().json::<Value>().await.unwrap()["results"][0].clone()); }
    let first = results.iter().find(|r| r["status"] == "accepted").unwrap().clone();
    assert_eq!(results.iter().filter(|r| r["status"] == "already_recorded").count(), 7, "{results:?}");
    for mut repeat in results { repeat["status"] = json!("accepted"); assert_eq!(repeat, first, "a repeat returns the first outcome"); }
    // The key is new to the server process and the content is the same.
    let h = Harness::reopen(h.stop().await).await;
    let mut wrong = one.clone();
    wrong["rating"] = json!("again");
    let results = submit(&h, &key, &[one, wrong, review("twice", NEW, "good"), review("twice", NEW, "easy")]).await;
    assert_eq!(statuses(&results), ["already_recorded", "conflict", "accepted", "conflict"]);
    assert_eq!(results[0]["due_at_ms"], first["due_at_ms"]);
    assert_eq!(results[1], json!({"review_id":"same","status":"conflict"}));
    let c = open(&h, &id);
    assert_eq!(count(&c, "SELECT count(*) FROM revlog"), 2);
    // Receipts expire after 30 days, never earlier, and name nothing readable.
    let receipts = Connection::open(h.path().join("state/study.sqlite")).unwrap();
    receipts.execute("UPDATE review_receipts SET created=created-?1", [30 * DAY * 1000 - 60_000]).unwrap();
    let bytes = std::fs::read(h.path().join("state/study.sqlite-wal")).unwrap();
    assert!(!bytes.windows(5).any(|w| w == b"twice"));
    let again = review("other", NEW_EASY, "good");
    assert_eq!(statuses(&submit(&h, &key, &[again]).await), ["accepted"]);
    assert_eq!(count(&receipts, "SELECT count(*) FROM review_receipts"), 3);
    receipts.execute("UPDATE review_receipts SET created=created-60001", []).unwrap();
    submit(&h, &key, &[review("last", LEARNING, "good")]).await;
    assert_eq!(count(&receipts, "SELECT count(*) FROM review_receipts"), 2);
    h.stop().await;
}

#[tokio::test]
async fn a_crash_around_the_commit_neither_loses_nor_repeats_a_review() {
    use std::{io::BufRead, process::{Command, Stdio}};
    for (phase, committed) in [("submit_reviews_before_commit", false), ("submit_reviews_after_commit", true)] {
        let (h, id, _, key) = single().await;
        let body = batch(&[review("lost", DUE, "good"), review("also", OVERDUE, "hard")]);
        let temp = h.stop().await;
        let (signal, sweep) = (temp.path().join("review-phase"), temp.path().join("review-sweep"));
        let mut child = Child(Command::new(binary()).args(["serve", temp.path().join("owner").to_str().unwrap(), ORIGIN, "127.0.0.1:0"])
            .env("MEGURI_TEST_KILL_PHASE", phase).env("MEGURI_TEST_SIGNAL_FILE", &signal)
            // Park the startup backup sweep: while it reads the collection, a write is busy.
            .env("MEGURI_TEST_BACKUP_START_SIGNAL", &sweep)
            .stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap());
        let stdout = child.0.stdout.take().unwrap();
        let line = within(tokio::task::spawn_blocking(move || {
            let mut line = String::new();
            std::io::BufReader::new(stdout).read_line(&mut line).unwrap();
            line
        })).await.unwrap();
        let base = format!("http://{}", line.trim().strip_prefix("listening ").unwrap());
        wait_file(&sweep, &mut child).await;
        let send = reqwest::Client::builder().no_proxy().build().unwrap()
            .post(format!("{base}/api/v1/submit_reviews")).bearer_auth(&key).json(&body).send();
        let lost = tokio::spawn(send);
        wait_file(&signal, &mut child).await;
        child.0.kill().unwrap();
        child.0.wait().unwrap();
        assert!(within(lost).await.unwrap().is_err(), "the response is lost");
        let h = Harness::reopen(temp).await;
        assert_eq!(count(&open(&h, &id), "SELECT count(*) FROM revlog"), if committed { 2 } else { 0 }, "{phase}");
        let results = ok(&h, &key, "submit_reviews", body.clone()).await["results"].clone();
        let expected = if committed { "already_recorded" } else { "accepted" };
        assert_eq!(statuses(results.as_array().unwrap()), [expected; 2], "{phase}");
        assert!(results[0]["due_at_ms"].is_i64());
        assert_eq!(count(&open(&h, &id), "SELECT count(*) FROM revlog"), 2, "{phase}");
        h.stop().await;
    }
}

#[tokio::test]
async fn refused_cards_never_stop_the_others_and_can_be_sent_again() {
    let (h, id, _, key) = single().await;
    let c = open(&h, &id);
    c.execute("DELETE FROM cards WHERE id=?1", [NEW]).unwrap();
    c.execute("UPDATE cards SET queue=-1 WHERE id=?1", [OVERDUE]).unwrap();
    c.execute("UPDATE cards SET did=2,odid=1,odue=5 WHERE id=?1", [EARLY]).unwrap();
    c.execute("UPDATE cards SET did=99 WHERE id=?1", [NEW_EASY]).unwrap();
    // A sibling whose stored row cannot be read refuses only its own note.
    c.execute("INSERT INTO cards SELECT 109,nid,did,ord,mod,usn,9,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM cards WHERE id=?1", [SIBLING]).unwrap();
    c.execute("UPDATE cards SET nid=19 WHERE id IN(109,?1)", [SIBLING]).unwrap();
    // A second preset that the scheduler refuses.
    let mut preset = DeckConfigMessage::builtin_defaults();
    preset.set_fsrs_params_6(vec![1.0; 34]);
    c.execute("INSERT INTO deck_config VALUES(2,'Refused preset',0,0,?1)", [ProtoBlob::new(preset).to_bytes().into_owned()]).unwrap();
    let mut normal = meguri_model::proto::deck::NormalDeck::default();
    normal.config_id = 2;
    let kind = meguri_model::proto::deck::DeckKindMessage::new(meguri_model::proto::deck::DeckKind::Normal(normal));
    c.execute("INSERT INTO decks SELECT 3,'Refused deck',0,0,common,?1 FROM decks WHERE id=1", [ProtoBlob::new(kind).to_bytes().into_owned()]).unwrap();
    c.execute("UPDATE cards SET did=3 WHERE id=?1", [LEECH]).unwrap();
    let suspended: String = c.query_row("SELECT quote(due)||quote(ivl)||quote(mod)||quote(usn)||data FROM cards WHERE id=?1", [OVERDUE], |r| r.get(0)).unwrap();
    let sent = [review("a", NEW, "good"), review("b", DUE, "good"), review("c", OVERDUE, "good"), review("d", EARLY, "good"),
        review("e", NEW_EASY, "good"), review("f", LEECH, "good"), review("h", SIBLING, "good"), review("g", LEARNING, "easy")];
    let results = submit(&h, &key, &sent).await;
    assert_eq!(statuses(&results), ["not_found", "accepted", "suspended", "filtered_deck", "unsupported_card", "unsupported_preset", "unsupported_card", "accepted"]);
    assert_eq!(results[2], json!({"review_id":"c","status":"suspended"}));
    assert_eq!(count(&c, "SELECT count(*) FROM revlog"), 2);
    assert_eq!(c.query_row("SELECT quote(due)||quote(ivl)||quote(mod)||quote(usn)||data FROM cards WHERE id=?1", [OVERDUE], |r| r.get::<_, String>(0)).unwrap(), suspended);
    c.execute("UPDATE cards SET queue=2 WHERE id=?1", [OVERDUE]).unwrap();
    assert_eq!(statuses(&submit(&h, &key, &sent).await),
        ["not_found", "already_recorded", "accepted", "filtered_deck", "unsupported_card", "unsupported_preset", "unsupported_card", "already_recorded"]);
    // A call that records nothing changes nothing, not even the stamps.
    let stamps = "SELECT usn||':'||mod FROM col";
    let before: String = c.query_row(stamps, [], |r| r.get(0)).unwrap();
    submit(&h, &key, &sent).await;
    assert_eq!(c.query_row(stamps, [], |r| r.get::<_, String>(0)).unwrap(), before);
    c.execute("UPDATE config SET val=?1 WHERE key='fsrs'", [b"false".as_slice()]).unwrap();
    fails(&h, &key, "submit_reviews", batch(&sent), 422, "unsupported_collection").await;
    h.stop().await;
}

#[tokio::test]
async fn buried_cards_count_nowhere_and_times_stay_between_the_last_review_and_now() {
    let (h, id, _, key, today) = dated().await;
    let c = open(&h, &id);
    // Buried today: day maintenance leaves the card buried.
    c.execute("INSERT INTO config VALUES('lastUnburied',0,0,?1)", [today.to_string().into_bytes()]).unwrap();
    c.execute("UPDATE cards SET queue=-3,mod=?1 WHERE id=?2", params![now() / 1000, OVERDUE]).unwrap();
    let counts = |c: &Connection| c.query_row("SELECT common FROM decks WHERE id=1", [], |r| r.get::<_, Vec<u8>>(0))
        .map(|b| ProtoBlob::<meguri_model::proto::deck::DeckCommon>::decode(&b).unwrap().clone()).unwrap();
    let known = count(&c, &format!("SELECT json_extract(data,'$.lrt') FROM cards WHERE id={LEARNING}")) * 1000;
    let begin = now();
    // A long run of taken IDs, with a much later row at the end of the table.
    c.execute_batch(&format!("WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM n WHERE i<1499) INSERT INTO revlog SELECT {begin}-7200000+i,1,0,3,1,1,2500,1,1 FROM n;")).unwrap();
    let timed = |name: &str, card: i64, at: i64, taken: u64| json!({"review_id":name,"card_id":card.to_string(),"rating":"good","answered_at_ms":at,"taken_ms":taken});
    let hour_ago = begin - 3_600_000;
    let results = submit(&h, &key, &[
        timed("buried", OVERDUE, hour_ago, 5000), timed("collides", DUE, hour_ago, 9_000_000), timed("ancient", LEARNING, 0, 0),
        timed("future", EARLY, begin + 9 * DAY * 1000, 1), timed("step", NEW, hour_ago, 1), timed("next", NEW, 0, 1), timed("run", LEECH, begin - 7_200_000, 1),
    ]).await;
    assert_eq!(statuses(&results), vec!["accepted"; 7]);
    assert_eq!(c.query_row("SELECT id FROM revlog WHERE cid=?1", [LEECH], |r| r.get::<_, i64>(0)).unwrap(), begin - 7_200_000 + 1500);
    let row = |card: i64, n: i64| c.query_row("SELECT id,time FROM revlog WHERE cid=?1 ORDER BY id LIMIT 1 OFFSET ?2", [card, n], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).unwrap();
    let last = |card: i64| count(&c, &format!("SELECT json_extract(data,'$.lrt') FROM cards WHERE id={card}"));
    assert_eq!(row(OVERDUE, 0), (hour_ago, 5000));
    assert_eq!(row(DUE, 0), (hour_ago + 1, 60_000), "a taken ID moves by a millisecond; the time is capped");
    assert_eq!(last(DUE), (hour_ago + 1) / 1000);
    let learning = row(LEARNING, 0).0;
    assert_eq!(learning, known, "never before the last review");
    let early = row(EARLY, 0).0;
    assert!(early >= begin && early <= now(), "never after the request");
    assert!(row(NEW, 1).0 == hour_ago + 3, "the second answer follows the first");
    // Steps and days run from the request, not from the old answer.
    assert!(results[4]["due_at_ms"].as_i64().unwrap() >= begin, "{}", results[4]);
    assert_eq!(count(&c, &format!("SELECT queue FROM cards WHERE id={OVERDUE}")), 2, "a buried card becomes active");
    let common = counts(&c);
    assert_eq!((common.review_studied, common.new_studied), (3, 1), "the buried card is in neither count");
    h.stop().await;
}

#[tokio::test]
async fn an_open_web_session_refreshes_and_goes_on() {
    let (h, id, cookie, key) = single().await;
    let started = start(&h, &cookie, &id).await;
    let mut session = started.clone();
    let first = data(&h, &cookie, &id, "answer", answer(&session, "generated-first")).await;
    assert_eq!(first["result"], "accepted");
    session["head"] = first["head"].clone();
    let shown = session["head"]["cards"][0]["card_id"].as_str().unwrap().parse().unwrap();
    assert_eq!(statuses(&submit(&h, &key, &[review("elsewhere", shown, "easy")]).await), ["accepted"]);
    // The offer on screen is stale: nothing is counted twice.
    let stale = data(&h, &cookie, &id, "answer", answer(&session, "generated-stale")).await;
    assert!(stale["result"] == "not_current" || stale["result"] == "changed", "{stale}");
    let fresh = data(&h, &cookie, &id, "refresh", json!({"session_id":started["session_id"],"minutes_west":-60,"shown_card_id":null})).await;
    session["head"] = fresh["head"].clone();
    assert_ne!(session["head"]["cards"][0]["card_id"], shown.to_string());
    // Both answers changed the deck's counts, so the older one cannot be undone.
    assert!(fresh["head"]["undo"].is_null());
    let later = data(&h, &cookie, &id, "answer", answer(&session, "generated-later")).await;
    assert_eq!(later["result"], "accepted");
    let c = open(&h, &id);
    assert_eq!(count(&c, "SELECT count(*) FROM revlog"), 3);
    assert_eq!(count(&c, &format!("SELECT count(*) FROM revlog WHERE cid={shown}")), 1);
    // Its own newer answers can still be undone.
    data(&h, &cookie, &id, "undo", json!({"session_id":started["session_id"],"step_id":later["head"]["undo"]["step_id"]})).await;
    assert_eq!(count(&c, "SELECT count(*) FROM revlog"), 2);
    assert_eq!(request(&h, &cookie, &id, "overview", json!({"minutes_west":-60})).await.status(), 200);
    h.stop().await;
}

/// Rows that together exceed one recovery intent: day maintenance of a large
/// backlog, and leeches on huge notes. One note is too large even alone.
#[tokio::test]
async fn a_call_larger_than_one_commit_still_saves_every_review_that_fits() {
    let (h, id, _, key) = single().await;
    let c = open(&h, &id);
    c.execute_batch("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<6000)
        INSERT INTO cards SELECT 100000+i,14,1,0,1,0,2,-2,9000,10,2500,5,0,0,0,0,0,'{\"s\":10,\"d\":5,\"dr\":0.9,\"decay\":0.5}' FROM n;").unwrap();
    for (n, bytes) in [(1, 150_000), (2, 150_000), (3, 150_000), (4, 450_000)] {
        c.execute("INSERT INTO notes SELECT 100+?1,'generated-large-'||?1,mid,0,0,'',replace(hex(zeroblob(?2/2)),'0','x'),'x',0,0,'' FROM notes WHERE id=18", params![n, bytes]).unwrap();
        c.execute("INSERT INTO cards SELECT 200+?1,100+?1,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM cards WHERE id=?2", [n, LEECH]).unwrap();
    }
    let sent = [review("1", 201, "again"), review("2", 202, "again"), review("4", 204, "again"), review("3", 203, "again"), review("5", NEW, "good")];
    let results = submit(&h, &key, &sent).await;
    assert_eq!(statuses(&results), ["accepted", "accepted", "unsupported_card", "accepted", "accepted"]);
    assert_eq!(count(&c, "SELECT count(*) FROM cards WHERE id>100000 AND queue=-2"), 0, "the backlog is restored");
    assert_eq!(count(&c, "SELECT count(*) FROM revlog"), 4);
    assert_eq!(count(&c, "SELECT count(*) FROM notes WHERE tags LIKE '%leech%'"), 3);
    assert_eq!(count(&c, "SELECT lapses FROM cards WHERE id=204"), 7);
    assert_eq!(statuses(&submit(&h, &key, &sent).await), ["already_recorded", "already_recorded", "unsupported_card", "already_recorded", "already_recorded"]);
    h.stop().await;
}

#[tokio::test]
async fn a_device_receives_the_review_in_its_next_incremental_sync() {
    async fn native(h: &Harness, key: &str, name: &str, body: Value) -> Value {
        let r = h.client.post(format!("{}/sync/{name}", h.base))
            .header("anki-sync", json!({"v":11,"k":key,"s":"generated-review-peer","c":"synthetic"}).to_string())
            .body(zstd::stream::encode_all(serde_json::to_vec(&body).unwrap().as_slice(), 0).unwrap()).send().await.unwrap();
        assert_eq!(r.status(), 200, "{name}");
        serde_json::from_slice(&zstd::stream::decode_all(r.bytes().await.unwrap().as_ref()).unwrap()).unwrap()
    }
    let (h, id, _, key) = single().await;
    let (_, device) = h.service.native_login(IP, "root.admin", PASSWORD.into()).await.unwrap();
    let before = native(&h, &device, "meta", json!({"v":11,"cv":"synthetic"})).await;
    // Rows from before this instant are the device's own state already.
    open(&h, &id).execute("UPDATE col SET usn=usn+1", []).unwrap();
    let min = before["usn"].as_i64().unwrap() + 1;
    submit(&h, &key, &[review("synced", DUE, "good"), review("leech", LEECH, "again")]).await;
    assert!(native(&h, &device, "meta", json!({"v":11,"cv":"synthetic"})).await["usn"].as_i64().unwrap() > min);
    native(&h, &device, "start", json!({"minUsn":min,"lnewer":false,"graves":null})).await;
    let changes = native(&h, &device, "applyChanges", json!({"changes":{"models":[],"decks":[[],[]],"tags":[]}})).await;
    assert_eq!(changes["tags"], json!(["leech"]));
    assert_eq!(changes["decks"][0].as_array().unwrap().len(), 1, "the studied counts travel with the deck");
    let chunk = native(&h, &device, "chunk", json!({})).await;
    let ids = |name: &str, column: usize| { let mut ids = chunk[name].as_array().unwrap().iter().map(|r| r[column].as_i64().unwrap()).collect::<Vec<_>>(); ids.sort(); ids };
    assert_eq!(ids("cards", 0), [DUE, SIBLING, LEECH]);
    assert_eq!(ids("revlog", 1), [DUE, LEECH]);
    assert_eq!(ids("notes", 0), [18]);
    // The round owns the writer now: a review waits instead of breaking it.
    fails(&h, &key, "submit_reviews", batch(&[review("later", NEW, "good")]), 503, "busy").await;
    native(&h, &device, "abort", json!({})).await;
    assert_eq!(statuses(&submit(&h, &key, &[review("later", NEW, "good")]).await), ["accepted"]);
    h.stop().await;
}

#[tokio::test]
async fn read_only_keys_and_malformed_batches_are_refused() {
    let (h, id, cookie, key) = single().await;
    let (read, _) = create(&h, &cookie, "Dashboard", "read").await;
    fails(&h, &read, "submit_reviews", batch(&[review("no", DUE, "good")]), 403, "read_only_key").await;
    let good = review("ok", DUE, "good");
    let with = |name: &str, value: Value| { let mut r = good.clone(); r[name] = value; batch(&[r]) };
    let many: Vec<Value> = (0..101).map(|i| review(&format!("r{i}"), DUE, "good")).collect();
    for body in [json!({}), batch(&[]), batch(&many), json!({"minutes_west":1440,"reviews":[good]}), json!({"reviews":[good]}),
        with("review_id", json!("")), with("review_id", json!("a b")), with("review_id", json!("é")), with("review_id", json!("x".repeat(129))),
        with("card_id", json!(DUE)), with("card_id", json!("0")), with("rating", json!("ok")), with("rating", json!(3)),
        with("answered_at_ms", json!(-1)), with("answered_at_ms", json!(1.5)), with("answered_at_ms", json!(1u64 << 53)),
        with("taken_ms", json!(-1)), with("extra", json!(true))] {
        fails(&h, &key, "submit_reviews", body, 400, "invalid_input").await;
    }
    assert_eq!(count(&open(&h, &id), "SELECT count(*) FROM revlog"), 0);
    // A full batch in one call.
    let many: Vec<Value> = many[..100].iter().enumerate().map(|(i, r)| { let mut r = r.clone(); r["card_id"] = json!([NEW, NEW_EASY, DUE, OVERDUE, EARLY][i % 5].to_string()); r }).collect();
    assert_eq!(statuses(&submit(&h, &key, &many).await), vec!["accepted"; 100]);
    assert_eq!(count(&open(&h, &id), "SELECT count(*) FROM revlog"), 100);
    h.stop().await;
}

#[tokio::test]
async fn a_grant_needs_write_access_but_no_management_approval() {
    let (h, id, cookie, _) = single().await;
    let c = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build().unwrap();
    let read = grant(&h, &c, &cookie, false, true).await;
    // Consent without a permission version: this writer cannot use management.
    let limited = grant(&h, &c, &cookie, true, true).await;
    let send = |token: &Value| mcp_request(&h, &c, token["access_token"].as_str().unwrap(), "tools/call",
        json!({"name":"submit_reviews","arguments":batch(&[review("grant", DUE, "good")])})).send();
    let refused = send(&read).await.unwrap();
    assert_eq!(refused.status(), 403);
    assert!(refused.headers()["www-authenticate"].to_str().unwrap().contains("insufficient_scope"));
    assert_eq!(count(&open(&h, &id), "SELECT count(*) FROM revlog"), 0);
    let saved: Value = send(&limited).await.unwrap().json().await.unwrap();
    assert_eq!(saved["result"]["structuredContent"]["results"][0]["status"], "accepted", "{saved}");
    h.stop().await;
}

fn digits(c: &Connection, column: &str) -> String {
    json!(c.query_row(&format!("SELECT {column} FROM review_receipts"), [], |r| r.get::<_, Vec<u8>>(0)).unwrap()).to_string()
}

#[tokio::test]
async fn receipts_outlive_a_data_reset_and_end_with_the_account() {
    let h = Harness::new().await;
    h.setup().await;
    let admin = h.login("root.admin", PASSWORD).await;
    let id = h.member(&admin, "review.member").await["id"].as_str().unwrap().to_owned();
    let member = h.login("review.member", PASSWORD).await;
    let (key, _) = create(&h, &member, "Reader", "read_write").await;
    prepare(&h, &id);
    let sent = [review("kept", DUE, "good")];
    submit(&h, &key, &sent).await;
    let receipts = Connection::open(h.path().join("state/study.sqlite")).unwrap();
    let held = "SELECT count(*) FROM review_receipts";
    // As after a failed completion: committed, but still only an intent.
    let body: String = receipts.query_row("SELECT json_object('changes',json('[]'),'outcome',json_object('submitted_reviews',json_array(json_object(
        'id',json(?1),'content',json(?2),'at',created,'outcome',json(body))))) FROM review_receipts", params![digits(&receipts, "id"), digits(&receipts, "content")], |r| r.get(0)).unwrap();
    receipts.execute("DELETE FROM review_receipts", []).unwrap();
    receipts.execute("INSERT INTO study_receipts VALUES(?1,'0:generated','reviews:generated',X'00',?2,1,?3)", params![id, now(), body]).unwrap();
    assert_eq!(h.post(&format!("/api/admin/accounts/{id}/reset-data"), json!({}), Some(&admin)).await.status(), 200);
    assert_eq!(count(&receipts, held), 1);
    // The device uploads its collection again, and the application repeats.
    prepare(&h, &id);
    assert_eq!(statuses(&submit(&h, &key, &sent).await), ["already_recorded"]);
    receipts.execute("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<99999) INSERT INTO review_receipts SELECT ?1,CAST('generated-'||i AS BLOB),X'00',?2,'{}' FROM n", params![id, now()]).unwrap();
    fails(&h, &key, "submit_reviews", batch(&[review("full", LEARNING, "good")]), 503, "review_capacity").await;
    assert_eq!(statuses(&submit(&h, &key, &sent).await), ["already_recorded"], "a repeat needs no room");
    assert_eq!(h.post(&format!("/api/admin/accounts/{id}/disable"), json!({}), Some(&admin)).await.status(), 200);
    let deleted = h.post(&format!("/api/admin/accounts/{id}/delete"), json!({}), Some(&admin)).await;
    assert_eq!(deleted.status(), 200, "{}", deleted.text().await.unwrap());
    assert_eq!(count(&receipts, held), 0);
    h.stop().await;
}
