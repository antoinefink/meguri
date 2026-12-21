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
// Filtered membership has its own budget; ordinary organization actions retain
// their existing caps. A disjoint 5000 -> 5000 rebuild uses 10,000 changes.
const MAX_FILTERED_SELECTED: usize = 5000;
const MAX_FILTERED_CHANGES: usize = 10_000;
const MAX_FILTERED_DECKS: usize = 11; // target plus at most ten new ancestors
const MAX_FILTERED_WORK_ROWS: usize = 50_000;
const MAX_FILTERED_WORK_BYTES: usize = 32 * 1024 * 1024;
const FILTERED_SAMPLE: usize = 32;
// Leave room for journal::Plan's preview fields (and the apply receipt) around
// effects, including revision/plan handles and optional recovery metadata.
const FILTERED_ENVELOPE_BYTES: usize = 4096;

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
struct Filtered {
    mode: FilteredMode,
    #[serde(default, deserialize_with="non_null")] deck_id: Option<String>,
    #[serde(default, deserialize_with="non_null")] name: Option<String>,
    #[serde(default, deserialize_with="non_null")] search: Option<String>,
    #[serde(default, deserialize_with="non_null")] limit: Option<u32>,
    #[serde(default, deserialize_with="non_null")] order: Option<i32>,
    #[serde(default, deserialize_with="non_null")] reschedule: Option<bool>,
    #[serde(default, deserialize_with="non_null")] allow_empty: Option<bool>,
}
#[derive(Deserialize)]
#[serde(rename_all="snake_case")]
enum FilteredMode { Empty, Create, Rebuild }

fn schema(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object", "properties":properties,"required":required,"additionalProperties":false})
}
pub(super) fn descriptors() -> Vec<(&'static str, &'static str, Value)> {
    let id = json!({"type":"string","pattern":"^[0-9]{1,19}$","description":"Positive decimal signed-64-bit collection ID."});
    let many = json!({"type":"array","items":id,"minItems":1,"maxItems":MAX_TARGETS,"uniqueItems":true});
    let name = json!({"type":"string","maxLength":MAX_NAME});
    let mut filtered_schema=schema(json!({"deck_id":id,"mode":{"type":"string","enum":["empty","create","rebuild"]},"name":name,"search":{"type":"string","maxLength":4096},"limit":{"type":"integer","minimum":1,"maximum":MAX_FILTERED_SELECTED},"order":{"type":"integer","minimum":0,"maximum":10},"reschedule":{"type":"boolean"},"allow_empty":{"type":"boolean"}}), &["mode"]);
    let mut branches = Vec::new();
    for (mode, required) in [("empty",vec!["mode","deck_id"]),("create",vec!["mode","name","search"]),("rebuild",vec!["mode","deck_id"])] {
        let mut properties = filtered_schema["properties"].clone();
        properties.as_object_mut().unwrap().retain(|key,_| match mode {
            "empty" => matches!(key.as_str(),"mode"|"deck_id"),
            "create" => key != "deck_id",
            _ => true,
        });
        properties["mode"] = json!({"type":"string","const":mode});
        branches.push(schema(properties,&required));
    }
    filtered_schema["oneOf"] = json!(branches);
    vec![
        ("create_deck", "Create a normal deck and missing ancestors, or return the existing deck. At most 1000 affected objects; returns IDs, exact counts, losses and readback. Uses management preview/apply and frozen collection revision.", schema(json!({"name":name}), &["name"])),
        ("update_deck", "Rename a deck and descendants or edit a normal deck description. Preserve unknown data. At most 1000 affected objects; returns IDs, exact counts, losses and readback. Requires management preview/apply.", schema(json!({"deck_id":id,"name":name,"description":{"type":"string","maxLength":65536},"markdown_description":{"type":"boolean"}}), &["deck_id"])),
        ("move_decks", "Reparent distinct decks in input order; omit target_deck_id for top level. Filtered parents are forbidden. At most 100 targets and 1000 affected objects; returns IDs, exact counts, losses and readback. Requires management preview/apply.", schema(json!({"deck_ids":many,"target_deck_id":id}), &["deck_ids"])),
        ("delete_decks", "Delete deck subtrees, their cards and notes left without cards; filtered cards return home and deck 1 is reset. Review history is retained. Destructive: requires management preview/apply and its safety point. At most 100 targets and 1000 affected objects; returns exact losses and readback.", schema(json!({"deck_ids":many}), &["deck_ids"])),
        ("move_cards", "Move distinct cards to a normal deck, return filtered cards home, remap learning steps and preserve stability, difficulty, last review, retention, decay and opaque card data. At most 100 targets; returns IDs, exact counts, losses and readback. Requires management preview/apply.", schema(json!({"card_ids":many,"deck_id":id}), &["card_ids","deck_id"])),
        ("set_card_flags", "Set the low three flag bits (0 clears), preserving other bits and modification time. At most 100 distinct cards; returns IDs, exact counts, losses and readback. Requires management preview/apply.", schema(json!({"card_ids":many,"flag":{"type":"integer","minimum":0,"maximum":7}}), &["card_ids","flag"])),
        ("set_card_state", "Suspend, bury, unsuspend or unbury distinct cards, preserving unrelated scheduling and siblings. Restoring a negative queue uses card type and due. At most 1000 explicit cards; up to 100 returns IDs, exact counts, losses and readback. Larger explicit batches use the search selection summary with exact counts, bounded samples, identity digests and selection_revision. Requires management preview/apply.", schema(json!({"card_ids":many,"state":{"type":"string","enum":["suspend","unsuspend","bury","unbury"]}}), &["card_ids","state"])),
        ("forget_cards", "Reset distinct cards to new, with original-position and repetition-count choices. Leaves filtered decks and adds a reset history marker per card. Destructive scheduling change: requires management preview/apply. At most 100 cards; returns IDs, exact counts, losses and readback.", schema(json!({"card_ids":many,"restore_position":{"type":"boolean"},"reset_counts":{"type":"boolean"},"context":{"type":"string","enum":["none","browser","reviewer"]}}), &["card_ids","restore_position","reset_counts"])),
        ("manage_filtered_deck", "Create-and-build, rebuild or empty a native filtered deck. Create requires name and search; limit defaults to 100 (maximum 5000 across terms), order to random (1), reschedule to true. Rebuild requires deck_id and may override definition. Empty accepts only deck_id and mode and keeps the saved definition. Supported orders 0–10 follow filtered-study F2; no suspended/buried cards or cards in another filtered deck. Rebuild releases existing members before gathering. No-match create/definition update refuses and rolls back unless allow_empty:true; a standalone rebuild can empty. Preserves schedules, opaque memory and review history; stamps all membership changes. At most 10000 released plus gathered cards and 11 changed decks. Large results contain bounded samples, exact counts and SHA-256 identity digests. Native management preview/apply only.", filtered_schema),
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
        Action::Filtered(a) => decks::manage_filtered(c,a,now,&stamps,&mut out,runtime)?,
    }
    let value = out.result(c)?;
    Backend::result_json(&value)?;
    if out.effective() { stamps.save(c)?; }
    Ok(value)
}

// Selection keeps the ordinary per-chunk validation/work limits, but consumes
// only compact effects and saves one collection stamp for the whole action.
pub(super) struct SelectedState { stamps: Stamps, effective: bool }
impl SelectedState {
    pub(super) fn new(c: &Connection, now: i64) -> Result<Self> {
        Ok(Self { stamps: Stamps::read(c,now)?, effective: false })
    }
    pub(super) fn chunk(&mut self, c: &Connection, args: &Value) -> Result<Value> {
        let action: State = decode(args)?;
        let mut out = Effects::default();
        cards::state(c,action,&self.stamps,&mut out)?;
        let value = out.result_mode(c,false,false)?;
        Backend::result_json(&value)?;
        self.effective |= out.effective();
        Ok(value)
    }
    pub(super) fn finish(self, c: &Connection) -> Result<()> {
        if self.effective { self.stamps.save(c)?; }
        Ok(())
    }
}

#[derive(Default)]
struct FilteredEffects { released: usize, gathered: usize, deck_id: Option<i64> }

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
    filtered: Option<FilteredEffects>,
    release_decks: std::collections::BTreeMap<i64, cards::ReleaseDeckKind>,
}
impl Effects {
    fn work(&mut self, bytes: usize) -> Result<()> {
        self.examined += 1;
        self.bytes = self.bytes.checked_add(bytes).ok_or_else(too_large)?;
        let (rows, bytes) = if self.filtered.is_some() {(MAX_FILTERED_WORK_ROWS, MAX_FILTERED_WORK_BYTES)} else {(10*MAX_AFFECTED, MAX_WORK_BYTES)};
        if self.examined>rows {return Err(Error::too_large(self.examined as u64,rows as u64,"rows"));}
        if self.bytes>bytes {return Err(Error::too_large(self.bytes as u64,bytes as u64,"bytes"));}
        Ok(())
    }
    fn bound(&self) -> Result<()> {
        if let Some(f) = &self.filtered {
            if f.released + f.gathered > MAX_FILTERED_CHANGES || self.card_ids.len() > MAX_FILTERED_CHANGES
                || self.deck_ids.len() > MAX_FILTERED_DECKS { return Err(too_large()); }
            return Ok(());
        }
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
    fn result(&self, c: &Connection) -> Result<Value> { self.result_mode(c,false,true) }
    fn result_mode(&self, c: &Connection, force_sample: bool, read_cards: bool) -> Result<Value> {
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
        let result_limit = if self.filtered.is_some() {super::MAX_RESULT_BYTES-FILTERED_ENVELOPE_BYTES} else {super::MAX_RESULT_BYTES};
        let mut sampled = self.filtered.is_some() && (force_sample || card_ids.len() > MAX_AFFECTED);
        if !sampled && read_cards {
            for id in card_ids.difference(&self.deleted_cards) {
                let value = cards::load(c,*id)?.readback();
                bytes += super::size(&value)?;
                if self.filtered.is_some() && bytes > result_limit {
                    sampled = true;
                    break;
                }
                if bytes > super::MAX_RESULT_BYTES { return Err(too_large()); }
                cards.push(value);
            }
        }
        if sampled {
            cards.clear();
            let mut sample_bytes = 0;
            for id in card_ids.iter().take(FILTERED_SAMPLE) {
                let value = cards::load(c,*id)?.readback();
                sample_bytes += super::size(&value)?;
                if sample_bytes > super::MAX_RESULT_BYTES/4 { break; }
                cards.push(value);
            }
        }
        let strings = |ids: &BTreeSet<i64>| ids.iter().map(i64::to_string).collect::<Vec<_>>();
        let affected_cards = if sampled {self.card_ids.iter().take(FILTERED_SAMPLE).copied().collect()} else {self.card_ids.clone()};
        let mut result = json!({"changed":self.changed,"unchanged":self.unchanged,"results":self.targets,
            "affected":{"deck_ids":strings(&self.deck_ids),"card_ids":strings(&affected_cards),"note_ids":strings(&self.note_ids),"config_keys":self.config_keys,"revlog_ids":self.revlog_ids.iter().map(i64::to_string).collect::<Vec<_>>()},
            "counts":{"decks_created":self.created_decks.len(),"decks_updated":self.deck_ids.len()-self.created_decks.len()-self.deleted_decks.len(),"decks_deleted":self.deleted_decks.len(),"cards_updated":self.card_ids.len()-self.deleted_cards.len(),"cards_deleted":self.deleted_cards.len(),"notes_deleted":self.deleted_notes.len(),"config_deleted":self.deleted_config,"config_updated":self.config_keys.len()-self.deleted_config,"review_logs_added":self.revlog_ids.len()},
            "losses":{"decks":self.deleted_decks.len(),"cards":self.deleted_cards.len(),"notes":self.deleted_notes.len(),"review_history":0,"scheduling_reset_card_ids":strings(&self.reset_cards),"memory_cleared_card_ids":strings(&self.memory_cleared),"repetitions":self.repetitions_lost,"lapses":self.lapses_lost},
            "readback":{"decks":decks,"cards":cards,"deleted_deck_ids":strings(&self.deleted_decks),"deleted_card_ids":strings(&self.deleted_cards),"deleted_note_ids":strings(&self.deleted_notes)}});
        if let Some(f) = &self.filtered {
            let members = decks::filtered_member_ids(c,f.deck_id.ok_or_else(unsupported)?)?;
            let members = members.into_iter().collect::<BTreeSet<_>>();
            result["filtered"] = json!({"released":f.released,"gathered":f.gathered,
                "membership_count":members.len(),"membership_sha256":identity_digest(&members),
                "affected_card_count":self.card_ids.len(),"affected_cards_sha256":identity_digest(&self.card_ids),
                "sampled":sampled,"card_sample_limit":FILTERED_SAMPLE});
        }
        // Preserve complete small readbacks only when the outer journal
        // preview and receipt will also fit the public result budget.
        if self.filtered.is_some() && !sampled && super::size(&result)? > result_limit {
            return self.result_mode(c,true,read_cards);
        }
        Ok(result)
    }
}

// Identity only, independent of sample size and card payload: domain separator,
// u64 little-endian count, then ascending signed-i64 little-endian card IDs.
fn identity_digest(ids: &BTreeSet<i64>) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"meguri.filtered.card-identities.v1\0");
    hash.update((ids.len() as u64).to_le_bytes());
    for id in ids { hash.update(id.to_le_bytes()); }
    hash.finalize().iter().map(|b|format!("{b:02x}")).collect()
}
