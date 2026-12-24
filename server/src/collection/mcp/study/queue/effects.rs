// SPDX-License-Identifier: MIT
use super::*;
use crate::collection::mcp::write::{self, Stamps};
use meguri_model::{
    card::CardType,
    ids::{DeckConfigId, RevlogId},
    proto::deck::DeckKind,
    time::EpochSecs,
    usn::Usn,
};
use meguri_sched::{
    answer::{self, AnswerPlan},
    memory::{
        items::{History, HistoryForm},
        resolve::preset_cutoff,
    },
    model::{card_sched::CardSched, deck_sched::DeckSched, preset::PresetView},
    states::{engine::AnswerState, fsrs_glue::FsrsCache},
};
use meguri_storage::{Record, queries::revlog_fsrs::HistorySelection};
use rusqlite::params;
use std::collections::BTreeMap;

/// Only statically known model schemas reach SQL. Replace is deliberately
/// avoided: an UPDATE must not perform SQLite's delete-and-insert side effects.
pub(super) fn update<R: Record>(c: &Connection, row: &R) -> Result<()> {
    let columns = R::TABLE.columns();
    let assignments = columns[1..]
        .iter()
        .enumerate()
        .map(|(i, name)| format!("\"{name}\"=?{}", i + 2))
        .collect::<Vec<_>>()
        .join(",");
    let changed = c
        .execute(
            &format!(
                "UPDATE {} SET {assignments} WHERE \"{}\"=?1",
                R::TABLE.name(),
                columns[0]
            ),
            rusqlite::params_from_iter(row.to_cells()),
        )
        .map_err(storage)?;
    if changed != 1 {
        return Err(missing());
    }
    Ok(())
}

pub(super) fn config(c: &Connection, key: &str, value: Value, stamps: &Stamps) -> Result<()> {
    let bytes = serde_json::to_vec(&value).map_err(storage)?;
    // Keep an equal config value byte-for-byte, including its timestamps.
    if write::config(c, key)? == Some(value) {
        return Ok(());
    }
    c.execute("INSERT INTO config(key,usn,mtime_secs,val) VALUES(?1,?2,?3,?4) ON CONFLICT(key) DO UPDATE SET usn=excluded.usn,mtime_secs=max(config.mtime_secs,excluded.mtime_secs),val=excluded.val",
        params![key,stamps.usn,stamps.seconds,bytes]).map_err(storage)?;
    Ok(())
}

pub(super) fn prepare(c: &Connection, now: i64) -> Result<()> {
    let rows = BorrowedRows(c);
    let cfg = SchedConfig::new(&rows);
    if cfg.fsrs().map_err(storage)? {
        return Ok(());
    }
    // prepare has no browser offset. Its memory-only computation uses the
    // collection offset; start/overview always use the supplied browser offset.
    let boundary = day::read(c, now, cfg.local_offset().map_err(storage)?)?.next_day_at;
    let mut groups = BTreeMap::<DeckConfigId, Vec<meguri_model::deck::Deck>>::new();
    for deck in rows.deck_rows().map_err(storage)? {
        if let DeckKind::Normal(normal) = &deck.kind.kind {
            groups
                .entry(DeckConfigId(normal.config_id))
                .or_default()
                .push(deck);
        }
    }
    let mut cache = FsrsCache::default();
    let mut updates = Vec::new();
    for (preset_id, decks) in groups {
        let preset = PresetView::for_config(&rows, preset_id).map_err(storage)?;
        let Ok(model) = cache.model(&preset) else {
            continue;
        };
        let cutoff = preset_cutoff(&preset).map_err(storage)?;
        let retentions = decks
            .iter()
            .map(|d| {
                let normal = match &d.kind.kind {
                    DeckKind::Normal(n) => Some(n),
                    _ => None,
                };
                (
                    d.id,
                    DeckSched::new(normal, &d.common).retention(preset.fields().desired_retention),
                )
            })
            .collect::<BTreeMap<_, _>>();
        rows.visit_fsrs_histories(
            &HistorySelection::HomeDecks(decks.iter().map(|d| d.id).collect()),
            |card, history| -> std::result::Result<(), meguri_storage::StorageError> {
                if card.card_type == CardType::New || history.is_empty() {
                    return Ok(());
                }
                let memory = History::select(history, cutoff, HistoryForm::Memory)
                    .map(|h| h.memory(model, boundary, preset.fields().historical_retention))
                    .transpose()
                    .map_err(|_| meguri_storage::StorageError::Mode {
                        detail: "FSRS memory preparation failed".into(),
                    })?;
                let retention = retentions[&CardSched::new(&card).home_deck()];
                let mut desired = card.data.clone();
                desired.memory_state = memory;
                desired.desired_retention = Some(retention);
                desired.decay = Some(preset.decay());
                if !card.data.same_memory_values(&desired) {
                    let mut changed = card.clone();
                    changed.data = desired;
                    updates.push(changed);
                }
                Ok(())
            },
        )
        .map_err(storage)?;
    }
    let stamps = Stamps::read(c, now)?;
    for mut card in updates {
        card.mtime = EpochSecs(stamps.seconds.max(card.mtime.0));
        card.usn = Usn(stamps.usn);
        // E3 changes data and stamps only; preserve every scheduling cell.
        c.execute(
            "UPDATE cards SET data=?1,mod=?2,usn=?3 WHERE id=?4",
            params![card.data.to_text(), card.mtime.0, stamps.usn, card.id.0],
        )
        .map_err(storage)?;
    }
    config(c, "fsrs", json!(true), &stamps)?;
    stamps.save(c)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn answer(
    c: &Connection,
    now: i64,
    answered_at: i64,
    today: u32,
    before: &Card,
    prediction: &states::Prediction,
    chosen: &AnswerState,
    plan: &AnswerPlan,
    rating: Rating,
) -> Result<Vec<CardId>> {
    let rows = BorrowedRows(c);
    let stamps = Stamps::read(c, now)?;
    let mut card = plan.card.clone();
    card.usn = Usn(stamps.usn);
    card.mtime = EpochSecs(stamps.seconds.max(before.mtime.0));
    update(c, &card)?;
    let mut log = answer::revlog::row(card.id, rating, chosen, plan.elapsed_ms);
    // History identifies the validated effective answer instant. Publication
    // stamps above still use receipt time for C7 incremental delivery.
    log.id = RevlogId(write::allocate(c, "revlog", answered_at)?);
    log.usn = Usn(stamps.usn);
    let columns = <meguri_model::revlog::RevlogEntry as Record>::TABLE
        .columns()
        .join(",");
    c.execute(
        &format!("INSERT INTO revlog({columns}) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)"),
        rusqlite::params_from_iter(log.to_cells()),
    )
    .map_err(storage)?;
    let mut deck = rows.deck(before.deck_id).map_err(storage)?;
    while let Some(value) = deck {
        let mut changed = answer::deck_stats::answered(
            &value,
            today,
            before.queue,
            plan.elapsed_ms,
            stamps.seconds.max(value.mtime.0),
        );
        changed.usn = Usn(stamps.usn);
        update(c, &changed)?;
        deck = match value.name.rsplit_once('\u{1f}') {
            Some((parent, _)) => rows.deck_with_name(parent).map_err(storage)?,
            None => None,
        };
    }
    let buried = if prediction.preview {
        Vec::new()
    } else {
        rows.cards_of_note(before.note_id)
            .map_err(storage)?
            .into_iter()
            .filter(|s| {
                s.id != before.id
                    && answer::siblings::allowed(before.queue, s.queue, prediction.preset.fields())
            })
            .map(|s| s.id)
            .collect::<Vec<_>>()
    };
    if !buried.is_empty() {
        // Establish the marker before any buried queue, in this transaction.
        config(c, "lastUnburied", json!(today), &stamps)?;
        for id in &buried {
            c.execute(
                "UPDATE cards SET queue=-2,mod=max(mod,?1),usn=?2 WHERE id=?3",
                params![stamps.seconds, stamps.usn, id.0],
            )
            .map_err(storage)?;
        }
    }
    if plan.leech {
        let note = rows
            .note(before.note_id)
            .map_err(storage)?
            .ok_or_else(missing)?;
        // A recurring leech must not normalize or stamp an already tagged note.
        if !note
            .tags
            .split_whitespace()
            .any(|t| unicase::UniCase::new(t) == unicase::UniCase::new("leech"))
        {
            let (tags, registered) =
                write::edit_tags(c, &note.tags, Some(&["leech".into()]), None)?;
            if tags != note.tags {
                c.execute(
                    "UPDATE notes SET tags=?1,mod=max(mod,?2),usn=?3 WHERE id=?4",
                    params![tags, stamps.seconds, stamps.usn, note.id.0],
                )
                .map_err(storage)?;
                write::register_tags(c, &registered, stamps.usn)?;
            }
        }
    }
    stamps.save(c)?;
    Ok(buried)
}
