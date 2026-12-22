//! The activity heatmap's day counts (`stats/activity-heatmap` AH2 to AH5):
//! one statement per scope, bounded by the review log's primary key and
//! aggregated in Rust with each card's first counted non-cram review.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use meguri_model::ids::DeckId;
use rusqlite::{Connection, Row, types::ValueRef};

use crate::StorageError;

/// Days the query covers, `k` = 0 (today) to 370: 52 full weeks and the
/// current one (AH5).
pub const ACTIVITY_DAYS: u32 = 371;

const DAY_SECS: i64 = 86_400;

/// Which rows count (AH4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityScope<'a> {
    /// Every counted row, deleted cards' rows included.
    Collection,
    /// Rows of existing cards whose home deck (`odid` when not 0, else
    /// `did`) is one of these decks: a deck and its descendants.
    HomeDecks(&'a [DeckId]),
}

/// Collection scope. `?1` is the window's first id.
/// The `id` range is a rowid range: the statement never reads rows before it.
pub const COLLECTION_SQL: &str = "SELECT id, cid, type, factor FROM revlog \
     WHERE id >= ?1 AND ease > 0";

/// Deck scope for `decks` deck ids, bound as `?2` onwards. Each half of
/// the card set has its own index: `ix_cards_sched` (`did` first) for cards
/// in their home deck, the partial `idx_cards_odid` for cards in a filtered
/// deck. Their rows come through `ix_revlog_cid` with the rowid bound. The
/// ids are a plain list of parameters, not `json_each`, so SQLite knows how
/// few they are and keeps to the indexes even with ANALYZE statistics.
pub fn deck_sql(decks: usize) -> String {
    let list = (0..decks.max(1)).map(|i| format!("?{}", i + 2)).collect::<Vec<_>>().join(", ");
    format!(
        "SELECT r.id, r.cid, r.type, r.factor FROM revlog r \
         WHERE r.id >= ?1 AND r.ease > 0 AND r.cid IN (\
           SELECT c.id FROM cards c WHERE c.odid = 0 AND c.did IN ({list}) \
           UNION ALL \
           SELECT c.id FROM cards c WHERE c.odid != 0 AND c.odid IN ({list}))"
    )
}

/// The first review-log id of the window for `next_day_at` (AH5): the rows
/// with `id >= ` it are those with `k <= 370`, and every later row.
pub fn window_start(next_day_at: i64) -> i64 {
    next_day_at
        .saturating_sub(i64::from(ACTIVITY_DAYS) * DAY_SECS)
        .saturating_add(1)
        .saturating_mul(1000)
}

/// AH10: every review belongs to one kind; review is the remainder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActivityDayCounts {
    pub reviews: u32,
    pub new: u32,
    pub learning: u32,
}

/// The counts of days 0 to 370, zeros included (AH3, AH6).
pub(crate) fn day_counts(
    conn: &Connection,
    scope: ActivityScope<'_>,
    next_day_at: i64,
) -> Result<Vec<ActivityDayCounts>, StorageError> {
    let mut counts = vec![ActivityDayCounts::default(); ACTIVITY_DAYS as usize];
    for (k, n) in sparse_day_counts(conn, scope, next_day_at, window_start(next_day_at))? {
        if let Some(slot) = usize::try_from(k).ok().and_then(|k| counts.get_mut(k)) {
            *slot = n;
        }
    }
    Ok(counts)
}

/// Missing days are zero; space follows studied days, not the oldest timestamp.
pub(crate) fn history_counts(
    conn: &Connection,
    scope: ActivityScope<'_>,
    next_day_at: i64,
) -> Result<Vec<(i64, ActivityDayCounts)>, StorageError> {
    sparse_day_counts(conn, scope, next_day_at, i64::MIN)
}

// Like the row-id hasher in meguri-search: integer keys need only one multiply.
#[derive(Default)]
struct IdHasher(u64);
impl Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0.rotate_left(8) ^ u64::from(*byte)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
    }
    fn write_i64(&mut self, value: i64) {
        self.0 = (value as u64 ^ self.0).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}
type IdMap<V> = HashMap<i64, V, BuildHasherDefault<IdHasher>>;

/// Keep the upper rowid bound usable with ix_revlog_cid's trailing rowid,
/// but leave the index optional for collections missing it (schema-18 S6.1).
pub const OLDER_SQL: &str = "SELECT EXISTS(SELECT 1 FROM revlog \
    WHERE cid = ?1 AND id < ?2 AND ease > 0 \
    AND NOT (typeof(type) = 'integer' AND (type & 255) = 3 AND typeof(factor) = 'integer' AND factor = 0) LIMIT 1)";

/// Visit every older row, including unrated rows, so each walk block is bounded.
/// Evaluate the rating in SQL to preserve its storage-class comparison rules.
pub const OLDER_WALK_SQL: &str = "SELECT cid, type, factor, ease > 0 FROM revlog NOT INDEXED \
    WHERE id < ?1 ORDER BY id DESC";

const OLDER_WALK_BLOCK_ROWS: usize = 4096;
// Measured rowid walks cost about 1/12 of an ix_revlog_cid probe per row.
const OLDER_WALK_ROWS_PER_PROBE: usize = 12;

fn integer(row: &Row<'_>, column: usize) -> rusqlite::Result<Option<i64>> {
    Ok(match row.get_ref(column)? {
        ValueRef::Integer(value) => Some(value),
        _ => None,
    })
}

/// True when older history is exhausted or no candidate remains to probe.
fn discard_older_candidates(
    conn: &Connection,
    start: i64,
    first: &mut IdMap<(i64, usize, bool)>,
) -> Result<bool, StorageError> {
    if first.is_empty() {
        return Ok(true);
    }
    let mut statement = conn.prepare_cached(OLDER_WALK_SQL)?;
    let mut rows = statement.query([start])?;
    let Some(mut row) = rows.next()? else {
        return Ok(true);
    };
    // Check the schema only when a switch to probes would otherwise happen.
    // Without the card index, one walk costs less than a scan for each card.
    let mut card_index = None;
    let mut can_probe = || -> Result<bool, StorageError> {
        if let Some(exists) = card_index {
            return Ok(exists);
        }
        let sql = "SELECT EXISTS(SELECT 1 FROM sqlite_master \
            WHERE type = 'index' AND name = 'ix_revlog_cid' COLLATE NOCASE \
            AND tbl_name = 'revlog' COLLATE NOCASE)";
        let exists = conn.prepare_cached(sql)?.query_row([], |row| row.get::<_, bool>(0))?;
        card_index = Some(exists);
        Ok(exists)
    };
    if first.len() < OLDER_WALK_BLOCK_ROWS.div_ceil(OLDER_WALK_ROWS_PER_PROBE) && can_probe()? {
        return Ok(false);
    }
    loop {
        let before = first.len();
        for _ in 0..OLDER_WALK_BLOCK_ROWS {
            if row.get::<_, Option<bool>>(3)? == Some(true)
                && !(integer(row, 1)?.map(|kind| kind & 255) == Some(3) && integer(row, 2)? == Some(0))
                && let Some(cid) = integer(row, 0)?
            {
                first.remove(&cid);
                if first.is_empty() {
                    return Ok(true);
                }
            }
            let Some(next) = rows.next()? else {
                return Ok(true);
            };
            row = next;
        }
        let dropped = before - first.len();
        if (dropped * OLDER_WALK_ROWS_PER_PROBE < OLDER_WALK_BLOCK_ROWS
            || first.len() < OLDER_WALK_BLOCK_ROWS.div_ceil(OLDER_WALK_ROWS_PER_PROBE))
            && can_probe()?
        {
            return Ok(false);
        }
    }
}

/// AH3: floor milliseconds to seconds, then truncate elapsed days toward zero.
fn day_for_id(next_day_at: i64, id: i64) -> i64 {
    let seconds = id.div_euclid(1000);
    match next_day_at.checked_sub(seconds) {
        Some(elapsed) => (elapsed / DAY_SECS).max(0),
        // The difference may exceed i64, but its day quotient always fits.
        None => ((i128::from(next_day_at) - i128::from(seconds)) / i128::from(DAY_SECS)).max(0) as i64,
    }
}

fn sparse_day_counts(
    conn: &Connection,
    scope: ActivityScope<'_>,
    next_day_at: i64,
    start: i64,
) -> Result<Vec<(i64, ActivityDayCounts)>, StorageError> {
    let (sql, values) = match scope {
        ActivityScope::Collection => (COLLECTION_SQL.to_owned(), vec![start]),
        ActivityScope::HomeDecks([]) => return Ok(Vec::new()),
        ActivityScope::HomeDecks(decks) => {
            let mut values = Vec::with_capacity(decks.len() + 1);
            values.push(start);
            values.extend(decks.iter().map(|d| d.0));
            (deck_sql(decks.len()), values)
        }
    };
    let mut statement = conn.prepare_cached(&sql)?;
    let mut rows = statement.query(rusqlite::params_from_iter(values))?;
    let mut counts: Vec<(i64, ActivityDayCounts)> = Vec::with_capacity(ACTIVITY_DAYS as usize);
    let mut days = IdMap::with_capacity_and_hasher(ACTIVITY_DAYS as usize, BuildHasherDefault::default());
    let mut current = None;
    // Keep only the oldest counted non-cram row per identifiable card in this scan.
    let mut first: IdMap<(i64, usize, bool)> = IdMap::with_capacity_and_hasher(1024, BuildHasherDefault::default());
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let day = day_for_id(next_day_at, id);
        let slot = match current {
            Some((previous, slot)) if previous == day => slot,
            _ => {
                let slot = *days.entry(day).or_insert_with(|| {
                    counts.push((day, ActivityDayCounts::default()));
                    counts.len() - 1
                });
                current = Some((day, slot));
                slot
            }
        };
        let kind = integer(row, 2)?.map(|value| value & 255).filter(|kind| *kind <= 5).unwrap_or(0);
        let learning = matches!(kind, 0 | 2);
        let count = &mut counts[slot].1;
        count.reviews = count.reviews.saturating_add(1);
        if learning {
            count.learning = count.learning.saturating_add(1);
        }
        if kind == 3 && integer(row, 3)? == Some(0) {
            continue;
        }
        // The heatmap counted these rows before it needed card ids (AH10).
        // An unreadable cid still counts, but cannot identify a first review.
        let Some(cid) = integer(row, 1)? else {
            continue;
        };
        match first.entry(cid) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert((id, slot, learning));
            }
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                if id < entry.get().0 {
                    entry.insert((id, slot, learning));
                }
            }
        }
    }
    drop(rows);
    drop(statement);
    let older_complete = start == i64::MIN || discard_older_candidates(conn, start, &mut first)?;
    let mut first: Vec<_> = first.into_iter().collect();
    // Probe the remaining cards in cid order to visit ix_revlog_cid pages in sequence.
    // All-history scans already contain each first review and never walk or probe.
    let mut older = if !older_complete {
        first.sort_unstable_by_key(|(cid, _)| *cid);
        Some(conn.prepare_cached(OLDER_SQL)?)
    } else {
        None
    };
    for (cid, (_, slot, learning)) in first {
        if let Some(older) = older.as_mut()
            && older.query_row((cid, start), |row| row.get::<_, bool>(0))?
        {
            continue;
        }
        let count = &mut counts[slot].1;
        count.new = count.new.saturating_add(1);
        if learning {
            count.learning = count.learning.saturating_sub(1);
        }
    }
    for (_, count) in &mut counts {
        count.learning = count.learning.min(count.reviews.saturating_sub(count.new));
    }
    counts.sort_unstable_by_key(|(day, _)| *day);
    Ok(counts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::{params, types::Value};

    struct ModelReview {
        id: i64,
        cid: Value,
        ease: i64,
        kind: Value,
        factor: Value,
    }

    impl ModelReview {
        fn cram(&self) -> bool {
            matches!(self.kind, Value::Integer(kind) if kind & 255 == 3) && self.factor == Value::Integer(0)
        }
    }

    fn model_counts(rows: &[ModelReview], n: i64, start: i64) -> Vec<(i64, ActivityDayCounts)> {
        let mut days = std::collections::BTreeMap::<i64, ActivityDayCounts>::new();
        for row in rows.iter().filter(|row| row.id >= start && row.ease > 0) {
            let day = ((n - row.id.div_euclid(1000)) / 86_400).max(0);
            let count = days.entry(day).or_default();
            count.reviews += 1;
            let new = matches!(row.cid, Value::Integer(_))
                && !row.cram()
                && !rows.iter().any(|older| older.id < row.id && older.cid == row.cid && older.ease > 0 && !older.cram());
            if new {
                count.new += 1;
            } else {
                let kind = match row.kind {
                    Value::Integer(kind) if kind & 255 <= 5 => kind & 255,
                    _ => 0,
                };
                if matches!(kind, 0 | 2) {
                    count.learning += 1;
                }
            }
        }
        days.into_iter().collect()
    }

    #[test]
    fn bounded_walk_and_probe_paths_match_a_whole_history_model() {
        let n = 1_791_856_800;
        let start = window_start(n);
        let review = |cid| ModelReview {
            id: 0,
            cid: Value::Integer(cid),
            ease: 3,
            kind: Value::Integer(0),
            factor: Value::Integer(2500),
        };
        let matching = |cards| (1..=cards).map(review).collect::<Vec<_>>();
        // Oldest first: the first block drops 100 cards, then probes must
        // still find the 400 matching rows beyond the unrelated run.
        let mut sparse = matching(400);
        sparse.extend((0..OLDER_WALK_BLOCK_ROWS).map(|_| review(-1)));
        sparse.extend((401..=500).map(review));
        // Two full full blocks must both be followed by another block.
        let mut repeated = Vec::new();
        for group in 0..3 {
            repeated.extend((0..OLDER_WALK_BLOCK_ROWS - 400).map(|_| review(-1)));
            repeated.extend((1..=400).map(|cid| review(group * 400 + cid)));
        }
        let cram = (1..=400)
            .map(|cid| ModelReview { kind: Value::Integer(259), factor: Value::Integer(0), ..review(cid) })
            .collect();
        // All of these rows must count towards the first block's limit.
        let unrated_only = (1..=400).map(|cid| ModelReview { ease: 0, ..review(cid) }).collect();
        let mut unrated = matching(400);
        unrated.extend((0..OLDER_WALK_BLOCK_ROWS * 2).map(|_| ModelReview { ease: 0, ..review(1) }));
        let odd_kind = (1..=400)
            .map(|cid| ModelReview {
                kind: match cid % 4 {
                    0 => Value::Text("odd".into()),
                    1 => Value::Real(3.5),
                    2 => Value::Blob(vec![3]),
                    _ => Value::Null,
                },
                ..review(cid)
            })
            .collect();
        let odd_cid = (1..=400)
            .map(|cid: i32| ModelReview { cid: Value::Real(f64::from(cid) + 0.5), ..review(i64::from(cid)) })
            .collect();
        let odd_factor = (1..=400)
            .map(|cid| ModelReview { kind: Value::Integer(3), factor: Value::Text("odd".into()), ..review(cid) })
            .collect();
        let cases = [
            ("all found", 400, matching(400), Vec::new(), true),
            ("full blocks", 1200, repeated, Vec::new(), true),
            ("early stop", 1000, sparse, (1..=400).chain(501..=1000).collect(), false),
            ("skip", 4, matching(4), (1..=4).collect(), false),
            ("below walk threshold", 341, matching(341), (1..=341).collect(), false),
            ("at walk threshold", 342, matching(342), Vec::new(), true),
            ("cram only", 400, cram, (1..=400).collect(), true),
            ("unrated only", 400, unrated_only, (1..=400).collect(), true),
            ("unrated run", 400, unrated, (1..=400).collect(), false),
            ("non-integer type", 400, odd_kind, Vec::new(), true),
            ("non-integer cid", 400, odd_cid, (1..=400).collect(), true),
            ("non-integer factor", 400, odd_factor, Vec::new(), true),
            ("first log row", 400, vec![review(1)], (2..=400).collect(), true),
            ("no candidates", 0, matching(4), Vec::new(), true),
            ("no older row, few cards", 4, Vec::new(), (1..=4).collect(), true),
            ("no older row, many cards", 400, Vec::new(), (1..=400).collect(), true),
        ];
        for (name, cards, mut rows, survivors, complete) in cases {
            let conn = Connection::open_in_memory().unwrap();
            conn.execute_batch("CREATE TABLE revlog (id INTEGER PRIMARY KEY, cid INTEGER, ease INTEGER, type INTEGER, factor INTEGER);
                CREATE INDEX ix_revlog_cid ON revlog(cid);").unwrap();
            let length = i64::try_from(rows.len()).unwrap();
            for (offset, row) in rows.iter_mut().enumerate() {
                row.id = start - length + i64::try_from(offset).unwrap();
            }
            for cid in 1..=cards {
                rows.push(ModelReview { id: start + cid * 1000, kind: Value::Integer(cid % 6), ..review(cid) });
                rows.push(ModelReview { id: n * 1000 + cid, ..review(cid) });
            }
            {
                let mut insert = conn.prepare("INSERT INTO revlog VALUES (?1, ?2, ?3, ?4, ?5)").unwrap();
                for row in &rows {
                    insert.execute(params![row.id, row.cid, row.ease, row.kind, row.factor]).unwrap();
                }
            }
            let expected = model_counts(&rows, n, start);
            let final_survivors: Vec<_> = (1..=cards)
                .filter(|cid| {
                    !rows.iter().any(|row| row.id < start && row.cid == Value::Integer(*cid) && row.ease > 0 && !row.cram())
                })
                .collect();
            for indexed in [true, false] {
                if !indexed {
                    conn.execute_batch("DROP INDEX ix_revlog_cid").unwrap();
                }
                let mut first: IdMap<_> = (1..=cards).map(|cid| (cid, (start + cid * 1000, 0, false))).collect();
                assert_eq!(
                    discard_older_candidates(&conn, start, &mut first).unwrap(),
                    !indexed || complete,
                    "{name}, indexed={indexed}: older history complete"
                );
                let mut remaining: Vec<_> = first.into_keys().collect();
                remaining.sort_unstable();
                assert_eq!(
                    &remaining,
                    if indexed { &survivors } else { &final_survivors },
                    "{name}, indexed={indexed}: walk survivors"
                );
                assert_eq!(
                    sparse_day_counts(&conn, ActivityScope::Collection, n, start).unwrap(),
                    expected,
                    "{name}, indexed={indexed}"
                );
            }
        }
    }

    #[test]
    fn rust_days_match_the_sql_expression_at_integer_edges() {
        let conn = Connection::open_in_memory().unwrap();
        // CAST also handles SQLite promoting an overflowing subtraction to REAL.
        let mut sql = conn.prepare("SELECT CAST(max(0, (?1 - CASE WHEN ?2 >= 0 THEN ?2 / 1000 ELSE (?2 + 1) / 1000 - 1 END) / 86400) AS INTEGER)").unwrap();
        let ids = [
            i64::MIN, i64::MIN + 1, -86_400_001, -86_400_000, -86_399_999,
            -1001, -1000, -999, -1, 0, 1, 999, 1000, 1001,
            86_399_999, 86_400_000, 86_400_001, i64::MAX - 1, i64::MAX,
        ];
        for next_day_at in [i64::MIN, -86_401, -86_400, -1, 0, 1, 86_399, 86_400, 86_401, 1_791_856_800, i64::MAX] {
            for id in ids {
                let expected: i64 = sql.query_row((next_day_at, id), |row| row.get(0)).unwrap();
                assert_eq!(day_for_id(next_day_at, id), expected, "N={next_day_at}, id={id}");
            }
        }
        let oldest_second = i64::MIN.div_euclid(1000);
        let boundary = oldest_second.rem_euclid(DAY_SECS);
        for next_day_at in [boundary - 1, boundary, boundary + 1] {
            let expected: i64 = sql.query_row((next_day_at, i64::MIN), |row| row.get(0)).unwrap();
            assert_eq!(day_for_id(next_day_at, i64::MIN), expected, "N={next_day_at}, id=MIN");
        }
    }

    #[test]
    fn nullable_columns_keep_unknown_kinds_learning_and_unknown_cards_not_new() {
        // A relaxed synthetic table also covers NULL, which schema 18's
        // NOT NULL constraints ordinarily prevent storing.
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE revlog (id INTEGER PRIMARY KEY, cid INTEGER, ease INTEGER, type INTEGER, factor INTEGER);
            CREATE INDEX ix_revlog_cid ON revlog(cid);
            INSERT INTO revlog VALUES (1000, 1, 3, 1, 2500), (2000, 1, 3, NULL, 0),
                (3000, NULL, 3, 0, 0), (4000, NULL, 3, 1, 0);").unwrap();
        let expected = vec![(0, ActivityDayCounts { reviews: 4, new: 1, learning: 2 })];
        assert_eq!(sparse_day_counts(&conn, ActivityScope::Collection, 10, i64::MIN).unwrap(), expected);
        assert_eq!(sparse_day_counts(&conn, ActivityScope::Collection, 10, window_start(10)).unwrap(), expected);
    }

    #[test]
    fn the_window_starts_one_second_after_371_days_before_the_boundary() {
        let n = 1_791_856_800;
        assert_eq!(window_start(n), (n - 371 * 86_400 + 1) * 1000);
        // k of the window's first row is 370; one millisecond earlier is outside.
        let k = |id: i64| (n - id / 1000) / 86_400;
        assert_eq!(k(window_start(n)), 370);
        assert_eq!(k(window_start(n) - 1), 371);
        assert_eq!(window_start(i64::MIN), i64::MIN);
    }
}
