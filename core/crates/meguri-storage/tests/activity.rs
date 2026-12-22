//! The activity heatmap's day counts (`stats/activity-heatmap` AH2 to AH5):
//! which rows count, on which day, per scope; the statements' plans never
//! scan the review log; and the counts stay right and quick on a review log
//! of a million rows.
mod common;

use std::path::Path;
use std::time::Duration;

use common::{empty_collection, open, plain};
use meguri_model::ids::DeckId;
use meguri_model::rng::{RandomSource, SeededRandom};
use meguri_storage::queries::activity::{
    ACTIVITY_DAYS, ActivityDayCounts, ActivityScope, COLLECTION_SQL, OLDER_SQL, day_cards_sql, deck_sql, window_start,
};
use meguri_storage::rusqlite::{Connection, params};
use meguri_storage::{ReadRows, ReaderRole};
use meguri_testkit::wallclock::Stopwatch;

/// 2026-10-13 04:00 Europe/Paris: `stats/day-buckets` B3's `N`.
const N: i64 = 1_791_856_800;
const DAY: i64 = 86_400;

fn insert_card(conn: &Connection, id: i64, did: i64, odid: i64) {
    conn.execute(
        "INSERT INTO cards (id, nid, did, ord, mod, usn, type, queue, due, ivl, factor, reps, lapses, left, odue, odid, flags, data) \
         VALUES (?1, ?1, ?2, 0, 0, 0, 2, 2, ?3, 1, 2500, 1, 0, 0, 0, ?4, 0, '')",
        params![id, did, id % 500, odid],
    )
    .unwrap();
}

fn insert_review(conn: &Connection, id: i64, cid: i64, ease: i64, kind: i64) {
    conn.execute(
        "INSERT INTO revlog (id, cid, usn, ease, ivl, lastIvl, factor, time, type) VALUES (?1, ?2, 0, ?3, 1, 1, 2500, 4000, ?4)",
        params![id, cid, ease, kind],
    )
    .unwrap();
}

fn counts(path: &Path, scope: ActivityScope<'_>, next_day_at: i64) -> Vec<u32> {
    let collection = open(path).unwrap();
    let reader = collection.reader_factory().open(ReaderRole::Query).unwrap();
    reader.activity_day_counts(scope, next_day_at).unwrap().into_iter().map(|day| day.reviews).collect()
}

fn history_reviews(reader: &impl ReadRows, scope: ActivityScope<'_>, n: i64) -> Vec<(i64, u32)> {
    reader.activity_history_counts(scope, n).unwrap().into_iter().map(|(day, count)| (day, count.reviews)).collect()
}

/// `k` values as (day, count) pairs, zeros left out.
fn days(counts: &[u32]) -> Vec<(usize, u32)> {
    counts.iter().enumerate().filter(|(_, n)| **n > 0).map(|(k, n)| (k, *n)).collect()
}

#[test]
fn rows_land_on_anki_days_back_from_the_boundary_and_only_rated_rows_count() {
    let (_dir, path) = empty_collection();
    {
        let conn = plain(&path);
        insert_card(&conn, 1, 10, 0);
        let ms = |secs: i64| secs * 1000;
        // AH3's table: the boundary itself is today; one day before it is day 1.
        insert_review(&conn, ms(N), 1, 3, 1);
        insert_review(&conn, ms(N - 1), 1, 3, 1);
        insert_review(&conn, ms(N - DAY) + 999, 1, 3, 1);
        insert_review(&conn, ms(N - DAY - 1), 1, 3, 1);
        // After the boundary (clock skew): today.
        insert_review(&conn, ms(N + 3_600), 1, 3, 1);
        insert_review(&conn, ms(N + 90_000), 1, 3, 1);
        // AH2: answers of every type count; unrated rows never do.
        for (offset, ease, kind) in [(10, 3, 0), (11, 1, 2), (12, 3, 3), (13, 2, 4), (14, 0, 4), (15, 0, 5), (16, 0, 1)] {
            insert_review(&conn, ms(N - 2 * DAY - offset), 1, ease, kind);
        }
        // The window's edges: day 370 is in it, day 371 is not.
        insert_review(&conn, window_start(N), 1, 4, 1);
        insert_review(&conn, window_start(N) - 1, 1, 4, 1);
        // A deleted card's row counts for the collection only.
        insert_review(&conn, ms(N - 5 * DAY), 999, 3, 1);
    }
    let all = counts(&path, ActivityScope::Collection, N);
    assert_eq!(all.len(), ACTIVITY_DAYS as usize);
    assert_eq!(days(&all), [(0, 4), (1, 2), (2, 4), (5, 1), (370, 1)]);
    let deck = counts(&path, ActivityScope::HomeDecks(&[DeckId(10)]), N);
    assert_eq!(days(&deck), [(0, 4), (1, 2), (2, 4), (370, 1)]);
    // A deck nobody's card is in, and no deck at all, count nothing.
    assert!(days(&counts(&path, ActivityScope::HomeDecks(&[DeckId(11)]), N)).is_empty());
    assert!(days(&counts(&path, ActivityScope::HomeDecks(&[]), N)).is_empty());
    // A later boundary moves every row one day back.
    let next = counts(&path, ActivityScope::Collection, N + DAY);
    assert_eq!(days(&next), [(0, 2), (1, 2), (2, 2), (3, 4), (6, 1)]);
}

#[test]
fn sparse_history_uses_the_same_day_bounds_without_dense_ancient_padding() {
    let (_dir, path) = empty_collection();
    {
        let conn = plain(&path);
        insert_card(&conn, 1, 10, 0);
        insert_card(&conn, 2, 99, 10);
        insert_card(&conn, 3, 10, 20);
        insert_review(&conn, window_start(N), 1, 3, 1);
        insert_review(&conn, window_start(N) - 1, 1, 3, 1);
        insert_review(&conn, (N - 500 * DAY) * 1000, 2, 2, 0);
        insert_review(&conn, (N - 500 * DAY) * 1000 + 1, 3, 2, 0);
        insert_review(&conn, (N - 700 * DAY) * 1000, 999, 4, 1);
        insert_review(&conn, (N - 800 * DAY) * 1000, 1, 0, 4);
        insert_review(&conn, (N + DAY) * 1000, 1, 3, 1);
        insert_review(&conn, i64::MIN, 1, 3, 1);
    }
    let collection = open(&path).unwrap();
    let reader = collection.reader_factory().open(ReaderRole::Query).unwrap();
    let ancient = (N - i64::MIN.div_euclid(1000)) / DAY;
    let all = history_reviews(&reader, ActivityScope::Collection, N);
    assert_eq!(all, vec![(0, 1), (370, 1), (371, 1), (500, 2), (700, 1), (ancient, 1)]);
    let scoped = history_reviews(&reader, ActivityScope::HomeDecks(&[DeckId(10)]), N);
    assert_eq!(scoped, vec![(0, 1), (370, 1), (371, 1), (500, 1), (ancient, 1)]);
    assert!(reader.activity_history_counts(ActivityScope::HomeDecks(&[]), N).unwrap().is_empty());
    assert_eq!(days(&reader.activity_day_counts(ActivityScope::Collection, N).unwrap().iter().map(|day| day.reviews).collect::<Vec<_>>()), vec![(0, 1), (370, 1)]);
}

#[test]
fn negative_milliseconds_floor_to_seconds_at_distinguishing_day_boundaries() {
    let (_dir, path) = empty_collection();
    {
        let conn = plain(&path);
        insert_card(&conn, 1, 10, 0);
        insert_card(&conn, 2, 99, 10);
        for (index, id) in [i64::MIN, -1001, -1000, -999, -1, 0, 999, 1000].into_iter().enumerate() {
            insert_review(&conn, id, 1 + (index % 2) as i64, 3, 1);
        }
    }
    let collection = open(&path).unwrap();
    let reader = collection.reader_factory().open(ReaderRole::Query).unwrap();
    let oldest_second = i64::MIN.div_euclid(1000);
    for scope in [ActivityScope::Collection, ActivityScope::HomeDecks(&[DeckId(10)])] {
        // At N = 86399, -1 ms floors to -1 s and belongs to day 1, not day 0.
        let boundary = DAY - 1;
        let ancient = (boundary - oldest_second) / DAY;
        assert_eq!(history_reviews(&reader, scope, boundary), [(0, 3), (1, 4), (ancient, 1)]);
        assert_eq!(days(&reader.activity_day_counts(scope, boundary).unwrap().iter().map(|day| day.reviews).collect::<Vec<_>>()), [(0, 3), (1, 4)]);

        // Put i64::MIN itself exactly a whole number of days before N. Truncating
        // its fractional second would put it one day later; subtracting 999 overflows.
        let boundary = oldest_second.rem_euclid(DAY);
        let ancient = (boundary - oldest_second) / DAY;
        assert_eq!(history_reviews(&reader, scope, boundary), [(0, 7), (ancient, 1)]);
        assert_eq!(days(&reader.activity_day_counts(scope, boundary).unwrap().iter().map(|day| day.reviews).collect::<Vec<_>>()), [(0, 7)]);
    }
}

#[test]
fn deck_scope_follows_the_home_deck_of_cards_as_they_are_now() {
    let (_dir, path) = empty_collection();
    {
        let conn = plain(&path);
        insert_card(&conn, 1, 10, 0); // in its home deck
        insert_card(&conn, 2, 20, 0); // a subdeck
        insert_card(&conn, 3, 99, 10); // in a filtered deck, home 10
        insert_card(&conn, 4, 10, 30); // sitting in 10 with another home: not 10's
        insert_card(&conn, 5, 30, 0);
        for cid in 1..=5 {
            insert_review(&conn, N * 1000 - cid, cid, 3, 1);
        }
    }
    let scope = |decks: &[DeckId]| days(&counts(&path, ActivityScope::HomeDecks(decks), N));
    assert_eq!(scope(&[DeckId(10)]), [(0, 2)]);
    assert_eq!(scope(&[DeckId(10), DeckId(20)]), [(0, 3)]);
    assert_eq!(scope(&[DeckId(30)]), [(0, 2)]);
    assert!(scope(&[DeckId(99)]).is_empty(), "a filtered deck holds no home cards");
    // Moving a card moves its rows at once.
    plain(&path).execute("UPDATE cards SET did = 30 WHERE id = 1", []).unwrap();
    assert_eq!(scope(&[DeckId(10)]), [(0, 1)]);
    assert_eq!(scope(&[DeckId(30)]), [(0, 3)]);
}

/// The plan's detail lines, with the values bound as the query binds them.
fn plan(conn: &Connection, sql: &str) -> Vec<String> {
    let mut statement = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
    let n = statement.parameter_count();
    let values: Vec<meguri_storage::rusqlite::types::Value> = (1..=n)
        .map(|i| match i {
            1 if sql == OLDER_SQL => 1.into(),
            3 => 10.into(),
            2 => window_start(N).into(),
            _ => N.into(),
        })
        .collect();
    statement
        .query_map(meguri_storage::rusqlite::params_from_iter(values), |row| row.get::<_, String>(3))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// The review log is never scanned: it is read by rowid range or through
/// `ix_revlog_cid` with the rowid bound.
fn assert_bounded(lines: &[String], context: &str) {
    for line in lines {
        let scan = line.starts_with("SCAN revlog") || line.starts_with("SCAN r ") || line == "SCAN r";
        assert!(!scan, "{context}: {line} in {lines:#?}");
    }
    let searches: Vec<&String> = lines.iter().filter(|l| l.contains("SEARCH revlog") || l.contains("SEARCH r ")).collect();
    assert!(!searches.is_empty(), "{context}: the review log is searched: {lines:#?}");
    // Every read of the review log keeps the window's rowid bound: a search by card
    // alone would read each card's whole history.
    for line in searches {
        assert!(line.contains("rowid>?"), "{context}: {line} drops the window bound in {lines:#?}");
    }
}

/// Both halves of the deck scope's card set come through their index.
fn assert_plans(conn: &Connection, context: &str) {
    let older = plan(conn, OLDER_SQL);
    assert!(older.iter().any(|line| line.contains("ix_revlog_cid") && line.contains("cid=? AND rowid<?")),
        "{context}: older rows: {older:#?}");
    assert!(!older.iter().any(|line| line.starts_with("SCAN revlog")), "{context}: older rows: {older:#?}");
    for decks in [0, 1, 2] {
        let lines = plan(conn, &day_cards_sql(decks));
        assert!(lines.iter().any(|line| line.contains("SEARCH r USING INTEGER PRIMARY KEY (rowid>? AND rowid<?)")),
            "{context}: day cards ({decks} decks): {lines:#?}");
        assert!(lines.iter().any(|line| line.contains("SEARCH c USING INTEGER PRIMARY KEY (rowid=?)")),
            "{context}: day cards ({decks} decks): {lines:#?}");
        assert!(!lines.iter().any(|line| line.starts_with("SCAN ")), "{context}: {lines:#?}");
    }
    let collection = plan(conn, COLLECTION_SQL);
    assert_bounded(&collection, context);
    assert!(
        collection.iter().any(|l| l.contains("INTEGER PRIMARY KEY (rowid>?)")),
        "{context}: a rowid range: {collection:#?}"
    );
    let deck = plan(conn, &deck_sql(1));
    assert_bounded(&deck, context);
    assert!(deck.iter().any(|l| l.contains("ix_cards_sched")), "{context}: {deck:#?}");
    assert!(!deck.iter().any(|l| l.starts_with("SCAN c")), "{context}: {deck:#?}");
    assert!(deck.iter().any(|l| l.contains("idx_cards_odid")), "{context}: {deck:#?}");
}

#[test]
fn neither_statement_scans_the_review_log() {
    let (_dir, path) = empty_collection();
    let conn = plain(&path);
    assert_plans(&conn, "fresh file");
    // Anki's own files carry ANALYZE statistics (storage/schema-18 S5): three
    // years of a small collection's history, then statistics. (The name
    // indexes need `unicase`, which this plain connection lacks.)
    for card in 1..=300 {
        insert_card(&conn, card, 10 + card % 20, 0);
    }
    for row in 0..3_000 {
        insert_review(&conn, (N - row * 3 * 365 * DAY / 3_000) * 1000 - row, 1 + row % 300, 3, 1);
    }
    assert_plans(&conn, "small file before ANALYZE");
    conn.execute_batch("ANALYZE revlog; ANALYZE cards").unwrap();
    assert_plans(&conn, "analyzed file");
}

/// Draws below `n` from the model's deterministic source, so the expected
/// counts can be computed from the same sequence.
fn below(source: &SeededRandom, n: u64) -> u64 {
    source.next_u64() % n
}

const CARDS: i64 = 100_000;
const REVIEWS: i64 = 1_000_000;
/// The large deck: 40% of the cards, a fifth of them through a filtered deck.
const LARGE: i64 = 2;
/// A small deck of 500 cards.
const SMALL: i64 = 7;

fn home_and_current(card: i64) -> (i64, i64, i64) {
    match card % 100 {
        0..=7 => (LARGE, 50, LARGE),   // in filtered deck 50, home LARGE
        8..=39 => (LARGE, LARGE, 0),
        40 if card % 2 == 0 => (SMALL, SMALL, 0),
        h => (100 + h % 9, 100 + h % 9, 0),
    }
}

#[test]
fn a_million_reviews_count_correctly_and_quickly() {
    let (_dir, path) = empty_collection();
    let mix = SeededRandom::new(20_261_120);
    let mut history_all = std::collections::BTreeMap::<i64, ActivityDayCounts>::new();
    let mut history_large = std::collections::BTreeMap::<i64, ActivityDayCounts>::new();
    let mut history_small = std::collections::BTreeMap::<i64, ActivityDayCounts>::new();
    let mut first = std::collections::HashMap::<i64, (i64, bool)>::new();
    let built = Stopwatch::start();
    {
        let mut conn = plain(&path);
        let tx = conn.transaction().unwrap();
        {
            let mut cards = tx
                .prepare(
                    "INSERT INTO cards (id, nid, did, ord, mod, usn, type, queue, due, ivl, factor, reps, lapses, left, odue, odid, flags, data) \
                     VALUES (?1, ?1, ?2, 0, 0, 0, 2, 2, ?3, 1, 2500, 1, 0, 0, 0, ?4, 0, '')",
                )
                .unwrap();
            for card in 1..=CARDS {
                let (_, did, odid) = home_and_current(card);
                cards.execute(params![card, did, card % 500, odid]).unwrap();
            }
            let mut reviews = tx
                .prepare("INSERT INTO revlog (id, cid, usn, ease, ivl, lastIvl, factor, time, type) VALUES (?1, ?2, 0, ?3, 1, 1, 2500, 4000, ?4)")
                .unwrap();
            // Four years of history up to a few hours after the boundary;
            // ids made unique by a per-row offset, as a busy log has them.
            let span_ms = 4 * 365 * DAY * 1000;
            let end = N * 1000 + 6 * 3_600_000;
            let mut used = std::collections::HashSet::with_capacity(REVIEWS as usize);
            let mut inserted = 0;
            while inserted < REVIEWS {
                let id = end - below(&mix, span_ms as u64) as i64;
                if !used.insert(id) {
                    continue;
                }
                inserted += 1;
                // A tenth of the cards hold no row (deleted cards' rows: ids past CARDS).
                let card = 1 + below(&mix, (CARDS + CARDS / 10) as u64) as i64;
                let ease = if below(&mix, 20) == 0 { 0 } else { 1 + below(&mix, 4) as i64 };
                let kind = if ease == 0 { 4 } else { below(&mix, 3) as i64 };
                reviews.execute(params![id, card, ease, kind]).unwrap();
                if ease == 0 {
                    continue;
                }
                let k = ((N - id / 1000) / DAY).max(0) as usize;
                let learning = kind == 0 || kind == 2;
                first.entry(card).and_modify(|oldest| {
                    if id < oldest.0 {
                        *oldest = (id, learning);
                    }
                }).or_insert((id, learning));
                let add = |history: &mut std::collections::BTreeMap<i64, ActivityDayCounts>| {
                    let day = history.entry(k as i64).or_default();
                    day.reviews += 1;
                    day.learning += u32::from(learning);
                };
                add(&mut history_all);
                if card <= CARDS {
                    match home_and_current(card).0 {
                        LARGE => add(&mut history_large),
                        SMALL => add(&mut history_small),
                        _ => {}
                    }
                }
            }
        }
        tx.commit().unwrap();
    }
    eprintln!("built {CARDS} cards and {REVIEWS} reviews in {:?}", built.elapsed());

    for (card, (id, learning)) in first {
        let k = ((N - id / 1000) / DAY).max(0);
        let promote = |history: &mut std::collections::BTreeMap<i64, ActivityDayCounts>| {
            let day = history.get_mut(&k).unwrap();
            day.new += 1;
            day.learning -= u32::from(learning);
        };
        promote(&mut history_all);
        if card <= CARDS {
            match home_and_current(card).0 {
                LARGE => promote(&mut history_large),
                SMALL => promote(&mut history_small),
                _ => {}
            }
        }
    }
    let bounded = |history: &std::collections::BTreeMap<i64, ActivityDayCounts>| {
        (0..ACTIVITY_DAYS).map(|k| history.get(&i64::from(k)).copied().unwrap_or_default()).collect::<Vec<_>>()
    };
    let expected_all = bounded(&history_all);
    let expected_large = bounded(&history_large);
    let expected_small = bounded(&history_small);
    let collection = open(&path).unwrap();
    let reader = collection.reader_factory().open(ReaderRole::Query).unwrap();
    fn timed<T: std::fmt::Debug + PartialEq>(read: impl Fn() -> T) -> (T, Duration, Duration) {
        // The first run reads the pages in; report the warm one too.
        let cold = Stopwatch::start();
        let first = read();
        let cold = cold.elapsed();
        let warm = Stopwatch::start();
        let second = read();
        let warm = warm.elapsed();
        assert_eq!(first, second);
        (first, cold, warm)
    }
    // stats/history-reads H19: year-window log reads under 300 ms; all history
    // under 1 s. The nextest reservation runs this test alone. Time each query
    // sequentially, including its sparse decoding, with both cold and warm checks.
    for (name, scope, expected, history) in [
        ("collection", ActivityScope::Collection, &expected_all, &history_all),
        ("large deck", ActivityScope::HomeDecks(&[DeckId(LARGE)]), &expected_large, &history_large),
        ("small deck", ActivityScope::HomeDecks(&[DeckId(SMALL)]), &expected_small, &history_small),
    ] {
        let (bounded, cold, warm) = timed(|| reader.activity_day_counts(scope, N).unwrap());
        eprintln!("activity bounded, {name}, {} reviews: {cold:?} cold / {warm:?} warm", expected.iter().map(|day| day.reviews).sum::<u32>());
        assert_eq!(&bounded, expected, "{name} bounded counts");
        for (run, took) in [("cold", cold), ("warm", warm)] {
            assert!(took < Duration::from_millis(300), "{name} bounded {run} took {took:?}");
        }

        let (sparse, cold, warm) = timed(|| reader.activity_history_counts(scope, N).unwrap());
        let expected: Vec<_> = history.iter().map(|(&k, &n)| (k, n)).collect();
        eprintln!(
            "activity all history, {name}, {} reviews: {cold:?} cold / {warm:?} warm",
            history.values().map(|day| day.reviews).sum::<u32>()
        );
        assert_eq!(sparse, expected, "{name} all-history counts");
        for (run, took) in [("cold", cold), ("warm", warm)] {
            assert!(took < Duration::from_secs(1), "{name} all-history {run} took {took:?}");
        }
    }

    // Both before and after ANALYZE, the plans stay bounded at this size too.
    drop(reader);
    drop(collection);
    let conn = plain(&path);
    assert_plans(&conn, "million-row file before ANALYZE");
    conn.execute_batch("ANALYZE revlog; ANALYZE cards").unwrap();
    assert_plans(&conn, "analyzed million-row file");
    eprintln!("analyzed plans: collection {:#?}, deck {:#?}", plan(&conn, COLLECTION_SQL), plan(&conn, &deck_sql(1)));
}

#[test]
fn ah10_table_is_partitioned_per_row_in_both_reads_and_scopes() {
    let (_dir, path) = empty_collection();
    let table = [
        vec![(0, 3, 0), (0, 3, 0), (1, 3, 2500)],
        vec![(0, 1, 0), (1, 1, 2300), (2, 3, 2300)],
        vec![(3, 3, 0), (0, 3, 0)],
        vec![(3, 3, 2500), (1, 3, 2500)],
        vec![(4, 0, 0), (1, 3, 2500)],
        vec![(0, 3, 0), (4, 0, 0), (0, 3, 0)],
        vec![(1, 3, 2500), (4, 2, 0), (6, 3, 0), (259, 3, 0)],
    ];
    let kinds = [vec!['n', 'l', 'r'], vec!['n', 'r', 'l'], vec!['r', 'n'],
                 vec!['n', 'r'], vec!['-', 'n'], vec!['n', '-', 'l'], vec!['n', 'r', 'l', 'r']];
    let mut expected = std::collections::BTreeMap::new();
    {
        let conn = plain(&path);
        for (card, rows) in table.iter().enumerate() {
            // Card order and timestamp order disagree, as a deck's cid lookup does.
            let cid = 10 - card as i64;
            insert_card(&conn, cid, 10, 0);
            for (index, &(kind, ease, factor)) in rows.iter().enumerate() {
                let day = 30 - (card * 4 + index) as i64;
                let id = (N - day * DAY) * 1000;
                insert_review(&conn, id, cid, ease, kind);
                conn.execute("UPDATE revlog SET factor = ?1 WHERE id = ?2", params![factor, id]).unwrap();
                if kinds[card][index] != '-' {
                    expected.insert(day, ActivityDayCounts { reviews: 1,
                        new: u32::from(kinds[card][index] == 'n'), learning: u32::from(kinds[card][index] == 'l') });
                }
            }
        }
    }
    let collection = open(&path).unwrap();
    let reader = collection.reader_factory().open(ReaderRole::Query).unwrap();
    for scope in [ActivityScope::Collection, ActivityScope::HomeDecks(&[DeckId(10)])] {
        let history = reader.activity_history_counts(scope, N).unwrap();
        assert_eq!(history, expected.iter().map(|(&day, &count)| (day, count)).collect::<Vec<_>>());
        let bounded = reader.activity_day_counts(scope, N).unwrap();
        for (day, count) in bounded.iter().enumerate() {
            assert_eq!(*count, expected.get(&(day as i64)).copied().unwrap_or_default(), "day {day}");
            assert!(count.new + count.learning <= count.reviews);
        }
    }
}

#[test]
fn bounded_first_reviews_look_before_the_window_and_ignore_cram_and_reset() {
    let (_dir, path) = empty_collection();
    {
        let conn = plain(&path);
        for cid in 1..=4 {
            insert_card(&conn, cid, 10, 0);
        }
        for (cid, kind, ease, factor) in [(1, 0, 3, 0), (2, 3, 3, 0), (3, 4, 0, 0), (4, 259, 3, 0)] {
            let id = window_start(N) - cid;
            insert_review(&conn, id, cid, ease, kind);
            conn.execute("UPDATE revlog SET factor = ?1 WHERE id = ?2", params![factor, id]).unwrap();
            insert_review(&conn, N * 1000 + cid, cid, 3, 0);
        }
    }
    let collection = open(&path).unwrap();
    let reader = collection.reader_factory().open(ReaderRole::Query).unwrap();
    for scope in [ActivityScope::Collection, ActivityScope::HomeDecks(&[DeckId(10)])] {
        assert_eq!(reader.activity_day_counts(scope, N).unwrap()[0], ActivityDayCounts { reviews: 4, new: 3, learning: 1 });
        assert_eq!(reader.activity_history_counts(scope, N).unwrap()[0].1, ActivityDayCounts { reviews: 4, new: 3, learning: 1 });
    }
    let conn = plain(&path);
    let lines = plan(&conn, OLDER_SQL);
    assert!(lines.iter().any(|line| line.contains("ix_revlog_cid") && line.contains("rowid<?")), "{lines:?}");
    assert!(!lines.iter().any(|line| line.starts_with("SCAN revlog")), "{lines:?}");
}

#[test]
fn missing_revlog_card_index_preserves_bounded_and_all_history_counts() {
    let (_dir, path) = empty_collection();
    {
        let conn = plain(&path);
        for cid in 1..=4 {
            insert_card(&conn, cid, if cid == 4 { 20 } else { 10 }, 0);
        }
        // A rated older row prevents a new review; older cram and reset rows
        // do not. Card 5 is deleted but still counts in collection scope.
        for (cid, kind, ease, factor) in [(1, 0, 3, 0), (2, 259, 3, 0), (3, 4, 0, 0), (4, 1, 3, 2500), (5, 2, 3, 2500)] {
            let id = window_start(N) - cid;
            insert_review(&conn, id, cid, ease, kind);
            conn.execute("UPDATE revlog SET factor = ?1 WHERE id = ?2", params![factor, id]).unwrap();
            insert_review(&conn, N * 1000 + cid, cid, 3, 0);
        }
    }
    let read = || {
        let collection = open(&path).unwrap();
        let reader = collection.reader_factory().open(ReaderRole::Query).unwrap();
        [ActivityScope::Collection, ActivityScope::HomeDecks(&[DeckId(10)])].map(|scope| {
            (reader.activity_day_counts(scope, N).unwrap(), reader.activity_history_counts(scope, N).unwrap())
        })
    };
    let indexed = read();
    let collection_today = ActivityDayCounts { reviews: 5, new: 2, learning: 3 };
    let deck_today = ActivityDayCounts { reviews: 3, new: 2, learning: 1 };
    let mut collection_window = vec![ActivityDayCounts::default(); ACTIVITY_DAYS as usize];
    collection_window[0] = collection_today;
    let mut deck_window = vec![ActivityDayCounts::default(); ACTIVITY_DAYS as usize];
    deck_window[0] = deck_today;
    assert_eq!(indexed, [
        (collection_window, vec![(0, collection_today), (371, ActivityDayCounts { reviews: 4, new: 3, learning: 0 })]),
        (deck_window, vec![(0, deck_today), (371, ActivityDayCounts { reviews: 2, new: 1, learning: 0 })]),
    ]);
    plain(&path).execute_batch("DROP INDEX ix_revlog_cid").unwrap();
    assert_eq!(read(), indexed);
}

#[test]
fn odd_kind_and_factor_storage_classes_follow_g4_and_only_integer_zero_makes_cram() {
    let (_dir, path) = empty_collection();
    {
        let conn = plain(&path);
        insert_card(&conn, 1, 10, 0);
        for (offset, kind, factor) in [(0, "'odd'", "0"), (1, "3", "'odd'"), (2, "2.5", "0.5"),
            (3, "6", "0"), (4, "-1", "0"), (5, "x'03'", "0"), (6, "258", "0"), (7, "259", "0")] {
            conn.execute_batch(&format!("INSERT INTO revlog VALUES ({}, 1, 0, 3, 1, 1, {factor}, 1, {kind})", N * 1000 + offset)).unwrap();
        }
    }
    let collection = open(&path).unwrap();
    let reader = collection.reader_factory().open(ReaderRole::Query).unwrap();
    for scope in [ActivityScope::Collection, ActivityScope::HomeDecks(&[DeckId(10)])] {
        let expected = ActivityDayCounts { reviews: 8, new: 1, learning: 5 };
        assert_eq!(reader.activity_day_counts(scope, N).unwrap()[0], expected);
        assert_eq!(reader.activity_history_counts(scope, N).unwrap(), [(0, expected)]);
    }
}

#[test]
fn non_integer_card_ids_count_without_becoming_new() {
    let (_dir, path) = empty_collection();
    {
        let conn = plain(&path);
        for (offset, cid) in ["1.5", "'odd'", "x'01'"].into_iter().enumerate() {
            for (review, kind) in [0, 1].into_iter().enumerate() {
                let id = N * 1000 + (offset * 2 + review) as i64;
                conn.execute_batch(&format!("INSERT INTO revlog VALUES ({id}, {cid}, 0, 3, 1, 1, 0, 1, {kind})")).unwrap();
            }
        }
    }
    let collection = open(&path).unwrap();
    let reader = collection.reader_factory().open(ReaderRole::Query).unwrap();
    let expected = ActivityDayCounts { reviews: 6, new: 0, learning: 3 };
    assert_eq!(reader.activity_day_counts(ActivityScope::Collection, N).unwrap()[0], expected);
    assert_eq!(reader.activity_history_counts(ActivityScope::Collection, N).unwrap(), [(0, expected)]);
}

#[test]
fn day_cards_use_the_displayed_boundary_home_decks_and_existing_distinct_cards() {
    let (_dir, path) = empty_collection();
    {
        let conn = plain(&path);
        for (cid, did, odid) in [(1, 10, 0), (2, 99, 10), (3, 10, 20), (4, 20, 0),
            (5, 10, 0), (6, 10, 0), (7, 20, 0), (8, 10, 0)] {
            insert_card(&conn, cid, did, odid);
        }
        for (id, cid, ease) in [(N * 1000, 1, 3), ((N - 1) * 1000, 2, 3),
            ((N - DAY) * 1000 + 999, 3, 3), ((N - DAY - 1) * 1000, 4, 3),
            ((N + DAY) * 1000, 1, 3), ((N + DAY) * 1000 + 1, 999, 3), ((N - 2) * 1000, 4, 0),
            // Separate cards ensure none of these boundary rows can be missed
            // behind a second review of the same card on that day.
            ((N + DAY) * 1000 + 2, 5, 3), ((N - DAY + 1) * 1000, 6, 3),
            ((N - DAY + 1) * 1000 - 1, 7, 3), (-1, 8, 3)] {
            insert_review(&conn, id, cid, ease, 1);
        }
    }
    let collection = open(&path).unwrap();
    let reader = collection.reader_factory().open(ReaderRole::Query).unwrap();
    let read = |scope, day| reader.activity_day_cards(scope, N, day).unwrap();
    assert_eq!(read(ActivityScope::Collection, 0), [1, 2, 5, 6]);
    assert_eq!(read(ActivityScope::Collection, 1), [3, 4, 7]);
    assert_eq!(read(ActivityScope::HomeDecks(&[DeckId(10)]), 0), [1, 2, 5, 6]);
    assert!(read(ActivityScope::HomeDecks(&[DeckId(10)]), 1).is_empty());
    assert_eq!(read(ActivityScope::HomeDecks(&[DeckId(20)]), 1), [3, 4, 7]);
    assert!(read(ActivityScope::HomeDecks(&[DeckId(99)]), 0).is_empty());
    assert!(read(ActivityScope::HomeDecks(&[]), 0).is_empty());
    assert!(read(ActivityScope::Collection, -1).is_empty());
    assert!(read(ActivityScope::Collection, i64::MAX).is_empty());
    assert!(reader.activity_day_cards(ActivityScope::Collection, i64::MIN, 1).unwrap().is_empty());
    assert!(reader.activity_day_cards(ActivityScope::Collection, i64::MAX, 1).unwrap().is_empty());
    assert_eq!(reader.activity_day_cards(ActivityScope::Collection, N + DAY, 1).unwrap(), [1, 2, 6]);
    // Floor -1 ms to -1 s: at N = DAY - 1 this is day 1, not day 0.
    for (scope, today) in [
        (ActivityScope::Collection, vec![1, 2, 3, 4, 5, 6, 7]),
        (ActivityScope::HomeDecks(&[DeckId(10)]), vec![1, 2, 5, 6]),
    ] {
        assert_eq!(reader.activity_day_cards(scope, DAY - 1, 1).unwrap(), [8]);
        assert_eq!(reader.activity_day_cards(scope, DAY - 1, 0).unwrap(), today);
    }
}
