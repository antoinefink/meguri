//! Ordered, bounded history reads and raw-type cutoff counts (U46).

use crate::{
    StorageError,
    rows::{Cell, Record, Table},
};
use meguri_model::{
    card::Card,
    ids::{CardId, DeckId},
    revlog::RevlogEntry,
};
use rusqlite::{Connection, OptionalExtension};

#[derive(Clone, Debug)]
pub enum HistorySelection {
    HomeDecks(Vec<DeckId>),
    Cards(Vec<CardId>),
}
impl HistorySelection {
    fn predicate(&self) -> &'static str {
        match self {
            Self::HomeDecks(_) => {
                "(CASE WHEN c.odid != 0 THEN c.odid ELSE c.did END) IN (SELECT value FROM json_each(?1))"
            }
            Self::Cards(_) => "c.id IN (SELECT value FROM json_each(?1))",
        }
    }
    fn json(&self) -> String {
        let ids: Vec<i64> = match self {
            Self::HomeDecks(ids) => ids.iter().map(|id| id.0).collect(),
            Self::Cards(ids) => ids.iter().map(|id| id.0).collect(),
        };
        // Only integers enter this bound parameter; no SQL is assembled from
        // caller text, and the full i64 id survives JSON without a float.
        serde_json::to_string(&ids).expect("integer id lists serialize")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IncludedCount {
    pub included: u64,
    pub total: u64,
}
impl IncludedCount {
    pub fn warning(self) -> bool {
        self.total > 0 && u128::from(self.included) * 10 < u128::from(self.total)
    }
}

pub(crate) fn last_review_time(conn: &Connection, card: CardId) -> Result<Option<i64>, StorageError> {
    Ok(conn.prepare_cached("SELECT id FROM revlog WHERE cid=?1 AND ease BETWEEN 1 AND 4 AND NOT(type=3 AND factor=0) ORDER BY id DESC LIMIT 1")?
        .query_row([card.0],|row|row.get::<_,i64>(0)).optional()?.map(|id|id/1000))
}

// Seek normal membership once per listed deck; scan only nonzero odid entries
// for filtered membership. Unary + prevents the latter arm using the did index.
const HOME_DECKS_SQL: &str = "SELECT value FROM json_each(?1) d \
    WHERE EXISTS(SELECT 1 FROM cards WHERE did=d.value AND odid=0) \
    UNION SELECT odid FROM cards WHERE odid!=0 AND +did IN (SELECT value FROM json_each(?1)) \
    ORDER BY 1";
/// Reads each card of the listed decks and no other: the choice when filtered decks hold
/// so many cards that scanning their entries could cost more than the listed decks.
const HOME_DECKS_BY_CARD_SQL: &str = "SELECT DISTINCT CASE WHEN odid!=0 THEN odid ELSE did END FROM cards \
    WHERE did IN (SELECT value FROM json_each(?1)) ORDER BY 1";
const FILTERED_CARDS_SCANNED: i64 = 2_000;

fn home_decks_sql(conn: &Connection) -> Result<&'static str, StorageError> {
    let filtered = conn
        .prepare_cached("SELECT count(*) FROM (SELECT 1 FROM cards WHERE odid!=0 LIMIT ?1)")?
        .query_row([FILTERED_CARDS_SCANNED + 1], |row| row.get::<_, i64>(0))?;
    Ok(if filtered > FILTERED_CARDS_SCANNED { HOME_DECKS_BY_CARD_SQL } else { HOME_DECKS_SQL })
}

pub(crate) fn home_decks_in(conn: &Connection, decks: &[DeckId]) -> Result<Vec<DeckId>, StorageError> {
    let ids = serde_json::to_string(&decks.iter().map(|id| id.0).collect::<Vec<_>>()).expect("integer ids serialize");
    Ok(conn.prepare_cached(home_decks_sql(conn)?)?
        .query_map([ids],|row|row.get::<_,i64>(0).map(DeckId))?.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(crate) fn selection_count(conn: &Connection, selection: &HistorySelection) -> Result<u64, StorageError> {
    let sql = format!("SELECT count(*) FROM cards c WHERE {}", selection.predicate());
    Ok(conn
        .prepare_cached(&sql)?
        .query_row([selection.json()], |row| row.get::<_, i64>(0))? as u64)
}

pub(crate) fn count(
    conn: &Connection,
    selection: &HistorySelection,
    cutoff: i64,
    exclude_suspended: bool,
) -> Result<IncludedCount, StorageError> {
    let sql = format!(
        "SELECT count(*),coalesce(sum(EXISTS(SELECT 1 FROM revlog r WHERE r.cid=c.id AND r.type=0 AND r.id>?2)),0) FROM cards c WHERE {} AND c.type!=0 AND (?3=0 OR c.queue!=-1)",
        selection.predicate()
    );
    Ok(conn
        .prepare_cached(&sql)?
        .query_row((selection.json(), cutoff, exclude_suspended), |row| {
            Ok(IncludedCount {
                total: row.get::<_, i64>(0)? as u64,
                included: row.get::<_, i64>(1)? as u64,
            })
        })?)
}

/// One statement per preset, ordered by cid then id, keeping one card's
/// history at a time. A callback error stops the statement immediately.
pub(crate) fn visit<E: From<StorageError>>(
    conn: &Connection,
    selection: &HistorySelection,
    mut each: impl FnMut(Card, &[RevlogEntry]) -> Result<(), E>,
) -> Result<(), E> {
    let columns = |table: Table, alias: &str| {
        table
            .columns()
            .iter()
            .map(|column| format!("{alias}.\"{column}\""))
            .collect::<Vec<_>>()
            .join(",")
    };
    let sql = format!(
        "SELECT {},{} FROM cards c LEFT JOIN revlog r ON r.cid=c.id WHERE {} ORDER BY c.id,r.id",
        columns(Table::Cards, "c"),
        columns(Table::Revlog, "r"),
        selection.predicate()
    );
    let mut statement = conn.prepare_cached(&sql).map_err(StorageError::from)?;
    let mut found = statement.query([selection.json()]).map_err(StorageError::from)?;
    let mut card: Option<Card> = None;
    let mut history = Vec::new();
    let width = Table::Cards.columns().len();
    while let Some(row) = found.next().map_err(StorageError::from)? {
        let id = row.get::<_, i64>(0).map_err(StorageError::from)?;
        if card.as_ref().is_none_or(|current| current.id.0 != id) {
            if let Some(previous) = card.take() {
                each(previous, &history)?;
                history.clear();
            }
            let cells = (0..width)
                .map(|index| row.get_ref(index).map(Cell::from_ref))
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(StorageError::from)?;
            card = Some(Card::from_cells(&cells).map_err(StorageError::from)?);
        }
        if !matches!(
            row.get_ref(width).map_err(StorageError::from)?,
            rusqlite::types::ValueRef::Null
        ) {
            let cells = (width..width + Table::Revlog.columns().len())
                .map(|index| row.get_ref(index).map(Cell::from_ref))
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(StorageError::from)?;
            history.push(RevlogEntry::from_cells(&cells).map_err(StorageError::from)?);
        }
    }
    if let Some(last) = card {
        each(last, &history)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_decks_matches_old_query_and_seeks_normal_and_filtered_membership() {
        let conn = Connection::open_in_memory().unwrap();
        crate::collation::register(&conn).unwrap();
        for sql in crate::schema::ddl18_statements() {
            conn.execute_batch(sql).unwrap();
        }
        // Both normal and filtered cards in the same did; repeated home ids,
        // a filtered-only deck, normal-only deck and empty/missing decks.
        for (id, did, odid) in [(1, 10, 0), (2, 10, 0), (3, 10, 20), (4, 99, 20),
            (5, 99, 30), (6, 30, 0), (7, 40, 50), (8, 77, 88)] {
            conn.execute("INSERT INTO cards VALUES (?1,1,?2,0,0,0,0,0,0,0,0,0,0,0,0,?3,0,'')", (id, did, odid)).unwrap();
        }
        for ids in [vec![], vec![10], vec![99], vec![40], vec![10, 99, 30, 40],
            vec![99, 10, 99, 10, 30, 999], vec![999], vec![0]] {
            let json = serde_json::to_string(&ids).unwrap();
            let expected = conn.prepare(HOME_DECKS_BY_CARD_SQL).unwrap().query_map([&json], |r| r.get::<_, i64>(0).map(DeckId))
                .unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
            assert_eq!(home_decks_in(&conn, &ids.into_iter().map(DeckId).collect::<Vec<_>>()).unwrap(), expected);
        }
        let plan = conn.prepare(&format!("EXPLAIN QUERY PLAN {HOME_DECKS_SQL}")).unwrap()
            .query_map(["[10,99]"], |r| r.get::<_, String>(3)).unwrap()
            .collect::<rusqlite::Result<Vec<_>>>().unwrap();
        assert!(plan.iter().any(|d| d.starts_with("SEARCH cards ") && d.contains("USING INDEX ix_cards_sched (did=?)")), "{plan:?}");
        assert!(plan.iter().any(|d| d.contains("SCAN cards USING INDEX idx_cards_odid")), "{plan:?}");
        assert!(!plan.iter().any(|d| d == "SCAN cards"), "{plan:?}");

        assert_eq!(home_decks_sql(&conn).unwrap(), HOME_DECKS_SQL);
        conn.execute("WITH RECURSIVE n(i) AS (SELECT 100 UNION ALL SELECT i+1 FROM n WHERE i<2200) \
            INSERT INTO cards SELECT i,1,500,0,0,0,0,0,0,0,0,0,0,0,0,600,0,'' FROM n", []).unwrap();
        assert_eq!(home_decks_sql(&conn).unwrap(), HOME_DECKS_BY_CARD_SQL);
        assert_eq!(home_decks_in(&conn, &[DeckId(10), DeckId(500)]).unwrap(), [DeckId(10), DeckId(20), DeckId(600)]);
    }
}
