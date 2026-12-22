//! U41 read-only inputs. All collection SQL stays here. Callers hold one
//! short snapshot for metadata, the four gather phases and grouped facts.
use crate::{
    StorageError,
    rows::{self, Record, Table},
};
use meguri_model::{card::Card, ids::DeckId};
use rusqlite::Connection;

#[derive(Clone, Copy, Debug)]
pub enum Phase {
    Intraday,
    Interday,
    Review,
    New,
    FilteredIntraday,
    FilteredInterday,
    FilteredReview,
    FilteredNew,
}

pub(crate) fn candidates(
    conn: &Connection,
    decks: &[DeckId],
    phase: Phase,
    order: u8,
    today: u32,
    now: i64,
    boundary: i64,
) -> Result<Vec<Card>, StorageError> {
    candidates_overlay(conn, decks, phase, order, today, now, boundary, &[])
}

fn candidates_overlay_sql(phase: Phase, order: u8, has_overrides: bool) -> String {
    let predicate = match phase {
        Phase::Intraday => "c.queue IN (1,4) AND c.due<=?4",
        Phase::Interday => "c.queue=3 AND c.due<=?2",
        Phase::Review => "c.queue=2 AND c.due<=?2",
        Phase::New => "c.queue=0",
        Phase::FilteredIntraday => "c.queue IN (1,4) AND c.due<?4",
        Phase::FilteredInterday => "c.queue=3 AND c.due<=?2",
        Phase::FilteredReview => "c.queue=2",
        Phase::FilteredNew => "c.queue=0",
    };
    let keys = match phase {
        Phase::FilteredIntraday | Phase::FilteredInterday | Phase::FilteredReview | Phase::FilteredNew => "c.due,fnvhash(c.id,c.mod)",
        Phase::Intraday | Phase::New => "c.did,c.id",
        _ => match order {
            1 => "c.due,d.key,fnvhash(c.id,c.mod)",
            2 => "d.key,c.due,fnvhash(c.id,c.mod)",
            3 => "c.ivl,fnvhash(c.id,c.mod)",
            4 => "c.ivl DESC,fnvhash(c.id,c.mod)",
            5 => "meguri_card_f32(c.data,'d') DESC,fnvhash(c.id,c.mod)",
            6 => "meguri_card_f32(c.data,'d'),fnvhash(c.id,c.mod)",
            7 => "meguri_retrievability(c.data,c.due,c.ivl,?2,?3),fnvhash(c.id,c.mod)",
            8 => "fnvhash(c.id,c.mod)",
            9 => "c.nid,c.ord,fnvhash(c.id,c.mod)",
            10 => "c.nid DESC,c.ord,fnvhash(c.id,c.mod)",
            11 => "meguri_retrievability(c.data,c.due,c.ivl,?2,?3) DESC,fnvhash(c.id,c.mod)",
            12 => "meguri_relative_retrievability(c.data,c.due,c.ivl,?2,?3),fnvhash(c.id,c.mod)",
            _ => "c.due,fnvhash(c.id,c.mod)",
        },
    };
    let membership = match phase {
        Phase::FilteredIntraday | Phase::FilteredInterday | Phase::FilteredReview | Phase::FilteredNew => "1",
        _ => "c.odid=0",
    };
    let columns = Table::Cards
        .columns()
        .iter()
        .map(|c| format!("c.\"{c}\""))
        .collect::<Vec<_>>()
        .join(",");
    // Gather/order/bury consume scalars only and reduce candidates to queue
    // entries. Head/answer readers reload the full card by id. Keep c.data
    // in the inner arms and all sort expressions, including overlay ordering.
    let output_columns = Table::Cards.columns().iter().map(|column| {
        if *column == "data" { "'' AS data".into() } else { format!("c.\"{column}\"") }
    }).collect::<Vec<_>>().join(",");
    if !has_overrides {
        return format!(
            "SELECT {output_columns} FROM cards c JOIN json_each(?1) d ON c.did=d.value WHERE {predicate} AND {membership} AND ?2 IS NOT NULL AND ?3 IS NOT NULL AND ?4 IS NOT NULL AND ?5 IS NOT NULL ORDER BY {keys}"
        );
    }
    let projection = Table::Cards
        .columns()
        .iter()
        .enumerate()
        .map(|(i, column)| format!("json_extract(o.value,'$[{i}]') AS \"{column}\""))
        .collect::<Vec<_>>()
        .join(",");
    let outer_keys = keys.replace("d.key", "c.\"__dkey\"");
    format!(
        "WITH override_cards AS (SELECT {projection} FROM json_each(?5) o) \
         SELECT {output_columns} FROM (\
           SELECT {columns},d.key AS \"__dkey\" FROM main.cards c JOIN json_each(?1) d ON c.did=d.value \
             WHERE {predicate} AND {membership} AND c.id NOT IN (SELECT id FROM override_cards) \
             AND ?2 IS NOT NULL AND ?3 IS NOT NULL AND ?4 IS NOT NULL AND ?5 IS NOT NULL \
           UNION ALL \
           SELECT {columns},d.key AS \"__dkey\" FROM override_cards c JOIN json_each(?1) d ON c.did=d.value \
             WHERE {predicate} AND {membership} \
             AND ?2 IS NOT NULL AND ?3 IS NOT NULL AND ?4 IS NOT NULL AND ?5 IS NOT NULL\
         ) c ORDER BY {outer_keys}"
    )
}

/// A read-only CTE substitutes pending card postimages before the same U41
/// predicates and ordering. It creates no table and writes no collection data.
#[allow(clippy::too_many_arguments)]
pub(crate) fn candidates_overlay(
    conn: &Connection,
    decks: &[DeckId],
    phase: Phase,
    order: u8,
    today: u32,
    now: i64,
    boundary: i64,
    overrides: &[Card],
) -> Result<Vec<Card>, StorageError> {
    let ids = serde_json::to_string(&decks.iter().map(|d| d.0).collect::<Vec<_>>()).expect("integer ids");
    let sql = candidates_overlay_sql(phase, order, !overrides.is_empty());
    let override_values = overrides
        .iter()
        .map(|card| {
            card.to_cells()
                .into_iter()
                .map(|cell| match cell {
                    rows::Cell::Integer(v) => serde_json::Value::from(v),
                    rows::Cell::Text(v) => serde_json::Value::String(String::from_utf8_lossy(&v).into_owned()),
                    _ => unreachable!("Card::to_cells writes integer and text cells"),
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let overrides_json = serde_json::to_string(&override_values).expect("card row values");
    let mut statement = conn.prepare_cached(&sql)?;
    let found = statement.query_map((ids, i64::from(today), now, boundary, overrides_json), |row| {
        rows::row_image(row, Table::Cards)
    })?;
    found
        .map(|row| rows::cards::candidate_from_cells(&row?).map_err(StorageError::from))
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub new: u32,
    pub review: u32,
    pub interday: u32,
    pub intraday: u32,
}
#[derive(Clone, Debug)]
pub struct DeckAggregate {
    pub deck: DeckId,
    pub cards: u64,
    pub today: Totals,
    pub tomorrow: Totals,
    pub next_change_at: Option<i64>,
    pub learning_remaining: u32,
    pub compatibility_next_due: Option<i64>,
    pub learning_remaining_today: u32,
    pub learning_later_today: u32,
    pub next_learning_due: Option<i64>,
    pub sibling_buried: u32,
    pub user_buried: u32,
}

/// Exactly one grouped card aggregation, including tomorrow's read-only
/// unbury projection. No deck loop issues SQL and no card images are loaded.
pub(crate) fn aggregate(
    conn: &Connection,
    today: u32,
    now: i64,
    boundary: i64,
    ahead: u32,
    filtered: &[DeckId],
) -> Result<Vec<DeckAggregate>, StorageError> {
    let filtered = serde_json::to_string(&filtered.iter().map(|d| d.0).collect::<Vec<_>>()).expect("integer ids");
    let sums = |q: &str, day: &str, instant: &str| {
        format!(
            "sum({q}=0),sum({q}=2 AND (due<={day} OR did IN (SELECT value FROM json_each(?6)))),sum({q}=3 AND due<={day}),sum(({q}=1 AND due<{instant}+?4) OR ({q}=4 AND due<={instant}+?4))"
        )
    };
    let current = sums("queue", "?1", "?2");
    let tomorrow = sums("projected_queue", "?5", "?3");
    let sql = format!("SELECT did,count(*),{current},{tomorrow},
        min(CASE WHEN queue=1 AND due-?4+1>?2 THEN due-?4+1 WHEN queue=4 AND due-?4>?2 THEN due-?4 END),
        sum(queue=1),min(CASE WHEN queue=1 THEN due END),
        sum(queue IN (1,4) AND due<=?3),sum(queue IN (1,4) AND due>?2 AND due<=?3),
        min(CASE WHEN queue IN (1,4) AND due>?2 AND due<=?3 THEN due END),
        sum(queue=-2),sum(queue=-3)
        FROM (SELECT *,CASE WHEN queue IN (-2,-3) THEN CASE type WHEN 0 THEN 0 WHEN 2 THEN 2 ELSE CASE WHEN due>1000000000 THEN 1 ELSE 3 END END ELSE queue END AS projected_queue FROM cards)
        GROUP BY did");
    let mut statement = conn.prepare_cached(&sql)?;
    Ok(statement
        .query_map(
            (
                i64::from(today),
                now,
                boundary,
                i64::from(ahead),
                i64::from(today.wrapping_add(1)),
                filtered,
            ),
            |r| {
                let totals = |i: usize| -> rusqlite::Result<Totals> {
                    Ok(Totals {
                        new: r.get(i)?,
                        review: r.get(i + 1)?,
                        interday: r.get(i + 2)?,
                        intraday: r.get(i + 3)?,
                    })
                };
                let cards: i64 = r.get(1)?;
                let cards = u64::try_from(cards).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(1, cards))?;
                Ok(DeckAggregate {
                    deck: DeckId(r.get(0)?),
                    cards,
                    today: totals(2)?,
                    tomorrow: totals(6)?,
                    next_change_at: r.get(10)?,
                    learning_remaining: r.get(11)?,
                    compatibility_next_due: r.get(12)?,
                    learning_remaining_today: r.get(13)?,
                    learning_later_today: r.get(14)?,
                    next_learning_due: r.get(15)?,
                    sibling_buried: r.get(16)?,
                    user_buried: r.get(17)?,
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

fn empty_sql(includes_zero_deck: bool) -> &'static str {
    if includes_zero_deck {
        "SELECT EXISTS(SELECT 1 FROM cards WHERE did IN (SELECT value FROM json_each(?1))) \
         OR EXISTS(SELECT 1 FROM cards WHERE odid IN (SELECT value FROM json_each(?1)))"
    } else {
        "SELECT EXISTS(SELECT 1 FROM cards WHERE did IN (SELECT value FROM json_each(?1))) \
         OR EXISTS(SELECT 1 FROM cards WHERE odid != 0 AND odid IN (SELECT value FROM json_each(?1)))"
    }
}

pub(crate) fn empty(conn: &Connection, decks: &[DeckId]) -> Result<bool, StorageError> {
    if decks.is_empty() {
        return Ok(true);
    }
    let ids = serde_json::to_string(&decks.iter().map(|d| d.0).collect::<Vec<_>>()).expect("integer ids");
    let sql = empty_sql(decks.contains(&DeckId(0)));
    let mut statement = conn.prepare_cached(sql)?;
    Ok(!statement.query_row([ids], |r| r.get::<_, bool>(0))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use meguri_model::{
        card::{CardQueue, CardType},
        card_data::CardData,
        ids::{CardId, NoteId},
        time::EpochSecs,
        usn::Usn,
    };
    use rusqlite::functions::FunctionFlags;

    fn schema18_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::collation::register(&conn).unwrap();
        for statement in crate::schema::ddl18_statements() {
            conn.execute_batch(statement).unwrap();
        }
        conn.create_scalar_function("fnvhash", 2, FunctionFlags::SQLITE_DETERMINISTIC, |ctx| {
            Ok(ctx.get::<i64>(0)? ^ ctx.get::<i64>(1)?)
        })
        .unwrap();
        conn
    }

    fn plan_details(conn: &Connection, sql: &str, params: impl rusqlite::Params) -> Vec<String> {
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        stmt.query_map(params, |row| row.get::<_, String>(3))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn card(id: i64, nid: i64, did: i64, odid: i64, queue: CardQueue, due: i32, ivl: u32) -> Card {
        Card {
            id: CardId(id),
            note_id: NoteId(nid),
            deck_id: DeckId(did),
            ord: 0,
            mtime: EpochSecs(id),
            usn: Usn(0),
            card_type: match queue {
                CardQueue::New => CardType::New,
                CardQueue::Review => CardType::Review,
                CardQueue::Learning | CardQueue::InterdayLearning => CardType::Learning,
                _ => CardType::Review,
            },
            queue,
            due,
            interval: ivl,
            ease_factor: 2500,
            reps: 1,
            lapses: 0,
            remaining_steps: 0,
            original_due: 0,
            original_deck_id: DeckId(odid),
            flags: 0,
            data: CardData::default(),
        }
    }

    fn insert_card(conn: &Connection, c: &Card) {
        let cells = c.to_cells();
        rows::insert(conn, Table::Cards, &cells).unwrap();
    }

    #[test]
    fn candidates_overlay_plan_uses_ix_cards_sched_for_base_cards() {
        let conn = schema18_conn();
        for phase in [Phase::Intraday, Phase::Interday, Phase::Review, Phase::New] {
            for order in [0u8, 1, 2, 3] {
                let sql = candidates_overlay_sql(phase, order, true);
                let plan = plan_details(&conn, &sql, ("[1,2]", 10i64, 1_000i64, 2_000i64, "[]"));
                let base_arm: Vec<&str> = plan
                    .iter()
                    .map(String::as_str)
                    .take_while(|d| *d != "UNION ALL")
                    .collect();
                assert!(
                    base_arm.iter().any(|d| d.contains("SEARCH c USING INDEX ix_cards_sched")),
                    "expected ix_cards_sched seek for {phase:?} order {order}, got: {plan:?}"
                );
                assert!(
                    !base_arm.iter().any(|d| d.contains("SCAN c") || d.contains("SCAN main.cards")),
                    "unexpected full cards scan for {phase:?} order {order}, got: {plan:?}"
                );
            }
        }
    }

    #[test]
    fn candidates_overlay_suppresses_moved_overrides_and_preserves_deck_key_order() {
        let conn = schema18_conn();
        insert_card(&conn, &card(1, 1, 10, 0, CardQueue::Review, 5, 10));
        insert_card(&conn, &card(2, 2, 20, 0, CardQueue::Review, 5, 10));
        insert_card(&conn, &card(3, 3, 20, 0, CardQueue::Review, 3, 10));
        // Card 1 moved out of Review (buried); card 2 moved to due=2 in deck 10; card 4 newly in deck 20.
        let overrides = vec![
            card(1, 1, 10, 0, CardQueue::BuriedByScheduler, 5, 10),
            card(2, 2, 10, 0, CardQueue::Review, 2, 10),
            card(4, 4, 20, 0, CardQueue::Review, 2, 10),
        ];
        // Deck order [20, 10] gives d.key(20)=0 < d.key(10)=1.
        let by_due_then_deck = candidates_overlay(
            &conn,
            &[DeckId(20), DeckId(10)],
            Phase::Review,
            1,
            10,
            1_000,
            2_000,
            &overrides,
        )
        .unwrap();
        assert_eq!(
            by_due_then_deck.iter().map(|c| c.id).collect::<Vec<_>>(),
            vec![CardId(4), CardId(2), CardId(3)]
        );
        let by_deck_then_due = candidates_overlay(
            &conn,
            &[DeckId(20), DeckId(10)],
            Phase::Review,
            2,
            10,
            1_000,
            2_000,
            &overrides,
        )
        .unwrap();
        assert_eq!(
            by_deck_then_due.iter().map(|c| c.id).collect::<Vec<_>>(),
            vec![CardId(4), CardId(3), CardId(2)]
        );
    }

    #[test]
    fn empty_plan_uses_indexes_and_preserves_zero_deck_behavior() {
        let conn = schema18_conn();
        let sql = empty_sql(false);
        let plan = plan_details(&conn, sql, ["[10,20]"]);
        assert!(
            plan.iter().any(|d| d.contains("ix_cards_sched"))
                && plan.iter().any(|d| d.contains("idx_cards_odid")),
            "expected ix_cards_sched and idx_cards_odid in plan: {plan:?}"
        );
        assert!(
            !plan.iter().any(|d| d.contains("SCAN cards")),
            "unexpected full cards scan in empty_sql(false): {plan:?}"
        );
        assert!(empty(&conn, &[]).unwrap());
        assert!(empty(&conn, &[DeckId(10)]).unwrap());
        // Filtered card whose home deck is 10.
        insert_card(&conn, &card(1, 1, 99, 10, CardQueue::Review, 5, 10));
        // Normal card with odid = 0 in deck 30.
        insert_card(&conn, &card(2, 2, 30, 0, CardQueue::New, 1, 0));
        assert!(!empty(&conn, &[DeckId(10)]).unwrap());
        assert!(!empty(&conn, &[DeckId(99)]).unwrap());
        assert!(empty(&conn, &[DeckId(40)]).unwrap());
        // DeckId(0) retains legacy odid = 0 match.
        assert!(!empty(&conn, &[DeckId(0)]).unwrap());
    }
    #[test]
    fn candidate_projection_omits_json_but_preserves_scalar_errors_and_sql_order_keys() {
        use std::sync::{Arc, Mutex};
        let conn = schema18_conn();
        let seen = Arc::new(Mutex::new(Vec::new()));
        for (name, args) in [("meguri_card_f32", 2), ("meguri_retrievability", 5), ("meguri_relative_retrievability", 5)] {
            let seen = seen.clone();
            conn.create_scalar_function(name, args, FunctionFlags::SQLITE_DETERMINISTIC, move |ctx| {
                let text = ctx.get::<String>(0)?;
                assert!(!text.is_empty(), "sort scalars must see actual data");
                let data: serde_json::Value = serde_json::from_str(&text).unwrap();
                seen.lock().unwrap().push(text);
                Ok(data["d"].as_f64().unwrap())
            }).unwrap();
        }
        let mut cards = Vec::new();
        for (id, did, odid, queue, due) in [(1, 10, 0, CardQueue::Review, 4), (2, 20, 0, CardQueue::Review, 3),
            (3, 10, 0, CardQueue::New, 1), (4, 20, 0, CardQueue::Learning, 1500),
            (5, 10, 0, CardQueue::InterdayLearning, 3), (6, 20, 10, CardQueue::Review, 1)] {
            let mut c = card(id, id, did, odid, queue, due, 10);
            c.data = CardData::parse(&format!("{{\"d\":{},\"s\":4,\"cd\":\"large custom data {}\"}}", 7 - id, "x".repeat(4096)));
            insert_card(&conn, &c); cards.push(c);
        }
        let mut overrides = vec![cards[0].clone(), cards[1].clone()];
        overrides[0].queue = CardQueue::BuriedByScheduler;
        overrides[1].data = CardData::parse("{\"d\":9,\"s\":8,\"cd\":\"overlay custom data\"}");
        for overlay in [false, true] {
            let active = if overlay { overrides.as_slice() } else { &[] };
            let json = serde_json::to_string(&active.iter().map(|c| c.to_cells().into_iter().map(|v| match v {
                rows::Cell::Integer(v) => serde_json::Value::from(v),
                rows::Cell::Text(v) => serde_json::Value::String(String::from_utf8(v).unwrap()),
                _ => unreachable!(),
            }).collect::<Vec<_>>()).collect::<Vec<_>>()).unwrap();
            for phase in [Phase::Intraday, Phase::Interday, Phase::Review, Phase::New,
                Phase::FilteredIntraday, Phase::FilteredInterday, Phase::FilteredReview, Phase::FilteredNew] {
                for order in 0..=12 {
                    let sql = candidates_overlay_sql(phase, order, overlay);
                    // The previous full projection, with identical predicates and keys.
                    let reference = sql.replacen("'' AS data", "c.\"data\"", 1);
                    let expected = conn.prepare(&reference).unwrap()
                        .query_map(("[20,10]", 10, 1000, 2000, &json), |r| rows::row_image(r, Table::Cards)).unwrap()
                        .map(|r| Card::from_cells(&r.unwrap()).unwrap()).collect::<Vec<_>>();
                    let actual = candidates_overlay(&conn, &[DeckId(20), DeckId(10)], phase, order, 10, 1000, 2000, active).unwrap();
                    assert_eq!(actual.len(), expected.len());
                    for (a, e) in actual.iter().zip(&expected) {
                        assert_eq!(&a.to_cells()[..17], &e.to_cells()[..17], "{phase:?} order {order} overlay {overlay}");
                        assert_eq!(a.data.to_text(), CardData::default().to_text());
                    }
                }
            }
        }
        let seen = seen.lock().unwrap();
        assert!(seen.iter().any(|v| v.contains("large custom data")));
        assert!(seen.iter().any(|v| v.contains("overlay custom data")));
        // All scalar coercions/errors are shared with the full card reader.
        for column in 0..17 {
            let mut cells = cards[0].to_cells(); cells[column] = rows::Cell::Null;
            assert_eq!(Card::from_cells(&cells).err(), rows::cards::candidate_from_cells(&cells).err());
        }
    }

}
