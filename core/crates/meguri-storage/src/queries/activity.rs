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

/// Collection scope. `?1` is `N` (epoch seconds), `?2` the window's first id.
/// The `id` range is a rowid range: the statement never reads rows before it.
/// Negative milliseconds need floor seconds. Adding 1 before dividing is safe
/// even for i64::MIN; nonnegative ids keep their plain integer division.
pub const COLLECTION_SQL: &str = "SELECT max(0, (?1 - CASE WHEN id >= 0 THEN id / 1000 ELSE (id + 1) / 1000 - 1 END) / 86400), id, cid, type, factor FROM revlog \
     WHERE id >= ?2 AND ease > 0";

/// Deck scope for `decks` deck ids, bound as `?3` onwards. Each half of
/// the card set has its own index: `ix_cards_sched` (`did` first) for cards
/// in their home deck, the partial `idx_cards_odid` for cards in a filtered
/// deck. Their rows come through `ix_revlog_cid` with the rowid bound. The
/// ids are a plain list of parameters, not `json_each`, so SQLite knows how
/// few they are and keeps to the indexes even with ANALYZE statistics.
pub fn deck_sql(decks: usize) -> String {
    let list = (0..decks.max(1)).map(|i| format!("?{}", i + 3)).collect::<Vec<_>>().join(", ");
    format!(
        "SELECT max(0, (?1 - CASE WHEN r.id >= 0 THEN r.id / 1000 ELSE (r.id + 1) / 1000 - 1 END) / 86400), r.id, r.cid, r.type, r.factor FROM revlog r \
         WHERE r.id >= ?2 AND r.ease > 0 AND r.cid IN (\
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

fn integer(row: &Row<'_>, column: usize) -> rusqlite::Result<Option<i64>> {
    Ok(match row.get_ref(column)? {
        ValueRef::Integer(value) => Some(value),
        _ => None,
    })
}

fn sparse_day_counts(
    conn: &Connection,
    scope: ActivityScope<'_>,
    next_day_at: i64,
    start: i64,
) -> Result<Vec<(i64, ActivityDayCounts)>, StorageError> {
    let (sql, values) = match scope {
        ActivityScope::Collection => (COLLECTION_SQL.to_owned(), vec![next_day_at, start]),
        ActivityScope::HomeDecks([]) => return Ok(Vec::new()),
        ActivityScope::HomeDecks(decks) => {
            let mut values = vec![next_day_at, start];
            values.extend(decks.iter().map(|d| d.0));
            (deck_sql(decks.len()), values)
        }
    };
    let mut statement = conn.prepare_cached(&sql)?;
    let mut rows = statement.query(rusqlite::params_from_iter(values))?;
    let mut older = if start != i64::MIN { Some(conn.prepare_cached(OLDER_SQL)?) } else { None };
    let mut counts: Vec<(i64, ActivityDayCounts)> = Vec::new();
    let mut days = IdMap::default();
    let mut current = None;
    // None means this card already had a counted non-cram row before the window.
    let mut first: IdMap<Option<(i64, usize, bool)>> = IdMap::default();
    while let Some(row) = rows.next()? {
        let day: i64 = row.get(0)?;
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
        let kind = integer(row, 3)?.map(|value| value & 255).filter(|kind| *kind <= 5).unwrap_or(0);
        let learning = matches!(kind, 0 | 2);
        let count = &mut counts[slot].1;
        count.reviews = count.reviews.saturating_add(1);
        if learning {
            count.learning = count.learning.saturating_add(1);
        }
        if kind == 3 && integer(row, 4)? == Some(0) {
            continue;
        }
        let id: i64 = row.get(1)?;
        // The heatmap counted these rows before it needed card ids (AH10).
        // An unreadable cid still counts, but cannot identify a first review.
        let Some(cid) = integer(row, 2)? else {
            continue;
        };
        match first.entry(cid) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                let before = match older.as_mut() {
                    Some(older) => older.query_row((cid, start), |row| row.get::<_, bool>(0))?,
                    None => false,
                };
                entry.insert((!before).then_some((id, slot, learning)));
            }
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                if let Some((oldest, _, _)) = entry.get() && id < *oldest {
                    entry.insert(Some((id, slot, learning)));
                }
            }
        }
    }
    for (_, slot, learning) in first.into_values().flatten() {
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

/// AH10.1: existing cards answered on the selected day, against the displayed N.
pub(crate) fn day_cards(
    conn: &Connection,
    scope: ActivityScope<'_>,
    next_day_at: i64,
    days_ago: i64,
) -> Result<Vec<i64>, StorageError> {
    if days_ago < 0 {
        return Ok(Vec::new());
    }
    let Some(offset) = days_ago.checked_add(1).and_then(|k| k.checked_mul(DAY_SECS)) else {
        return Ok(Vec::new());
    };
    let lower = (i128::from(next_day_at) - i128::from(offset) + 1).saturating_mul(1000);
    let upper = if days_ago == 0 {
        i128::from(i64::MAX)
    } else {
        (i128::from(next_day_at) - i128::from(offset - DAY_SECS)).saturating_mul(1000).saturating_add(999)
    };
    if lower > i128::from(i64::MAX) || upper < i128::from(i64::MIN) {
        return Ok(Vec::new());
    }
    let start = i64::try_from(lower).unwrap_or(i64::MIN);
    let end = i64::try_from(upper).unwrap_or(i64::MAX);
    let mut values = vec![start, end];
    let decks = match scope {
        ActivityScope::Collection => 0,
        ActivityScope::HomeDecks([]) => return Ok(Vec::new()),
        ActivityScope::HomeDecks(decks) => {
            values.extend(decks.iter().map(|deck| deck.0));
            decks.len()
        }
    };
    let sql = day_cards_sql(decks);
    let mut statement = conn.prepare_cached(&sql)?;
    Ok(statement.query_map(rusqlite::params_from_iter(values), |row| row.get(0))?.collect::<Result<_, _>>()?)
}

/// AH10.1's statement: zero decks means Collection, otherwise ids bind
/// from ?3. Keep the bounded rowid lookup outside the card lookup even
/// when DISTINCT and ORDER BY could favor walking ix_revlog_cid.
pub fn day_cards_sql(decks: usize) -> String {
    let filter = if decks == 0 {
        String::new()
    } else {
        let list = (0..decks).map(|i| format!("?{}", i + 3)).collect::<Vec<_>>().join(", ");
        format!(" AND ((c.odid = 0 AND c.did IN ({list})) OR (c.odid != 0 AND c.odid IN ({list})))")
    };
    format!("SELECT DISTINCT r.cid FROM revlog r NOT INDEXED CROSS JOIN cards c \
        WHERE c.id = r.cid AND r.id >= ?1 AND r.id <= ?2 AND r.ease > 0{filter} ORDER BY r.cid")
}

#[cfg(test)]
mod tests {
    use super::*;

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
