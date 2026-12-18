// SPDX-License-Identifier: MIT
//! M13 organization actions. The management framework owns the transaction,
//! frozen expected_revision, authority, recovery point, receipts and rollback.
//! Raw duplicate JSON members must be rejected by that framework before Value
//! conversion. These typed decoders also reject unknown members and nulls.
use super::{Backend, Context, WriteRuntime, input, invalid, sql_error, too_large, unsupported};
use super::write::Stamps as CollectionStamps;
use crate::{Error, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::collections::BTreeSet;

mod decks;
mod cards;
#[cfg(test)] mod tests;

const MAX_TARGETS: usize = 100;
const MAX_AFFECTED: usize = 1000;
const MAX_WORK_BYTES: usize = 2 * 1024 * 1024;
const MAX_NAME: usize = 1024;

struct Stamps { usn: i32, seconds: i64, now: i64 }
impl Stamps {
    fn read(c: &Connection, now: i64) -> Result<Self> {
        let usn: i32 = c.query_row("SELECT usn FROM col WHERE id=1",[],|r|r.get(0)).map_err(sql_error)?;
        if usn<0 || now<=0 { return Err(unsupported()); }
        Ok(Self { usn, seconds: now.div_euclid(1000), now })
    }
    // Defer overflow-sensitive stamp construction until an effective write.
    // A genuine no-op is still usable when the stamp space is exhausted.
    fn save(&self, c: &Connection) -> Result<()> { CollectionStamps::read(c,self.now)?.save(c) }
}

fn decode<T: DeserializeOwned>(args: &Value) -> Result<T> {
    if !args.is_object() || super::size(args)? > super::MAX_REQUEST_BYTES { return Err(invalid()); }
    serde_json::from_value(args.clone()).map_err(|_| invalid())
}
fn non_null<'de, D, T>(d: D) -> std::result::Result<Option<T>, D::Error>
where D: serde::Deserializer<'de>, T: Deserialize<'de> {
    T::deserialize(d).map(Some)
}
fn ids(values: &[String]) -> Result<Vec<i64>> {
    if values.is_empty() || values.len() > MAX_TARGETS { return Err(invalid()); }
    let mut seen = BTreeSet::new();
    values.iter().map(|s| {
        let id = input::id(s)?;
        if !seen.insert(id) { return Err(invalid()); }
        Ok(id)
    }).collect()
}
fn not_found() -> Error { Error::new("not_found") }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateDeck { name: String }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateDeck {
    deck_id: String,
    #[serde(default, deserialize_with="non_null")] name: Option<String>,
    #[serde(default, deserialize_with="non_null")] description: Option<String>,
    #[serde(default, deserialize_with="non_null")] markdown_description: Option<bool>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveDecks {
    deck_ids: Vec<String>,
    #[serde(default, deserialize_with="non_null")] target_deck_id: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteDecks { deck_ids: Vec<String> }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveCards { card_ids: Vec<String>, deck_id: String }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Flags { card_ids: Vec<String>, flag: u8 }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct State { card_ids: Vec<String>, state: CardState }
#[derive(Deserialize)]
#[serde(rename_all="snake_case")]
enum CardState { Suspend, Unsuspend, Bury, Unbury }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Forget {
    card_ids: Vec<String>, restore_position: bool, reset_counts: bool,
    #[serde(default, deserialize_with="non_null")] context: Option<ChoiceContext>,
}
#[derive(Deserialize)]
#[serde(rename_all="snake_case")]
enum ChoiceContext { None, Browser, Reviewer }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Filtered { deck_id: String, mode: EmptyMode }
#[derive(Deserialize)]
#[serde(rename_all="snake_case")]
enum EmptyMode { Empty }

fn schema(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object", "properties":properties,"required":required,"additionalProperties":false})
}
pub(super) fn descriptors() -> Vec<(&'static str, &'static str, Value)> {
    let id = json!({"type":"string","pattern":"^[0-9]{1,19}$","description":"Positive decimal signed-64-bit collection ID."});
    let many = json!({"type":"array","items":id,"minItems":1,"maxItems":MAX_TARGETS,"uniqueItems":true});
    let name = json!({"type":"string","maxLength":MAX_NAME});
    vec![
        ("create_deck", "Create a normal deck and missing ancestors, or return the existing deck. At most 1000 affected objects; returns IDs, exact counts, losses and readback. Uses management preview/apply and frozen collection revision.", schema(json!({"name":name}), &["name"])),
        ("update_deck", "Rename a deck and descendants or edit a normal deck description. Preserve unknown data. At most 1000 affected objects; returns IDs, exact counts, losses and readback. Requires management preview/apply.", schema(json!({"deck_id":id,"name":name,"description":{"type":"string","maxLength":65536},"markdown_description":{"type":"boolean"}}), &["deck_id"])),
        ("move_decks", "Reparent distinct decks in input order; omit target_deck_id for top level. Filtered parents are forbidden. At most 100 targets and 1000 affected objects; returns IDs, exact counts, losses and readback. Requires management preview/apply.", schema(json!({"deck_ids":many,"target_deck_id":id}), &["deck_ids"])),
        ("delete_decks", "Delete deck subtrees, their cards and notes left without cards; filtered cards return home and deck 1 is reset. Review history is retained. Destructive: requires management preview/apply and its safety point. At most 100 targets and 1000 affected objects; returns exact losses and readback.", schema(json!({"deck_ids":many}), &["deck_ids"])),
        ("move_cards", "Move distinct cards to a normal deck, return filtered cards home, remap learning steps and clear prior memory parameters. Moves requiring FSRS history recomputation are unavailable. At most 100 targets; returns IDs, exact counts, losses and readback. Requires management preview/apply.", schema(json!({"card_ids":many,"deck_id":id}), &["card_ids","deck_id"])),
        ("set_card_flags", "Set the low three flag bits (0 clears), preserving other bits and modification time. At most 100 distinct cards; returns IDs, exact counts, losses and readback. Requires management preview/apply.", schema(json!({"card_ids":many,"flag":{"type":"integer","minimum":0,"maximum":7}}), &["card_ids","flag"])),
        ("set_card_state", "Suspend, bury, unsuspend or unbury distinct cards, preserving unrelated scheduling and siblings. Restoring a negative queue uses card type and due. At most 100 cards; returns IDs, exact counts, losses and readback. Requires management preview/apply.", schema(json!({"card_ids":many,"state":{"type":"string","enum":["suspend","unsuspend","bury","unbury"]}}), &["card_ids","state"])),
        ("forget_cards", "Reset distinct cards to new, with original-position and repetition-count choices. Leaves filtered decks and adds a reset history marker per card. Destructive scheduling change: requires management preview/apply. At most 100 cards; returns IDs, exact counts, losses and readback.", schema(json!({"card_ids":many,"restore_position":{"type":"boolean"},"reset_counts":{"type":"boolean"},"context":{"type":"string","enum":["none","browser","reviewer"]}}), &["card_ids","restore_position","reset_counts"])),
        ("manage_filtered_deck", "Empty an existing filtered deck, returning its cards home and preserving its definition. Only mode empty is supported. At most 1000 affected objects; returns IDs, exact counts, losses and readback. Requires management preview/apply.", schema(json!({"deck_id":id,"mode":{"type":"string","enum":["empty"]}}), &["deck_id","mode"])),
    ]
}

/// No save on no-op; exactly one collection stamp save for an effective action.
pub(super) fn execute(_backend: &Backend, c: &Connection, _ctx: &Context, name: &str,
    args: &Value, runtime: &impl WriteRuntime) -> Result<Value> {
    enum Action {
        Create(CreateDeck), Update(UpdateDeck), MoveDecks(MoveDecks), Delete(DeleteDecks),
        MoveCards(MoveCards), Flags(Flags), State(State), Forget(Forget), Filtered(Filtered),
    }
    // Strict domain decoding precedes collection reads or runtime work.
    let action = match name {
        "create_deck" => Action::Create(decode(args)?),
        "update_deck" => Action::Update(decode(args)?),
        "move_decks" => Action::MoveDecks(decode(args)?),
        "delete_decks" => Action::Delete(decode(args)?),
        "move_cards" => Action::MoveCards(decode(args)?),
        "set_card_flags" => Action::Flags(decode(args)?),
        "set_card_state" => Action::State(decode(args)?),
        "forget_cards" => Action::Forget(decode(args)?),
        "manage_filtered_deck" => Action::Filtered(decode(args)?),
        _ => return Err(Error::new("unknown_tool")),
    };
    let mut out = Effects::default();
    // Reading stamps does not write. The runtime is frozen by preview/apply.
    let now = runtime.now_millis()?;
    let stamps = Stamps::read(c, now)?;
    match action {
        Action::Create(a) => decks::create(c,a,now,&stamps,&mut out)?,
        Action::Update(a) => decks::update(c,a,now,&stamps,&mut out)?,
        Action::MoveDecks(a) => decks::move_decks(c,a,&stamps,&mut out)?,
        Action::Delete(a) => decks::delete(c,a,&stamps,&mut out)?,
        Action::MoveCards(a) => cards::move_cards(c,a,&stamps,&mut out)?,
        Action::Flags(a) => cards::flags(c,a,&stamps,&mut out)?,
        Action::State(a) => cards::state(c,a,&stamps,&mut out)?,
        Action::Forget(a) => cards::forget(c,a,now,&stamps,&mut out)?,
        Action::Filtered(a) => decks::empty(c,a,&stamps,&mut out)?,
    }
    let value = out.result(c)?;
    Backend::result_json(&value)?;
    if out.effective() { stamps.save(c)?; }
    Ok(value)
}

#[derive(Default)]
struct Effects {
    changed: usize, unchanged: usize, targets: Vec<Value>,
    deck_ids: BTreeSet<i64>, card_ids: BTreeSet<i64>, note_ids: BTreeSet<i64>,
    created_decks: BTreeSet<i64>, deleted_decks: BTreeSet<i64>,
    deleted_cards: BTreeSet<i64>, deleted_notes: BTreeSet<i64>,
    config_keys: BTreeSet<String>, deleted_config: usize, revlog_ids: Vec<i64>,
    reset_cards: BTreeSet<i64>, memory_cleared: BTreeSet<i64>,
    repetitions_lost: u64, lapses_lost: u64,
    examined: usize, bytes: usize,
}
impl Effects {
    fn work(&mut self, bytes: usize) -> Result<()> {
        self.examined += 1;
        self.bytes = self.bytes.checked_add(bytes).ok_or_else(too_large)?;
        if self.examined > 10 * MAX_AFFECTED || self.bytes > MAX_WORK_BYTES { return Err(too_large()); }
        Ok(())
    }
    fn bound(&self) -> Result<()> {
        if self.deck_ids.len() + self.card_ids.len() + self.note_ids.len() + self.config_keys.len() + self.revlog_ids.len() > MAX_AFFECTED { return Err(too_large()); }
        Ok(())
    }
    fn effective(&self) -> bool {
        !self.deck_ids.is_empty() || !self.card_ids.is_empty() || !self.note_ids.is_empty() || !self.config_keys.is_empty() || !self.revlog_ids.is_empty()
    }
    fn target(&mut self, kind: &str, id: i64, changed: bool) {
        if changed { self.changed += 1; } else { self.unchanged += 1; }
        self.targets.push(json!({(kind):id.to_string(),"changed":changed}));
    }
    fn result(&self, c: &Connection) -> Result<Value> {
        self.bound()?;
        let mut deck_ids = self.deck_ids.clone();
        let mut card_ids = self.card_ids.clone();
        for target in &self.targets {
            if let Some(id) = target.get("deck_id").and_then(Value::as_str) { deck_ids.insert(input::id(id)?); }
            if let Some(id) = target.get("card_id").and_then(Value::as_str) { card_ids.insert(input::id(id)?); }
        }
        let mut decks = Vec::new();
        let mut bytes = 0;
        for id in deck_ids.difference(&self.deleted_decks) {
            let d = super::read::deck(c,*id)?.ok_or_else(unsupported)?;
            let description = match &d.kind.kind {
                meguri_model::proto::deck::DeckKind::Normal(n) => json!({"description":n.description,"markdown_description":n.markdown_description,"preset_id":n.config_id.to_string()}),
                meguri_model::proto::deck::DeckKind::Filtered(_) => Value::Null,
            };
            let value = json!({"deck_id":id.to_string(),"name":d.human_name(),"filtered":decks::filtered(&d),"details":description});
            bytes += super::size(&value)?;
            if bytes > super::MAX_RESULT_BYTES { return Err(too_large()); }
            decks.push(value);
        }
        let mut cards = Vec::new();
        for id in card_ids.difference(&self.deleted_cards) {
            let value = cards::load(c,*id)?.readback();
            bytes += super::size(&value)?;
            if bytes > super::MAX_RESULT_BYTES { return Err(too_large()); }
            cards.push(value);
        }
        let strings = |ids: &BTreeSet<i64>| ids.iter().map(i64::to_string).collect::<Vec<_>>();
        Ok(json!({"changed":self.changed,"unchanged":self.unchanged,"results":self.targets,
            "affected":{"deck_ids":strings(&self.deck_ids),"card_ids":strings(&self.card_ids),"note_ids":strings(&self.note_ids),"config_keys":self.config_keys,"revlog_ids":self.revlog_ids.iter().map(i64::to_string).collect::<Vec<_>>()},
            "counts":{"decks_created":self.created_decks.len(),"decks_updated":self.deck_ids.len()-self.created_decks.len()-self.deleted_decks.len(),"decks_deleted":self.deleted_decks.len(),"cards_updated":self.card_ids.len()-self.deleted_cards.len(),"cards_deleted":self.deleted_cards.len(),"notes_deleted":self.deleted_notes.len(),"config_deleted":self.deleted_config,"config_updated":self.config_keys.len()-self.deleted_config,"review_logs_added":self.revlog_ids.len()},
            "losses":{"decks":self.deleted_decks.len(),"cards":self.deleted_cards.len(),"notes":self.deleted_notes.len(),"review_history":0,"scheduling_reset_card_ids":strings(&self.reset_cards),"memory_cleared_card_ids":strings(&self.memory_cleared),"repetitions":self.repetitions_lost,"lapses":self.lapses_lost},
            "readback":{"decks":decks,"cards":cards,"deleted_deck_ids":strings(&self.deleted_decks),"deleted_card_ids":strings(&self.deleted_cards),"deleted_note_ids":strings(&self.deleted_notes)}}))
    }
}
