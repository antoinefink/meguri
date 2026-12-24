// SPDX-License-Identifier: MIT
use super::*;
use crate::collection::mcp::write::Stamps;
use meguri_model::clock::UtcOffset;
use meguri_sched::timing::{self, DayInputs, SchedDay};

pub(super) fn offset(west: i32) -> Result<UtcOffset> {
    if !(-1439..=1439).contains(&west) {
        return Err(invalid());
    }
    UtcOffset::from_seconds(-west * 60).ok_or_else(invalid)
}

pub(super) fn read(c: &Connection, now: i64, west: i32) -> Result<SchedDay> {
    let rows = BorrowedRows(c);
    let config = SchedConfig::new(&rows);
    Ok(timing::sched_day(&DayInputs {
        crt: rows.col().map_err(storage)?.created.0,
        creation_offset: config.creation_offset().map_err(storage)?,
        rollover_hour: config.rollover_hour().map_err(storage)?,
        now: now.div_euclid(1000),
        offset: offset(west)?,
    }))
}

/// Read-only D7 postimages, also used by overview and head before start.
pub(super) fn restorations(c: &Connection, today: u32) -> Result<Vec<Card>> {
    let rows = BorrowedRows(c);
    if !timing::needs_unbury(
        SchedConfig::new(&rows).last_unburied().map_err(storage)?,
        today,
    ) {
        return Ok(Vec::new());
    }
    let mut restored = Vec::new();
    for row in rows.cards_in_queues(&[-2, -3]).map_err(storage)? {
        let Some(queue) = timing::unburied_queue(row.card_type, row.due)
            .and_then(meguri_model::card::CardQueue::from_stored)
        else {
            continue;
        };
        if let Some(mut card) = rows.card(row.id).map_err(storage)? {
            card.queue = queue;
            restored.push(card);
        }
    }
    Ok(restored)
}

/// D8.2: preserve restored card stamps; publish only a nonempty maintenance
/// change. Never repair rollover or persist the browser's localOffset.
pub(super) fn maintain(c: &Connection, now: i64, west: i32) -> Result<()> {
    let day = read(c, now, west)?;
    let restored = restorations(c, day.today)?;
    if restored.is_empty() {
        return Ok(());
    }
    let stamps = Stamps::read(c, now)?;
    for card in restored {
        c.execute(
            "UPDATE cards SET queue=?1 WHERE id=?2 AND queue IN (-2,-3)",
            rusqlite::params![card.queue.stored(), card.id.0],
        )
        .map_err(storage)?;
    }
    effects::config(c, "lastUnburied", json!(day.today), &stamps)?;
    stamps.save(c)
}
