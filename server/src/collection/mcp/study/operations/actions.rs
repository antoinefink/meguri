// SPDX-License-Identifier: MIT
use super::*;
use meguri_model::ids::{DeckConfigId, NoteId};
use meguri_sched::{
    model::{card_sched::CardSched, preset::PresetView},
    ops,
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Flag {
        card_id: String,
        flag: u8,
    },
    Mark {
        note_id: String,
        marked: bool,
    },
    BuryCard {
        card_id: String,
    },
    SuspendCard {
        card_id: String,
    },
    BuryNote {
        note_id: String,
    },
    SuspendNote {
        note_id: String,
    },
    SetDue {
        card_id: String,
        days: String,
    },
    Forget {
        card_id: String,
        restore_position: bool,
        reset_counts: bool,
    },
    DeleteNote {
        note_id: String,
        note_revision: String,
        note_card_count: u64,
    },
}
fn target(text: &str) -> Result<i64> {
    id(&json!(text))
}

pub(super) fn run(c: &Connection, now: i64, west: i32, value: &Value) -> Result<()> {
    let action: Action = decode(value)?;
    match action {
        Action::Flag { card_id, flag } => flag_card(c, now, target(&card_id)?, flag),
        Action::Mark { note_id, marked } => mark(c, now, target(&note_id)?, marked),
        Action::BuryCard { card_id } => {
            queues(c, now, west, vec![card(c, target(&card_id)?)?], true)
        }
        Action::SuspendCard { card_id } => {
            queues(c, now, west, vec![card(c, target(&card_id)?)?], false)
        }
        Action::BuryNote { note_id } | Action::SuspendNote { note_id } => {
            let note = target(&note_id)?;
            let rows = meguri_storage::paging::BorrowedRows(c);
            if rows.note(NoteId(note)).map_err(storage)?.is_none() {
                return Err(missing());
            }
            let cards = rows.cards_of_note(NoteId(note)).map_err(storage)?;
            queues(c, now, west, cards, value["kind"] == "bury_note")
        }
        Action::SetDue { card_id, days } => set_due(c, now, west, target(&card_id)?, &days),
        Action::Forget {
            card_id,
            restore_position,
            reset_counts,
        } => forget(c, now, target(&card_id)?, restore_position, reset_counts),
        Action::DeleteNote {
            note_id,
            note_revision,
            note_card_count,
        } => delete(c, now, target(&note_id)?, &note_revision, note_card_count),
    }
}

fn flag_card(c: &Connection, now: i64, id: i64, flag: u8) -> Result<()> {
    if flag > 7 {
        return Err(invalid());
    }
    let old = card(c, id)?;
    if old.user_flag() == flag {
        return Ok(());
    }
    let stamps = write::Stamps::read(c, now)?;
    c.execute(
        "UPDATE cards SET flags=(flags & ~7) | ?1,mod=max(mod,?2),usn=?3 WHERE id=?4",
        params![flag, stamps.seconds, stamps.usn, id],
    )?;
    stamps.save(c)
}
fn mark(c: &Connection, now: i64, id: i64, marked: bool) -> Result<()> {
    let old: String = c
        .query_row("SELECT tags FROM notes WHERE id=?1", [id], |r| r.get(0))
        .optional()?
        .ok_or_else(missing)?;
    let names = crate::collection::mcp::read::tag_list(&old);
    let present = names
        .iter()
        .any(|tag| unicase::UniCase::new(tag.as_str()) == unicase::UniCase::new("marked"));
    if present == marked {
        return Ok(());
    }
    let add = vec!["marked".to_owned()];
    let (tags, registered) = if marked {
        write::append_tag(c, &old, "marked")?
    } else {
        write::edit_tags(c, &old, None, Some(&add))?
    };
    let stamps = write::Stamps::read(c, now)?;
    write::register_tags(c, &registered, stamps.usn)?;
    c.execute(
        "UPDATE notes SET tags=?1,mod=max(mod,?2),usn=?3 WHERE id=?4",
        params![tags, stamps.seconds, stamps.usn, id],
    )?;
    stamps.save(c)
}
fn queues(c: &Connection, now: i64, west: i32, cards: Vec<Card>, bury: bool) -> Result<()> {
    let today = if bury {
        let today = day(c, now, west)?.today;
        super::super::queue::maintain(c, now, west)?;
        Some(today)
    } else {
        None
    };
    let mut changed = Vec::new();
    for card in cards {
        // Maintenance may have restored a target buried on an earlier day.
        let mut card = if bury {
            super::card(c, card.id.0)?
        } else {
            card
        };
        if if bury {
            ops::bury::apply(&mut card)
        } else {
            ops::suspend::apply(&mut card)
        } {
            changed.push(card);
        }
    }
    if changed.is_empty() {
        return Ok(());
    }
    let stamps = write::Stamps::read(c, now)?;
    if let Some(today) = today {
        put_config(c, &stamps, "lastUnburied", &json!(today))?;
    }
    for card in changed {
        c.execute(
            "UPDATE cards SET queue=?1,mod=max(mod,?2),usn=?3 WHERE id=?4",
            params![card.queue.stored(), stamps.seconds, stamps.usn, card.id.0],
        )?;
    }
    stamps.save(c)
}

fn initial_ease(c: &Connection, card: &Card) -> Result<f32> {
    let rows = meguri_storage::paging::BorrowedRows(c);
    let home = deck(c, CardSched::new(card).home_deck().0)?;
    let meguri_model::proto::deck::DeckKind::Normal(normal) = &home.kind.kind else {
        return Err(invalid());
    };
    let config = match rows
        .deck_config(DeckConfigId(normal.config_id))
        .map_err(storage)?
    {
        Some(config) => Some(config),
        None => rows.deck_config(DeckConfigId(1)).map_err(storage)?,
    };
    Ok(config
        .as_ref()
        .map(|config| PresetView::new(config).fields().initial_ease)
        .unwrap_or(2.5))
}
fn set_due(c: &Connection, now: i64, west: i32, id: i64, text: &str) -> Result<()> {
    if text.len() > 128 {
        return Err(invalid());
    }
    let days = ops::set_due::Days::parse(text).map_err(|_| invalid())?;
    if !boolean(c, "fsrs", false)? {
        return Err(Error::new("fsrs_policy_pending"));
    }
    let mut card = card(c, id)?;
    protect_data(c, &card)?;
    let ease = initial_ease(c, &card)?;
    let day = day(c, now, west)?;
    let drawn = draw_days(days)?;
    let previous = card.interval;
    ops::set_due::apply(&mut card, drawn, day.today, day.next_day_at, ease);
    let stamps = write::Stamps::read(c, now)?;
    save_schedule(c, &stamps, &card, true)?;
    manual_history(c, now, &stamps, &card, previous, false)?;
    put_config(c, &stamps, "setDueReviewer", &json!(text))?;
    stamps.save(c)
}
fn draw_days(days: ops::set_due::Days) -> Result<u32> {
    if days.minimum == days.maximum {
        return Ok(days.minimum);
    }
    let span = u64::from(days.maximum) - u64::from(days.minimum) + 1;
    let threshold = span.wrapping_neg() % span;
    // Keep an OS randomness failure fallible; the shared mutation consumes the
    // drawn day and does not own the platform randomness source.
    for _ in 0..128 {
        let mut bytes = [0; 8];
        getrandom::fill(&mut bytes).map_err(|_| Error::new("storage_unavailable"))?;
        let value = u64::from_le_bytes(bytes);
        if value >= threshold {
            return Ok(days.minimum + (value % span) as u32);
        }
    }
    Err(Error::new("storage_unavailable"))
}
fn forget(c: &Connection, now: i64, id: i64, restore: bool, counts: bool) -> Result<()> {
    let mut card = card(c, id)?;
    protect_data(c, &card)?;
    let mut next = integer(c, "nextPos")?
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0);
    let previous = card.interval;
    ops::reset::apply(&mut card, &mut next, restore, counts);
    let stamps = write::Stamps::read(c, now)?;
    save_schedule(c, &stamps, &card, true)?;
    manual_history(c, now, &stamps, &card, previous, true)?;
    put_config(c, &stamps, "nextPos", &json!(next))?;
    put_config(c, &stamps, "restorePositionReviewer", &json!(restore))?;
    put_config(c, &stamps, "resetCountsReviewer", &json!(counts))?;
    stamps.save(c)
}
fn manual_history(
    c: &Connection,
    now: i64,
    stamps: &write::Stamps,
    card: &Card,
    previous: u32,
    reset: bool,
) -> Result<()> {
    let log_id = write::allocate(c, "revlog", now)?;
    c.execute("INSERT INTO revlog(id,cid,usn,ease,ivl,lastIvl,factor,time,type) VALUES(?1,?2,?3,0,?4,?5,?6,0,4)",
        params![log_id,card.id.0,stamps.usn,if reset {0} else {card.interval.min(i32::MAX as u32)},previous.min(i32::MAX as u32),if reset {0} else {ops::set_due::log_factor(card)}])?;
    Ok(())
}
fn delete(c: &Connection, now: i64, note: i64, revision: &str, count: u64) -> Result<()> {
    if revision.len() > 128 || revision.is_empty() || count == 0 {
        return Err(invalid());
    }
    let current = super::note_revision(c, note)?;
    let rows = meguri_storage::paging::BorrowedRows(c);
    let cards = rows.cards_of_note(NoteId(note)).map_err(storage)?;
    if current != revision || cards.len() as u64 != count {
        return Err(Error::new("note_conflict"));
    }
    let stamps = write::Stamps::read(c, now)?;
    for card in cards {
        crate::collection::mcp::browse::record_local_grave(c, card.id.0, 0, stamps.usn)?;
    }
    crate::collection::mcp::browse::record_local_grave(c, note, 1, stamps.usn)?;
    c.execute("DELETE FROM cards WHERE nid=?1", [note])?;
    c.execute("DELETE FROM notes WHERE id=?1", [note])?;
    // History is deliberately retained, including the rows of deleted cards.
    stamps.save(c)
}

/// Native reads are tolerant; a scheduling write must not erase malformed or
/// partially readable card data. Preserve opaque members through RawValue.
fn protect_data(c: &Connection, card: &Card) -> Result<()> {
    use std::collections::BTreeMap;
    let text: String = c.query_row("SELECT data FROM cards WHERE id=?1", [card.id.0], |r| {
        r.get(0)
    })?;
    if text.len() > 128 * 1024 {
        return Err(Error::new("result_too_large"));
    }
    if text.trim().is_empty() {
        return Ok(());
    }
    struct Members;
    impl<'de> serde::de::Visitor<'de> for Members {
        type Value = BTreeMap<String, Box<serde_json::value::RawValue>>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("card data object")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> std::result::Result<Self::Value, M::Error> {
            let mut values = BTreeMap::new();
            while let Some((key, value)) =
                map.next_entry::<String, Box<serde_json::value::RawValue>>()?
            {
                let raw = value.get();
                let valid = match key.as_str() {
                    "pos" | "lrt" | "s" | "d" | "dr" | "decay" if raw == "null" => true,
                    "pos" => serde_json::from_str::<u32>(raw).is_ok(),
                    "lrt" => serde_json::from_str::<i64>(raw).is_ok(),
                    "cd" => serde_json::from_str::<String>(raw).is_ok(),
                    "s" | "d" | "dr" | "decay" => {
                        let scale = match key.as_str() {
                            "s" => 10_000.0,
                            "dr" => 100.0,
                            _ => 1_000.0,
                        };
                        serde_json::from_str::<f32>(raw).is_ok_and(|v| (v * scale).is_finite())
                    }
                    _ => true,
                };
                if !valid || values.contains_key(&key) {
                    return Err(serde::de::Error::custom("unwritable card data"));
                }
                values.insert(key, value);
            }
            Ok(values)
        }
    }
    let mut deserializer = serde_json::Deserializer::from_str(&text);
    let values = serde::de::Deserializer::deserialize_map(&mut deserializer, Members)
        .map_err(|_| unsupported())?;
    deserializer.end().map_err(|_| unsupported())?;
    if card.data.memory_state.is_none()
        && ["s", "d"]
            .iter()
            .any(|key| values.get(*key).is_some_and(|v| v.get() != "null"))
    {
        return Err(unsupported());
    }
    let retained: BTreeMap<_, _> = card.data.unknown_keys().collect();
    for (key, value) in &values {
        if !matches!(
            key.as_str(),
            "pos" | "lrt" | "s" | "d" | "dr" | "decay" | "cd"
        ) && retained.get(key.as_str()).copied() != Some(value.get())
        {
            return Err(unsupported());
        }
    }
    Ok(())
}
