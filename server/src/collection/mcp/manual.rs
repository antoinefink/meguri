// SPDX-License-Identifier: MIT
//! Bounded manual scheduling mutations (servers/meguri-collection-mcp M12–M13).
//! The caller owns the transaction, live authority and whole-plan revision.
//! Raw JSON must pass the framework's duplicate-member check before Value.
use super::{Backend, Context, WriteRuntime, input, invalid, sql_error, too_large, unsupported, write};
use super::management::summary;
use crate::{Error, Result};
use meguri_model::{card_data::CardData, proto::deck::DeckKind};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const MAX_CARDS: usize = 100;
const MAX_REPOSITION_CARDS: usize = 1000;
const MAX_DATA_BYTES: usize = 256 * 1024;
const CARD_COLUMNS: &str = "id,nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reposition {
    card_ids: Vec<String>,
    start: u32,
    #[serde(default = "one")]
    step: u32,
    #[serde(default)]
    readback: summary::Readback,
}
fn one() -> u32 { 1 }

#[derive(Default, Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Source { #[default] None, Reviewer, Browser }
impl Source {
    fn key(self) -> Option<&'static str> {
        match self { Self::None => None, Self::Reviewer => Some("setDueReviewer"), Self::Browser => Some("setDueBrowser") }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetDue {
    card_ids: Vec<String>,
    #[serde(default)] spread: bool,
    #[serde(skip)] spread_offset: usize,
    days: String,
    #[serde(default)]
    context: Source,
}

pub(super) fn descriptors() -> Vec<(&'static str, &'static str, Value)> {
    let ids = json!({"type":"array","maxItems":MAX_CARDS,"uniqueItems":true,
        "items":{"type":"string","pattern":"^[0-9]{1,19}$","maxLength":19}});
    let mut reposition_ids=ids.clone();
    reposition_ids["maxItems"]=json!(MAX_REPOSITION_CARDS);
    vec![
        ("reposition_cards", "Preview new-card positions in explicit card order (maximum 1000). Only normal-deck new cards; start and step are unsigned 32-bit integers. No randomization, shifting of other cards, sibling expansion or remembered options. Unselected cards keep their positions. Full readback is unchanged up to 100 cards; optional readback:summary (automatic above 100) reports exact counts, bounded ID samples, start, step and last position with ordered replay evidence. The frozen plan automatically carries summary through apply_changes, receipts and retries. Limits: 128 KiB card data per row, 256 KiB aggregate card data, 2 MiB dependencies, 512 KiB result. Apply through apply_changes.",
            json!({"type":"object","additionalProperties":false,"required":["card_ids","start"],
                "properties":{"card_ids":reposition_ids,"start":{"type":"integer","minimum":0,"maximum":u32::MAX},
                    "step":{"type":"integer","minimum":1,"maximum":u32::MAX,"default":1},"readback":summary::schema()}})),
        ("set_due_date", "Preview Set Due Date with FSRS rules, manual history rows and removal from filtered decks (maximum 100). days accepts N, N-M and an optional !, with unsigned 32-bit bounds; ranges are drawn independently in ascending card ID order. Scheduler day uses valid synced localOffset (minutes west), fixed for local rollover, or UTC when absent/invalid; creationOffset only supplies the creation date. Results disclose basis, offset and UTC boundary; no DST/travel prediction or timing-key writes. Optional context remembers the exact text. Missing targets reject the batch. Limits: 128 KiB card data per row, 256 KiB aggregate card data, 2 MiB dependencies, 512 KiB result. Apply through apply_changes.",
            json!({"type":"object","additionalProperties":false,"required":["card_ids","days"],
                "properties":{"card_ids":ids,"days":{"type":"string","minLength":1,"maxLength":128,
                    "pattern":"^[0-9]+(-[0-9]+)?!?$"},
                    "context":{"type":"string","enum":["none","reviewer","browser"],"default":"none"}}})),
    ]
}

fn typed<T: DeserializeOwned>(args: &Value) -> Result<T> {
    if !args.is_object() || super::size(args)? > super::MAX_REQUEST_BYTES { return Err(invalid()); }
    serde_json::from_value(args.clone()).map_err(|_| invalid())
}
fn ids(values: &[String]) -> Result<Vec<i64>> {
    bounded_ids(values,MAX_CARDS)
}
fn bounded_ids(values: &[String], max: usize) -> Result<Vec<i64>> {
    if values.len() > max { return Err(invalid()); }
    let mut seen = BTreeSet::new();
    values.iter().map(|value| {
        let id = input::id(value)?;
        // Compare numeric identities too, so 01 and 1 cannot target twice.
        if !seen.insert(id) { return Err(invalid()); }
        Ok(id)
    }).collect()
}

pub(super) fn execute(backend: &Backend, c: &Connection, ctx: &Context, name: &str,
    args: &Value, runtime: &impl WriteRuntime) -> Result<Value> {
    // Effects must never escape a caller's preview/apply transaction.
    if c.is_autocommit() { return Err(unsupported()); }
    let value = match name {
        "reposition_cards" => reposition(backend, c, ctx, typed(args)?, runtime)?,
        "set_due_date" => set_due(backend, c, ctx, typed(args)?, runtime)?,
        _ => return Err(Error::new("unknown_tool")),
    };
    Backend::result_json(&value)?;
    Ok(value)
}

struct Card {
    id: i64, note: i64, deck: i64, home: i64, kind: i64, queue: i64,
    due: i32, original_due: i32, interval: u32, factor: u16,
    data: CardData,
}

fn load(c: &Connection, ids: &[i64]) -> Result<Vec<Card>> {
    let mut total = 0usize;
    let mut cards = Vec::with_capacity(ids.len());
    let types = CARD_COLUMNS.split(',').take(17).map(|name|format!("typeof({name})='integer'"))
        .chain(std::iter::once("typeof(data)='text'".to_owned())).collect::<Vec<_>>().join(" AND ");
    for &id in ids {
        let meta: Option<(bool,i64)> = c.query_row(&format!("SELECT {types},coalesce(octet_length(data),0) FROM cards WHERE id=?1"), [id], |r| Ok((r.get(0)?,r.get(1)?)))
            .optional().map_err(sql_error)?;
        let (valid,bytes) = meta.ok_or_else(|| Error::new("not_found"))?;
        if !valid { return Err(unsupported()); }
        let bytes = usize::try_from(bytes).map_err(|_| unsupported())?;
        total = total.checked_add(bytes).ok_or_else(too_large)?;
        if bytes>super::MAX_RECORD_BYTES {return Err(Error::too_large(bytes as u64,super::MAX_RECORD_BYTES as u64,"bytes"));}
        if total>MAX_DATA_BYTES {return Err(Error::too_large(total as u64,MAX_DATA_BYTES as u64,"bytes"));}
        let (card,text) = c.query_row(&format!("SELECT {CARD_COLUMNS} FROM cards WHERE id=?1"), [id], |r| {
            // These fields are retained by manual actions, but must still fit
            // the native row types before any part of the batch is changed.
            let _template_ordinal: u16 = r.get("ord")?;
            let _update_sequence: i32 = r.get("usn")?;
            let _repetitions: u32 = r.get("reps")?;
            let _lapses: u32 = r.get("lapses")?;
            let _remaining_steps: u32 = r.get("left")?;
            let _flags: u8 = r.get("flags")?;
            let text: String = r.get(17)?;
            Ok((Card { id: r.get(0)?, note: r.get(1)?, deck: r.get(2)?,
                kind: r.get(6)?, queue: r.get(7)?, due: r.get(8)?, interval: r.get(9)?,
                factor: r.get(10)?, original_due: r.get(14)?, home: r.get(15)?,
                data: CardData::parse(&text), },text))
        }).map_err(sql_error)?;
        if card.note <= 0 || card.deck <= 0 || card.home < 0 || !(0..=3).contains(&card.kind)
            || !(-3..=4).contains(&card.queue) { return Err(unsupported()); }
        // CardData is tolerant on read; mutations must refuse lossy inputs.
        protect_unknown(&text, &card.data)?;
        cards.push(card);
    }
    Ok(cards)
}

fn protect_unknown(text: &str, data: &CardData) -> Result<()> {
    if text.trim().is_empty() { return Ok(()); }
    // RawValue preserves arbitrary unknown values, including 1e400. Inspect
    // known members before a map conversion could erase duplicate evidence.
    struct Members;
    impl<'de> serde::de::Visitor<'de> for Members {
        type Value = BTreeMap<String,Box<serde_json::value::RawValue>>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("card data object") }
        fn visit_map<M: serde::de::MapAccess<'de>>(self, mut map: M) -> std::result::Result<Self::Value,M::Error> {
            let mut object = BTreeMap::new();
            while let Some((key,value)) = map.next_entry::<String,Box<serde_json::value::RawValue>>()? {
                let raw = value.get();
                let known = match key.as_str() {
                    // C3 treats null numeric components as absent. Preserve
                    // that compatible reading; cd must always be a string.
                    "pos" | "lrt" | "s" | "d" | "dr" | "decay" if raw=="null" => Some(true),
                    "pos" => Some(serde_json::from_str::<u32>(raw).is_ok()),
                    "lrt" => Some(serde_json::from_str::<i64>(raw).is_ok()),
                    // C4 scales in f32 before rounding. A finite input can
                    // still overflow there and be silently encoded as null.
                    "s" | "d" | "dr" | "decay" => {
                        let scale = match key.as_str() { "s" => 10_000.0, "dr" => 100.0, _ => 1_000.0 };
                        Some(serde_json::from_str::<f32>(raw).is_ok_and(|value| (value * scale).is_finite()))
                    }
                    "cd" => Some(serde_json::from_str::<String>(raw).is_ok()),
                    _ => None,
                };
                if known.is_some_and(|valid| !valid || object.contains_key(&key)) {
                    return Err(serde::de::Error::custom("invalid card data"));
                }
                object.insert(key,value);
            }
            Ok(object)
        }
    }
    let mut de = serde_json::Deserializer::from_str(text);
    let object = serde::de::Deserializer::deserialize_map(&mut de,Members).map_err(|_|unsupported())?;
    de.end().map_err(|_|unsupported())?;
    // C3 discards both memory components when either is absent. A mutation
    // must not silently erase the surviving numeric component on rewrite.
    if data.memory_state.is_none() && ["s", "d"].iter()
        .any(|key| object.get(*key).is_some_and(|value| value.get() != "null")) {
        return Err(unsupported());
    }
    {
        let kept: BTreeMap<_, _> = data.unknown_keys().collect();
        for (key, value) in object {
            if !matches!(key.as_str(), "pos" | "s" | "d" | "dr" | "decay" | "lrt" | "cd")
                && kept.get(key.as_str()).copied() != Some(value.get()) { return Err(unsupported()); }
        }
    }
    Ok(())
}

fn readback(backend: &Backend, c: &Connection, ctx: &Context, id: i64) -> Result<Value> {
    c.query_row(&format!("SELECT {CARD_COLUMNS} FROM cards WHERE id=?1"), [id], |r| {
        let mut hash = Sha256::new();
        hash.update(b"mcp-manual-card-v1");
        for i in 0..18 { super::tokens::hash_value(&mut hash, r.get_ref(i)?); }
        let state: [u8; 32] = hash.finalize().into();
        let home: i64 = r.get(15)?;
        let deck: i64 = r.get(2)?;
        Ok((state, json!({"card_id":id.to_string(),"note_id":r.get::<_,i64>(1)?.to_string(),
            "deck_id":deck.to_string(),"home_deck_id":(if home!=0 {home} else {deck}).to_string(),
            "type":r.get::<_,i64>(6)?,"queue":r.get::<_,i64>(7)?,"due":r.get::<_,i32>(8)?,
            "interval":r.get::<_,u32>(9)?,"factor":r.get::<_,u16>(10)?,
            "template_ordinal":r.get::<_,u16>(3)?,"repetitions":r.get::<_,u32>(11)?,
            "lapses":r.get::<_,u32>(12)?,"left":r.get::<_,u32>(13)?,"flags":r.get::<_,u8>(16)?,
            "original_due":r.get::<_,i32>(14)?,"original_deck_id":home.to_string(),
            "mod":r.get::<_,i64>(4)?,"usn":r.get::<_,i32>(5)?})))
    }).map_err(sql_error).and_then(|(state, mut value)| {
        value["revision"] = json!(backend.revision(ctx, &state)?);
        Ok(value)
    })
}

fn base_result(backend: &Backend, c: &Connection, ctx: &Context, cards: &[Card], changed: usize,
    unchanged: usize, logs: &[i64], config: usize, changes: Vec<Value>) -> Result<Value> {
    let rows = cards.iter().map(|card| readback(backend, c, ctx, card.id)).collect::<Result<Vec<_>>>()?;
    let notes: BTreeSet<_> = cards.iter().map(|card| card.note.to_string()).collect();
    Ok(json!({"changed":changed+config,"unchanged":unchanged,
        "affected":{"card_ids":cards.iter().map(|card|card.id.to_string()).collect::<Vec<_>>(),
            "note_ids":notes,"review_log_ids":logs.iter().map(ToString::to_string).collect::<Vec<_>>()},
        "card_ids":cards.iter().map(|card|card.id.to_string()).collect::<Vec<_>>(),
        "note_ids":notes,"review_log_ids":logs.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "counts":{"target_cards":cards.len(),"changed_cards":changed,"unchanged_cards":unchanged,
            "review_log_rows":logs.len(),"config_rows":config,"displaced_cards":0,
            "deleted_cards":0,"deleted_notes":0,"deleted_review_logs":0},
        "losses":[],"changes":changes,"displaced_positions":[],"readback":{"cards":rows}}))
}

fn reposition(backend: &Backend, c: &Connection, ctx: &Context, args: Reposition,
    runtime: &impl WriteRuntime) -> Result<Value> {
    let targets = bounded_ids(&args.card_ids,MAX_REPOSITION_CARDS)?;
    let compact=args.readback==summary::Readback::Summary || targets.len()>MAX_CARDS;
    if args.step == 0 { return Err(invalid()); }
    let cards = load(c, &targets)?;
    let mut positions = Vec::with_capacity(cards.len());
    let mut decks = BTreeSet::new();
    let mut budget = 0;
    for (i, card) in cards.iter().enumerate() {
        if card.kind != 0 || card.home != 0 { return Err(invalid()); }
        if decks.insert(card.deck) { normal_preset(c, card.deck, &mut budget)?; }
        let position = u32::try_from(i).ok().and_then(|i| args.step.checked_mul(i))
            .and_then(|offset| args.start.checked_add(offset)).ok_or_else(invalid)?;
        positions.push(position);
    }
    let changed = cards.iter().zip(&positions).filter(|(card, position)| card.due as u32 != **position).count();
    let mut changes = Vec::new();
    if changed != 0 {
        let now = runtime.now_millis()?;
        let stamps = write::Stamps::read(c, now)?;
        for (card, position) in cards.iter().zip(&positions) {
            if card.due as u32 == *position { continue; }
            c.execute("UPDATE cards SET due=?1,mod=?2,usn=?3 WHERE id=?4",
                params![*position as i32, now.div_euclid(1000), stamps.usn, card.id]).map_err(sql_error)?;
            if !compact { changes.push(json!({"card_id":card.id.to_string(),"old_position":card.due as u32,"position":position})); }
        }
        stamps.save(c)?;
    }
    if !compact { return base_result(backend, c, ctx, &cards, changed, cards.len()-changed, &[], 0, changes); }
    let mut evidence=summary::Evidence::default();
    let mut notes=BTreeSet::new();
    let mut note_sample=Vec::new();
    for card in &cards {
        // Include unchanged targets too: a non-sampled no-op card can change
        // without appearing in the mutation images or collection revision.
        evidence.push("card",&(card.due as u32,readback(backend,c,ctx,card.id)?))?;
        if notes.insert(card.note) && note_sample.len()<summary::SAMPLE_IDS { note_sample.push(card.note.to_string()); }
    }
    Ok(json!({"changed":changed,"unchanged":cards.len()-changed,
        "affected":{"card_ids_sample":cards.iter().take(summary::SAMPLE_IDS).map(|card|card.id.to_string()).collect::<Vec<_>>(),"note_ids_sample":note_sample},
        "counts":{"target_cards":cards.len(),"target_notes":notes.len(),"changed_cards":changed,"unchanged_cards":cards.len()-changed,
            "review_log_rows":0,"config_rows":0,"displaced_cards":0,"deleted_cards":0,"deleted_notes":0,"deleted_review_logs":0},
        "losses":[],"readback":{"mode":"summary","digest":evidence.digest()?,"start":args.start,"step":args.step,"last_position":positions.last()}}))
}

#[derive(Debug, PartialEq, Eq)]
struct Days { low: u32, high: u32 }
fn parse_days(text: &str) -> Result<Days> {
    if text.is_empty() || text.len() > 128 { return Err(invalid()); }
    let plain = text.strip_suffix('!').unwrap_or(text);
    let mut parts = plain.split('-');
    let number = |part: &str| -> Result<u32> {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) { return Err(invalid()); }
        part.parse().map_err(|_| invalid())
    };
    let a = number(parts.next().ok_or_else(invalid)?)?;
    let b = parts.next().map(number).transpose()?.unwrap_or(a);
    if parts.next().is_some() { return Err(invalid()); }
    Ok(Days { low: a.min(b), high: a.max(b) })
}

fn draw(days: &Days, runtime: &impl WriteRuntime) -> Result<u32> {
    if days.low == days.high { return Ok(days.low); }
    let span = u64::from(days.high) - u64::from(days.low) + 1;
    // Reject the short tail instead of biasing a modulo draw. Limit work even
    // when an injected/broken randomness source repeatedly gives that tail.
    let tail = (u64::MAX % span + 1) % span;
    for _ in 0..16 {
        let value = runtime.guid_random_u64()?;
        if tail == 0 || value <= u64::MAX - tail {
            return Ok(days.low + (value % span) as u32);
        }
    }
    Err(super::busy())
}

#[derive(Debug)]
struct Day { today: u32, next: i64, clock: Value }
impl Day {
    fn value(&self)->Value {let mut v=self.clock.clone();v["next_day_at"]=json!(self.next);v["unit"]=json!("days");v}
}
// Share the stats/search clock while retaining manual operations' config USN
// validation and byte bounds. Timing reads never write maintenance state.
fn day(c: &Connection, now: i64) -> Result<Day> {
    let timing=super::history::Timing::read_with(c,now,|c,key|write::config_bounded(c,key,1024))?;
    Ok(Day {today:timing.today,next:timing.next,clock:timing.value()})
}

fn normal_preset(c: &Connection, home: i64, budget: &mut usize) -> Result<i64> {
    let bytes: Option<i64> = c.query_row("SELECT octet_length(name)+octet_length(common)+octet_length(kind) FROM decks WHERE id=?1", [home], |r| r.get(0))
        .optional().map_err(sql_error)?;
    let bytes = usize::try_from(bytes.ok_or_else(|| Error::new("not_found"))?).map_err(|_| unsupported())?;
    *budget = budget.checked_add(bytes).ok_or_else(too_large)?;
    if bytes > super::MAX_OBJECT_BYTES || *budget > super::MAX_PAGE_WORK_BYTES { return Err(too_large()); }
    let deck = super::read::deck(c, home)?.ok_or_else(|| Error::new("not_found"))?;
    let DeckKind::Normal(normal) = &deck.kind.kind else { return Err(invalid()); };
    Ok(normal.config_id)
}

fn starting_ease(c: &Connection, home: i64, budget: &mut usize) -> Result<u16> {
    let preset_id = normal_preset(c, home, budget)?;
    for id in if preset_id == 1 { vec![1] } else { vec![preset_id, 1] } {
        let bytes: Option<i64> = c.query_row("SELECT octet_length(name)+octet_length(config) FROM deck_config WHERE id=?1", [id], |r| r.get(0))
            .optional().map_err(sql_error)?;
        let Some(bytes) = bytes else { continue; };
        let bytes = usize::try_from(bytes).map_err(|_| unsupported())?;
        *budget = budget.checked_add(bytes).ok_or_else(too_large)?;
        if bytes > super::MAX_OBJECT_BYTES || *budget > super::MAX_PAGE_WORK_BYTES { return Err(too_large()); }
        let mut query = c.prepare("SELECT id,name,mtime_secs,usn,config FROM deck_config WHERE id=?1").map_err(sql_error)?;
        let mut rows = query.query([id]).map_err(sql_error)?;
        let preset = super::super::objects::preset(rows.next().map_err(sql_error)?.ok_or_else(unsupported)?)
            .map_err(|_| unsupported())?;
        return Ok((preset.config.for_use().initial_ease * 1000.0).round() as u16);
    }
    Ok(2500)
}

fn interval(card: &Card, day: &Day, distance: u32) -> u32 {
    if card.queue == 0 || card.interval == 0 { return 0; }
    if let Some(last) = card.data.last_review_secs {
        let elapsed = ((i128::from(day.next)-i128::from(last)).max(0)/86400) as u32;
        return elapsed.wrapping_add(distance);
    }
    let stored = i128::from(if card.home != 0 {card.original_due} else {card.due});
    let old_day = if stored > 1_000_000_000 { i128::from(day.today)+(stored-i128::from(day.next))/86400 } else {stored};
    (i128::from(card.interval)+i128::from(day.today)+i128::from(distance)-old_day).clamp(0, i128::from(u32::MAX)) as u32
}

fn set_due(backend: &Backend, c: &Connection, ctx: &Context, args: SetDue,
    runtime: &impl WriteRuntime) -> Result<Value> {
    let days = parse_days(&args.days)?;
    let targets = ids(&args.card_ids)?;
    let mut cards = load(c, &targets)?;
    let now = runtime.now_millis()?;
    let timing = day(c, now.div_euclid(1000))?;
    // Validate every home deck/preset before the first effect, including cards
    // whose existing ease means the starting value will not be used.
    let mut budget = 0;
    let mut ease = BTreeMap::new();
    for card in &cards {
        let home = if card.home != 0 {card.home} else {card.deck};
        if let std::collections::btree_map::Entry::Vacant(entry) = ease.entry(home) {
            entry.insert(starting_ease(c, home, &mut budget)?);
        }
    }
    let key = args.context.key();
    let config_changed = match key {
        Some(key) => write::config_bounded(c, key, 1024)? != Some(json!(args.days)), None => false,
    };
    let mut changes = BTreeMap::new();
    let mut logs = Vec::new();
    if !cards.is_empty() || config_changed {
        let stamps = write::Stamps::read(c, now)?;
        let mut order: Vec<_> = (0..cards.len()).collect();
        order.sort_by_key(|&i| cards[i].id);
        for (index,i) in order.into_iter().enumerate() {
            let card = &mut cards[i];
            let distance = if args.spread {days.low + ((index+args.spread_offset) as u64 % (u64::from(days.high)-u64::from(days.low)+1)) as u32} else {draw(&days, runtime)?};
            let new_interval = interval(card, &timing, distance);
            let due = timing.today.wrapping_add(distance) as i32;
            let home = if card.home != 0 {card.home} else {card.deck};
            let factor = if card.factor == 0 { ease[&home] } else {card.factor};
            let log_factor = card.data.memory_state.map(|memory|
                (((memory.difficulty-1.0)/9.0+0.1)*1000.0) as u16).unwrap_or(factor);
            if card.kind == 0 { card.data.new_position = Some((if card.home != 0 {card.original_due} else {card.due}) as u32); }
            let original_due = if card.home != 0 {0} else {card.original_due};
            c.execute("UPDATE cards SET did=?1,type=2,queue=2,due=?2,ivl=?3,factor=?4,odid=0,odue=?5,data=?6,mod=?7,usn=?8 WHERE id=?9",
                params![home,due,new_interval,factor,original_due,card.data.to_text(),now.div_euclid(1000),stamps.usn,card.id]).map_err(sql_error)?;
            let log_id = write::allocate(c, "revlog", now)?;
            c.execute("INSERT INTO revlog(id,cid,usn,ease,ivl,lastIvl,factor,time,type) VALUES(?1,?2,?3,0,?4,?5,?6,0,4)",
                params![log_id,card.id,stamps.usn,new_interval.min(i32::MAX as u32),card.interval.min(i32::MAX as u32),log_factor]).map_err(sql_error)?;
            logs.push(log_id);
            changes.insert(card.id, json!({"card_id":card.id.to_string(),"old_due":card.due,"due":due,
                "old_interval":card.interval,"interval":new_interval,"days_from_today":distance,
                "old_type":card.kind,"old_queue":card.queue,"old_factor":card.factor,
                "old_deck_id":card.deck.to_string(),"old_original_due":card.original_due,
                "returned_home":card.home!=0,"review_log_id":log_id.to_string(),"review_log_factor":log_factor}));
        }
        if config_changed {
            c.execute("INSERT INTO config(key,usn,mtime_secs,val) VALUES(?1,?2,?3,?4) ON CONFLICT(key) DO UPDATE SET usn=excluded.usn,mtime_secs=excluded.mtime_secs,val=excluded.val",
                params![key.ok_or_else(unsupported)?,stamps.usn,now.div_euclid(1000),serde_json::to_vec(&args.days).map_err(|_| invalid())?]).map_err(sql_error)?;
        }
        stamps.save(c)?;
    }
    let ordered_changes = cards.iter().filter_map(|card| changes.remove(&card.id)).collect();
    let mut value = base_result(backend, c, ctx, &cards, cards.len(), 0, &logs, usize::from(config_changed), ordered_changes)?;
    value["counts"]["returned_from_filtered_deck"] = json!(cards.iter().filter(|card|card.home!=0).count());
    value["counts"]["converted_to_review"] = json!(cards.iter().filter(|card|card.kind!=2).count());
    value["counts"]["reactivated_cards"] = json!(cards.iter().filter(|card|card.queue<0).count());
    value["losses"] = json!(cards.iter().map(|card|json!({"card_id":card.id.to_string(),
        "replaced_scheduling":true,"previous_type":card.kind,"previous_queue":card.queue,
        "previous_due":card.due,"previous_interval":card.interval,"review_history_deleted":false,
        "memory_state_removed":false})).collect::<Vec<_>>());
    value["day"] = timing.value();
    if let Some(key) = key { value["readback"]["remembered_text"] = json!({"key":key,"value":args.days}); }
    Ok(value)
}

// Trusted search expansion keeps public item caps while carrying the global
// deterministic spread position across chunks. The offset is never wire input.
pub(super) fn selected_due(backend:&Backend,c:&Connection,ctx:&Context,args:&Value,runtime:&impl WriteRuntime,offset:usize)->Result<Value> {
    if c.is_autocommit() {return Err(unsupported());}
    let mut args:SetDue=typed(args)?;args.spread_offset=offset;
    let result=set_due(backend,c,ctx,args,runtime)?;Backend::result_json(&result)?;Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use meguri_model::proto::{ProtoBlob, deck::{DeckCommon, DeckKindMessage, NormalDeck, FilteredDeck}, deck_config::DeckConfigMessage};
    use std::cell::Cell;

    const ORIGIN: i64 = 20_000 * 86400;
    const NOW: i64 = (ORIGIN + 20 * 86400 + 12 * 3600) * 1000;
    const BOUNDARY: i64 = ORIGIN + 21 * 86400 + 4 * 3600;
    struct Runtime { random: Cell<u64> }
    impl Runtime { fn new() -> Self { Self { random: Cell::new(0) } } }
    impl WriteRuntime for Runtime {
        fn now_millis(&self) -> Result<i64> { Ok(NOW) }
        fn guid_random_u64(&self) -> Result<u64> {
            let value = self.random.get(); self.random.set(value.wrapping_add(1)); Ok(value)
        }
        fn random_position(&self, _: u32) -> Result<u32> { panic!("reposition does not use insertion RNG") }
    }
    fn context() -> Context { Context { account: "generated-manual-account".into(), publication: "generated-publication".into() } }
    fn fixture() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        super::super::super::unicase::register(&c).unwrap();
        c.execute_batch(include_str!("../schema.sql")).unwrap();
        c.execute("INSERT INTO col VALUES(1,?1,123,42,18,0,7,0,'','','','','')", [ORIGIN]).unwrap();
        let common = ProtoBlob::new(DeckCommon::default()).to_bytes().into_owned();
        let mut normal = NormalDeck::default(); normal.config_id = 1;
        let kind = ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned();
        c.execute("INSERT INTO decks VALUES(1,'Generated home',0,0,?1,?2)", params![common,kind]).unwrap();
        let filtered = ProtoBlob::new(DeckKindMessage::new(DeckKind::Filtered(FilteredDeck::default()))).to_bytes().into_owned();
        c.execute("INSERT INTO decks VALUES(2,'Generated filtered',0,0,?1,?2)", params![common,filtered]).unwrap();
        let preset = ProtoBlob::new(DeckConfigMessage::builtin_defaults()).to_bytes().into_owned();
        c.execute("INSERT INTO deck_config VALUES(1,'Generated preset',0,0,?1)", [preset]).unwrap();
        for (key, value) in [("creationOffset",b"0".as_slice()),("rollover",b"4".as_slice())] {
            c.execute("INSERT INTO config VALUES(?1,0,0,?2)", params![key,value]).unwrap();
        }
        c
    }
    fn card(c: &Connection, id: i64, kind: i64, queue: i64, due: i64, ivl: u32, data: &str) {
        c.execute("INSERT INTO notes VALUES(?1,'generated-guid',10,111,0,' generated ','synthetic',0,0,0,'opaque note')", [id+1000]).unwrap();
        c.execute("INSERT INTO cards VALUES(?1,?2,1,0,111,3,?3,?4,?5,?6,0,9,2,123,0,0,17,?7)",
            params![id,id+1000,kind,queue,due,ivl,data]).unwrap();
    }
    fn run(c: &mut Connection, name: &str, args: Value, runtime: &impl WriteRuntime) -> Result<Value> {
        let tx = c.transaction().unwrap();
        let value = execute(&Backend::new([9;32]), &tx, &context(), name, &args, runtime)?;
        tx.commit().unwrap();
        Ok(value)
    }
    // Complete logical values of these disposable fixture tables, including
    // SQLite storage classes and opaque bytes. Used for exact no-op/rollback.
    fn snapshot(c: &Connection) -> Vec<String> {
        let mut result = Vec::new();
        for (table, key) in [("col","id"),("notes","id"),("cards","id"),("revlog","id"),("config","key"),("decks","id"),("deck_config","id")] {
            let mut query = c.prepare(&format!("SELECT * FROM {table} ORDER BY {key}")).unwrap();
            let columns = query.column_count();
            let mut rows = query.query([]).unwrap();
            while let Some(row) = rows.next().unwrap() {
                result.push(format!("{table}:{:?}",(0..columns).map(|i|format!("{:?}",row.get_ref(i).unwrap())).collect::<Vec<_>>()));
            }
        }
        result
    }

    #[test]
    fn strict_inputs_and_missing_targets_leave_every_fixture_value_unchanged() {
        let mut c = fixture(); card(&c,1,0,0,5,0,"{}");
        let before = snapshot(&c);
        for (name, args, code) in [
            ("reposition_cards",json!([["1"],0,1]),"invalid_input"),
            ("set_due_date",json!([["1"],"1","browser"]),"invalid_input"),
            ("set_due_date",json!({"card_ids":["1"],"days":null}),"invalid_input"),
            ("set_due_date",json!({"card_ids":["1"],"days":"1","context":null}),"invalid_input"),
            ("set_due_date",json!({"card_ids":["1"],"days":"1","extra":false}),"invalid_input"),
            ("set_due_date",json!({"card_ids":[1],"days":"1"}),"invalid_input"),
            ("set_due_date",json!({"card_ids":["1","01"],"days":"1"}),"invalid_input"),
            ("set_due_date",json!({"card_ids":["0"],"days":"1"}),"invalid_input"),
            ("set_due_date",json!({"card_ids":["9223372036854775808"],"days":"1"}),"invalid_input"),
            ("set_due_date",json!({"card_ids":["1","999"],"days":"1","context":"browser"}),"not_found"),
            ("reposition_cards",json!({"card_ids":["1"],"start":1.0}),"invalid_input"),
            ("reposition_cards",json!({"card_ids":["1"],"start":1,"step":null}),"invalid_input"),
            ("reposition_cards",json!({"card_ids":["1"],"start":1,"step":0}),"invalid_input"),
            ("reposition_cards",json!({"card_ids":["1"],"start":1,"shift":true}),"invalid_input"),
            ("reposition_cards",json!({"card_ids":["1"],"start":1,"readback":null}),"invalid_input"),
            ("reposition_cards",json!({"card_ids":["1"],"start":1,"readback":"full"}),"invalid_input"),
        ] {
            assert_eq!(run(&mut c,name,args,&Runtime::new()).unwrap_err().code,code);
            assert_eq!(snapshot(&c),before);
        }
        for raw in [br#"{"card_ids":[],"days":"1","days":"2"}"#.as_slice(),
            br#"{"card_ids":[],"card_ids":[],"days":"1"}"#.as_slice()] {
            assert!(Backend::parse::<SetDue>(raw).is_err());
        }
        let oversized: Vec<_> = (1..=MAX_CARDS+1).map(|id| id.to_string()).collect();
        assert_eq!(run(&mut c,"set_due_date",json!({"card_ids":oversized,"days":"1"}),&Runtime::new()).unwrap_err().code,"invalid_input");
        assert_eq!(snapshot(&c),before);
    }

    #[test]
    fn reposition_preserves_unselected_rows_and_unsigned_positions_and_noop_stamps() {
        let mut c = fixture();
        card(&c,10,0,-1,5,0,r#"{"pos":77,"future":{"nested":[1, 2]},"range":1e400}"#);
        card(&c,20,0,0,6,0,"{}"); card(&c,30,0,0,7,0,"{}");
        let untouched = readback(&Backend::new([9;32]),&c,&context(),30).unwrap();
        let args = json!({"card_ids":["20","10"],"start":u32::MAX-1});
        let result = run(&mut c,"reposition_cards",args.clone(),&Runtime::new()).unwrap();
        assert_eq!(result["changed"],2); assert_eq!(result["counts"]["displaced_cards"],0);
        assert_eq!(result["readback"]["cards"][0]["card_id"],"20");
        assert_eq!(result["readback"]["cards"][0]["due"],-2);
        assert_eq!(result["readback"]["cards"][1]["due"],-1);
        assert_eq!(readback(&Backend::new([9;32]),&c,&context(),30).unwrap(),untouched);
        let data: String = c.query_row("SELECT data FROM cards WHERE id=10",[],|r|r.get(0)).unwrap();
        assert!(data.contains(r#""future":{"nested":[1, 2]}"#)); assert!(data.contains(r#""range":1e400"#));
        assert!(data.contains(r#""pos":77"#));
        let before = snapshot(&c);
        let noop = run(&mut c,"reposition_cards",args,&Runtime::new()).unwrap();
        assert_eq!(noop["changed"],0); assert_eq!(noop["unchanged"],2); assert_eq!(snapshot(&c),before);
        assert_eq!(run(&mut c,"reposition_cards",json!({"card_ids":["10","20"],"start":u32::MAX}),&Runtime::new()).unwrap_err().code,"invalid_input");
        assert_eq!(snapshot(&c),before);
    }

    #[test]
    fn reposition_refuses_mixed_kinds_and_filtered_targets_before_writing() {
        let mut c = fixture(); card(&c,1,0,0,1,0,"{}"); card(&c,2,2,2,2,5,"{}");
        let before = snapshot(&c);
        assert_eq!(run(&mut c,"reposition_cards",json!({"card_ids":["1","2"],"start":10}),&Runtime::new()).unwrap_err().code,"invalid_input");
        assert_eq!(snapshot(&c),before);
        c.execute("UPDATE cards SET type=0,did=2,odid=1,odue=2 WHERE id=2",[]).unwrap();
        let before = snapshot(&c);
        assert_eq!(run(&mut c,"reposition_cards",json!({"card_ids":["1","2"],"start":10}),&Runtime::new()).unwrap_err().code,"invalid_input");
        assert_eq!(snapshot(&c),before);
    }

    #[test]
    fn generated_set_due_vectors_preserve_memory_unknowns_and_history_order() {
        let mut c = fixture();
        card(&c,10,2,2,25,10,&format!(r#"{{"s":4.5,"d":5.048,"lrt":{},"future":{{"a":[1, 2]}}}}"#,BOUNDARY-496800));
        card(&c,20,0,-1,2,0,"{}"); card(&c,30,2,-1,22,10,"{}");
        card(&c,40,3,1,NOW/1000+600,4,"{}"); card(&c,50,2,2,-100000,6,"{}");
        c.execute("UPDATE cards SET did=2,odid=1,odue=19 WHERE id=50",[]).unwrap();
        c.execute("UPDATE cards SET factor=2300 WHERE id=30",[]).unwrap();
        // Keep the first instant occupied and place a later row beyond it.
        for id in [NOW,NOW+5000] { c.execute("INSERT INTO revlog VALUES(?1,999,0,3,1,1,1,0,1)",[id]).unwrap(); }
        let notes_before: String = c.query_row("SELECT group_concat(data) FROM notes",[],|r|r.get(0)).unwrap();
        let result = run(&mut c,"set_due_date",json!({"card_ids":["50","30","10","40","20"],"days":"3!","context":"browser"}),&Runtime::new()).unwrap();
        assert_eq!(result["changed"],6); assert_eq!(result["counts"]["review_log_rows"],5);
        assert_eq!(result["readback"]["cards"][0]["card_id"],"50");
        assert_eq!(result["day"]["today"],20); assert_eq!(result["day"]["next_day_at"],BOUNDARY);
        for (id, interval, factor) in [(10,8,2500),(20,0,2500),(30,11,2300),(40,7,2500),(50,10,2500)] {
            let row: Vec<i64> = c.query_row(
                "SELECT type,queue,due,ivl,factor,did,odid,odue,left,flags FROM cards WHERE id=?1",[id],
                |r|(0..r.as_ref().column_count()).map(|column|r.get(column)).collect()).unwrap();
            assert_eq!(row,[2,2,23,interval,factor,1,0,0,123,17]);
        }
        let data: String = c.query_row("SELECT data FROM cards WHERE id=10",[],|r|r.get(0)).unwrap();
        assert!(data.contains(r#""s":4.5,"d":5.048"#)); assert!(data.contains(r#""future":{"a":[1, 2]}"#));
        let position: String = c.query_row("SELECT data FROM cards WHERE id=20",[],|r|r.get(0)).unwrap();
        assert_eq!(position,r#"{"pos":2}"#);
        let mut query = c.prepare("SELECT id,cid,ease,factor,time,type FROM revlog WHERE cid!=999 ORDER BY id").unwrap();
        let logs = query.query_map([],|r| {
            let columns=[0,1,2,3,4,5].map(|column|r.get::<_,i64>(column));
            columns.into_iter().collect::<rusqlite::Result<Vec<_>>>()
        }).unwrap()
            .collect::<std::result::Result<Vec<_>,_>>().unwrap();
        for (i,row) in logs.into_iter().enumerate() {
            let [id,cid,ease,factor,time,kind]: [i64;6]=row.try_into().unwrap();
            assert_eq!(id,NOW+5001+i as i64); assert_eq!(cid,(i as i64+1)*10);
            assert_eq!((ease,time,kind),(0,0,4)); if cid==10 { assert_eq!(factor,549); }
        }
        assert_eq!(write::config(&c,"setDueBrowser").unwrap(),Some(json!("3!")));
        assert_eq!(c.query_row("SELECT group_concat(data) FROM notes",[],|r|r.get::<_,String>(0)).unwrap(),notes_before);
        assert_eq!(c.query_row("SELECT usn FROM col",[],|r|r.get::<_,i32>(0)).unwrap(),8);
        assert_eq!(c.query_row("SELECT min(usn) FROM cards",[],|r|r.get::<_,i32>(0)).unwrap(),7);
    }

    #[test]
    fn days_parser_and_interval_arithmetic_cover_boundaries() {
        for (text, expected) in [("0",(0,0)),("007",(7,7)),("5-2!",(2,5)),("4294967295",(u32::MAX,u32::MAX))] {
            assert_eq!(parse_days(text).unwrap(),Days { low:expected.0, high:expected.1 });
        }
        for text in [""," "," 3","3 ","+3","-1","3--4","1-2-3","3.5","3!!","٣","4294967296","0-4294967296"] {
            assert!(parse_days(text).is_err(),"{text}");
        }
        let c = fixture(); card(&c,1,2,2,50,2,"{}");
        let mut cards = load(&c,&[1]).unwrap(); let card = &mut cards[0];
        let day = day(&c,ORIGIN+20*86400+12*3600).unwrap();
        assert_eq!(interval(card,&day,0),0);
        card.interval = u32::MAX; assert_eq!(interval(card,&day,u32::MAX),u32::MAX);
        card.data.last_review_secs = Some(i64::MAX); assert_eq!(interval(card,&day,3),3);
        card.data.last_review_secs = Some(BOUNDARY-5*86400-64800); assert_eq!(interval(card,&day,3),8);
        card.queue = 0; assert_eq!(interval(card,&day,3),0);
    }

    #[test]
    fn empty_context_only_changes_once_and_repeated_due_still_logs() {
        let mut c = fixture(); let before = snapshot(&c);
        let noop = run(&mut c,"set_due_date",json!({"card_ids":[],"days":"1"}),&Runtime::new()).unwrap();
        assert_eq!(noop["changed"],0); assert_eq!(snapshot(&c),before);
        let args = json!({"card_ids":[],"days":"5-2!","context":"reviewer"});
        let changed = run(&mut c,"set_due_date",args.clone(),&Runtime::new()).unwrap();
        assert_eq!(changed["changed"],1); assert_eq!(changed["counts"]["changed_cards"],0);
        let before = snapshot(&c);
        assert_eq!(run(&mut c,"set_due_date",args,&Runtime::new()).unwrap()["changed"],0);
        assert_eq!(snapshot(&c),before);
        card(&c,1,2,2,23,10,"{}");
        let args = json!({"card_ids":["1"],"days":"3"});
        for _ in 0..2 { assert_eq!(run(&mut c,"set_due_date",args.clone(),&Runtime::new()).unwrap()["changed"],1); }
        assert_eq!(c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),2);
    }

    #[test]
    fn preview_rollback_and_apply_replay_use_identical_frozen_rng() {
        let mut c = fixture();
        for id in [1,2,3,4] { card(&c,id,2,2,25,10,r#"{"s":4.5,"d":5.048}"#); }
        let before = snapshot(&c);
        let args = json!({"card_ids":["4","2","1","3"],"days":"5-2!"});
        let (preview, after) = {
            let tx = c.transaction().unwrap();
            let result = execute(&Backend::new([9;32]),&tx,&context(),"set_due_date",&args,&Runtime::new()).unwrap();
            let after = snapshot(&tx); tx.rollback().unwrap(); (result,after)
        };
        assert_eq!(snapshot(&c),before);
        let applied = run(&mut c,"set_due_date",args,&Runtime::new()).unwrap();
        assert_eq!(preview,applied); assert_eq!(snapshot(&c),after);
        for change in applied["changes"].as_array().unwrap() {
            let d = change["days_from_today"].as_u64().unwrap(); assert!((2..=5).contains(&d));
            assert_eq!(change["due"].as_u64().unwrap(),20+d);
            assert_eq!(change["interval"].as_u64().unwrap(),5+d);
        }
    }

    #[test]
    fn opaque_data_loss_and_size_overflow_refuse_without_effects() {
        let mut c = fixture(); card(&c,1,0,0,1,0,"{}");
        for data in ["not JSON", "{", "null", "false", "42", r#""opaque""#, "[]", "[1,2,3]",
            r#"{"cd":null,"future":{"must":"survive"}}"#,
            r#"{"s":1,"s":2,"d":5,"lrt":1700000000,"cd":"x"}"#,
            r#"{"pos":1,"pos":2}"#, r#"{"cd":"x","cd":"y"}"#,
            r#"{"pos":4294967296}"#, r#"{"pos":1.0}"#, r#"{"lrt":9223372036854775808}"#,
            r#"{"s":1e400,"d":5}"#, r#"{"s":1e40,"d":5}"#, r#"{"dr":1e40}"#,
            r#"{"decay":1e400}"#, r#"{"cd":{}}"#, r#"{"cd":5}"#,
            r#"{"future":true} trailing"#] {
            c.execute("UPDATE cards SET data=?1 WHERE id=1",[data]).unwrap();
            let before = snapshot(&c);
            for (name,args) in [("set_due_date",json!({"card_ids":["1"],"days":"1"})),
                ("reposition_cards",json!({"card_ids":["1"],"start":2}))] {
                assert_eq!(run(&mut c,name,args,&Runtime::new()).unwrap_err().code,"unsupported_collection","{data}");
                assert_eq!(snapshot(&c),before,"{data}");
            }
        }
        c.execute("UPDATE cards SET data=?1 WHERE id=1",["x".repeat(super::super::MAX_RECORD_BYTES+1)]).unwrap();
        let before = snapshot(&c);
        assert_eq!(run(&mut c,"set_due_date",json!({"card_ids":["1"],"days":"1"}),&Runtime::new()).unwrap_err().code,"result_too_large");
        assert_eq!(snapshot(&c),before);
        c.execute("UPDATE cards SET data='{}' WHERE id=1",[]).unwrap();
        for id in [2,3,4] { card(&c,id,0,0,id,0,&format!(r#"{{"future":"{}"}}"#,"z".repeat(100_000))); }
        let before = snapshot(&c);
        assert_eq!(run(&mut c,"set_due_date",json!({"card_ids":["2","3","4"],"days":"1"}),&Runtime::new()).unwrap_err().code,"result_too_large");
        assert_eq!(snapshot(&c),before);
    }

    #[test]
    fn scaled_finite_card_data_overflow_rejects_the_whole_generated_batch() {
        for data in [
            r#"{"s":1e36,"d":5}"#, r#"{"s":-1e36,"d":5}"#,
            r#"{"s":1,"d":1e36}"#, r#"{"s":1,"d":-1e36}"#,
            r#"{"dr":1e37}"#, r#"{"dr":-1e37}"#,
            r#"{"decay":1e36}"#, r#"{"decay":-1e36}"#,
        ] {
            let mut c = fixture();
            card(&c,1,0,0,1,0,"{}"); card(&c,2,0,0,2,0,data);
            let before = snapshot(&c);
            for (name,args) in [
                ("set_due_date",json!({"card_ids":["1","2"],"days":"1-3","context":"browser"})),
                ("reposition_cards",json!({"card_ids":["1","2"],"start":10})),
            ] {
                let runtime = Runtime::new();
                assert_eq!(run(&mut c,name,args,&runtime).unwrap_err().code,"unsupported_collection","{data}");
                assert_eq!(runtime.random.get(),0);
                assert_eq!(snapshot(&c),before,"{data}");
            }
        }
    }

    #[test]
    fn incomplete_memory_rejects_instead_of_erasing_the_surviving_component() {
        for data in [r#"{"s":1.5}"#, r#"{"d":5}"#,
            r#"{"s":1.5,"d":null}"#, r#"{"s":null,"d":5}"#] {
            let mut c = fixture(); card(&c,1,2,2,1,1,data);
            let before = snapshot(&c);
            assert_eq!(run(&mut c,"set_due_date",json!({"card_ids":["1"],"days":"1"}),&Runtime::new()).unwrap_err().code,"unsupported_collection");
            assert_eq!(snapshot(&c),before);
        }
    }

    #[test]
    fn large_safe_scaled_values_and_absent_memory_remain_supported() {
        for data in [r#"{"s":1e34,"d":1e35,"dr":1e36,"decay":1e35}"#,
            r#"{"s":-1e34,"d":-1e35,"dr":-1e36,"decay":-1e35}"#,
            r#"{"s":null,"d":null,"dr":null,"decay":null}"#] {
            let mut c = fixture(); card(&c,1,2,2,1,1,data);
            run(&mut c,"set_due_date",json!({"card_ids":["1"],"days":"1"}),&Runtime::new()).unwrap();
            let stored: String = c.query_row("SELECT data FROM cards WHERE id=1",[],|r|r.get(0)).unwrap();
            assert_eq!(stored,CardData::parse(data).to_text());
            let decoded = CardData::parse(&stored);
            let original = CardData::parse(data);
            let actual=(decoded.memory_state.is_some(),decoded.desired_retention.is_some(),decoded.decay.is_some());
            let expected=(original.memory_state.is_some(),original.desired_retention.is_some(),original.decay.is_some());
            assert_eq!(actual,expected);
            if let Some(memory) = decoded.memory_state {
                assert!(memory.stability.is_finite() && memory.difficulty.is_finite());
            }
            assert!(decoded.desired_retention.is_none_or(f32::is_finite));
            assert!(decoded.decay.is_none_or(f32::is_finite));
        }
    }

    #[test]
    fn manual_usns_reject_out_of_range_integers_without_truncation_or_effects() {
        for table in ["cards","col","decks","deck_config"] {
            for usn in [i64::from(i32::MIN)-1,i64::from(i32::MAX)+1,4_294_967_297,i64::MIN,i64::MAX] {
                let mut c = fixture(); card(&c,1,0,0,1,0,"{}");
                c.execute(&format!("UPDATE {table} SET usn=?1 WHERE id=1"),[usn]).unwrap();
                let before = snapshot(&c);
                for (name,args) in [
                    ("set_due_date",json!({"card_ids":["1"],"days":"1","context":"browser"})),
                    ("reposition_cards",json!({"card_ids":["1"],"start":10})),
                ] {
                    // Reposition reads the deck but does not use a preset.
                    if table=="deck_config" && name=="reposition_cards" { continue; }
                    assert_eq!(run(&mut c,name,args,&Runtime::new()).unwrap_err().code,"unsupported_collection","{table}:{usn}");
                    assert_eq!(snapshot(&c),before,"{table}:{usn}");
                }
            }
        }
        for (name,args) in [
            ("set_due_date",json!({"card_ids":["1"],"days":"1","context":"browser"})),
            ("reposition_cards",json!({"card_ids":["1"],"start":10})),
        ] {
            let mut c = fixture(); card(&c,1,0,0,1,0,"{}");
            c.execute("UPDATE col SET usn=?1",[i32::MAX]).unwrap();
            let before = snapshot(&c);
            assert_eq!(run(&mut c,name,args.clone(),&Runtime::new()).unwrap_err().code,"unsupported_collection");
            assert_eq!(snapshot(&c),before);
            c.execute("UPDATE col SET usn=?1",[i32::MAX-1]).unwrap();
            run(&mut c,name,args,&Runtime::new()).unwrap();
            assert_eq!(c.query_row("SELECT usn FROM col",[],|r|r.get::<_,i64>(0)).unwrap(),i64::from(i32::MAX));
            assert_eq!(c.query_row("SELECT usn FROM cards",[],|r|r.get::<_,i64>(0)).unwrap(),i64::from(i32::MAX)-1);
        }
    }

    #[test]
    fn preserved_card_integer_ranges_refuse_generated_batches_without_effects() {
        for (column,min,max) in [
            ("ord",0,i64::from(u16::MAX)),
            ("usn",i64::from(i32::MIN),i64::from(i32::MAX)),
            ("reps",0,i64::from(u32::MAX)),
            ("lapses",0,i64::from(u32::MAX)),
            ("left",0,i64::from(u32::MAX)),
            ("flags",0,i64::from(u8::MAX)),
        ] {
            for value in [min-1,max+1] {
                let mut c = fixture();
                card(&c,1,0,0,1,0,"{}"); card(&c,2,0,0,2,0,"{}");
                c.execute(&format!("UPDATE cards SET {column}=?1 WHERE id=2"),[value]).unwrap();
                let before = snapshot(&c);
                for (name,args) in [
                    ("reposition_cards",json!({"card_ids":["1","2"],"start":10})),
                    ("set_due_date",json!({"card_ids":["1","2"],"days":"1-3","context":"browser"})),
                ] {
                    let runtime = Runtime::new();
                    assert_eq!(run(&mut c,name,args,&runtime).unwrap_err().code,"unsupported_collection","{name}/{column}/{value}");
                    assert_eq!(runtime.random.get(),0,"invalid rows must be refused before drawing days");
                    assert_eq!(snapshot(&c),before,"{name}/{column}/{value}");
                }
            }
        }
    }

    #[test]
    fn manual_rejects_wrong_sqlite_types_before_raw_card_reads() {
        for column in CARD_COLUMNS.split(',').skip(1).take(16) {
            let mut c = fixture(); card(&c,1,0,0,1,0,"{}");
            c.execute(&format!("UPDATE cards SET {column}=?1 WHERE id=1"),["x".repeat(super::super::MAX_PAGE_WORK_BYTES+1)]).unwrap();
            let before = snapshot(&c);
            assert_eq!(run(&mut c,"reposition_cards",json!({"card_ids":["1"],"start":2}),&Runtime::new()).unwrap_err().code,"unsupported_collection","{column}");
            assert_eq!(snapshot(&c),before);
        }
        let mut c = fixture(); card(&c,1,0,0,1,0,"{}");
        c.execute("UPDATE cards SET data=?1 WHERE id=1",[b"{}".as_slice()]).unwrap();
        let before = snapshot(&c);
        assert_eq!(run(&mut c,"set_due_date",json!({"card_ids":["1"],"days":"1"}),&Runtime::new()).unwrap_err().code,"unsupported_collection");
        assert_eq!(snapshot(&c),before);
    }

    #[test]
    fn reposition_keeps_validated_data_bytes_exactly() {
        let mut c = fixture();
        for (id,text) in [(1,""),(2,"  {} \n"),(3,r#"{ "s":1.234567, "d":4.56789, "cd":"{}", "future":1e400 }"#)] {
            card(&c,id,0,0,1,0,text);
            run(&mut c,"reposition_cards",json!({"card_ids":[id.to_string()],"start":20}),&Runtime::new()).unwrap();
            assert_eq!(c.query_row("SELECT data FROM cards WHERE id=?1",[id],|r|r.get::<_,String>(0)).unwrap(),text);
        }
    }

    #[test]
    fn manual_config_bounds_and_usns_fail_without_any_effects() {
        for key in ["rollover","creationOffset","localOffset","lastUnburied","setDueReviewer","setDueBrowser"] {
            for (usn,bytes,code) in [(rusqlite::types::Value::Integer(0),vec![b' ';1025],"result_too_large"),
                (rusqlite::types::Value::Text("broken".into()),b"\"1\"".to_vec(),"unsupported_collection"),
                (rusqlite::types::Value::Real(0.5),b"\"1\"".to_vec(),"unsupported_collection") ] {
                let mut c = fixture(); card(&c,1,0,0,1,0,"{}");
                c.execute("INSERT OR REPLACE INTO config VALUES(?1,?2,0,?3)",params![key,usn,bytes]).unwrap();
                let before = snapshot(&c);
                let context = if key=="setDueReviewer" {"reviewer"} else {"browser"};
                // Empty batches exercise equal-value remembered-text writes.
                for targets in [json!([]),json!(["1"])] {
                    assert_eq!(run(&mut c,"set_due_date",json!({"card_ids":targets,"days":"1","context":context}),&Runtime::new()).unwrap_err().code,code,"{key}");
                    assert_eq!(snapshot(&c),before);
                }
            }
        }
    }

    #[test]
    fn utc_day_uses_blob_only_config_and_nonzero_creation_offset() {
        let mut c = fixture();
        let now = ORIGIN+20*86400+4*3600;
        c.execute("UPDATE config SET val=?1 WHERE key='creationOffset'",[b"60".as_slice()]).unwrap();
        assert_eq!(day(&c,now).unwrap().today,21);
        assert_eq!(day(&c,now).unwrap().next,BOUNDARY);
        c.execute("UPDATE config SET val='60' WHERE key='creationOffset'",[]).unwrap();
        // TEXT is missing: legacy timing keeps the exact current boundary.
        assert_eq!(day(&c,now).unwrap().today,20);
        assert_eq!(day(&c,now).unwrap().next,now);
        c.execute("UPDATE config SET val='23' WHERE key='rollover'",[]).unwrap();
        assert_eq!(day(&c,now+1).unwrap().next,BOUNDARY);
        for key in ["setDueReviewer","setDueBrowser"] {
            c.execute("INSERT INTO config VALUES(?1,4294967297,0,'\"1\"')",[key]).unwrap();
            let context = if key=="setDueReviewer" {"reviewer"} else {"browser"};
            let args = json!({"card_ids":[],"days":"1","context":context});
            assert_eq!(run(&mut c,"set_due_date",args.clone(),&Runtime::new()).unwrap()["changed"],1);
            assert_eq!(c.query_row("SELECT typeof(val) FROM config WHERE key=?1",[key],|r|r.get::<_,String>(0)).unwrap(),"blob");
            let before = snapshot(&c);
            assert_eq!(run(&mut c,"set_due_date",args,&Runtime::new()).unwrap()["changed"],0);
            assert_eq!(snapshot(&c),before);
        }
    }

    #[test]
    fn home_validation_and_missing_preset_fallbacks() {
        let mut c = fixture(); card(&c,1,0,0,1,0,"{}"); card(&c,2,2,2,22,10,"{}");
        c.execute("UPDATE cards SET did=99 WHERE id=2",[]).unwrap();
        let before = snapshot(&c);
        assert_eq!(run(&mut c,"set_due_date",json!({"card_ids":["1","2"],"days":"1"}),&Runtime::new()).unwrap_err().code,"not_found");
        assert_eq!(snapshot(&c),before);
        c.execute("UPDATE cards SET did=2 WHERE id=2",[]).unwrap();
        let before = snapshot(&c);
        assert_eq!(run(&mut c,"set_due_date",json!({"card_ids":["1","2"],"days":"1"}),&Runtime::new()).unwrap_err().code,"invalid_input");
        assert_eq!(snapshot(&c),before);
        c.execute("UPDATE cards SET did=1 WHERE id=2",[]).unwrap();
        let mut normal = NormalDeck::default(); normal.config_id=99;
        let kind = ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned();
        c.execute("UPDATE decks SET kind=?1 WHERE id=1",[kind]).unwrap();
        let mut config = DeckConfigMessage::builtin_defaults(); config.initial_ease=1.7;
        let bytes = ProtoBlob::new(config).to_bytes().into_owned();
        c.execute("UPDATE deck_config SET config=?1 WHERE id=1",[bytes]).unwrap();
        let result = run(&mut c,"set_due_date",json!({"card_ids":["1"],"days":"1"}),&Runtime::new()).unwrap();
        assert_eq!(result["readback"]["cards"][0]["factor"],1700);
        c.execute("DELETE FROM deck_config",[]).unwrap();
        let result = run(&mut c,"set_due_date",json!({"card_ids":["2"],"days":"1"}),&Runtime::new()).unwrap();
        assert_eq!(result["readback"]["cards"][0]["factor"],2500);
    }

    #[test]
    fn set_due_date_uses_synced_winter_and_summer_offset_without_clock_writes() {
        struct At(i64);
        impl WriteRuntime for At {
            fn now_millis(&self)->Result<i64> {Ok(self.0*1000)}
            fn guid_random_u64(&self)->Result<u64> {Ok(0)}
            fn random_position(&self,_:u32)->Result<u32> {unreachable!()}
        }
        for (west,boundary,today) in [(-60,1894762800,1),(-120,1910397600,182)] {
            for modern in [true,false] {
                let mut c=fixture();
                c.execute("UPDATE col SET crt=1894676400",[]).unwrap();
                if modern {c.execute("UPDATE config SET val=?1 WHERE key='creationOffset'",[b"-60".as_slice()]).unwrap();}
                else {c.execute("DELETE FROM config WHERE key='creationOffset'",[]).unwrap();}
                c.execute("INSERT INTO config VALUES('localOffset',0,0,?1)",[serde_json::to_vec(&west).unwrap()]).unwrap();
                card(&c,1,2,2,0,21,"{}");
                let before=snapshot(&c);let changes=c.total_changes();
                for (instant,expected_day,expected_next) in [(boundary-1,today-1,boundary),
                    (boundary,today,if modern {boundary+86400}else{boundary}),
                    (boundary+1,today,boundary+86400)] {
                    let tx=c.transaction().unwrap();
                    let result=execute(&Backend::new([9;32]),&tx,&context(),"set_due_date",
                        &json!({"card_ids":["1"],"days":"1"}),&At(instant)).unwrap();
                    assert_eq!(result["day"]["today"],expected_day);
                    assert_eq!(result["day"]["next_day_at"],expected_next);
                    assert_eq!(result["day"]["utc_offset_seconds"],-west*60);
                    assert_eq!(result["day"]["basis"],"synced_local_offset");
                    assert_eq!(result["readback"]["cards"][0]["due"],expected_day+1);
                    assert_eq!(tx.query_row("SELECT count(*) FROM config WHERE key IN ('lastUnburied','rollover')",[],|r|r.get::<_,i64>(0)).unwrap(),1);
                    tx.rollback().unwrap();
                    assert_eq!(snapshot(&c),before);
                }
                // The mutation previews used transactions above. The clock
                // itself has no effects, even with missing maintenance keys.
                let after_previews=c.total_changes();assert!(after_previews>changes);
                day(&c,boundary).unwrap();assert_eq!(c.total_changes(),after_previews);
            }
        }
    }

    #[test]
    fn day_clock_utc_rollover_legacy_boundary_and_wrapped_due() {
        let mut c = fixture();
        assert_eq!(day(&c,ORIGIN+20*86400+4*3600-1).unwrap().today,19);
        assert_eq!(day(&c,ORIGIN+20*86400+4*3600).unwrap().today,20);
        assert_eq!(day(&c,ORIGIN+20*86400+4*3600).unwrap().next,BOUNDARY);
        c.execute("DELETE FROM config WHERE key='creationOffset'",[]).unwrap();
        let boundary = ORIGIN+20*86400+4*3600;
        assert_eq!(day(&c,boundary).unwrap().next,boundary);
        assert_eq!(day(&c,boundary+1).unwrap().next,BOUNDARY);
        card(&c,1,0,0,-1,0,"{}");
        let result = run(&mut c,"set_due_date",json!({"card_ids":["1"],"days":"4294967295"}),&Runtime::new()).unwrap();
        assert_eq!(result["readback"]["cards"][0]["due"],19);
        assert_eq!(c.query_row("SELECT data FROM cards WHERE id=1",[],|r|r.get::<_,String>(0)).unwrap(),r#"{"pos":4294967295}"#);
    }
}
