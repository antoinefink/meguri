// SPDX-License-Identifier: MIT
//! Search selectors expand only at the trusted domain boundary. Each plan is
//! replayed using the same clock/tape, and its source projection binds the full
//! matching identity set before commit, including equal-count swaps.
use super::*;

pub(crate) const ACTIONS:&[&str]=&["manage_tags","set_card_state","move_cards","set_due_date"];
const MAX_EXPLICIT_STATE:usize=1000;
pub(crate) fn schema(name:&str,mut s:Value)->Value {
    if !ACTIONS.contains(&name) {return s;}
    let target=if name=="manage_tags" {"notes"} else {"card_ids"};
    s["properties"]["search"]=super::super::card_search::selector_schema();
    if name=="set_card_state" {s["properties"]["card_ids"]["maxItems"]=json!(MAX_EXPLICIT_STATE);}
    if name=="set_due_date" {s["properties"]["spread"]=json!({"type":"boolean","description":"Spread ascending card IDs cyclically across days N-M, deterministically; default false keeps existing independently drawn range behavior."});}
    if let Some(req)=s["required"].as_array_mut() {req.retain(|v|v.as_str()!=Some(target));}
    s["oneOf"]=json!([{"required":[target]},{"required":["search"]}]);
    s
}
pub(crate) fn plan_schema()->Value {
    object(json!({"actions":{"type":"array","minItems":1,"maxItems":16,"items":object(json!({
        "action":{"type":"string","enum":ACTIONS},"arguments":{"type":"object","additionalProperties":true}}),&["action","arguments"])}}),&["actions"])
}
pub(crate) fn validate_plan(args:&Value)->Result<()> {
    for a in args["actions"].as_array().ok_or_else(invalid)? {
        let name=a["action"].as_str().ok_or_else(invalid)?;
        if !ACTIONS.contains(&name) {return Err(invalid());}
        let schema=&domain(name).ok_or_else(invalid)?.2;
        if !matches_schema_with_patterns(schema,&a["arguments"],0,&REGISTRY.patterns) {return Err(invalid());}
    }Ok(())
}
pub(crate) fn execute(backend:&Backend,c:&Connection,ctx:&Context,name:&str,args:&Value,runtime:&impl WriteRuntime)->Result<Option<Value>> {
    if name=="atomic_plan" {
        validate_plan(args)?;
        let mut results=vec![];let mut losses=vec![];let mut changed=0u64;let mut unchanged=0u64;let mut counts=BTreeMap::<String,u64>::new();
        for a in args["actions"].as_array().ok_or_else(invalid)? {
            let name=a["action"].as_str().ok_or_else(invalid)?;
            let result=super::execute_domain(backend,c,ctx,name,&a["arguments"],runtime)?;
            changed=changed.checked_add(result["changed"].as_u64().ok_or_else(unsupported)?).ok_or_else(too_large)?;
            unchanged+=result["unchanged"].as_u64().unwrap_or(0);
            if let Some(m)=result["counts"].as_object() {for (key,v) in m {if let Some(n)=v.as_u64() {let count=counts.entry(key.clone()).or_default();*count=count.checked_add(n).ok_or_else(too_large)?;}}}
            losses.push(json!({"action_index":results.len(),"action":name,"losses":result["losses"]}));
            results.push(json!({"action":name,"effects":result}));
        }
        counts.insert("actions".into(),results.len() as u64);
        return Ok(Some(json!({"changed":changed,"unchanged":unchanged,"actions":results,"atomic":true,"affected":{},"counts":counts,"losses":losses,"readback":{}})));
    }
    let explicit_state=name=="set_card_state" && args.get("search").is_none()
        && args["card_ids"].as_array().is_some_and(|ids|ids.len()>100);
    if !ACTIONS.contains(&name) || (args.get("search").is_none() && !explicit_state) {return Ok(None);}
    let now=runtime.now_millis()?;
    let ids=if explicit_state {
        let values=args["card_ids"].as_array().ok_or_else(invalid)?;
        if values.len()>MAX_EXPLICIT_STATE {return Err(invalid());}
        // Validate the entire list before splitting: aliases and duplicates
        // must not evade the ordinary executor's checks across chunks.
        let mut seen=BTreeSet::new();
        values.iter().map(|value| {
            let id=input::id(value.as_str().ok_or_else(invalid)?)?;
            if !seen.insert(id) {return Err(invalid());}
            Ok(id)
        }).collect::<Result<Vec<_>>>()?
    }else{super::super::card_search::selection(c,&args["search"],now.div_euclid(1000))?};
    let selection_revision=targeted::selection_revision(c,name,args,now,&ids)?;
    let mut args=args.clone();args.as_object_mut().ok_or_else(invalid)?.remove("search");
    let mut targets=ids.clone();
    if name=="manage_tags" {
        let mut notes=BTreeSet::new();
        for id in &ids {let nid:i64=c.query_row("SELECT nid FROM cards WHERE id=?1",[id],|r|r.get(0)).map_err(sql_error)?;notes.insert(nid);}
        targets=notes.into_iter().collect();
    }
    let mut changed=0u64;let mut unchanged=0u64;let mut sample=vec![];let mut counts=BTreeMap::<String,u64>::new();
    if name=="set_due_date" {
        for key in ["target_cards","changed_cards","unchanged_cards","review_log_rows","config_rows","displaced_cards",
            "deleted_cards","deleted_notes","deleted_review_logs","returned_from_filtered_deck","converted_to_review","reactivated_cards"] {
            counts.insert(key.into(),0);
        }
    }
    let mut log_rows=0u64;let mut losses=Losses::default();let mut day=None;
    // Empty searches still validate non-target input. Due-date actions run
    // their executor below, including context-only remembered-text changes.
    if targets.is_empty() {
        match name {
            "move_cards" => {
                let id=input::id(args["deck_id"].as_str().ok_or_else(invalid)?)?;
                let deck=super::super::read::deck(c,id)?.ok_or_else(||Error::new("not_found"))?;
                if !matches!(&deck.kind.kind,meguri_model::proto::deck::DeckKind::Normal(_)) {return Err(invalid());}
            },
            "manage_tags" => {
                let tags:Vec<String>=serde_json::from_value(args["tags"].clone()).map_err(|_|invalid())?;
                input::tag_inputs(&tags)?;
                if tags.iter().flat_map(|t|t.split([' ','\u{3000}'])).filter(|s|!s.is_empty()).count()>super::super::MAX_TAGS {return Err(invalid());}
                if args["mode"]=="apply" {super::super::write::canonical_tags(c,&tags)?;}
            },
            _ => {},
        }
    }
    // Keep each existing executor's item and result budgets. Aggregate only
    // exact counters and bounded samples, never 900 full readback objects.
    let chunk=if name=="manage_tags" {10}else{20};
    let mut state=if name=="set_card_state" && !targets.is_empty() {
        Some(super::super::organization::SelectedState::new(c,now)?)
    }else{None};
    let empty_due=(targets.is_empty() && name=="set_due_date").then_some(&[] as &[i64]);
    for (index,part) in targets.chunks(chunk).chain(empty_due).enumerate() {
        if name=="manage_tags" {
            let mut notes=vec![];
            for id in part {
                let note=super::super::read::stored_note(c,*id)?.ok_or_else(conflict)?;
                let nt=super::super::read::notetype(c,note.mid)?;
                notes.push(json!({"note_id":id.to_string(),"revision":backend.revision(ctx,&super::super::read::revision_state(note.state.clone(),&nt))?}));
            }
            args["notes"]=json!(notes);
        } else {args["card_ids"]=json!(part.iter().map(i64::to_string).collect::<Vec<_>>());}
        let result=if name=="set_due_date" {super::super::manual::selected_due(backend,c,ctx,&args,runtime,index*chunk)?}
            else if let Some(state)=&mut state {state.chunk(c,&args)?}
            else {super::execute_domain(backend,c,ctx,name,&args,runtime)?};
        if name=="set_due_date" {
            let current=result.get("day").ok_or_else(unsupported)?;
            if day.as_ref().is_some_and(|previous|previous!=current) {return Err(conflict());}
            day=Some(current.clone());
        }
        changed+=result["changed"].as_u64().ok_or_else(unsupported)?;unchanged+=result["unchanged"].as_u64().unwrap_or(0);
        if let Some(m)=result["counts"].as_object() {for (k,v) in m {if let Some(n)=v.as_u64() {*counts.entry(k.clone()).or_default()+=n;}}}
        log_rows+=result["counts"]["review_log_rows"].as_u64().unwrap_or(0);
        losses.add(&result["losses"])?;
        if sample.len()<20 {sample.extend(part.iter().take(20-sample.len()).map(|id|json!(id.to_string())));}
    }
    if let Some(state)=state {state.finish(c)?;}
    let mut result=json!({"changed":changed,"unchanged":unchanged,"selected_cards":ids.len(),"selected_targets":targets.len(),"sample":sample,"counts":counts,"review_log_rows":log_rows,
        "affected":{"sample":sample,"total":targets.len()},"readback":{},"sample_kind":if name=="manage_tags" {"note_id"}else{"card_id"},"selection_digest":tokens::shape(&ids)?,"target_digest":tokens::shape(&targets)?,"selection_revision":selection_revision,"losses":losses.value(),"readback_sample_only":true});
    if let Some(day)=day {result["day"]=day;}
    Ok(Some(result))
}

// Aggregate exact loss counters while retaining only a bounded explanatory
// sample. Object totals sum counters across loss categories; array totals count
// loss records. A loss-free chunk must never erase another chunk's disclosures.
#[derive(Default)]
struct Losses {total:u64,totals:BTreeMap<String,u64>,sample:Vec<Value>}
impl Losses {
    fn count(&mut self,key:&str,n:u64)->Result<()> {
        let count=self.totals.entry(key.into()).or_default();
        *count=count.checked_add(n).ok_or_else(too_large)?;Ok(())
    }
    fn add(&mut self,value:&Value)->Result<()> {
        match value {
            Value::Array(items)=>for item in items {
                self.total=self.total.checked_add(1).ok_or_else(too_large)?;
                if let Some(m)=item.as_object() {for (key,v) in m {if let Some(b)=v.as_bool() {self.count(key,u64::from(b))?;}}}
                if self.sample.len()<20 {self.sample.push(item.clone());}
            },
            Value::Object(m)=>for (key,v) in m {
                if let Some(n)=v.as_u64() {
                    self.total=self.total.checked_add(n).ok_or_else(too_large)?;
                    self.count(key,n)?;
                }
                else if let Some(items)=v.as_array() {
                    self.total=self.total.checked_add(items.len() as u64).ok_or_else(too_large)?;
                    self.count(key,items.len() as u64)?;
                    for item in items {if self.sample.len()<20 {self.sample.push(json!({"kind":key,"value":item}));}}
                } else {return Err(unsupported());}
            },
            _=>return Err(unsupported()),
        }Ok(())
    }
    fn value(self)->Value {json!({"total":self.total,"totals":self.totals,"sample":self.sample,"sample_limit":20})}
}
#[cfg(test)]
#[path="selection_regressions.rs"]
mod regressions;
#[cfg(test)]
#[path="explicit_state_tests.rs"]
mod explicit_state_tests;
