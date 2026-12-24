// SPDX-License-Identifier: MIT
//! W14 collection operations. The transport owns authority, the guarded writer
//! transaction, receipts and the before/after journal. No session state lives here.
use crate::{Error, Result};
use crate::collection::mcp::write;
use meguri_model::{card::Card, deck::Deck, ids::{CardId, DeckId}, clock::UtcOffset};
use meguri_sched::timing::{self, DayInputs, SchedDay};
use meguri_storage::{ReadRows, StorageError};
use rusqlite::{Connection, OptionalExtension, params};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

mod actions;
mod custom;
mod info;
mod settings;

pub(super) fn run(c: &Connection, now: i64, west: i32, name: &str, request: &Value) -> Result<Value> {
    if now <= 0 || !(-1439..=1439).contains(&west) { return Err(invalid()); }
    match name {
        "action" => { writer(c)?; actions::run(c, now, west, member(request, "action")?)?; Ok(Value::Null) }
        "deck-action" => { writer(c)?; custom::deck_action(c, now, west, member(request, "action")?)?; Ok(Value::Null) }
        "custom" => { writer(c)?; custom::run(c, now, west, request) }
        "card-info" => info::run(c, now, west, id(member(request, "card_id")?)?),
        "settings" => settings::run(c, now, west, member(request, "changes")?),
        _ => Err(invalid()),
    }
}

fn invalid() -> Error { Error::new("invalid_request") }
fn unsupported() -> Error { Error::new("unsupported_collection") }
fn missing() -> Error { Error::new("not_found") }
fn storage(error: StorageError) -> Error {
    match error {
        StorageError::Row(_) | StorageError::Mode { .. } => unsupported(),
        StorageError::Sqlite { code: 5 | 6, .. } => Error::new("collection_busy"),
        _ => Error::new("storage_unavailable"),
    }
}
fn member<'a>(v: &'a Value, key: &str) -> Result<&'a Value> { v.get(key).ok_or_else(invalid) }
fn decode<T: DeserializeOwned>(v: &Value) -> Result<T> {
    serde_json::from_value(v.clone()).map_err(|_| invalid())
}
fn id(v: &Value) -> Result<i64> {
    let text = v.as_str().ok_or_else(invalid)?;
    if text.is_empty() || text.len() > 19 || !text.bytes().all(|b| b.is_ascii_digit()) { return Err(invalid()); }
    text.parse::<i64>().ok().filter(|n| *n > 0).ok_or_else(invalid)
}
fn writer(c: &Connection) -> Result<()> {
    if c.is_autocommit() { Err(Error::new("storage_unavailable")) } else { Ok(()) }
}
fn card(c: &Connection, id: i64) -> Result<Card> {
    let rows = meguri_storage::paging::BorrowedRows(c);
    rows.card(CardId(id)).map_err(storage)?.ok_or_else(missing)
}
fn deck(c: &Connection, id: i64) -> Result<Deck> {
    let rows = meguri_storage::paging::BorrowedRows(c);
    rows.deck(DeckId(id)).map_err(storage)?.ok_or_else(missing)
}
fn config(c: &Connection, key: &str) -> Result<Option<Value>> { write::config_bounded(c, key, 524_288) }
fn integer(c: &Connection, key: &str) -> Result<Option<i128>> {
    Ok(config(c, key)?.and_then(|v| v.as_i64().map(i128::from).or_else(|| v.as_u64().map(i128::from))))
}
fn boolean(c: &Connection, key: &str, default: bool) -> Result<bool> {
    Ok(config(c, key)?.and_then(|v| v.as_bool()).unwrap_or(default))
}
fn day(c: &Connection, now: i64, west: i32) -> Result<SchedDay> {
    let crt = c.query_row("SELECT crt FROM col WHERE id=1", [], |r| r.get(0))?;
    let offset = UtcOffset::from_seconds(-west * 60).ok_or_else(invalid)?;
    Ok(timing::sched_day(&DayInputs {
        crt, creation_offset: timing::creation_offset(integer(c, "creationOffset")?), offset,
        rollover_hour: timing::rollover_hour(integer(c, "rollover")?).unwrap_or(4), now: now.div_euclid(1000),
    }))
}
fn put_config(c: &Connection, stamps: &write::Stamps, key: &str, value: &Value) -> Result<bool> {
    let bytes = serde_json::to_vec(value).map_err(|_| unsupported())?;
    let old: Option<(String, Vec<u8>)> = c.query_row(
        "SELECT typeof(val),CAST(val AS BLOB) FROM config WHERE key=?1", [key], |r| Ok((r.get(0)?, r.get(1)?)),
    ).optional()?;
    if old.as_ref().is_some_and(|(kind, old)| kind == "blob" && old == &bytes) { return Ok(false); }
    c.execute("INSERT INTO config(key,usn,mtime_secs,val) VALUES(?1,?2,?3,?4) ON CONFLICT(key) DO UPDATE SET usn=excluded.usn,mtime_secs=max(config.mtime_secs,excluded.mtime_secs),val=excluded.val",
        params![key, stamps.usn, stamps.seconds, bytes])?;
    Ok(true)
}
/// D8.2: preserve restored cards' stamps; publish a marker only for a real
/// restoration. Browser offsets and missing rollover keys are never persisted.
fn maintain_day(c: &Connection, now: i64, today: u32) -> Result<()> {
    if !timing::needs_unbury(timing::last_unburied(integer(c, "lastUnburied")?), today) { return Ok(()); }
    let changed = c.execute("UPDATE cards SET queue=CASE type WHEN 0 THEN 0 WHEN 2 THEN 2 WHEN 1 THEN CASE WHEN due>1000000000 THEN 1 ELSE 3 END WHEN 3 THEN CASE WHEN due>1000000000 THEN 1 ELSE 3 END END WHERE queue IN (-2,-3) AND type IN (0,1,2,3)", [])?;
    if changed != 0 {
        let stamps = write::Stamps::read(c, now)?;
        put_config(c, &stamps, "lastUnburied", &json!(today))?;
        stamps.save(c)?;
    }
    Ok(())
}
fn save_deck(c: &Connection, stamps: &write::Stamps, deck: &Deck) -> Result<()> {
    c.execute("INSERT INTO decks(id,name,mtime_secs,usn,common,kind) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET name=excluded.name,mtime_secs=max(decks.mtime_secs,excluded.mtime_secs),usn=excluded.usn,common=excluded.common,kind=excluded.kind",
        params![deck.id.0, deck.name, stamps.seconds, stamps.usn, deck.common.to_bytes().as_ref(), deck.kind.to_bytes().as_ref()])?;
    Ok(())
}
fn save_schedule(c: &Connection, stamps: &write::Stamps, card: &Card, data: bool) -> Result<()> {
    // Narrow SET lists keep opaque data byte-for-byte for assignment/queue ops.
    if data {
        c.execute("UPDATE cards SET did=?1,type=?2,queue=?3,due=?4,ivl=?5,factor=?6,reps=?7,lapses=?8,left=?9,odue=?10,odid=?11,data=?12,mod=max(mod,?13),usn=?14 WHERE id=?15",
            params![card.deck_id.0,card.card_type.stored(),card.queue.stored(),card.due,card.interval,card.ease_factor,card.reps,card.lapses,card.remaining_steps,card.original_due,card.original_deck_id.0,card.data.to_text(),stamps.seconds,stamps.usn,card.id.0])?;
    } else {
        c.execute("UPDATE cards SET did=?1,queue=?2,due=?3,odue=?4,odid=?5,mod=max(mod,?6),usn=?7 WHERE id=?8",
            params![card.deck_id.0,card.queue.stored(),card.due,card.original_due,card.original_deck_id.0,stamps.seconds,stamps.usn,card.id.0])?;
    }
    Ok(())
}
fn descendant(name: &str, parent: &str) -> bool {
    let parts: Vec<_> = name.split('\u{1f}').collect();
    let wanted: Vec<_> = parent.split('\u{1f}').collect();
    parts.len() > wanted.len() && parts.iter().zip(wanted).all(|(a,b)| unicase::UniCase::new(*a) == unicase::UniCase::new(b))
}

/// Render and Delete must use the same revision. It binds the exact raw note,
/// notetype/templates and sibling identities, including same-count replacement.
pub(super) fn note_revision(c: &Connection, note_id: i64) -> Result<String> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"meguri-web-study-note-v1");
    let mid: i64 = c.query_row("SELECT mid FROM notes WHERE id=?1", [note_id], |r| r.get(0)).optional()?.ok_or_else(missing)?;
    for (sql, key) in [
        ("SELECT id,guid,mid,mod,usn,tags,flds,sfld,csum,flags,data FROM notes WHERE id=?1", note_id),
        ("SELECT id,name,mtime_secs,usn,config FROM notetypes WHERE id=?1", mid),
        ("SELECT * FROM fields WHERE ntid=?1 ORDER BY ord", mid),
        ("SELECT * FROM templates WHERE ntid=?1 ORDER BY ord", mid),
        ("SELECT id FROM cards WHERE nid=?1 ORDER BY id", note_id),
    ] {
        hash.update(sql.as_bytes());
        let mut stmt = c.prepare(sql)?;
        let columns = stmt.column_count();
        let mut rows = stmt.query([key])?;
        while let Some(row) = rows.next()? {
            hash.update([0xff]);
            for index in 0..columns { crate::collection::mcp::tokens::hash_value(&mut hash, row.get_ref(index)?); }
        }
    }
    Ok(URL_SAFE_NO_PAD.encode(hash.finalize()))
}

#[cfg(test)]
mod tests;
