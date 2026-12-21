// SPDX-License-Identifier: MIT
//! Bounded note-domain actions. The management framework owns authority, raw
//! duplicate-member rejection, frozen plans, rollback and durable publication.
//! Every entry here runs inside its writer, and saves collection stamps once.
use super::*;
use super::{read, browse::siblings, write::{self, Stamps}};
use super::management::summary;
use regex::Regex;
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use unicase::UniCase;
use unicode_normalization::UnicodeNormalization;

mod empty_cards;
#[cfg(test)] mod large_tests;

const MAX_NOTES: usize = 50;
const MAX_NEW_NOTES: usize = 1000;
const MAX_CARDS: usize = 2048;
const MAX_DUPLICATE_CANDIDATES: usize = 200;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize="T: Deserialize<'de>"))]
struct Notes<T> { #[serde(deserialize_with="object_items")] notes: Vec<T> }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateNotes {
    #[serde(deserialize_with="object_items")] notes: Vec<CreateInput>,
    #[serde(default)] readback: summary::Readback,
}

// Serde's derived struct decoder also accepts positional arrays. Every nested
// proposal/target/row is an object on the wire, even when its members are valid.
fn object_items<'de, D, T>(d: D) -> std::result::Result<Vec<T>, D::Error>
where D: serde::Deserializer<'de>, T: Deserialize<'de> {
    struct Object<T>(T);
    impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
            struct Map<T>(std::marker::PhantomData<T>);
            impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Map<T> {
                type Value = Object<T>;
                fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("an object") }
                fn visit_map<M: serde::de::MapAccess<'de>>(self, map: M) -> std::result::Result<Self::Value, M::Error> {
                    T::deserialize(serde::de::value::MapAccessDeserializer::new(map)).map(Object)
                }
            }
            d.deserialize_map(Map(std::marker::PhantomData))
        }
    }
    Vec::<Object<T>>::deserialize(d).map(|items|items.into_iter().map(|item|item.0).collect())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Target { note_id: String, revision: String }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteTarget { note_id: String, revision: String, card_ids: Vec<String> }
#[derive(Deserialize)]
#[serde(tag="mode", rename_all="snake_case", deny_unknown_fields)]
enum ReplacementTarget { AllFields, Tags, Field { name: String } }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replace {
    #[serde(deserialize_with="object_items")] notes: Vec<Target>,
    find: String, replacement: String,
    regular_expression: bool, match_case: bool, target: ReplacementTarget,
}
#[derive(Deserialize)]
#[serde(rename_all="snake_case")]
enum TagMode { Apply, Remove }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tags { mode: TagMode, #[serde(deserialize_with="object_items")] notes: Vec<Target>, tags: Vec<String> }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportRow { values: Fields, tags: Vec<String> }
#[derive(Deserialize)]
#[serde(rename_all="snake_case")]
enum DuplicatePolicy { Allow, Reject, Skip }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Import {
    deck_id: String, note_type_id: String, field_mapping: Fields,
    #[serde(deserialize_with="object_items")] rows: Vec<ImportRow>,
    duplicate_policy: DuplicatePolicy,
    #[serde(default)] readback: summary::Readback,
}
#[derive(Deserialize)]
#[serde(rename_all="snake_case")]
enum MergeTags { KeepSurvivor, Union }
#[derive(Deserialize)]
#[serde(rename_all="snake_case")]
enum MergeCards { KeepSurvivorDiscardSources }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Merge {
    #[serde(deserialize_with="object_items")] notes: Vec<DeleteTarget>,
    survivor_note_id: String, field_sources: Fields,
    tags: MergeTags, cards: MergeCards,
}

fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}
fn text() -> Value { json!({"type":"string"}) }
fn id_schema() -> Value { json!({"type":"string","pattern":"^[0-9]{1,19}$","maxLength":19}) }
fn revision_schema() -> Value { json!({"type":"string","minLength":1,"maxLength":128}) }
fn fields_schema() -> Value { json!({"type":"object","maxProperties":MAX_FIELDS,"additionalProperties":{"type":"string"}}) }
fn tags_schema() -> Value { json!({"type":"array","maxItems":MAX_TAGS,"items":{"type":"string","maxLength":1024}}) }
fn list(item: Value) -> Value { json!({"type":"array","minItems":1,"maxItems":MAX_NOTES,"items":item}) }
fn new_list(item: Value) -> Value { let mut schema=list(item); schema["maxItems"]=json!(MAX_NEW_NOTES); schema }
fn target_schema(cards: bool) -> Value {
    if cards {
        object(json!({"note_id":id_schema(),"revision":revision_schema(),"card_ids":{"type":"array","maxItems":MAX_CARDS,"uniqueItems":true,"items":id_schema()}}), &["note_id","revision","card_ids"])
    } else { object(json!({"note_id":id_schema(),"revision":revision_schema()}), &["note_id","revision"]) }
}
fn edit_schema() -> Value {
    let mut schema=object(json!({"note_id":id_schema(),"revision":revision_schema(),"fields":fields_schema(),"add_tags":tags_schema(),"remove_tags":tags_schema()}), &["note_id","revision"]);
    schema["anyOf"]=json!([{"required":["fields"]},{"required":["add_tags"]},{"required":["remove_tags"]}]);
    schema
}
fn merge_targets_schema() -> Value { let mut schema=list(target_schema(true)); schema["minItems"]=json!(2); schema }
fn create_schema() -> Value {
    object(json!({"deck_id":id_schema(),"note_type_id":id_schema(),"fields":fields_schema(),"tags":tags_schema()}), &["deck_id","note_type_id","fields"])
}
pub(super) fn descriptors() -> Vec<(&'static str, &'static str, Value)> {
    vec![
        ("create_notes", "Create 1–1000 notes atomically; at most 2048 affected cards, 2 MiB of note work and the request/result/journal byte limits. Existing cards are preserved. By default, above 50 created notes, readback omits only derived added_at/edited_at timestamps; all fields, tags, revisions and card IDs remain. Optional readback:summary returns exact counts, losses and bounded ID samples with ordered replay evidence; the frozen plan automatically carries this choice through apply_changes, receipts and retries.", object(json!({"notes":new_list(create_schema()),"readback":summary::schema()}), &["notes"])),
        ("edit_notes", "Patch 1–50 revision-checked notes atomically; at most 2048 affected cards and 2 MiB of note work.", object(json!({"notes":list(edit_schema())}), &["notes"])),
        ("delete_notes", "Delete 1–50 revision-checked notes and their exact supplied sibling sets (at most 2048 cards). Preserve review history and write graves.", object(json!({"notes":list(target_schema(true))}), &["notes"])),
        ("find_and_replace", "Replace literal or regex text in explicit revision-checked notes, fields or tags; 50 notes, 2048 cards, 2 MiB of note work and replacement work, 16 KiB find text, 64 KiB replacement, and at most 256 capture references.", object(json!({"notes":list(target_schema(false)),"find":text(),"replacement":text(),"regular_expression":{"type":"boolean"},"match_case":{"type":"boolean"},"target":{"oneOf":[object(json!({"mode":{"const":"all_fields"}}), &["mode"]),object(json!({"mode":{"const":"tags"}}), &["mode"]),object(json!({"mode":{"const":"field"},"name":{"type":"string","minLength":1,"maxLength":1024}}), &["mode","name"])]}}), &["notes","find","replacement","regular_expression","match_case","target"])),
        ("generate_cards", "Generate required missing card ordinals for 1–50 revision-checked notes; preserve existing cards, at most 2048 affected cards and 2 MiB of note work.", object(json!({"notes":list(target_schema(false))}), &["notes"])),
        ("manage_empty_cards", "Preview removal of cards no longer required by current generation rules in 1–50 distinct explicit notes, including malformed or static-only fronts and obsolete cloze ordinals. Preserve required cards; keep_notes defaults to true and preserves the lowest ordinal then ID when all siblings are empty. keep_notes:false can delete notes with nonblank fields when their last card is removed: inspect reported losses before apply. Reports every empty, kept and deleted sibling, last-card note losses and scheduling losses. At most 2048 inspected cards and 2 MiB of note work. Only apply_changes commits; deletions require safety recovery.", empty_cards::schema()),
        ("import_notes", "Import 1–1000 structured rows with explicit source-column to field mapping. Duplicate policy allow, reject or skip compares the first field within the note type; at most 200 checksum candidates per row, 2048 cards, 2 MiB of note work and the request/result/journal byte limits. By default, above 50 created notes, readback omits only derived added_at/edited_at timestamps; all fields, tags, revisions and card IDs remain. Optional readback:summary returns exact created/skipped counts, losses and bounded ID samples with ordered replay evidence; the frozen plan automatically carries this choice through apply_changes, receipts and retries. No CSV or updates.", object(json!({"deck_id":id_schema(),"note_type_id":id_schema(),"field_mapping":fields_schema(),"rows":new_list(object(json!({"values":fields_schema(),"tags":tags_schema()}), &["values","tags"])),"duplicate_policy":{"enum":["allow","reject","skip"]},"readback":summary::schema()}), &["deck_id","note_type_id","field_mapping","rows","duplicate_policy"])),
        ("manage_tags", "Apply tags or remove tags and their descendants from 1–50 explicit revision-checked notes; 2048 cards and 2 MiB of note work. Registry rename, move, merge, delete and clear-unused are unavailable.", object(json!({"mode":{"enum":["apply","remove"]},"notes":list(target_schema(false)),"tags":tags_schema()}), &["mode","notes","tags"])),
        ("merge_notes", "Merge 2–50 same-type notes with an explicit survivor, source for every field, tag choice and discard-source-card choice. Preserve survivor cards and all review history; report discarded values and cards. At most 2048 cards and 2 MiB of note work.", object(json!({"notes":merge_targets_schema(),"survivor_note_id":id_schema(),"field_sources":fields_schema(),"tags":{"enum":["keep_survivor","union"]},"cards":{"enum":["keep_survivor_discard_sources"]}}), &["notes","survivor_note_id","field_sources","tags","cards"])),
    ]
}

fn parse<T: serde::de::DeserializeOwned>(v: &Value) -> Result<T> {
    // Raw duplicate object members must be rejected before Value construction
    // by the framework. At this boundary all modes also forbid explicit null.
    fn has_null(v: &Value) -> bool {
        match v { Value::Null=>true, Value::Array(a)=>a.iter().any(has_null), Value::Object(o)=>o.values().any(has_null), _=>false }
    }
    input::bounded_input(v)?;
    if !v.is_object() || has_null(v) { return Err(invalid()); }
    serde_json::from_value(v.clone()).map_err(|_|invalid())
}
fn count(n: usize) -> Result<()> { if n==0 || n>MAX_NOTES { Err(invalid()) } else { Ok(()) } }
fn new_count(n: usize) -> Result<()> { if n==0 || n>MAX_NEW_NOTES { Err(invalid()) } else { Ok(()) } }
fn ids<'a>(items: impl IntoIterator<Item=&'a str>, max: usize) -> Result<Vec<i64>> {
    let mut seen=BTreeSet::new(); let mut out=Vec::new();
    for value in items {
        let id=input::id(value)?;
        if !seen.insert(id) || out.len()==max { return Err(invalid()); }
        out.push(id);
    }
    Ok(out)
}
#[derive(Default)]
struct Budget { bytes: usize, cards: usize }
impl Budget {
    fn note(&mut self, n: &read::StoredNote) -> Result<()> {
        self.bytes=self.bytes.checked_add(n.fields.len()+n.tags.len()).ok_or_else(too_large)?;
        if self.bytes>MAX_PAGE_WORK_BYTES { return Err(Error::too_large(self.bytes as u64,MAX_PAGE_WORK_BYTES as u64,"bytes")); } Ok(())
    }
    fn cards(&mut self, n: usize) -> Result<()> {
        self.cards=self.cards.checked_add(n).ok_or_else(too_large)?;
        if self.cards>MAX_CARDS { return Err(Error::too_large(self.cards as u64,MAX_CARDS as u64,"rows")); } Ok(())
    }
}
fn checked(backend: &Backend, c: &Connection, ctx: &Context, id: &str, revision: &str, budget: &mut Budget) -> Result<read::StoredNote> {
    let id=input::id(id)?;
    if revision.is_empty() || revision.len()>128 { return Err(invalid()); }
    let n=read::stored_note(c,id)?.ok_or_else(conflict)?;
    budget.note(&n)?;
    let nt=read::notetype(c,n.mid)?;
    let current=backend.revision(ctx,&read::revision_state(n.state.clone(),&nt))?;
    if !crypto::same_digest(current.as_bytes(),revision.as_bytes()) { return Err(conflict()); }
    Ok(n)
}
fn check_targets(backend: &Backend,c: &Connection,ctx: &Context,targets: &[Target],budget: &mut Budget) -> Result<Vec<read::StoredNote>> {
    count(targets.len())?; ids(targets.iter().map(|n|n.note_id.as_str()),MAX_NOTES)?;
    targets.iter().map(|t|checked(backend,c,ctx,&t.note_id,&t.revision,budget)).collect()
}
fn check_deletes(backend: &Backend,c: &Connection,ctx: &Context,targets: &[DeleteTarget],budget: &mut Budget) -> Result<Vec<read::StoredNote>> {
    count(targets.len())?; ids(targets.iter().map(|n|n.note_id.as_str()),MAX_NOTES)?;
    targets.iter().map(|t| {
        let n=checked(backend,c,ctx,&t.note_id,&t.revision,budget)?;
        let actual=siblings(c,n.id)?;
        budget.cards(actual.len())?;
        let supplied=ids(t.card_ids.iter().map(String::as_str),MAX_CARDS)?.into_iter().collect::<BTreeSet<_>>();
        let live=actual.iter().map(|s|input::id(s)).collect::<Result<BTreeSet<_>>>()?;
        if supplied!=live { return Err(conflict()); }
        Ok(n)
    }).collect()
}
// All helpers see the same instant, but consume the framework's frozen entropy
// stream normally. No private randomness, wall clock or counters live here.
struct At<'a, R> { runtime: &'a R, now: i64 }
impl<R: WriteRuntime> WriteRuntime for At<'_,R> {
    fn now_millis(&self) -> Result<i64> { Ok(self.now) }
    fn guid_random_u64(&self) -> Result<u64> { self.runtime.guid_random_u64() }
    fn random_position(&self,counter: u32) -> Result<u32> { self.runtime.random_position(counter) }
}
#[derive(Default)]
struct Outcome {
    changed: usize, unchanged: usize, created: usize,
    affected: Vec<String>, affected_cards: Vec<String>, generated: Vec<String>, deleted_cards: Vec<String>, deleted_notes: Vec<String>,
    registered: usize, response_bytes: usize, readback: Vec<Value>, rows: Vec<Value>, discarded: Vec<Value>, discarded_tags: Vec<Value>,
    summary: bool, input_rows: Option<usize>, evidence: summary::Evidence,
}
impl Outcome {
    fn read_note(&mut self,backend: &Backend,c: &Connection,ctx: &Context,id: i64) -> Result<()> {
        let n=read::stored_note(c,id)?.ok_or_else(unsupported)?;
        let nt=read::notetype(c,n.mid)?;
        self.push_readback(json!({"note":backend.note_result(ctx,&n,&nt)?,"card_ids":siblings(c,id)?}))
    }
    // Default large creation readbacks retain every normalized field/tag and identity.
    // Only the two display timestamps (derived from ID/mod) are omitted. Decide
    // from the actual created count, so mostly-skipped imports stay unchanged.
    fn read_created(&mut self,backend: &Backend,c: &Connection,ctx: &Context) -> Result<()> {
        let compact=self.created>MAX_NOTES;
        for index in 0..self.affected.len() {
            let id=input::id(&self.affected[index])?;
            let n=read::stored_note(c,id)?.ok_or_else(unsupported)?;
            let nt=read::notetype(c,n.mid)?;
            let mut note=serde_json::to_value(backend.note_result(ctx,&n,&nt)?).map_err(|_|unsupported())?;
            if compact {
                let note=note.as_object_mut().ok_or_else(unsupported)?;
                note.remove("added_at"); note.remove("edited_at");
            }
            self.push_readback(json!({"note":note,"card_ids":siblings(c,id)?}))?;
        }
        Ok(())
    }
    fn charge_response(&mut self,value: &Value) -> Result<()> {
        // Serialize each entry once instead of repeatedly serializing growing
        // arrays. Include commas and the four arrays' brackets conservatively.
        let next=self.response_bytes.checked_add(size(value)?+1).ok_or_else(too_large)?;
        if next+8>MAX_RESULT_BYTES-TOKEN_RESERVE { return Err(too_large()); }
        self.response_bytes=next; Ok(())
    }
    fn push_readback(&mut self,value: Value) -> Result<()> {
        if self.summary { return self.evidence.push("readback",&value); }
        self.charge_response(&value)?;
        if self.response_bytes+8+size(&self.discarded)?+size(&self.discarded_tags)?>MAX_RESULT_BYTES-TOKEN_RESERVE { return Err(too_large()); }
        self.readback.push(value); Ok(())
    }
    fn row(&mut self,value: Value) -> Result<()> {
        if self.summary { return self.evidence.push("row",&value); }
        // Skipped rows also consume result space, even with no note readback.
        self.charge_response(&value)?; self.rows.push(value); Ok(())
    }
    fn generated(&mut self,c: &Connection,id: i64,before: &[String],budget: &mut Budget) -> Result<()> {
        let after=siblings(c,id)?; budget.cards(after.len())?;
        let generated=after.into_iter().filter(|id|!before.contains(id)).collect::<Vec<_>>();
        self.affected_cards.extend_from_slice(&generated); self.generated.extend(generated); Ok(())
    }
    fn finish(mut self,c: &Connection,stamps: Option<Stamps>) -> Result<Value> {
        if self.summary {
            self.evidence.push("identities",&(&self.affected,&self.affected_cards,&self.generated))?;
            let mut counts=json!({"notes_created":self.created,"notes_changed":self.changed,"notes_unchanged":self.unchanged,
                "affected_notes":self.affected.len(),"affected_cards":self.affected_cards.len(),"cards_generated":self.generated.len(),
                "notes_deleted":0,"cards_deleted":0,"tags_registered":self.registered});
            if let Some(rows)=self.input_rows {
                counts["input_rows"]=json!(rows); counts["rows_created"]=json!(self.created); counts["rows_skipped"]=json!(self.unchanged);
            }
            let result=json!({"changed":self.changed,"unchanged":self.unchanged,
                "affected":{"note_ids_sample":self.affected.iter().take(summary::SAMPLE_IDS).collect::<Vec<_>>(),
                    "card_ids_sample":self.affected_cards.iter().take(summary::SAMPLE_IDS).collect::<Vec<_>>(),"tags_registered":self.registered},
                "counts":counts,
                "losses":{"discarded_fields":[],"discarded_tags":[],"cards":0,"scheduling_card_ids":[],"review_history_deleted":0},
                "readback":{"mode":"summary","digest":self.evidence.digest()?}});
            Backend::result_json(&result)?;
            if let Some(stamps)=stamps { stamps.save(c)?; }
            return Ok(result);
        }
        let result=json!({"changed":self.changed,"unchanged":self.unchanged,
            "affected_note_ids":self.affected,"affected_card_ids":self.affected_cards,
            "generated_card_ids":self.generated,"deleted_note_ids":self.deleted_notes,"deleted_card_ids":self.deleted_cards,
            "counts":{"notes_created":self.created,"notes_changed":self.changed,"notes_unchanged":self.unchanged,"cards_generated":self.generated.len(),"notes_deleted":self.deleted_notes.len(),"cards_deleted":self.deleted_cards.len(),"tags_registered":self.registered},
            "losses":{"discarded_fields":self.discarded,"discarded_tags":self.discarded_tags,"cards":self.deleted_cards.len(),"scheduling_card_ids":self.deleted_cards,"review_history_deleted":0},
            "readback":self.readback,"rows":self.rows});
        Backend::result_json(&result)?;
        if let Some(stamps)=stamps { stamps.save(c)?; }
        Ok(result)
    }
}
fn delete(c: &Connection,id: i64,cards: &[String],stamps: &Stamps,out: &mut Outcome) -> Result<()> {
    for card in cards {
        browse::record_local_grave(c,input::id(card)?,0,stamps.usn)?;
    }
    browse::record_local_grave(c,id,1,stamps.usn)?;
    c.execute("DELETE FROM cards WHERE nid=?1",[id]).map_err(sql_error)?;
    c.execute("DELETE FROM notes WHERE id=?1",[id]).map_err(sql_error)?;
    out.affected_cards.extend_from_slice(cards); out.deleted_cards.extend_from_slice(cards); out.deleted_notes.push(id.to_string());
    out.affected.push(id.to_string()); out.changed+=1;
    out.push_readback(json!({"note_id":id.to_string(),"deleted":true,"card_ids":cards}))?;
    Ok(())
}

pub(super) fn execute(backend: &Backend,c: &Connection,ctx: &Context,name: &str,args: &Value,runtime: &impl WriteRuntime) -> Result<Value> {
    #[cfg(not(target_arch="wasm32"))]
    if c.is_autocommit() { return Err(unsupported()); }
    if !matches!(name,"create_notes"|"edit_notes"|"delete_notes"|"find_and_replace"|"generate_cards"|"manage_empty_cards"|"import_notes"|"manage_tags"|"merge_notes") { return Err(Error::new("unknown_tool")); }
    let runtime=At { runtime,now:runtime.now_millis()? };
    if name=="manage_empty_cards" { return empty_cards::execute(backend,c,ctx,parse(args)?,&runtime); }
    let mut out=Outcome::default(); let mut budget=Budget::default(); let mut saved=None;
    match name {
        "create_notes" => {
            let input: CreateNotes=parse(args)?; new_count(input.notes.len())?;
            out.summary=input.readback==summary::Readback::Summary;
            // Validate every proposal's live dependencies before the first insert.
            for n in &input.notes {
                let did=input::id(&n.deck_id)?; let mid=input::id(&n.note_type_id)?;
                if !read::deck(c,did)?.is_some_and(|d|matches!(&d.kind.kind,meguri_model::proto::deck::DeckKind::Normal(_))) { return Err(invalid()); }
                if !c.query_row("SELECT EXISTS(SELECT 1 FROM notetypes WHERE id=?1)",[mid],|r|r.get::<_,bool>(0)).map_err(sql_error)? { return Err(invalid()); }
                let nt=read::notetype(c,mid)?; generation::validate_type(&nt)?;
                write::patch_fields(c,&nt,None,&n.fields,&[])?;
                write::canonical_tags(c,n.tags.as_deref().unwrap_or(&[]))?;
            }
            for n in &input.notes {
                let (r,s,registered)=backend.create_note_in_transaction(c,ctx,n,&runtime,&[])?;
                let id=input::id(&r.note_id)?; let stored=read::stored_note(c,id)?.ok_or_else(unsupported)?; budget.note(&stored)?;
                out.registered+=registered; out.created+=1;
                out.generated(c,id,&[],&mut budget)?; out.affected.push(r.note_id); out.changed+=1;
                saved=Some(s);
            }
            out.read_created(backend,c,ctx)?;
        },
        "edit_notes" => {
            let input: Notes<EditInput>=parse(args)?; count(input.notes.len())?;
            ids(input.notes.iter().map(|n|n.note_id.as_str()),MAX_NOTES)?;
            for n in &input.notes {
                let note=checked(backend,c,ctx,&n.note_id,&n.revision,&mut budget)?;
                let nt=read::notetype(c,note.mid)?;
                if n.fields.is_none() && n.add_tags.is_none() && n.remove_tags.is_none() { return Err(invalid()); }
                write::patch_fields(c,&nt,Some(&note.fields),n.fields.as_ref().unwrap_or(&Fields::default()),&[])?;
                write::edit_tags(c,&note.tags,n.add_tags.as_deref(),n.remove_tags.as_deref())?;
            }
            for n in &input.notes {
                let id=input::id(&n.note_id)?; let before=siblings(c,id)?;
                let (_,stamps,registered)=backend.edit_note_in_transaction(c,ctx,n,&runtime,&[])?;
                out.registered+=registered;
                out.generated(c,id,&before,&mut budget)?;
                if let Some(s)=stamps { out.changed+=1; out.affected.push(id.to_string()); saved=Some(s); } else { out.unchanged+=1; }
                out.read_note(backend,c,ctx,id)?;
            }
        },
        "delete_notes" => {
            let input: Notes<DeleteTarget>=parse(args)?;
            let notes=check_deletes(backend,c,ctx,&input.notes,&mut budget)?;
            let stamps=Stamps::read(c,runtime.now)?;
            for n in notes { delete(c,n.id,&siblings(c,n.id)?,&stamps,&mut out)?; }
            saved=Some(stamps);
        },
        "generate_cards" => {
            let input: Notes<Target>=parse(args)?;
            let notes=check_targets(backend,c,ctx,&input.notes,&mut budget)?;
            let stamps=Stamps::read(c,runtime.now)?;
            for n in notes {
                let nt=read::notetype(c,n.mid)?; generation::validate_type(&nt)?;
                let before=siblings(c,n.id)?; let old=out.generated.len();
                generation::generate(c,n.id,&nt,&n.fields,&n.tags,None,runtime.now,stamps.usn,&runtime)?;
                out.generated(c,n.id,&before,&mut budget)?;
                if out.generated.len()>old { out.changed+=1; out.affected.push(n.id.to_string()); } else { out.unchanged+=1; }
                out.read_note(backend,c,ctx,n.id)?;
            }
            if out.changed>0 { saved=Some(stamps); }
        },
        "find_and_replace" => replace(backend,c,ctx,parse(args)?,&runtime,&mut budget,&mut out,&mut saved)?,
        "import_notes" => import(backend,c,ctx,parse(args)?,&runtime,&mut budget,&mut out,&mut saved)?,
        "manage_tags" => tags(backend,c,ctx,parse(args)?,&runtime,&mut budget,&mut out,&mut saved)?,
        "merge_notes" => merge(backend,c,ctx,parse(args)?,&runtime,&mut budget,&mut out,&mut saved)?,
        _ => unreachable!(),
    }
    out.finish(c,saved)
}

#[allow(clippy::too_many_arguments)]
fn replace(backend: &Backend,c: &Connection,ctx: &Context,input: Replace,runtime: &At<'_,impl WriteRuntime>,budget: &mut Budget,out: &mut Outcome,saved: &mut Option<Stamps>) -> Result<()> {
    let mut notes=check_targets(backend,c,ctx,&input.notes,budget)?;
    if input.find.len()>16*1024 || input.replacement.len()>64*1024 { return Err(invalid()); }
    let in_tags=matches!(&input.target,ReplacementTarget::Tags);
    if in_tags && input.replacement.contains([' ','\u{3000}']) { return Err(invalid()); }
    if let ReplacementTarget::Field { name }=&input.target {
        if name.is_empty() || name.len()>1024 { return Err(invalid()); }
    }
    let pattern=if input.regular_expression { input.find.clone() } else { regex::escape(&input.find) };
    let pattern=if input.match_case {pattern} else {format!("(?i){pattern}")};
    let pattern=if !in_tags && write::config(c,"normalize_note_text")?.and_then(|v|v.as_bool()).unwrap_or(true) { pattern.nfc().collect::<String>() } else {pattern};
    let regex=Regex::new(&pattern).map_err(|_|invalid())?;
    let stamps=Stamps::read(c,runtime.now)?;
    if in_tags { notes.sort_by_key(|n|n.id); } else { notes.sort_by_key(|n|(n.mid,n.id)); }
    let mut results=BTreeMap::new();
    let mut generated_by_note=BTreeMap::new();
    let parts=if input.regular_expression { replacement_parts(&regex,&input.replacement)? } else {vec![ReplacementPart::Literal(&input.replacement)]};
    let replacement_work=std::cell::Cell::new(0usize);
    charge_work(&replacement_work,input.replacement.len())?;
    for n in notes {
        let mut matched=false;
        let apply=|old: &str,matched: &mut bool| -> Result<String> {
            // Construct replacements incrementally: replace_all can otherwise
            // allocate an unbounded product before a post-hoc size check.
            let mut result=String::new(); let mut at=0;
            let mut matches=regex.captures_iter(old);
            loop {
                // A leftmost search can inspect the whole remaining suffix.
                // Charge before next(), including the final failed search, so
                // repeated searches cannot do quadratic unaccounted work.
                charge_work(&replacement_work,old.len()-at+1)?;
                let Some(captures)=matches.next() else { break; };
                *matched=true;
                let m=captures.get(0).ok_or_else(unsupported)?;
                append(&mut result,&old[at..m.start()])?;
                charge_work(&replacement_work,parts.len().max(1))?;
                for part in &parts {
                    let value=match part {
                        ReplacementPart::Literal(value)=>*value,
                        ReplacementPart::Capture(index)=>index.and_then(|i|captures.get(i)).map(|m|m.as_str()).unwrap_or(""),
                    };
                    charge_work(&replacement_work,value.len())?;
                    append(&mut result,value)?;
                }
                at=m.end();
            }
            append(&mut result,&old[at..])?; Ok(result)
        };
        let nt=read::notetype(c,n.mid)?;
        let (fields,tags,registered)=if in_tags {
            let mut names=Vec::new();
            for tag in read::tag_list(&n.tags) { names.push(apply(&tag,&mut matched)?); }
            if !matched { (n.fields.clone(),n.tags.clone(),vec![]) }
            else { let (tags,registered)=write::canonical_tags(c,&names)?; (n.fields.clone(),tags,registered) }
        } else {
            let values=n.fields.split('\u{1f}').collect::<Vec<_>>();
            let selected=match &input.target {
                ReplacementTarget::AllFields=>None,
                ReplacementTarget::Field { name }=> {
                    match nt.fields.iter().position(|f|UniCase::new(f.name.as_str())==UniCase::new(name.as_str())) {
                        Some(i)=>Some(i), None=> { results.insert(n.id,false); continue; },
                    }
                },
                ReplacementTarget::Tags=>unreachable!(),
            };
            let mut replaced=Vec::new();
            for (i,value) in values.iter().enumerate() {
                replaced.push(if selected.is_none_or(|selected|i==selected) { apply(value,&mut matched)? } else { (*value).to_owned() });
            }
            if matched && values.len()!=nt.fields.len() { return Err(unsupported()); }
            if matched { for value in &mut replaced { *value=write::normalized(c,value)?; } }
            let fields=replaced.join("\u{1f}");
            if fields.len()>MAX_RECORD_BYTES { return Err(too_large()); }
            let tags=if matched { join_tags(&read::tag_list(&n.tags)) } else {n.tags.clone()};
            (fields,tags,vec![])
        };
        // F6 compares fields only. An equal replacement must not canonicalize
        // tag spacing or generate cards as a side effect.
        let changed=matched && if in_tags {tags!=n.tags} else {fields!=n.fields};
        results.insert(n.id,changed);
        if !changed { continue; }
        if in_tags {
            c.execute("UPDATE notes SET tags=?1,mod=?2,usn=?3 WHERE id=?4",params![tags,stamps.seconds,stamps.usn,n.id]).map_err(sql_error)?;
            out.registered+=write::register_tags(c,&registered,stamps.usn)?;
        } else {
            generation::validate_type(&nt)?;
            let derived=super::super::notes::derive_saved_values(&fields,nt.config.sort_field_idx as usize);
            let before=siblings(c,n.id)?;
            c.execute("UPDATE notes SET flds=?1,tags=?2,sfld=?3,csum=?4,mod=?5,usn=?6 WHERE id=?7",params![fields,tags,derived.sort_field,derived.checksum,stamps.seconds,stamps.usn,n.id]).map_err(sql_error)?;
            generation::generate(c,n.id,&nt,&fields,&tags,None,runtime.now,stamps.usn,runtime)?;
            // Account at the output pass, after restoring input order.
            generated_by_note.insert(n.id,siblings(c,n.id)?.into_iter().filter(|id|!before.contains(id)).collect::<Vec<_>>());
        }
    }
    for target in &input.notes {
        let id=input::id(&target.note_id)?;
        budget.cards(siblings(c,id)?.len())?;
        let generated=generated_by_note.remove(&id).unwrap_or_default();
        out.affected_cards.extend_from_slice(&generated); out.generated.extend(generated);
        if *results.get(&id).ok_or_else(unsupported)? { out.changed+=1; out.affected.push(id.to_string()); }
        else { out.unchanged+=1; }
        out.read_note(backend,c,ctx,id)?;
    }
    if out.changed>0 { *saved=Some(stamps); }
    Ok(())
}
enum ReplacementPart<'a> { Literal(&'a str), Capture(Option<usize>) }
fn replacement_parts<'a>(regex: &Regex, text: &'a str) -> Result<Vec<ReplacementPart<'a>>> {
    let mut parts=Vec::new(); let mut at=0; let mut references=0;
    while at<text.len() {
        let Some(offset)=text[at..].find('$') else { parts.push(ReplacementPart::Literal(&text[at..])); break; };
        let dollar=at+offset;
        if dollar>at { parts.push(ReplacementPart::Literal(&text[at..dollar])); }
        let tail=&text[dollar+1..];
        if tail.starts_with('$') { parts.push(ReplacementPart::Literal("$")); at=dollar+2; continue; }
        let reference=if let Some(braced)=tail.strip_prefix('{') {
            braced.find('}').map(|end|(&braced[..end],dollar+end+3))
        } else {
            let end=tail.bytes().take_while(|b|b.is_ascii_alphanumeric() || *b==b'_').count();
            (end>0).then_some((&tail[..end],dollar+1+end))
        };
        if let Some((name,end))=reference {
            references+=1;
            if references>MAX_FIELDS { return Err(too_large()); }
            let index=match name.parse::<u64>() {
                Ok(index)=>usize::try_from(index).ok().filter(|i|*i<regex.captures_len()),
                Err(_)=>regex.capture_names().position(|candidate|candidate==Some(name)),
            };
            parts.push(ReplacementPart::Capture(index)); at=end;
        } else { parts.push(ReplacementPart::Literal("$")); at=dollar+1; }
    }
    Ok(parts)
}
fn charge_work(work: &std::cell::Cell<usize>, bytes: usize) -> Result<()> {
    let next=work.get().checked_add(bytes).ok_or_else(too_large)?;
    if next>MAX_PAGE_WORK_BYTES { return Err(too_large()); }
    work.set(next); Ok(())
}
fn append(out: &mut String,value: &str) -> Result<()> {
    if out.len().checked_add(value.len()).ok_or_else(too_large)?>MAX_RECORD_BYTES { return Err(too_large()); }
    out.push_str(value); Ok(())
}
fn join_tags(tags: &[String]) -> String { if tags.is_empty() {String::new()} else {format!(" {} ",tags.join(" "))} }

#[allow(clippy::too_many_arguments)]
fn import(backend: &Backend,c: &Connection,ctx: &Context,input: Import,runtime: &At<'_,impl WriteRuntime>,budget: &mut Budget,out: &mut Outcome,saved: &mut Option<Stamps>) -> Result<()> {
    new_count(input.rows.len())?;
    out.summary=input.readback==summary::Readback::Summary;
    out.input_rows=Some(input.rows.len());
    let mid=input::id(&input.note_type_id)?;
    if !c.query_row("SELECT EXISTS(SELECT 1 FROM notetypes WHERE id=?1)",[mid],|r|r.get::<_,bool>(0)).map_err(sql_error)? { return Err(invalid()); }
    let nt=read::notetype(c,mid)?; generation::validate_type(&nt)?;
    let did=input::id(&input.deck_id)?;
    if !read::deck(c,did)?.is_some_and(|d|matches!(&d.kind.kind,meguri_model::proto::deck::DeckKind::Normal(_))) { return Err(invalid()); }
    if input.field_mapping.0.is_empty() || input.field_mapping.0.len()>MAX_FIELDS { return Err(invalid()); }
    let mut destinations=BTreeSet::new();
    for (column,field) in &input.field_mapping.0 {
        if column.is_empty() || column.len()>1024 || !destinations.insert(field) || !nt.fields.iter().any(|f|f.name==*field) { return Err(invalid()); }
    }
    // Mapping is explicit: require every target field once, every mapped source
    // in each row, and reject unused source columns instead of discarding data.
    if destinations.len()!=nt.fields.len() { return Err(invalid()); }
    let mut proposals=Vec::new();
    for row in input.rows {
        if row.values.0.len()!=input.field_mapping.0.len() { return Err(invalid()); }
        let mut fields=BTreeMap::new();
        for (column,field) in &input.field_mapping.0 { fields.insert(field.clone(),row.values.0.get(column).ok_or_else(invalid)?.clone()); }
        let n=CreateInput { deck_id:input.deck_id.clone(),note_type_id:input.note_type_id.clone(),fields:Fields(fields),tags:Some(row.tags) };
        write::patch_fields(c,&nt,None,&n.fields,&[])?; write::canonical_tags(c,n.tags.as_deref().unwrap_or(&[]))?;
        proposals.push(n);
    }
    for (index,n) in proposals.into_iter().enumerate() {
        let fields=write::patch_fields(c,&nt,None,&n.fields,&[])?;
        let duplicates=if matches!(&input.duplicate_policy,DuplicatePolicy::Allow) {vec![]} else {duplicates(c,mid,&fields,budget)?};
        if !duplicates.is_empty() {
            if matches!(&input.duplicate_policy,DuplicatePolicy::Reject) { return Err(conflict()); }
            out.unchanged+=1; out.row(json!({"index":index,"status":"skipped","duplicate_note_ids":duplicates}))?; continue;
        }
        let (r,stamps,registered)=backend.create_note_in_transaction(c,ctx,&n,runtime,&[])?;
        let id=input::id(&r.note_id)?; budget.note(&read::stored_note(c,id)?.ok_or_else(unsupported)?)?;
        out.registered+=registered; out.created+=1;
        out.generated(c,id,&[],budget)?;
        out.row(json!({"index":index,"status":"created","note_id":r.note_id}))?;
        out.affected.push(r.note_id); out.changed+=1; *saved=Some(stamps);
    }
    out.read_created(backend,c,ctx)?;
    Ok(())
}
fn duplicates(c: &Connection,mid: i64,fields: &str,budget: &mut Budget) -> Result<Vec<String>> {
    let first=fields.split('\u{1f}').next().ok_or_else(invalid)?;
    let derived=super::super::notes::derive_saved_values(first,0);
    let indexed: bool=c.query_row("SELECT count(*)=1 AND min(name)='csum' AND min(coll)='BINARY' FROM pragma_index_xinfo('ix_notes_csum') WHERE key=1",[],|r|r.get::<_,Option<bool>>(0)).map_err(sql_error)?.unwrap_or(false);
    if !indexed { return Err(unsupported()); }
    // Do not filter by mid in SQL: a large collision bucket must hit the work
    // cap even if none of its members belongs to this note type.
    let mut q=c.prepare("SELECT id,mid FROM notes INDEXED BY ix_notes_csum WHERE csum=?1 ORDER BY id LIMIT 201").map_err(sql_error)?;
    let candidates=q.query_map([derived.checksum],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).map_err(sql_error)?.collect::<rusqlite::Result<Vec<_>>>().map_err(sql_error)?;
    if candidates.len()>MAX_DUPLICATE_CANDIDATES { return Err(too_large()); }
    let mut out=Vec::new();
    for (id,kind) in candidates {
        if kind!=mid { continue; }
        let stored=read::stored_note(c,id)?.ok_or_else(unsupported)?; budget.note(&stored)?;
        let value=stored.fields.split('\u{1f}').next().ok_or_else(unsupported)?;
        if super::super::notes::derive_saved_values(value,0).sort_field==derived.sort_field {out.push(id.to_string());}
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn tags(backend: &Backend,c: &Connection,ctx: &Context,input: Tags,runtime: &At<'_,impl WriteRuntime>,budget: &mut Budget,out: &mut Outcome,saved: &mut Option<Stamps>) -> Result<()> {
    let notes=check_targets(backend,c,ctx,&input.notes,budget)?;
    input::tag_inputs(&input.tags)?;
    let stamps=Stamps::read(c,runtime.now)?;
    let names=input.tags.iter().flat_map(|t|t.split([' ','\u{3000}'])).filter(|s|!s.is_empty()).map(str::to_owned).collect::<Vec<_>>();
    if names.len()>MAX_TAGS { return Err(invalid()); }
    let added=if matches!(&input.mode,TagMode::Apply) {
        let (text,pending)=write::canonical_tags(c,&input.tags)?;
        out.registered+=write::register_tags(c,&pending,stamps.usn)?;
        read::tag_list(&text)
    } else { vec![] };
    let remove=if matches!(&input.mode,TagMode::Remove) && !names.is_empty() {
        Some(Regex::new(&format!("(?i)^(?:{})(?:::|$)",names.iter().map(|t|regex::escape(t)).collect::<Vec<_>>().join("|"))).map_err(|_|invalid())?)
    } else { None };
    for n in notes {
        let mut tags=read::tag_list(&n.tags);
        let changed=match &input.mode {
            TagMode::Apply=> {
                let missing=added.iter().filter(|a|!tags.iter().any(|t|UniCase::new(t)==UniCase::new(*a))).cloned().collect::<Vec<_>>();
                if missing.is_empty() { false } else {
                    tags.extend(missing);
                    let mut seen=BTreeSet::new(); tags.retain(|t|seen.insert(UniCase::new(t.clone())));
                    tags.sort_by(|a,b|UniCase::new(a).cmp(&UniCase::new(b))); true
                }
            },
            TagMode::Remove=> {
                let old=tags.len(); tags.retain(|t|!remove.as_ref().is_some_and(|r|r.is_match(t))); old!=tags.len()
            },
        };
        let text=if changed {join_tags(&tags)} else {n.tags.clone()};
        if tags.len()>MAX_TAGS || text.len()+n.fields.len()>MAX_RECORD_BYTES { return Err(too_large()); }
        if changed && text!=n.tags {
            c.execute("UPDATE notes SET tags=?1,mod=?2,usn=?3 WHERE id=?4",params![text,stamps.seconds,stamps.usn,n.id]).map_err(sql_error)?;
            out.changed+=1; out.affected.push(n.id.to_string());
        } else { out.unchanged+=1; }
        budget.cards(siblings(c,n.id)?.len())?;
        out.read_note(backend,c,ctx,n.id)?;
    }
    if out.changed>0 || out.registered>0 { *saved=Some(stamps); }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn merge(backend: &Backend,c: &Connection,ctx: &Context,input: Merge,runtime: &At<'_,impl WriteRuntime>,budget: &mut Budget,out: &mut Outcome,saved: &mut Option<Stamps>) -> Result<()> {
    let notes=check_deletes(backend,c,ctx,&input.notes,budget)?;
    if notes.len()<2 { return Err(invalid()); }
    let survivor_id=input::id(&input.survivor_note_id)?;
    let survivor=notes.iter().find(|n|n.id==survivor_id).ok_or_else(invalid)?;
    if notes.iter().any(|n|n.mid!=survivor.mid) { return Err(invalid()); }
    let nt=read::notetype(c,survivor.mid)?; generation::validate_type(&nt)?;
    if input.field_sources.0.len()!=nt.fields.len() || input.field_sources.0.keys().any(|key|!nt.fields.iter().any(|f|f.name==*key)) { return Err(invalid()); }
    let mut chosen=BTreeMap::new(); let mut fields=BTreeMap::new();
    for (index,f) in nt.fields.iter().enumerate() {
        let source=input::id(input.field_sources.0.get(&f.name).ok_or_else(invalid)?)?;
        let note=notes.iter().find(|n|n.id==source).ok_or_else(invalid)?;
        let values=note.fields.split('\u{1f}').collect::<Vec<_>>();
        if values.len()!=nt.fields.len() { return Err(unsupported()); }
        chosen.insert(f.name.clone(),(source,values[index].to_owned()));
        if source!=survivor_id { fields.insert(f.name.clone(),values[index].to_owned()); }
    }
    for n in &notes {
        let values=n.fields.split('\u{1f}').collect::<Vec<_>>();
        if values.len()!=nt.fields.len() { return Err(unsupported()); }
        let lost=nt.fields.iter().zip(values).filter(|(f,value)|chosen.get(&f.name).is_some_and(|(source,kept)|*source!=n.id && kept.as_str()!=*value)).map(|(f,value)|(f.name.clone(),value.to_owned())).collect::<BTreeMap<_,_>>();
        if !lost.is_empty() { out.discarded.push(json!({"note_id":n.id.to_string(),"fields":lost})); }
        if size(&out.discarded)?>MAX_RESULT_BYTES/2 { return Err(too_large()); }
    }
    if matches!(&input.tags,MergeTags::KeepSurvivor) {
        let kept=read::tag_list(&survivor.tags);
        for n in &notes {
            if n.id==survivor_id { continue; }
            let discarded=read::tag_list(&n.tags).into_iter().filter(|t|!kept.iter().any(|k|UniCase::new(k)==UniCase::new(t))).collect::<Vec<_>>();
            if !discarded.is_empty() { out.discarded_tags.push(json!({"note_id":n.id.to_string(),"tags":discarded})); }
        }
    }
    let tags=match input.tags {
        MergeTags::KeepSurvivor=>None,
        MergeTags::Union=> {
            let mut union=read::tag_list(&survivor.tags).into_iter().map(UniCase::new).collect::<BTreeSet<_>>();
            let mut added=Vec::new();
            for n in &notes {
                if n.id==survivor_id { continue; }
                for tag in read::tag_list(&n.tags) {
                    if union.insert(UniCase::new(tag.clone())) { added.push(tag); }
                    if union.len()>MAX_TAGS { return Err(too_large()); }
                }
            }
            if union.len()>MAX_TAGS { return Err(too_large()); }
            if added.is_empty() {None} else {Some(added)}
        },
    };
    let revision=input.notes.iter().find(|n|input::id(&n.note_id).ok()==Some(survivor_id)).ok_or_else(invalid)?.revision.clone();
    let patch=EditInput {note_id:survivor_id.to_string(),revision,fields:if fields.is_empty() {None} else {Some(Fields(fields))},add_tags:tags,remove_tags:None};
    let before=siblings(c,survivor_id)?;
    let changed=if patch.fields.is_some() || patch.add_tags.is_some() {
        let (_,changed,registered)=backend.edit_note_in_transaction(c,ctx,&patch,runtime,&[])?;
        out.registered+=registered; changed.is_some()
    } else {false};
    // Initial sibling sets were already charged; only new cards add work here.
    let generated=siblings(c,survivor_id)?.into_iter().filter(|id|!before.contains(id)).collect::<Vec<_>>();
    budget.cards(generated.len())?;
    let stamps=Stamps::read(c,runtime.now)?;
    let MergeCards::KeepSurvivorDiscardSources=input.cards;
    for n in &notes {
        if n.id==survivor_id {
            if changed { out.changed+=1; out.affected.push(survivor_id.to_string()); }
            else {out.unchanged+=1;}
            out.affected_cards.extend_from_slice(&generated); out.generated.extend_from_slice(&generated);
            out.read_note(backend,c,ctx,survivor_id)?;
        } else { delete(c,n.id,&siblings(c,n.id)?,&stamps,out)?; }
    }
    *saved=Some(stamps); Ok(())
}

#[cfg(all(test,not(target_arch="wasm32")))]
mod tests {
    use super::*;
    use meguri_model::proto::{ProtoBlob,deck::{DeckCommon,DeckKind,DeckKindMessage,NormalDeck},deck_config::DeckConfigMessage,notetype::{NotetypeConfig,FieldConfig,TemplateConfig}};
    use std::{cell::Cell,os::unix::fs::OpenOptionsExt};

    struct Runtime { now: i64, entropy: Cell<u64> }
    impl WriteRuntime for Runtime {
        fn now_millis(&self) -> Result<i64> { Ok(self.now) }
        fn guid_random_u64(&self) -> Result<u64> { let value=self.entropy.get(); self.entropy.set(value+1); Ok(value) }
        fn random_position(&self,_: u32) -> Result<u32> { panic!("generated fixture uses ordered insertion") }
    }
    struct Fixture { _dir: tempfile::TempDir, c: Connection, backend: Backend, ctx: Context }
    impl Fixture {
        fn new() -> Self {
            let dir=tempfile::tempdir().unwrap(); let path=dir.path().join("generated.anki2");
            std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();
            super::super::super::schema::create_blank(&path,123,456).unwrap();
            let c=super::super::super::schema::open(&path,true).unwrap();
            let common=ProtoBlob::new(DeckCommon::default()).to_bytes().into_owned();
            let mut normal=NormalDeck::default(); normal.config_id=1;
            let kind=ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned();
            c.execute("INSERT INTO decks VALUES(1,'Generated',0,0,?1,?2)",params![common,kind]).unwrap();
            c.execute("INSERT INTO deck_config VALUES(1,'Generated',0,0,?1)",[ProtoBlob::new(DeckConfigMessage::default()).to_bytes().into_owned()]).unwrap();
            c.execute("INSERT INTO notetypes VALUES(10,'Generated',0,0,?1)",[ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned()]).unwrap();
            for (ord,name) in [(0,"Front"),(1,"Back"),(2,"Reverse")] {
                c.execute("INSERT INTO fields VALUES(10,?1,?2,?3)",params![ord,name,ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();
            }
            for (ord,front) in [(0,"{{Front}}"),(1,"{{#Reverse}}{{Back}}{{/Reverse}}")] {
                let mut config=TemplateConfig::default(); config.q_format=front.into();
                c.execute("INSERT INTO templates VALUES(10,?1,?2,0,0,?3)",params![ord,format!("Generated {ord}"),ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
            }
            c.execute("INSERT INTO config VALUES('nextPos',0,0,?1)",[b"1".as_slice()]).unwrap();
            Self { _dir:dir,c,backend:Backend::new([7;32]),ctx:Context {account:"generated".into(),publication:"generated".into()} }
        }
        fn run(&self,name: &str,args: Value,now: i64) -> Result<Value> {
            let tx=self.c.unchecked_transaction().unwrap();
            let result=execute(&self.backend,&tx,&self.ctx,name,&args,&Runtime {now,entropy:Cell::new(100)});
            match result { Ok(value)=> {tx.commit().unwrap();Ok(value)}, Err(e)=>Err(e) }
        }
        fn create(&self,front: &str,reverse: &str,now: i64) -> String {
            self.run("create_notes",json!({"notes":[proposal(front,reverse)]}),now).unwrap()["affected_note_ids"][0].as_str().unwrap().to_owned()
        }
        fn note(&self,id: &str) -> NoteResult {
            let stored=read::stored_note(&self.c,input::id(id).unwrap()).unwrap().unwrap();
            self.backend.note_result(&self.ctx,&stored,&read::notetype(&self.c,stored.mid).unwrap()).unwrap()
        }
        fn target(&self,id: &str) -> Value { json!({"note_id":id,"revision":self.note(id).revision}) }
        fn deletion(&self,id: &str) -> Value { json!({"note_id":id,"revision":self.note(id).revision,"card_ids":siblings(&self.c,input::id(id).unwrap()).unwrap()}) }
        fn stamps(&self) -> (i64,i64) { self.c.query_row("SELECT mod,usn FROM col WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap() }
        fn cards(&self,id: &str) -> Vec<(i64,i64,i64,String)> {
            let mut q=self.c.prepare("SELECT id,ord,due,data FROM cards WHERE nid=?1 ORDER BY id").unwrap();
            let cards=q.query_map([input::id(id).unwrap()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
            cards
        }
    }
    fn proposal(front: &str,reverse: &str) -> Value { json!({"deck_id":"1","note_type_id":"10","fields":{"Front":front,"Back":"answer","Reverse":reverse},"tags":["Generated::tag"]}) }

    #[test]
    fn batch_create_uses_one_stamp_and_native_large_id_positions() {
        let f=Fixture::new(); let now=9_007_199_254_741_011i64;
        let result=f.run("create_notes",json!({"notes":[proposal("cafe\u{301}","yes"),proposal("other","")]}),now).unwrap();
        let first=now.to_string(); let second=(now+1).to_string();
        assert_eq!(result["affected_note_ids"],json!([first,second]));
        assert_eq!(result["counts"]["notes_created"],2); assert_eq!(result["counts"]["cards_generated"],3);
        assert_eq!(result["counts"]["tags_registered"],1);
        assert_eq!(f.note(&first).fields["Front"],"café"); assert_eq!(f.stamps(),(now,1));
        assert_eq!(f.cards(&first).iter().map(|c|c.2).collect::<Vec<_>>(),vec![1,1]); assert_eq!(f.cards(&second)[0].2,2);
        let usns: Vec<i64>=f.c.prepare("SELECT usn FROM notes UNION ALL SELECT usn FROM cards UNION ALL SELECT usn FROM tags").unwrap().query_map([],|r|r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert!(usns.iter().all(|u|*u==0));
        assert!(write::config(&f.c,"curModel").unwrap().is_none());
    }

    #[test]
    fn mixed_edit_preserves_opaque_bytes_existing_cards_and_noop_stamps() {
        let f=Fixture::new(); let a=f.create("a","",1000); let b=f.create("b","",1001);
        f.c.execute("UPDATE notes SET flags=19,data='opaque',flds='a'||char(31)||'é'||char(31) WHERE id=?1",[input::id(&a).unwrap()]).unwrap();
        f.c.execute("UPDATE cards SET data='opaque-card',type=2,queue=2,due=700,reps=9 WHERE nid=?1",[input::id(&a).unwrap()]).unwrap();
        let cards=f.cards(&a); let mut edit=f.target(&a); edit["fields"]=json!({"Front":"changed","Reverse":"yes"});
        let mut noop=f.target(&b); noop["fields"]=json!({"Front":"b"});
        let before=f.stamps();
        let result=f.run("edit_notes",json!({"notes":[edit,noop]}),2000).unwrap();
        assert_eq!(result["changed"],1); assert_eq!(result["unchanged"],1); assert_eq!(f.stamps(),(2000,before.1+1));
        assert_eq!(&f.cards(&a)[..1],cards.as_slice()); assert_eq!(f.cards(&a).len(),2);
        assert_eq!(f.note(&a).fields["Back"],"e\u{301}");
        let opaque:(i64,String)=f.c.query_row("SELECT flags,data FROM notes WHERE id=?1",[input::id(&a).unwrap()],|r|Ok((r.get(0)?,r.get(1)?))).unwrap(); assert_eq!(opaque,(19,"opaque".into()));
        let mut noop=f.target(&a); noop["fields"]=json!({"Front":"changed"}); let stamps=f.stamps();
        assert_eq!(f.run("edit_notes",json!({"notes":[noop]}),3000).unwrap()["changed"],0); assert_eq!(f.stamps(),stamps);
    }

    #[test]
    fn late_invalid_edit_and_stale_noop_roll_back_entire_batch() {
        let f=Fixture::new(); let a=f.create("a","",1000); let b=f.create("b","",1001);
        let before=f.note(&a); let stamp=f.stamps();
        let mut one=f.target(&a); one["fields"]=json!({"Front":"changed"});
        let mut two=f.target(&b); two["fields"]=json!({"Unknown":"invalid"});
        assert_eq!(f.run("edit_notes",json!({"notes":[one,two]}),2000).unwrap_err().code,"invalid_input");
        assert_eq!(f.note(&a),before); assert_eq!(f.stamps(),stamp);
        let mut stale=f.target(&a); stale["revision"]=json!("stale"); stale["fields"]=json!({"Front":"a"});
        assert_eq!(f.run("edit_notes",json!({"notes":[stale]}),2000).unwrap_err().code,"conflict"); assert_eq!(f.stamps(),stamp);
    }

    #[test]
    fn deletion_rechecks_sibling_swap_preserves_history_and_republishes_reinserted_ids() {
        let f=Fixture::new(); let id=f.create("a","yes",1000); let target=f.deletion(&id); let old=f.cards(&id)[0].0;
        f.c.execute("UPDATE cards SET id=id+100 WHERE id=?1",[old]).unwrap();
        let stamp=f.stamps(); assert_eq!(f.run("delete_notes",json!({"notes":[target]}),2000).unwrap_err().code,"conflict"); assert_eq!(f.stamps(),stamp);
        let target=f.deletion(&id); let cards=f.cards(&id);
        f.c.execute("INSERT INTO revlog(id,cid,usn,ease,ivl,lastIvl,factor,time,type) VALUES(5000,?1,0,3,1,1,2500,100,1)",[cards[0].0]).unwrap();
        // Save actual rows, delete them once, then model a later native
        // reinsert with the same note/card IDs. The next local deletion must
        // be visible to a client already past the first deletion's USN.
        f.c.execute("CREATE TEMP TABLE saved_note AS SELECT * FROM notes WHERE id=?1",[input::id(&id).unwrap()]).unwrap();
        f.c.execute("CREATE TEMP TABLE saved_cards AS SELECT * FROM cards WHERE nid=?1",[input::id(&id).unwrap()]).unwrap();
        let first_usn=f.stamps().1;
        let result=f.run("delete_notes",json!({"notes":[target]}),2000).unwrap();
        assert_eq!(result["counts"]["cards_deleted"],2); assert_eq!(result["counts"]["notes_deleted"],1);
        f.c.execute("INSERT INTO notes SELECT * FROM saved_note",[]).unwrap();
        f.c.execute("INSERT INTO cards SELECT * FROM saved_cards",[]).unwrap();
        let prior_usn=f.stamps().1;
        assert!(prior_usn>first_usn);
        assert!(super::super::super::graves::outgoing(&f.c,prior_usn as i32).unwrap().notes.is_empty());
        let result=f.run("delete_notes",json!({"notes":[f.deletion(&id)]}),3000).unwrap();
        assert_eq!(result["counts"]["cards_deleted"],2);
        assert!(read::stored_note(&f.c,input::id(&id).unwrap()).unwrap().is_none());
        assert_eq!(f.c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),1);
        assert_eq!(f.c.query_row("SELECT count(*) FROM graves",[],|r|r.get::<_,i64>(0)).unwrap(),3);
        let outgoing=super::super::super::graves::outgoing(&f.c,prior_usn as i32).unwrap();
        assert_eq!(outgoing.notes,vec![input::id(&id).unwrap()]);
        assert_eq!(outgoing.cards,cards.iter().map(|card|card.0).collect::<Vec<_>>());
        let usns:Vec<i64>=f.c.prepare("SELECT usn FROM graves ORDER BY type,oid").unwrap().query_map([],|r|r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(usns,vec![prior_usn;3]);
    }

    #[test]
    fn replacement_literals_regex_normalization_and_generation_preserve_cards() {
        let f=Fixture::new(); let a=f.create("café","",1000); let b=f.create("café","",1001);
        let original=f.cards(&a);
        let result=f.run("find_and_replace",json!({"notes":[f.target(&b),f.target(&a)],"find":"cafe\u{301}","replacement":"$5","regular_expression":false,"match_case":true,"target":{"mode":"field","name":"front"}}),2000).unwrap();
        assert_eq!(result["affected_note_ids"],json!([b,a])); assert_eq!(f.note(&a).fields["Front"],"$5"); assert_eq!(f.cards(&a),original);
        f.run("find_and_replace",json!({"notes":[f.target(&a)],"find":"(\\d)","replacement":"<${1}>","regular_expression":true,"match_case":true,"target":{"mode":"all_fields"}}),3000).unwrap();
        assert_eq!(f.note(&a).fields["Front"],"$<5>");
        let stamp=f.stamps();
        let result=f.run("find_and_replace",json!({"notes":[f.target(&a)],"find":"","replacement":"","regular_expression":false,"match_case":false,"target":{"mode":"all_fields"}}),4000).unwrap();
        assert_eq!(result["changed"],0); assert_eq!(f.stamps(),stamp);
        let result=f.run("find_and_replace",json!({"notes":[f.target(&b),f.target(&a)],"find":"^$","replacement":"yes","regular_expression":true,"match_case":true,"target":{"mode":"field","name":"Reverse"}}),4000).unwrap();
        assert_eq!(result["counts"]["cards_generated"],2);
        let generated=json!([f.cards(&b)[1].0.to_string(),f.cards(&a)[1].0.to_string()]);
        assert_eq!(result["generated_card_ids"],generated); assert_eq!(result["affected_card_ids"],generated);
        assert_eq!(result["affected_note_ids"],json!([b,a]));
        assert_eq!(result["readback"][0]["note"]["note_id"],b); assert_eq!(result["readback"][1]["note"]["note_id"],a);
        assert!(f.cards(&a)[1].0<f.cards(&b)[1].0); assert_eq!(f.cards(&a)[0],original[0]);
    }

    #[test]
    fn replacement_failure_rolls_back_and_tag_target_never_generates_cards() {
        let f=Fixture::new(); let a=f.create("a","",1000); let before=f.note(&a); let stamp=f.stamps();
        assert_eq!(f.run("find_and_replace",json!({"notes":[f.target(&a)],"find":"(","replacement":"x","regular_expression":true,"match_case":true,"target":{"mode":"all_fields"}}),2000).unwrap_err().code,"invalid_input");
        assert_eq!(f.note(&a),before); assert_eq!(f.stamps(),stamp);
        let huge="x".repeat(64*1024);
        assert_eq!(f.run("find_and_replace",json!({"notes":[f.target(&a)],"find":"","replacement":huge,"regular_expression":false,"match_case":true,"target":{"mode":"all_fields"}}),2000).unwrap_err().code,"result_too_large");
        assert_eq!(f.stamps(),stamp); assert_eq!(f.note(&a),before);
        let cards=f.cards(&a);
        f.run("find_and_replace",json!({"notes":[f.target(&a)],"find":"Generated","replacement":"Changed","regular_expression":false,"match_case":true,"target":{"mode":"tags"}}),2000).unwrap();
        assert_eq!(f.note(&a).tags,vec!["Changed::tag"]); assert_eq!(f.cards(&a),cards);
    }

    #[test]
    fn structured_import_detects_existing_and_in_batch_duplicates_and_rejects_atomically() {
        let f=Fixture::new(); f.create("<b>same</b>","",1000);
        let input=json!({"deck_id":"1","note_type_id":"10","field_mapping":{"word":"Front","answer":"Back","reverse":"Reverse"},"rows":[{"values":{"word":"same","answer":"new","reverse":""},"tags":[]},{"values":{"word":"fresh","answer":"new","reverse":""},"tags":[]},{"values":{"word":"<i>fresh</i>","answer":"new","reverse":""},"tags":[]}],"duplicate_policy":"skip"});
        let result=f.run("import_notes",input.clone(),2000).unwrap();
        assert_eq!(result["changed"],1); assert_eq!(result["unchanged"],2); assert_eq!(result["rows"][2]["status"],"skipped");
        let mut reject=input; reject["duplicate_policy"]=json!("reject"); reject["rows"][0]["values"]["word"]=json!("before-error");
        let stamp=f.stamps(); let notes=f.c.query_row("SELECT count(*) FROM notes",[],|r|r.get::<_,i64>(0)).unwrap();
        assert_eq!(f.run("import_notes",reject,3000).unwrap_err().code,"conflict"); assert_eq!(f.stamps(),stamp);
        assert_eq!(f.c.query_row("SELECT count(*) FROM notes",[],|r|r.get::<_,i64>(0)).unwrap(),notes);
    }

    #[test]
    fn tag_removal_uses_descendant_simple_folding_and_preserves_registry_and_note_bytes() {
        let f=Fixture::new(); let id=f.create("a","",1000);
        f.c.execute("UPDATE notes SET tags=' c ß::kid ss::kid a b a ',data='opaque' WHERE id=?1",[input::id(&id).unwrap()]).unwrap();
        let fields=f.note(&id).fields; let cards=f.cards(&id);
        let result=f.run("manage_tags",json!({"mode":"remove","notes":[f.target(&id)],"tags":["SS","a"]}),2000).unwrap();
        assert_eq!(result["changed"],1);
        assert_eq!(f.c.query_row("SELECT tags FROM notes WHERE id=?1",[input::id(&id).unwrap()],|r|r.get::<_,String>(0)).unwrap()," c ß::kid b ");
        assert_eq!(f.note(&id).fields,fields); assert_eq!(f.cards(&id),cards);
        let result=f.run("manage_tags",json!({"mode":"apply","notes":[f.target(&id)],"tags":["Parent","parent::Child"]}),3000).unwrap();
        assert_eq!(result["counts"]["tags_registered"],2); assert!(f.note(&id).tags.contains(&"Parent::Child".to_owned()));
        let stamp=f.stamps(); assert_eq!(f.run("manage_tags",json!({"mode":"apply","notes":[f.target(&id)],"tags":["PARENT"]}),4000).unwrap()["changed"],0); assert_eq!(f.stamps(),stamp);
    }

    #[test]
    fn merge_requires_choices_keeps_survivor_schedule_and_reports_losses() {
        let f=Fixture::new(); let a=f.create("survivor","yes",1000); let b=f.create("source","",1001);
        f.c.execute("UPDATE cards SET type=2,queue=2,due=444,data='opaque-schedule' WHERE nid=?1",[input::id(&a).unwrap()]).unwrap();
        let cards=f.cards(&a); let source_cards=f.cards(&b);
        let args=json!({"notes":[f.deletion(&b),f.deletion(&a)],"survivor_note_id":a,"field_sources":{"Front":b,"Back":a,"Reverse":a},"tags":"keep_survivor","cards":"keep_survivor_discard_sources"});
        let result=f.run("merge_notes",args,2000).unwrap();
        assert_eq!(f.cards(&a),cards); assert!(f.cards(&b).is_empty()); assert_eq!(f.note(&a).fields["Front"],"source");
        assert_eq!(result["counts"]["notes_deleted"],1); assert_eq!(result["counts"]["cards_deleted"],source_cards.len());
        assert_eq!(result["losses"]["discarded_fields"][1]["fields"]["Front"],"survivor");
        assert_eq!(result["losses"]["review_history_deleted"],0); assert_eq!(f.stamps(),(2000,3));
        assert_eq!(result["affected_note_ids"],json!([b,a]));
        assert_eq!(result["readback"][0]["note_id"],b); assert_eq!(result["readback"][1]["note"]["note_id"],a);
    }

    #[test]
    fn merge_reports_deleted_and_generated_cards_in_caller_note_order() {
        let f=Fixture::new(); let a=f.create("survivor","",1000); let b=f.create("source","yes",1001);
        let source_cards=siblings(&f.c,input::id(&b).unwrap()).unwrap(); let survivor_cards=f.cards(&a);
        let result=f.run("merge_notes",json!({"notes":[f.deletion(&b),f.deletion(&a)],"survivor_note_id":a,"field_sources":{"Front":a,"Back":a,"Reverse":b},"tags":"keep_survivor","cards":"keep_survivor_discard_sources"}),2000).unwrap();
        let generated=f.cards(&a)[1].0.to_string();
        let mut affected=source_cards.clone(); affected.push(generated.clone());
        assert_eq!(result["generated_card_ids"],json!([generated])); assert_eq!(result["deleted_card_ids"],json!(source_cards));
        assert_eq!(result["affected_card_ids"],json!(affected)); assert_eq!(result["affected_note_ids"],json!([b,a]));
        assert_eq!(f.cards(&a)[0],survivor_cards[0]);
    }

    #[test]
    fn merge_preserves_raw_survivor_fields_and_does_not_report_chosen_source_as_lost() {
        let f=Fixture::new(); let a=f.create("survivor","",1000); let b=f.create("source","",1001);
        for (id,fields) in [(&a,"survivor\u{1f}e\u{301}\r\u{1f}"),(&b,"cafe\u{301}\r\u{1f}other\u{1f}")] {
            f.c.execute("UPDATE notes SET flds=?1 WHERE id=?2",params![fields,input::id(id).unwrap()]).unwrap();
        }
        let result=f.run("merge_notes",json!({"notes":[f.deletion(&b),f.deletion(&a)],"survivor_note_id":a,"field_sources":{"Front":b,"Back":a,"Reverse":a},"tags":"keep_survivor","cards":"keep_survivor_discard_sources"}),2000).unwrap();
        assert_eq!(f.note(&a).fields["Front"],"café");
        assert_eq!(f.note(&a).fields["Back"],"e\u{301}\r");
        let losses=result["losses"]["discarded_fields"].as_array().unwrap();
        assert_eq!(losses.len(),2);
        assert_eq!(losses[0],json!({"note_id":b,"fields":{"Back":"other"}}));
        assert_eq!(losses[1],json!({"note_id":a,"fields":{"Front":"survivor"}}));
    }

    #[test]
    fn merge_all_survivor_choices_skip_edit_and_preserve_revision_and_raw_tags() {
        let f=Fixture::new(); let a=f.create("survivor","",1000); let b=f.create("source","",1001);
        f.c.execute("UPDATE notes SET flds='é'||char(13)||char(31)||'answer'||char(31),tags=' Generated::tag  ' WHERE id=?1",[input::id(&a).unwrap()]).unwrap();
        let before=f.note(&a); let cards=f.cards(&a);
        let result=f.run("merge_notes",json!({"notes":[f.deletion(&a),f.deletion(&b)],"survivor_note_id":a,"field_sources":{"Front":a,"Back":a,"Reverse":a},"tags":"union","cards":"keep_survivor_discard_sources"}),2000).unwrap();
        assert_eq!(f.note(&a),before); assert_eq!(f.cards(&a),cards);
        assert_eq!(result["changed"],1); assert_eq!(result["unchanged"],1);
        assert_eq!(result["affected_note_ids"],json!([b]));
        assert_eq!(result["readback"][0]["note"]["note_id"],a); assert_eq!(result["readback"][1]["note_id"],b);
        assert_eq!(f.c.query_row("SELECT tags FROM notes WHERE id=?1",[input::id(&a).unwrap()],|r|r.get::<_,String>(0)).unwrap()," Generated::tag  ");
    }

    #[test]
    fn overlapping_tag_edits_and_merge_union_cap_unique_tags_and_roll_back_overflow() {
        let f=Fixture::new(); let a=f.create("survivor","",1000); let b=f.create("source","",1001);
        let tags=(0..130).map(|i|format!("Tag{i:03}")).collect::<Vec<_>>();
        f.c.execute("UPDATE notes SET tags=?1 WHERE id=?2",params![join_tags(&tags),input::id(&a).unwrap()]).unwrap();
        f.c.execute("UPDATE notes SET tags='' WHERE id=?1",[input::id(&b).unwrap()]).unwrap();
        let merge_args=|source: &str|json!({"notes":[f.deletion(source),f.deletion(&a)],"survivor_note_id":a,"field_sources":{"Front":a,"Back":a,"Reverse":a},"tags":"union","cards":"keep_survivor_discard_sources"});
        let result=f.run("merge_notes",merge_args(&b),2000).unwrap();
        assert_eq!(result["unchanged"],1); assert_eq!(f.note(&a).tags.len(),130);
        let mut edit=f.target(&a); edit["add_tags"]=json!(tags.iter().map(|t|t.to_lowercase()).chain(std::iter::once("new".into())).collect::<Vec<_>>());
        f.run("edit_notes",json!({"notes":[edit]}),3000).unwrap();
        assert_eq!(f.note(&a).tags.len(),131);
        let mut edit=f.target(&a); edit["add_tags"]=json!((0..125).map(|i|format!("extra{i:03}")).collect::<Vec<_>>());
        f.run("edit_notes",json!({"notes":[edit]}),4000).unwrap();
        assert_eq!(f.note(&a).tags.len(),MAX_TAGS);
        let before=f.note(&a); let stamp=f.stamps();
        let mut noop=f.target(&a); noop["add_tags"]=json!(["TAG000"]);
        assert_eq!(f.run("edit_notes",json!({"notes":[noop]}),5000).unwrap()["changed"],0); assert_eq!(f.stamps(),stamp);
        let mut overflow=f.target(&a); overflow["add_tags"]=json!(["overflow"]);
        assert_eq!(f.run("edit_notes",json!({"notes":[overflow]}),5000).unwrap_err().code,"result_too_large");
        assert_eq!(f.note(&a),before); assert_eq!(f.stamps(),stamp);
        let c=f.create("another source","",5001); let stamp=f.stamps();
        assert_eq!(f.run("merge_notes",merge_args(&c),6000).unwrap_err().code,"result_too_large");
        assert_eq!(f.note(&a),before); assert_eq!(f.stamps(),stamp); assert!(!f.cards(&c).is_empty());
    }

    #[test]
    fn merge_union_deduplicates_source_tags_before_building_edit() {
        let f=Fixture::new(); let a=f.create("survivor","",1000); let b=f.create("source","",1001); let c=f.create("source2","",1002);
        let tags=(0..130).map(|i|format!("Tag{i:03}")).collect::<Vec<_>>();
        for id in [&a,&b,&c] { f.c.execute("UPDATE notes SET tags=?1 WHERE id=?2",params![join_tags(&tags),input::id(id).unwrap()]).unwrap(); }
        f.c.execute("UPDATE notes SET tags=tags||' fresh FRESH ' WHERE id=?1",[input::id(&b).unwrap()]).unwrap();
        let result=f.run("merge_notes",json!({"notes":[f.deletion(&b),f.deletion(&a),f.deletion(&c)],"survivor_note_id":a,"field_sources":{"Front":a,"Back":a,"Reverse":a},"tags":"union","cards":"keep_survivor_discard_sources"}),2000).unwrap();
        assert_eq!(f.note(&a).tags.len(),131); assert!(f.note(&a).tags.contains(&"fresh".into()));
        assert_eq!(result["affected_note_ids"],json!([b,a,c]));
        assert_eq!(result["readback"][1]["note"]["note_id"],a);
    }

    #[test]
    fn regex_small_capture_expansion_on_large_match_and_work_limits() {
        let f=Fixture::new(); let front=format!("a{}","b".repeat(70*1024)); let id=f.create(&front,"",1000);
        f.run("find_and_replace",json!({"notes":[f.target(&id)],"find":"(a)b+","replacement":"$1-$1","regular_expression":true,"match_case":true,"target":{"mode":"field","name":"Front"}}),2000).unwrap();
        assert_eq!(f.note(&id).fields["Front"],"a-a");
        // A tiny result still has a finite search-work budget. This pattern
        // repeatedly searches a long suffix before taking its empty branch.
        let front="a".repeat(4096);
        let other=f.create(&front,"",3000); let before=f.note(&other); let stamp=f.stamps();
        assert_eq!(f.run("find_and_replace",json!({"notes":[f.target(&other)],"find":"a*z|","replacement":"","regular_expression":true,"match_case":true,"target":{"mode":"field","name":"Front"}}),4000).unwrap_err().code,"result_too_large");
        assert_eq!(f.note(&other),before); assert_eq!(f.stamps(),stamp);
        let oversized="$1".repeat(MAX_FIELDS+1);
        assert_eq!(f.run("find_and_replace",json!({"notes":[f.target(&other)],"find":"(a)","replacement":oversized,"regular_expression":true,"match_case":true,"target":{"mode":"field","name":"Front"}}),4000).unwrap_err().code,"result_too_large");
        assert_eq!(f.stamps(),stamp);
        let large=f.create(&"a".repeat(70*1024),"",5000); let before=f.note(&large); let stamp=f.stamps();
        assert_eq!(f.run("find_and_replace",json!({"notes":[f.target(&large)],"find":"a+","replacement":"$0$0","regular_expression":true,"match_case":true,"target":{"mode":"field","name":"Front"}}),6000).unwrap_err().code,"result_too_large");
        assert_eq!(f.note(&large),before); assert_eq!(f.stamps(),stamp);
    }

    #[test]
    fn bounded_replacement_decoder_matches_regex_syntax() {
        let regex=Regex::new("(?P<n>a)(b)?").unwrap(); let captures=regex.captures("a").unwrap();
        for replacement in ["$$-$ -${", "$n/$1/$0", "${+1}-$1a-${missing}-$2", "${18446744073709551616}", "${}-é-$!", "$", "${n}"] {
            let mut expected=String::new(); captures.expand(replacement,&mut expected);
            let mut actual=String::new();
            for part in replacement_parts(&regex,replacement).unwrap() {
                let value=match part { ReplacementPart::Literal(value)=>value, ReplacementPart::Capture(index)=>index.and_then(|i|captures.get(i)).map(|m|m.as_str()).unwrap_or("") };
                append(&mut actual,value).unwrap();
            }
            assert_eq!(actual,expected,"{replacement}");
        }
    }

    #[test]
    fn generation_adds_only_missing_ordinals_and_noop_is_unstamped() {
        let f=Fixture::new(); let id=f.create("a","yes",1000); let all=f.cards(&id); let card=all[1].0;
        f.c.execute("DELETE FROM cards WHERE id=?1",[card]).unwrap();
        let existing=f.cards(&id);
        let result=f.run("generate_cards",json!({"notes":[f.target(&id)]}),2000).unwrap();
        assert_eq!(result["changed"],1); assert_eq!(result["counts"]["cards_generated"],1); assert_eq!(f.cards(&id)[0],existing[0]);
        let stamp=f.stamps(); let cards=f.cards(&id);
        assert_eq!(f.run("generate_cards",json!({"notes":[f.target(&id)]}),3000).unwrap()["changed"],0); assert_eq!(f.stamps(),stamp); assert_eq!(f.cards(&id),cards);
    }

    fn extra_empty_sibling(f:&Fixture,note:&str,id:i64,ord:i64) {
        f.c.execute("INSERT INTO cards SELECT ?1,nid,did,?2,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM cards WHERE nid=?3 LIMIT 1",
            params![id,ord,input::id(note).unwrap()]).unwrap();
    }

    #[test]
    fn empty_cards_standard_preserves_required_siblings_and_opaque_schedule() {
        let f=Fixture::new(); let id=f.create("front","yes",9007199254740993);
        f.c.execute("UPDATE notes SET flds=?1 WHERE id=?2",params!["front\u{1f}answer\u{1f}",input::id(&id).unwrap()]).unwrap();
        f.c.execute("UPDATE cards SET type=2,queue=2,due=444,data='opaque-schedule' WHERE nid=?1",[input::id(&id).unwrap()]).unwrap();
        extra_empty_sibling(&f,&id,7,9); // An ordinal without a template is empty.
        extra_empty_sibling(&f,&id,8,0); // Every required ordinal is preserved, including duplicates.
        let before=f.cards(&id); let reverse=before.iter().find(|c|c.1==1).unwrap().0.to_string();
        let required=before.iter().filter(|c|c.1==0).cloned().collect::<Vec<_>>();
        let stamp=f.stamps();
        let result=f.run("manage_empty_cards",json!({"note_ids":[id]}),9007199254741993).unwrap();
        assert_eq!(f.cards(&id),required);
        assert_eq!(result["deleted_card_ids"],json!([reverse,"7"]));
        assert_eq!(result["empty_card_ids"],result["deleted_card_ids"]);
        assert_eq!(result["kept_card_ids"],json!(["8",required[1].0.to_string()]));
        assert_eq!(result["rows"][0]["card_ids"],json!(["8",required[1].0.to_string(),reverse,"7"]));
        assert_eq!(result["rows"][0]["all_empty"],false); assert_eq!(result["deleted_note_ids"],json!([]));
        assert_eq!(result["losses"]["scheduling_card_ids"],result["deleted_card_ids"]);
        assert_eq!(result["readback"][0]["note"]["fields"]["Front"],"front");
        let graves=super::super::super::graves::outgoing(&f.c,stamp.1 as i32).unwrap();
        assert_eq!(graves.cards.len(),2); assert!(graves.notes.is_empty());
        let stamp=f.stamps(); let cards=f.cards(&id);
        assert_eq!(f.run("manage_empty_cards",json!({"note_ids":[id],"keep_notes":false}),9007199254742993).unwrap()["changed"],0);
        assert_eq!(f.stamps(),stamp); assert_eq!(f.cards(&id),cards);
    }

    #[test]
    fn empty_cards_all_empty_keeps_lowest_ordinal_then_id_without_g6() {
        let f=Fixture::new(); let id=f.create("front","yes",1000);
        let cards=f.cards(&id);
        f.c.execute("UPDATE notes SET flds=?1 WHERE id=?2",params!["\u{1f}\u{1f}",input::id(&id).unwrap()]).unwrap();
        f.c.execute("UPDATE cards SET ord=9 WHERE id=?1",[cards[0].0]).unwrap();
        f.c.execute("UPDATE cards SET ord=2 WHERE id=?1",[cards[1].0]).unwrap();
        extra_empty_sibling(&f,&id,7,2);
        let result=f.run("manage_empty_cards",json!({"note_ids":[id]}),2000).unwrap();
        assert_eq!(result["rows"][0]["all_empty"],true);
        assert_eq!(result["empty_card_ids"],json!(["7",cards[1].0.to_string(),cards[0].0.to_string()]));
        assert_eq!(result["kept_empty_card_ids"],json!(["7"])); assert_eq!(f.cards(&id)[0].1,2);
        assert_eq!(result["generated_card_ids"],json!([])); assert_eq!(result["deleted_note_ids"],json!([]));
        let stamp=f.stamps(); let note=f.note(&id); let cards=f.cards(&id);
        assert_eq!(f.run("manage_empty_cards",json!({"note_ids":[id]}),3000).unwrap()["changed"],0);
        assert_eq!(f.stamps(),stamp); assert_eq!(f.note(&id),note); assert_eq!(f.cards(&id),cards);
    }

    #[test]
    fn empty_cards_delete_last_card_writes_both_graves_retains_revlog_and_schema() {
        let f=Fixture::new(); let id=f.create("","",1000); let card=f.cards(&id)[0].0;
        // The creation fallback exists, but E1 does not deem it required.
        f.c.execute("INSERT INTO revlog VALUES(5000,?1,0,3,1,1,2500,100,1)",[card]).unwrap();
        let scm=f.c.query_row("SELECT scm FROM col",[],|r|r.get::<_,i64>(0)).unwrap(); let stamp=f.stamps();
        let result=f.run("manage_empty_cards",json!({"note_ids":[id],"keep_notes":false}),2000).unwrap();
        assert_eq!(result["deleted_card_ids"],json!([card.to_string()])); assert_eq!(result["deleted_note_ids"],json!([id]));
        assert_eq!(result["losses"]["last_card_note_ids"],json!([id]));
        assert_eq!(result["losses"]["discarded_fields"][0]["fields"]["Back"],"answer");
        assert_eq!(result["readback"][0]["deleted"],true);
        assert!(read::stored_note(&f.c,input::id(&id).unwrap()).unwrap().is_none());
        let graves=super::super::super::graves::outgoing(&f.c,stamp.1 as i32).unwrap();
        assert_eq!(graves.cards,vec![card]); assert_eq!(graves.notes,vec![input::id(&id).unwrap()]);
        assert_eq!(f.c.query_row("SELECT count(*) FROM revlog WHERE cid=?1",[card],|r|r.get::<_,i64>(0)).unwrap(),1);
        assert_eq!(f.c.query_row("SELECT scm FROM col",[],|r|r.get::<_,i64>(0)).unwrap(),scm); assert_eq!(f.stamps(),(2000,stamp.1+1));
    }

    #[test]
    fn empty_cards_cloze_uses_all_fields_and_caps_ordinals_at_499() {
        let f=Fixture::new(); let id=f.create("{{c1::a}}","",1000);
        let mut config=NotetypeConfig::default(); config.kind=1;
        f.c.execute("UPDATE notetypes SET config=?1 WHERE id=10",[ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
        for (card,ord) in [(7,1),(8,2),(9,499)] { extra_empty_sibling(&f,&id,card,ord); }
        f.c.execute("UPDATE notes SET flds=?1 WHERE id=?2",params!["{{c1::a}}\u{1f}{{c3::extra}} {{c700::high}}\u{1f}",input::id(&id).unwrap()]).unwrap();
        let result=f.run("manage_empty_cards",json!({"note_ids":[id],"keep_notes":false}),2000).unwrap();
        assert_eq!(result["deleted_card_ids"],json!(["7"])); assert_eq!(result["kept_card_ids"],json!(["1000","8","9"]));
        assert_eq!(f.cards(&id).len(),3);
        f.c.execute("UPDATE notes SET flds=?1 WHERE id=?2",params!["plain\u{1f}{{c0::label}}\u{1f}",input::id(&id).unwrap()]).unwrap();
        let result=f.run("manage_empty_cards",json!({"note_ids":[id]}),3000).unwrap();
        assert_eq!(result["kept_empty_card_ids"],json!(["1000"])); assert_eq!(result["deleted_card_ids"],json!(["8","9"]));
    }

    #[test]
    fn empty_cards_standard_invalid_and_special_fronts_follow_required_analysis() {
        for front in ["{{Front}}{{#Back}}", "{{^Deck}}{{Front}}{{/Deck}}", "static text"] {
            let f=Fixture::new(); let id=f.create("front","",1000);
            let mut config=TemplateConfig::default(); config.q_format=front.into();
            f.c.execute("UPDATE templates SET config=?1 WHERE ntid=10 AND ord=0",[ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
            let result=f.run("manage_empty_cards",json!({"note_ids":[id],"keep_notes":false}),2000).unwrap();
            assert_eq!(result["deleted_card_ids"],json!(["1000"]),"{front}"); assert_eq!(result["deleted_note_ids"],json!([id]));
        }
    }

    #[test]
    fn empty_cards_bounds_full_noop_readback_and_rejects_malformed_ordinals() {
        let f=Fixture::new(); let id=f.create("front","",1000);
        f.c.execute("UPDATE cards SET ord=-1",[]).unwrap(); let stamp=f.stamps();
        assert_eq!(f.run("manage_empty_cards",json!({"note_ids":[id]}),2000).unwrap_err().code,"unsupported_collection"); assert_eq!(f.stamps(),stamp);
        let f=Fixture::new(); let mut notes=Vec::new(); let large="x".repeat(60*1024);
        for now in 1000..1005 {
            let mut item=proposal(&large,""); item["fields"]["Back"]=json!(large);
            notes.push(f.run("create_notes",json!({"notes":[item]}),now).unwrap()["affected_note_ids"][0].as_str().unwrap().to_owned());
        }
        let stamp=f.stamps();
        assert_eq!(f.run("manage_empty_cards",json!({"note_ids":notes}),2000).unwrap_err().code,"result_too_large");
        assert_eq!(f.stamps(),stamp); assert_eq!(f.c.query_row("SELECT count(*) FROM graves",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    }

    #[test]
    fn empty_cards_cardless_notes_are_noops_and_missing_notes_refuse_whole_batch() {
        let f=Fixture::new(); let id=f.create("","",1000);
        f.c.execute("DELETE FROM cards WHERE nid=?1",[input::id(&id).unwrap()]).unwrap(); let stamp=f.stamps(); let note=f.note(&id);
        let result=f.run("manage_empty_cards",json!({"note_ids":[id],"keep_notes":false}),2000).unwrap();
        assert_eq!(result["changed"],0); assert_eq!(result["unchanged"],1); assert_eq!(result["rows"][0]["all_empty"],false);
        assert_eq!(f.note(&id),note); assert_eq!(f.stamps(),stamp); assert!(f.cards(&id).is_empty());
        assert_eq!(f.run("manage_empty_cards",json!({"note_ids":[id,"999"],"keep_notes":false}),2000).unwrap_err().code,"conflict");
        assert_eq!(f.stamps(),stamp);
    }

    #[test]
    fn empty_cards_strict_arguments_and_limits_leave_no_effects() {
        let f=Fixture::new(); let id=f.create("","",1000); let stamp=f.stamps(); let cards=f.cards(&id);
        for args in [json!({"note_ids":[]}),json!({"note_ids":[id,id]}),json!({"note_ids":[1]}),
            json!({"note_ids":[id],"keep_notes":null}),json!({"note_ids":[id],"keep_notes":"false"}),
            json!({"note_ids":[id],"card_ids":["1"]}),json!({"note_ids":["01"]}),json!({"note_ids":["9223372036854775808"]}),
            json!({"note_ids":(1..=51).map(|id|id.to_string()).collect::<Vec<_>>()}),json!([[id],false])] {
            assert_eq!(f.run("manage_empty_cards",args,2000).unwrap_err().code,"invalid_input");
        }
        assert!(Backend::parse::<empty_cards::Input>(br#"{"note_ids":["1"],"note_ids":["2"]}"#).is_err());
        assert!(Backend::parse::<empty_cards::Input>(br#"{"note_ids":["1"],"keep_notes":true,"keep_notes":false}"#).is_err());
        assert_eq!(f.stamps(),stamp); assert_eq!(f.cards(&id),cards);
        // Bound inspected siblings even if the keep-one result would be tiny.
        for card in 2000..4048 { extra_empty_sibling(&f,&id,card,1); }
        assert_eq!(f.run("manage_empty_cards",json!({"note_ids":[id]}),5000).unwrap_err().code,"result_too_large");
        assert_eq!(f.stamps(),stamp); assert_eq!(f.cards(&id).len(),2049);
    }

    #[test]
    fn typed_validation_rejects_unknown_null_duplicate_ids_types_and_modes() {
        let f=Fixture::new(); let id=f.create("a","",1000); let stamp=f.stamps();
        for (name,args) in [
            ("create_notes",json!({"notes":[proposal("b","")],"extra":true})),
            ("create_notes",json!({"notes":[proposal("b","")],"readback":null})),
            ("create_notes",json!({"notes":[proposal("b","")],"readback":"full"})),
            ("create_notes",json!({"notes":[{"deck_id":1,"note_type_id":"10","fields":{}}]})),
            ("edit_notes",json!({"notes":[{"note_id":id,"revision":f.note(&id).revision,"fields":null}]})),
            ("generate_cards",json!({"notes":[f.target(&id),f.target(&id)]})),
            ("manage_tags",json!({"mode":"rename","notes":[f.target(&id)],"tags":["new"]})),
            ("create_notes",json!({"notes":[]})),
        ] { assert_eq!(f.run(name,args,2000).unwrap_err().code,"invalid_input"); }
        assert_eq!(f.run("unavailable",json!({}),2000).unwrap_err().code,"unknown_tool"); assert_eq!(f.stamps(),stamp);
        assert!(Backend::parse::<CreateNotes>(br#"{"notes":[{"deck_id":"1","note_type_id":"10","fields":{"Front":"x","Front":"y"}}]}"#).is_err());
        assert!(Backend::parse::<Notes<Target>>(br#"{"notes":[{"note_id":"1","revision":"x","revision":"y"}]}"#).is_err());
        assert_eq!(execute(&f.backend,&f.c,&f.ctx,"create_notes",&json!({"notes":[proposal("b","")]}),&Runtime {now:2000,entropy:Cell::new(100)}).unwrap_err().code,"unsupported_collection");
    }

    #[test]
    fn nested_structs_reject_positional_arrays_in_every_batch_tool() {
        let f=Fixture::new(); let a=f.create("a","",1000); let b=f.create("b","",1001); let stamp=f.stamps();
        let revision=f.note(&a).revision;
        let target=json!([a,revision]);
        let deletion=json!([a,revision,siblings(&f.c,input::id(&a).unwrap()).unwrap()]);
        for (name,args) in [
            ("create_notes",json!({"notes":[["1","10",{"Front":"array"},[]]]})),
            ("edit_notes",json!({"notes":[[a,revision,{"Front":"array"},[],[]]]})),
            ("delete_notes",json!({"notes":[deletion.clone()]})),
            ("generate_cards",json!({"notes":[target.clone()]})),
            ("find_and_replace",json!({"notes":[target.clone()],"find":"a","replacement":"b","regular_expression":false,"match_case":true,"target":{"mode":"all_fields"}})),
            ("manage_tags",json!({"mode":"apply","notes":[target],"tags":["new"]})),
            ("merge_notes",json!({"notes":[deletion,f.deletion(&b)],"survivor_note_id":a,"field_sources":{"Front":a,"Back":a,"Reverse":a},"tags":"union","cards":"keep_survivor_discard_sources"})),
            ("import_notes",json!({"deck_id":"1","note_type_id":"10","field_mapping":{"front":"Front","back":"Back","reverse":"Reverse"},"rows":[[{"front":"array","back":"answer","reverse":""},[]]],"duplicate_policy":"allow"})),
            ("create_notes",json!([[proposal("array","")]])),
        ] { assert_eq!(f.run(name,args,2000).unwrap_err().code,"invalid_input","{name}"); }
        assert_eq!(f.stamps(),stamp); assert_eq!(f.note(&a).fields["Front"],"a");
        assert!(Backend::parse::<CreateNotes>(br#"{"notes":[["1","10",{"Front":"array"},[]]]}"#).is_err());
        assert!(Backend::parse::<Notes<Target>>(br#"{"notes":[["1","revision"]]}"#).is_err());
        assert!(Backend::parse::<Import>(br#"{"deck_id":"1","note_type_id":"10","field_mapping":{},"rows":[{"values":{"a":"x","a":"y"},"tags":[]}],"duplicate_policy":"allow"}"#).is_err());
    }

    #[test]
    fn descriptors_keep_nine_tools_and_merge_minimum_matches_validation() {
        let schemas=descriptors();
        assert_eq!(schemas.iter().map(|(name,_,_)|*name).collect::<Vec<_>>(),vec!["create_notes","edit_notes","delete_notes","find_and_replace","generate_cards","manage_empty_cards","import_notes","manage_tags","merge_notes"]);
        let merge=&schemas.iter().find(|(name,_,_)|*name=="merge_notes").unwrap().2;
        assert_eq!(merge["properties"]["notes"]["minItems"],2);
        let f=Fixture::new(); let id=f.create("a","",1000); let stamp=f.stamps();
        assert_eq!(f.run("merge_notes",json!({"notes":[f.deletion(&id)],"survivor_note_id":id,"field_sources":{"Front":id,"Back":id,"Reverse":id},"tags":"union","cards":"keep_survivor_discard_sources"}),2000).unwrap_err().code,"invalid_input");
        assert_eq!(f.stamps(),stamp);
    }

    #[test]
    fn missing_creation_and_import_note_types_are_invalid_input_without_effects() {
        let f=Fixture::new(); let stamp=f.stamps();
        let mut missing=proposal("missing",""); missing["note_type_id"]=json!("99");
        assert_eq!(f.run("create_notes",json!({"notes":[proposal("valid",""),missing]}),1000).unwrap_err().code,"invalid_input");
        assert_eq!(f.run("import_notes",json!({"deck_id":"1","note_type_id":"99","field_mapping":{"front":"Front"},"rows":[{"values":{"front":"missing"},"tags":[]}],"duplicate_policy":"allow"}),1000).unwrap_err().code,"invalid_input");
        assert_eq!(f.c.query_row("SELECT count(*) FROM notes",[],|r|r.get::<_,i64>(0)).unwrap(),0); assert_eq!(f.stamps(),stamp);
    }

    #[test]
    fn excessive_batches_results_and_duplicate_buckets_leave_no_effects() {
        let f=Fixture::new(); let stamp=f.stamps();
        assert_eq!(f.run("create_notes",json!({"notes":(0..MAX_NEW_NOTES+1).map(|_|proposal("a","")).collect::<Vec<_>>()}),1000).unwrap_err().code,"invalid_input");
        assert_eq!(f.stamps(),stamp);
        let large="x".repeat(60*1024);
        let mut targets=Vec::new();
        for now in 1000..1005 {
            let mut item=proposal(&large,""); item["fields"]["Back"]=json!(large);
            let result=f.run("create_notes",json!({"notes":[item]}),now).unwrap();
            let id=result["affected_note_ids"][0].as_str().unwrap();
            let mut patch=f.target(id); patch["add_tags"]=json!(["must-rollback"]); targets.push(patch);
        }
        let stamp=f.stamps();
        // A small request whose required full readback is over 512 KiB.
        assert_eq!(f.run("edit_notes",json!({"notes":targets}),2000).unwrap_err().code,"result_too_large");
        assert_eq!(f.stamps(),stamp);
        assert_eq!(f.c.query_row("SELECT count(*) FROM tags WHERE tag='must-rollback'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        let id=f.create("same","",3000);
        for key in 4000..4201 {
            f.c.execute("INSERT INTO notes SELECT ?1,guid,mid,mod,usn,tags,flds,sfld,csum,flags,data FROM notes WHERE id=?2",params![key,input::id(&id).unwrap()]).unwrap();
        }
        let stamp=f.stamps();
        let args=json!({"deck_id":"1","note_type_id":"10","field_mapping":{"front":"Front","back":"Back","reverse":"Reverse"},"rows":[{"values":{"front":"same","back":"answer","reverse":""},"tags":[]}],"duplicate_policy":"skip"});
        assert_eq!(f.run("import_notes",args,5000).unwrap_err().code,"result_too_large"); assert_eq!(f.stamps(),stamp);
    }
}
