// SPDX-License-Identifier: MIT
//! Bounded M11 inspection. Collection strings are always inert output data.
use super::*;
use meguri_model::proto::deck::DeckKind;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
mod objects;
mod notes;
mod previews;
#[cfg(meguri_native_server)]
pub(crate) mod bulk;

// Keep the transaction's original admission alive while rendering after COMMIT.
// The SQLite instruction/deadline budget ends before optional preview CPU work.
struct ReadAuthority<'a,A:Authority> {
    inner:&'a A,guard:std::cell::RefCell<Option<A::Guard>>,
}
impl<A:Authority> Authority for ReadAuthority<'_,A> {
    type Guard=();
    fn context(&self)->&Context {self.inner.context()}
    fn admit(&self,write:bool)->Result<()> {
        *self.guard.borrow_mut()=Some(self.inner.admit(write)?);Ok(())
    }
    fn recheck(&self,_:&())->Result<()> {
        self.inner.recheck(self.guard.borrow().as_ref().ok_or_else(unsupported)?)
    }
}

impl Backend {
    pub fn read_tool<A: Authority>(&self, path: &Path, authority: &A, name: &str, args: Value) -> Result<Value> {
        #[cfg(meguri_native_server)]
        let _scan_clock=(name=="audit_cards" || (name=="search_notes" && bulk::compact_notes(&args))
            || (name=="search_cards" && super::card_search::compact_cards(&args))).then(bulk::ScanClock::new);
        #[cfg(meguri_native_server)]
        if name=="audit_cards" {bulk::set_audit_progress(0);}
        #[cfg(meguri_native_server)]
        Self::validate_read(name,&args).map_err(bulk::with_audit_progress)?;
        #[cfg(not(meguri_native_server))]
        Self::validate_read(name,&args)?;
        #[cfg(meguri_native_server)]
        if name == "search_notes" && !bulk::compact_notes(&args) {
            let input = serde_json::from_value(args).map_err(|_| invalid())?;
            return serde_json::to_value(self.search_notes(path, authority, input)?).map_err(|_| unsupported());
        }
        if name=="get_capabilities" {
            let guard=authority.admit(false)?;
            let value=Self::capabilities_output(capabilities(),args["compact"]==true)?;
            authority.recheck(&guard)?;
            return Ok(value);
        }
        let held=ReadAuthority {inner:authority,guard:std::cell::RefCell::new(None)};
        let mut previews=previews::Batch::default();
        #[cfg(meguri_native_server)]
        let read_budget=if name=="audit_cards" || (name=="search_notes" && bulk::compact_notes(&args))
            || (name=="search_cards" && super::card_search::compact_cards(&args)) {"bulk_scan"}else{name};
        #[cfg(not(meguri_native_server))]
        let read_budget=name;
        let value=self.transaction_inner(path,&held,false,false,Some(read_budget),|c,_| {
            let ctx=authority.context();
            let value=match name {
                #[cfg(meguri_native_server)]
                "count_cards"|"simulate_workload"=>super::card_search::query(self,c,ctx,name,&args)?,
                #[cfg(meguri_native_server)]
                "search_notes"=>bulk::search(self,c,ctx,&args)?,
                #[cfg(meguri_native_server)]
                "audit_cards"=>bulk::audit(self,c,ctx,&args)?,
                #[cfg(meguri_native_server)]
                "search_cards" if super::card_search::compact_cards(&args)=>super::card_search::query(self,c,ctx,name,&args)?,
                "get_cards"=>self.cards(c,ctx,&args,&mut previews)?,
                "search_cards"=>self.search_cards(c,ctx,&args)?,
                "get_deck"=>self.deck_info(c,ctx,arg_id(&args,"deck_id")?)?,
                "get_deck_tree"=>self.object_page(c,ctx,name,&args,"decks","decks")?,
                "get_note_type"=>self.note_type_info(c,ctx,arg_id(&args,"note_type_id")?,args["compact"]==true)?,
                "list_presets"=>self.object_page(c,ctx,name,&args,"deck_config","presets")?,
                "get_deck_options"=>self.deck_options(c,ctx,arg_id(&args,"deck_id")?)?,
                "get_scheduling_preferences"=>self.preferences(c,ctx)?,
                "list_tags"=>self.tags(c,ctx,&args)?,
                "validate_notes"=>self.validate_notes(c,ctx,&args,&mut previews)?,
                "find_duplicates"=>self.duplicates(c,ctx,&args)?,
                "export_notes"=>self.export_notes(c,ctx,&args)?,
                "check_collection" | "validate_note_type"=>super::integrity::query(self,c,ctx,name,&args)?,
                _=>super::history::query(self,c,ctx,name,&args)?,
            };
            #[cfg(meguri_native_server)]
            Backend::result_json(&value).map_err(bulk::with_audit_progress)?;
            #[cfg(not(meguri_native_server))]
            Backend::result_json(&value)?;
            Ok(value)
        },None)?;
        if !matches!(name,"get_cards"|"validate_notes") {return Ok(value);}
        let value=previews.finish(value);
        Backend::result_json(&value)?;
        held.recheck(&())?;
        Ok(value)
    }
    fn cards(&self, c: &Connection, ctx: &Context, args: &Value, previews:&mut previews::Batch) -> Result<Value> {
        let mut cards=Vec::new(); let mut missing=Vec::new(); let mut bytes=0;let mut work=0;
        let ids=if let Some(count)=args["latest_count"].as_i64() {
            let mut q=c.prepare("SELECT id FROM cards WHERE id>0 ORDER BY id DESC LIMIT ?1").map_err(sql_error)?;
            let ids=q.query_map([count],|r|r.get::<_,i64>(0)).map_err(sql_error)?
                .collect::<rusqlite::Result<Vec<_>>>().map_err(sql_error)?;
            ids
        } else {
            args["card_ids"].as_array().ok_or_else(invalid)?.iter()
                .map(|id|input::id(id.as_str().ok_or_else(invalid)?)).collect::<Result<Vec<_>>>()?
        };
        for id in ids {
            if c.query_row("SELECT EXISTS(SELECT 1 FROM cards WHERE id=?1)",[id],|r|r.get::<_,bool>(0)).map_err(sql_error)? {
                let n=card_work(c,id)?;work+=n;if work>MAX_PAGE_WORK_BYTES {return Err(too_large());}
                let (mut card,mut state,flag)=card_header(c,id)?.ok_or_else(unsupported)?;
                let note=read::stored_note(c,arg_id(&card,"note_id")?)?.ok_or_else(unsupported)?;
                let nt=self.complete_card(c,ctx,&mut card,&mut state,&note)?;
                previews.stored(c,&card,&note,&nt,flag,args["preview_css"].as_str());
                push(&mut cards,card,&mut bytes)?;
            }
            else {missing.push(id.to_string());}
        }
        // Optional rendering has its own budget and cannot change admission or
        // truncate the ordinary card records. Search deliberately skips it.
        Ok(json!({"cards":cards,"missing_card_ids":missing}))
    }
    fn complete_card(&self,c:&Connection,ctx:&Context,value:&mut Value,state:&mut Sha256,stored:&read::StoredNote)->Result<meguri_model::notetype::Notetype> {
        let nt=read::notetype(c,stored.mid)?;
        state.update(read::revision_state(stored.state.clone(),&nt));
        hash_query(c,state,"SELECT id,name,mtime_secs,usn,config FROM notetypes WHERE id=?1",stored.mid)?;
        hash_query(c,state,"SELECT ntid,ord,name,mtime_secs,usn,config FROM templates WHERE ntid=?1 ORDER BY ord",stored.mid)?;
        value["note_type_id"]=json!(stored.mid.to_string());
        value["revision"]=json!(self.revision(ctx,&state.clone().finalize().into())?);
        checked_record(value)?;Ok(nt)
    }
    fn search_cards(&self, c: &Connection, ctx: &Context, args: &Value) -> Result<Value> {
        #[cfg(meguri_native_server)]
        let _scope=super::card_search::SearchScope::new(false);
        let (limit,shape,mut after)=self.start_page(ctx,"search_cards",args)?;
        let args=normalized_page(args)?;
        let query=args["query"].as_str().map(|q|regex::RegexBuilder::new(&regex::escape(q))
            .case_insensitive(true).build().map_err(|_|invalid())).transpose()?;
        let predicate=super::card_search::structured(c,&args)?;
        // Step matching SQL lazily: a later scalar failure must not discard a
        // valid prefix. The cursor stays before the failing candidate.
        let mut values=predicate.values.clone();values.push(rusqlite::types::Value::Integer(after));
        let mut q=c.prepare(&format!("SELECT c.id {} WHERE ({}) AND c.id>?{} ORDER BY c.id LIMIT {}",
            super::card_search::FROM,predicate.sql,values.len(),MAX_CANDIDATES+1)).map_err(sql_error)?;
        let mut rows=q.query(rusqlite::params_from_iter(values)).map_err(sql_error)?;
        let mut out=Vec::new();let mut bytes=0;let mut work=0;let mut examined=0;let mut more=false;let mut fit_stop=false;
        loop {
            let id=match rows.next().map_err(sql_error) {
                Ok(Some(row))=>row.get::<_,i64>(0).map_err(sql_error)?,
                Ok(None)=>break,
                Err(error) if error.code=="result_too_large" && !out.is_empty()=> {more=true;break;}
                Err(error)=>return Err(error),
            };
            if examined==MAX_CANDIDATES || out.len()==limit {more=true;break;}
            let raw=card_raw_work(c,id)?.ok_or_else(unsupported)?;
            if raw>MAX_PAGE_WORK_BYTES {return Err(too_large());}
            if work+raw>MAX_PAGE_WORK_BYTES {more=true;break;}
            work+=raw;
            let (mut value,mut state,_)=card_header(c,id)?.ok_or_else(unsupported)?;
            if !card_matches(&args,&value)? {examined+=1;after=id;continue;}
            // Reject numeric card filters before loading note text or layouts.
            let n=card_work(c,id)?;
            if n>MAX_PAGE_WORK_BYTES {return Err(too_large());}
            // card_work includes the card bytes already charged above. Replace
            // that provisional charge, so each candidate consumes its full work
            // once. A first candidate must either advance or fail closed.
            let full_work=work.checked_sub(raw).and_then(|used|used.checked_add(n)).ok_or_else(too_large)?;
            if full_work>MAX_PAGE_WORK_BYTES {
                if examined==0 {return Err(too_large());}
                more=true;break;
            }
            work=full_work;examined+=1;
            let note=read::stored_note(c,arg_id(&value,"note_id")?)?.ok_or_else(unsupported)?;
            let matches=args["note_type_id"].as_str().is_none_or(|mid|mid==note.mid.to_string())
                && query.as_ref().is_none_or(|q|note.fields.split('\u{1f}').any(|f|q.is_match(f)))
                && args["tag"].as_str().is_none_or(|tag|read::tag_list(&note.tags).iter().any(|t|unicase::UniCase::new(t.as_str())==unicase::UniCase::new(tag)));
            if matches {
                self.complete_card(c,ctx,&mut value,&mut state,&note)?;
                if !fits(&out,&value,bytes)? {more=true;fit_stop=true;break;}
                push(&mut out,value,&mut bytes)?;
            }
            after=id;
        }
        let incomplete=more && out.len()<limit && !fit_stop;
        self.finish_page(ctx,"search_cards",&shape,after,"cards",out,more,incomplete)
    }
    fn start_page(&self, ctx: &Context, name: &str, args: &Value) -> Result<(usize,String,i64)> {
        let limit=input::limit(args.get("limit").and_then(Value::as_u64).map(|v|v as usize))?;
        let filters=normalized_page(args)?;
        let shape=tokens::shape(&filters)?;
        let page=self.page(args.get("cursor").and_then(Value::as_str),ctx,name,&shape)?;
        if page.as_ref().is_some_and(|p|p.kind!=0) {return Err(invalid());}
        let after=page.map_or(0,|p|p.after);
        Ok((limit,shape,after))
    }
    #[allow(clippy::too_many_arguments)]
    fn finish_page(&self,ctx:&Context,name:&str,shape:&str,after:i64,key:&str,items:Vec<Value>,more:bool,incomplete:bool)->Result<Value> {
        let mut value=json!({"next_cursor":if more {Some(self.page_token(ctx,name,shape,0,after)?)} else {None}});
        value[key]=json!(items);
        if incomplete {value["scan_incomplete"]=json!(true);}
        Ok(value)
    }
}
fn card_header(c:&Connection,id:i64)->Result<Option<(Value,Sha256,i64)>> {
        if card_raw_work(c,id)?.is_none() {return Ok(None);}
        let mut q=c.prepare("SELECT id,nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data,CAST(ivl AS INTEGER) FROM cards WHERE id=?1").map_err(sql_error)?;
        let mut rows=q.query([id]).map_err(sql_error)?;
        let r=rows.next().map_err(sql_error)?.ok_or_else(unsupported)?;
        let mut state=object_state("card"); hash_row(&mut state,r)?;
        let num=|n|r.get::<_,i64>(n).map_err(sql_error);
        let note=num(1)?; let current=num(2)?; let home=num(15)?;
        if note<=0 || current<=0 || home<0 {return Err(unsupported());}
        let ordinal=u16::try_from(num(3)?).map_err(|_|unsupported())?;
        let kind=meguri_model::card::CardType::from_stored(num(6)?).ok_or_else(unsupported)?;
        let queue=meguri_model::card::CardQueue::from_stored(num(7)?).ok_or_else(unsupported)?;
        let unsigned=|n|num(n).and_then(|v|u32::try_from(v).map_err(|_|unsupported()));
        let tolerant_due=|n|->Result<i32> {match r.get_ref(n).map_err(sql_error)? {rusqlite::types::ValueRef::Integer(n)=>Ok(meguri_model::card::Card::i32_or_zero(n)),_=>Ok(0)}};
        let due=tolerant_due(8)?;let original=tolerant_due(14)?;
        let unit=if home!=0 && due<=0 {"filtered_position"} else {match queue {
            meguri_model::card::CardQueue::New=>if home!=0 {"filtered_position"}else{"position"},
            meguri_model::card::CardQueue::Learning|meguri_model::card::CardQueue::Preview=>"unix_seconds",
            meguri_model::card::CardQueue::Review|meguri_model::card::CardQueue::InterdayLearning=>"collection_day",
            _=>match kind {meguri_model::card::CardType::New=>if home!=0 {"filtered_position"}else{"position"},meguri_model::card::CardType::Learning|meguri_model::card::CardType::Relearning if due>1_000_000_000=>"unix_seconds",_=>"collection_day"},
        }};
        let data=meguri_model::card_data::CardData::parse(r.get_ref(17).map_err(sql_error)?.as_str().unwrap_or(""));
        if data.memory_state.as_ref().is_some_and(|m|!m.stability.is_finite() || !m.difficulty.is_finite()) {return Err(unsupported());}
        let original_unit=match kind {meguri_model::card::CardType::New=>"position",meguri_model::card::CardType::Learning|meguri_model::card::CardType::Relearning if original>1_000_000_000=>"unix_seconds",_=>"collection_day"};
        let flag=num(16)?;
        let value=json!({"card_id":id.to_string(),"note_id":note.to_string(),
            "template_ordinal":ordinal,"current_deck_id":current.to_string(),"home_deck_id":if home==0 {current}else{home}.to_string(),
            "flag":u8::try_from(flag).map_err(|_|unsupported())? & 7,"type":kind.stored(),"queue":queue.stored(),
            "due":{"value":due,"unit":unit},"original_due":if original==0 && home==0 {Value::Null}else{json!({"value":original,"unit":original_unit})},
            "interval":unsigned(18)?,"interval_unit":"days","repetitions":unsigned(11)?,"lapses":unsigned(12)?,
            "memory_state":data.memory_state.map(|m|json!({"stability":m.stability,"difficulty":m.difficulty})),
        });
        checked_record(&value)?; Ok(Some((value,state,flag)))
}
fn arg_id(args:&Value,key:&str)->Result<i64> {input::id(args[key].as_str().ok_or_else(invalid)?)}
fn checked_record(v:&Value)->Result<()> {if size(v)?>MAX_RECORD_BYTES {Err(too_large())}else{Ok(())}}
fn fits(out:&[Value],v:&Value,bytes:usize)->Result<bool> {
    checked_record(v)?;
    if bytes+size(v)?+TOKEN_RESERVE+4096>MAX_RESULT_BYTES {
        if out.is_empty() {return Err(too_large());} return Ok(false);
    } Ok(true)
}
fn push(out:&mut Vec<Value>,v:Value,bytes:&mut usize)->Result<()> {
    if !fits(out,&v,*bytes)? {return Err(too_large());} *bytes+=size(&v)?+1;out.push(v);Ok(())
}
fn record(c:&Connection,table:&str,id:i64,columns:&str)->Result<bool> {
    let expr=columns.split(',').map(|s|format!("coalesce(octet_length({s}),0)")).collect::<Vec<_>>().join("+");
    let n:Option<i64>=c.query_row(&format!("SELECT {expr} FROM {table} WHERE id=?1"),[id],|r|r.get(0)).optional().map_err(sql_error)?;
    match n {Some(n) if n<0 || n as u64>MAX_OBJECT_BYTES as u64=>Err(too_large()),_=>Ok(n.is_some())}
}
fn object_state(kind:&str)->Sha256 {
    let mut state=Sha256::new();state.update(b"mcp-object-v2");state.update((kind.len() as u64).to_le_bytes());state.update(kind.as_bytes());state
}
fn hash_row(hash:&mut Sha256,r:&rusqlite::Row<'_>)->Result<()> {
    hash.update((r.as_ref().column_count() as u64).to_le_bytes());
    for i in 0..r.as_ref().column_count() {tokens::hash_value(hash,r.get_ref(i).map_err(sql_error)?);} Ok(())
}
fn hash_query(c:&Connection,hash:&mut Sha256,sql:&str,id:impl rusqlite::ToSql)->Result<()> {
    hash.update((sql.len() as u64).to_le_bytes());hash.update(sql.as_bytes());
    let mut q=c.prepare(sql).map_err(sql_error)?;let mut rows=q.query([id]).map_err(sql_error)?;let mut count=0u64;
    while let Some(r)=rows.next().map_err(sql_error)? {hash.update([1]);hash_row(hash,r)?;count+=1;}
    hash.update([0]);hash.update(count.to_le_bytes());Ok(())
}
fn card_matches(args:&Value,v:&Value)->Result<bool> {
    for key in ["note_id","home_deck_id","current_deck_id","template_ordinal","flag"] {
        if args.get(key).is_some_and(|x|*x!=v[key]) {return Ok(false);}
    }
    if let Some(state)=args["state"].as_str() {
        let kind=v["type"].as_i64().ok_or_else(unsupported)?;let queue=v["queue"].as_i64().ok_or_else(unsupported)?;
        let matched=match state {"new"=>kind==0,"learning"=>kind==1,"review"=>kind==2,"relearning"=>kind==3,"suspended"=>queue== -1,"buried"=>matches!(queue,-2|-3),_=>false};
        if !matched {return Ok(false);}
    }
    for (field,lo,hi) in [("due","due_min","due_max"),("interval","interval_min","interval_max"),("lapses","lapses_min","lapses_max")] {
        let n=if field=="due" {&v[field]["value"]} else {&v[field]};
        let n=n.as_i64().ok_or_else(unsupported)?;
        if args[lo].as_i64().is_some_and(|lo|n<lo) || args[hi].as_i64().is_some_and(|hi|n>hi) {return Ok(false);}
    }
    Ok(true)
}
fn normalized_page(args:&Value)->Result<Value> {
    let mut filters=args.clone();let object=filters.as_object_mut().ok_or_else(invalid)?;object.remove("cursor");
    object.entry("limit").or_insert(json!(20));
    if object.get("include_descendants")==Some(&json!(false)) {object.remove("include_descendants");}
    if let Some(tag)=object.get_mut("tag") {let value=write::normalize_tag(tag.as_str().ok_or_else(invalid)?);*tag=json!(value);}
    Ok(filters)
}
fn capabilities()->Value {
    let tools=Backend::read_descriptors().into_iter().map(|(name,_,schema)|json!({"name":name,"inputSchema":schema,"securitySchemes":[{"scopes":["collection:read"]}]})).collect();
    Backend::runtime_capabilities(tools,&[],false)
}
impl Backend {
    pub fn runtime_capabilities(descriptors:Vec<Value>,granted:&[&str],direct_attachments:bool)->Value {
        let catalog_fingerprint=tokens::shape(&descriptors).expect("serializable catalog");
        let catalog_count=descriptors.len();
        let tools=descriptors.into_iter().map(|d|json!({"name":d["name"],"required_scopes":d["securitySchemes"][0]["scopes"],"input_schema":d["inputSchema"]})).collect::<Vec<_>>();
        let value=json!({"catalog":{"version":if cfg!(meguri_native_server) {"native-bulk-audit-1"}else{"portable-1"},"fingerprint":catalog_fingerprint,"tool_count":catalog_count},"tools":tools,"granted_scopes":granted,"modes":{"direct_attachments":direct_attachments,"staged_uploads":true},
            "limits":{"page_default":20,"page_max":50,"request_bytes":MAX_REQUEST_BYTES,"result_bytes":MAX_RESULT_BYTES,
                "record_bytes":MAX_RECORD_BYTES,"candidate_rows":MAX_CANDIDATES,"page_work_bytes":MAX_PAGE_WORK_BYTES,
                "validate_notes_batch_max":20,"duplicate_scope_max":notes::DUPLICATE_SCOPE,"duplicate_work_bytes":notes::DUPLICATE_WORK_BYTES,
                "duplicate_memory_bytes":notes::DUPLICATE_MEMORY_BYTES,
                "check_collection_candidates":super::integrity::CHECK_CANDIDATES,
                "check_collection_work_bytes":super::integrity::CHECK_WORK_BYTES,
                "check_collection_page_millis":500,"count_rows_max":MAX_COUNT_ROWS}});
        #[cfg(meguri_native_server)]
        let value={
            let mut value=value;
            value["limits"]["preview_snapshot_bytes"]=json!(super::management::MAX_SNAPSHOT_BYTES);
            value["limits"]["preview_snapshot_rows"]=Value::Null;
            value["limits"]["preview_capture"]=json!("changed_rows_only");
            value["limits"]["search_selection_max"]=json!(super::card_search::MAX_SELECTION);
            value["limits"]["compact_card_page_max"]=json!(1000);
            value["limits"]["compact_card_page_default"]=json!(200);
            value["limits"]["bulk_note_page_default"]=json!(bulk::PAGE);
            value["limits"]["bulk_note_page_max"]=json!(bulk::PAGE);
            value["limits"]["bulk_candidate_max"]=json!(bulk::ROWS);
            value["limits"]["bulk_work_bytes"]=json!(bulk::WORK_BYTES);
            value["limits"]["bulk_work_bytes_basis"]=json!("maximum working set: per-row input/render/predicates plus bounded retained IDs and caches; streamed cumulative input may exceed this; numeric sorts retain cumulative input limits");
            value["limits"]["bulk_type_cache_bytes"]=json!(16*1024*1024);
            value["limits"]["bulk_work_millis"]=json!(bulk::SCAN_MILLIS);
            value["limits"]["bulk_sqlite_instructions"]=json!(bulk::SQLITE_INSTRUCTIONS);
            value["limits"]["bulk_regex_program_bytes"]=json!(256*1024);
            value["limits"]["audit_page_max"]=json!(bulk::PAGE);
            value["limits"]["notes_download_bytes"]=json!(bulk::FILE_BYTES);
            value["bulk_guidance"]=json!(bulk::GUIDANCE);
            value["limits"]["safety_collection_bytes"]=json!(super::safety::MAX_COLLECTION_BYTES);
            value["limits"]["preview_bounded_note_type"]=json!({"action":"update_note_type",
                "patches":["css","field_options","template_options_except_front_name_deck_id"],
                "excluded":["name","field_name","template_name","front","deck_id"],
                "requires":"no implicit normalization or opaque-column replacement",
                "scope":"col row, target notetype, all its fields and templates; keyed dependencies only",
                "dependency_rows":super::management::projection::MAX_ROWS,
                "dependency_bytes":super::management::projection::MAX_BYTES,
                "source_collection_size_limit":false,"source_collection_rows_limit":false,
                "entry_points":["update_note_type","preview_changes"],
                "required_index":"idx_notetypes_name (unique, nonpartial, name COLLATE unicase)"});
            value["limits"]["preview_changes_max"]=json!(super::management::MAX_CHANGES);
            value["limits"]["preview_change_bytes"]=json!(super::management::MAX_IMAGE_BYTES);
            value
        };
        value
    }
    #[cfg(meguri_native_server)]
    pub(crate) fn preview_limits_description()->String {
        format!("Native previews track changed keyed rows only, including newly inserted logs; historic review rows do not consume the change budget. Everyday manage_tags, set_card_state, move_cards and set_due_date actions (including atomic_plan) use trusted target/dependency staging, independent of source collection size or row count, with at most 50000 dependency rows and 32 MiB dependency bytes. Mandatory destructive backups are separate: at most {} collection bytes, plus independent media/manifest bounds. Other domain actions use private SQLite staging (at most {} bytes, no collection row cap), still tracking only changes. Plans allow {} changed rows / {} serialized change bytes. Search selectors allow 10000 cards, deduplicate notes for tagging, return exact count and sample, and reject identity/revision drift before apply. A CSS/options-only update_note_type retains its narrower {}-row / {}-byte keyed dependency bound. No uploaded triggers or views execute. Limits report actual/limit/unit without content.",
            super::safety::MAX_COLLECTION_BYTES,super::management::MAX_SNAPSHOT_BYTES,
            super::management::MAX_CHANGES,super::management::MAX_IMAGE_BYTES,
            super::management::projection::MAX_ROWS,super::management::projection::MAX_BYTES)
    }
}
const MAX_COUNT_ROWS:usize=65_536;
#[derive(Default)]
struct Work {rows:usize,bytes:usize}
impl Work {
    fn charge(&mut self,bytes:usize)->Result<()> {
        self.rows+=1;self.bytes=self.bytes.checked_add(bytes+32).ok_or_else(too_large)?;
        if self.rows>MAX_COUNT_ROWS || self.bytes>MAX_PAGE_WORK_BYTES {Err(too_large())} else {Ok(())}
    }
}

fn card_work(c:&Connection,id:i64)->Result<usize> {
    let raw=card_raw_work(c,id)?.ok_or_else(unsupported)?;
    // Account for dependent bytes even though compact card output omits them.
    let n:i64=c.query_row("SELECT coalesce(octet_length(n.guid),0)+coalesce(octet_length(n.tags),0)+coalesce(octet_length(n.flds),0)+coalesce(octet_length(n.sfld),0)+coalesce(octet_length(n.data),0)+octet_length(t.name)+octet_length(t.config) FROM cards c JOIN notes n ON n.id=c.nid JOIN notetypes t ON t.id=n.mid WHERE c.id=?1",[id],|r|r.get(0)).map_err(sql_error)?;
    let layout:i64=c.query_row("SELECT coalesce((SELECT sum(octet_length(name)+octet_length(config)) FROM fields WHERE ntid=n.mid),0)+coalesce((SELECT sum(octet_length(name)+octet_length(config)) FROM templates WHERE ntid=n.mid),0) FROM cards c JOIN notes n ON n.id=c.nid WHERE c.id=?1",[id],|r|r.get(0)).map_err(sql_error)?;
    let total=n.checked_add(layout).and_then(|n|n.checked_add(16)).ok_or_else(too_large)?;
    raw.checked_add(usize::try_from(total).map_err(|_|too_large())?).ok_or_else(too_large)
}

fn card_raw_work(c:&Connection,id:i64)->Result<Option<usize>> {
    // Revision hashing consumes every raw column, even tolerant due/odue and
    // cast interval values. Measure TEXT/BLOB bytes in SQLite before selecting
    // the row; checking ValueRef after SELECT would already materialize them.
    const COLUMNS:&str="id,nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data";
    let bytes=COLUMNS.split(',').map(|col|format!("CASE WHEN typeof({col}) IN ('text','blob') THEN octet_length({col}) ELSE 0 END"))
        .collect::<Vec<_>>().join("+");
    let n:Option<i64>=c.query_row(&format!("SELECT {bytes}+144 FROM cards WHERE id=?1"),[id],|r|r.get(0)).optional().map_err(sql_error)?;
    n.map(|n| {
        let n=usize::try_from(n).map_err(|_|too_large())?;
        if n>MAX_OBJECT_BYTES+144 {return Err(too_large());}
        Ok(n)
    }).transpose()
}

fn notetype_work(nt:&meguri_model::notetype::Notetype)->usize {
    nt.name.len()+nt.config.to_bytes().len()
        +nt.fields.iter().map(|f|f.name.len()+f.config.to_bytes().len()).sum::<usize>()
        +nt.templates.iter().map(|t|t.name.len()+t.config.to_bytes().len()).sum::<usize>()
}

fn note_work(c:&Connection,id:i64,layout:bool)->Result<usize> {
    let n:i64=c.query_row("SELECT coalesce(octet_length(guid),0)+coalesce(octet_length(tags),0)+coalesce(octet_length(flds),0)+coalesce(octet_length(sfld),0)+coalesce(octet_length(data),0)+80 FROM notes WHERE id=?1",[id],|r|r.get(0)).map_err(sql_error)?;
    let mut total=usize::try_from(n).map_err(|_|too_large())?;
    if layout {
        let n:i64=c.query_row("SELECT octet_length(t.name)+octet_length(t.config)+coalesce((SELECT sum(octet_length(name)+octet_length(config)+32) FROM fields WHERE ntid=t.id),0)+coalesce((SELECT sum(octet_length(name)+octet_length(config)+48) FROM templates WHERE ntid=t.id),0) FROM notes n JOIN notetypes t ON t.id=n.mid WHERE n.id=?1",[id],|r|r.get(0)).map_err(sql_error)?;
        total=total.checked_add(usize::try_from(n).map_err(|_|too_large())?).ok_or_else(too_large)?;
    }
    Ok(total)
}

#[cfg(test)]
mod card_bound_tests {
    use super::*;

    fn fixture()->Connection {
        let c=Connection::open_in_memory().unwrap();
        crate::collection::unicase::register(&c).unwrap();
        c.execute_batch(include_str!("../schema.sql")).unwrap();
        card(&c,1);
        c
    }
    fn card(c:&Connection,id:i64) {
        c.execute("INSERT INTO cards VALUES(?1,10,1,0,1,0,0,0,1,0,0,0,0,0,0,0,0,'{}')",[id]).unwrap();
    }
    fn context()->Context {Context {account:"generated-card-bounds".into(),publication:"generated-publication".into()}}

    fn fixture_with_note()->Connection {
        use meguri_model::proto::{ProtoBlob,notetype::{NotetypeConfig,FieldConfig,TemplateConfig}};
        let c=fixture();
        let config=ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned();
        c.execute("INSERT INTO notetypes VALUES(10,'Generated',0,0,?1)",[config]).unwrap();
        let field=ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned();
        for (ord,name) in [(0,"Front"),(1,"Back")] {
            c.execute("INSERT INTO fields VALUES(10,?1,?2,?3)",params![ord,name,field]).unwrap();
        }
        let template=ProtoBlob::new(TemplateConfig::default()).to_bytes().into_owned();
        c.execute("INSERT INTO templates VALUES(10,0,'Generated',0,0,?1)",[template]).unwrap();
        c.execute("INSERT INTO notes VALUES(10,'generated-guid',10,0,0,' Generated ',?1,'',0,0,'')",
            ["CAFÉ K ς A.+[x]\\b\u{1f}tail"]).unwrap();
        c
    }

    #[test]
    fn card_queries_fold_unicode_escape_literals_and_keep_field_boundaries_across_pages() {
        let c=fixture_with_note();
        card(&c,2);
        let b=Backend::new([8;32]);let ctx=context();let changes=c.total_changes();
        for query in ["café","K","Σ",r"a.+[X]\b","TAIL"] {
            let args=json!({"query":query,"tag":"generated","limit":1});
            Backend::validate_read("search_cards",&args).unwrap();
            let first=b.search_cards(&c,&ctx,&args).unwrap();
            assert_eq!(first["cards"].as_array().unwrap().len(),1,"{query}");
            assert_eq!(first["cards"][0]["card_id"],"1","{query}");
            assert!(first["next_cursor"].is_string());
            let mut next=args.clone();next["cursor"]=first["next_cursor"].clone();
            let second=b.search_cards(&c,&ctx,&next).unwrap();
            assert_eq!(second["cards"].as_array().unwrap().len(),1,"{query}");
            assert_eq!(second["cards"][0]["card_id"],"2","{query}");
            assert!(second["next_cursor"].is_null());
        }
        for query in ["Azzx",r"a\.+\[x\]\\b","b\u{1f}tail","absent"] {
            let page=b.search_cards(&c,&ctx,&json!({"query":query})).unwrap();
            assert_eq!(page["cards"],json!([]),"{query}");
            assert!(page["next_cursor"].is_null());
            assert!(page.get("scan_incomplete").is_none());
        }
        let page=b.search_cards(&c,&ctx,&json!({"query":"café","tag":"absent"})).unwrap();
        assert_eq!(page["cards"],json!([]));
        assert_eq!(c.total_changes(),changes);
    }

    #[test]
    fn structured_pages_keep_valid_prefix_and_resume_before_oversized_sql_input() {
        for (filter,column,valid) in [("query","flds","tail"),("tag","tags"," Generated ")] {
            for limit in [1,3] {
                let c=fixture_with_note();let b=Backend::new([8;32]);let ctx=context();
                for id in 2..=4 {card(&c,id);}
                c.execute("INSERT INTO notes VALUES(11,'generated-later',10,0,0,' Generated ','tail','',0,0,'')",[]).unwrap();
                c.execute_batch("UPDATE cards SET nid=11 WHERE id IN (2,3); UPDATE cards SET type=2,queue=2 WHERE id=2").unwrap();
                c.execute(&format!("UPDATE notes SET {column}=?1 WHERE id=11"),["x".repeat(MAX_OBJECT_BYTES+1)]).unwrap();
                let mut args=json!({"state":"new","limit":limit});
                args[filter]=json!(if filter=="query" {"tail"}else{"generated"});
                let first=b.search_cards(&c,&ctx,&args).unwrap();
                assert_eq!(first["cards"].as_array().unwrap().len(),1,"{filter} limit={limit}");
                assert_eq!(first["cards"][0]["card_id"],"1");
                assert!(first["next_cursor"].is_string());
                let mut next=args.clone();next["cursor"]=first["next_cursor"].clone();
                assert_eq!(b.search_cards(&c,&ctx,&next).unwrap_err().code,"result_too_large");
                // Repair only the failing input. The cursor must still visit
                // card 3; card 2 remains excluded by the SQL state filter.
                c.execute(&format!("UPDATE notes SET {column}=?1 WHERE id=11"),[valid]).unwrap();
                let resumed=b.search_cards(&c,&ctx,&next).unwrap();
                assert_eq!(resumed["cards"][0]["card_id"],"3");
                if limit==1 {
                    next["cursor"]=resumed["next_cursor"].clone();
                    let last=b.search_cards(&c,&ctx,&next).unwrap();
                    assert_eq!(last["cards"][0]["card_id"],"4");assert!(last["next_cursor"].is_null());
                }else {
                    assert_eq!(resumed["cards"][1]["card_id"],"4");assert!(resumed["next_cursor"].is_null());
                }
            }
        }
    }

    #[test]
    fn oversized_raw_columns_fail_before_header_hash_or_dependent_loads() {
        for column in ["nid","did","ord","mod","usn","type","queue","due","ivl","factor","reps","lapses","left","odue","odid","flags","data"] {
            for value in [rusqlite::types::Value::Text("x".repeat(MAX_OBJECT_BYTES+1)),
                rusqlite::types::Value::Blob(vec![0;MAX_OBJECT_BYTES+1])] {
                let c=fixture();
                c.execute(&format!("UPDATE cards SET {column}=?1"),[value]).unwrap();
                assert_eq!(card_header(&c,1).err().unwrap().code,"result_too_large","{column}");
                let b=Backend::new([8;32]);
                assert_eq!(b.cards(&c,&context(),&json!({"card_ids":["1"]}),&mut previews::Batch::default()).unwrap_err().code,"result_too_large","{column}");
                assert_eq!(b.search_cards(&c,&context(),&json!({})).unwrap_err().code,"result_too_large","{column}");
                let page=b.search_cards(&c,&context(),&json!({"state":"review"})).unwrap();
                assert_eq!(page["cards"],json!([]),"{column}");
                assert!(page["next_cursor"].is_null(),"{column}");
                assert!(page.get("scan_incomplete").is_none(),"{column}");
            }
        }
    }

    #[test]
    fn all_raw_bytes_count_toward_card_record_and_page_work() {
        let c=fixture_with_note();
        let b=Backend::new([8;32]);let ctx=context();
        let text="x".repeat(300_000);
        c.execute("UPDATE cards SET due=?1,odue=?1",[&text]).unwrap();
        assert_eq!(card_header(&c,1).err().unwrap().code,"result_too_large");
        assert_eq!(b.search_cards(&c,&ctx,&json!({})).unwrap_err().code,"result_too_large");
        c.execute("UPDATE cards SET due=?1,odue=0",["x".repeat(220_000)]).unwrap();
        for id in 2..=10 {
            card(&c,id);
            c.execute("UPDATE cards SET due=?1 WHERE id=?2",params!["x".repeat(220_000),id]).unwrap();
        }
        // SQL exhausts nonmatches without loading or hashing their raw columns.
        let page=b.search_cards(&c,&ctx,&json!({"state":"review"})).unwrap();
        assert_eq!(page["cards"],json!([]));assert!(page["next_cursor"].is_null());
        assert!(page.get("scan_incomplete").is_none());
        // Matching cards still consume their full raw work and stop at the bound.
        let page=b.search_cards(&c,&ctx,&json!({"state":"new"})).unwrap();
        let count=page["cards"].as_array().unwrap().len();
        assert!(count>0 && count<10);
        let work=card_work(&c,1).unwrap();
        assert!(count*work<=MAX_PAGE_WORK_BYTES);
        assert!((count+1)*work>MAX_PAGE_WORK_BYTES);
        assert_eq!(page["scan_incomplete"],true);
        assert!(page["next_cursor"].is_string());
        let end=b.search_cards(&c,&ctx,&json!({"state":"new","cursor":page["next_cursor"]})).unwrap();
        assert_eq!(end["cards"].as_array().unwrap().len(),10-count);
        assert!(end["next_cursor"].is_null());
        assert!(end.get("scan_incomplete").is_none());
    }

    #[test]
    fn bounded_tolerant_columns_keep_read_values_and_raw_revision_evidence() {
        let c=fixture();
        c.execute("UPDATE cards SET due='first',odue=?1,ivl=3.75,mod='opaque',usn='opaque'",[b"opaque".as_slice()]).unwrap();
        let (first,state,_)=card_header(&c,1).unwrap().unwrap();
        assert_eq!(first["due"]["value"],0);assert!(first["original_due"].is_null());assert_eq!(first["interval"],3);
        c.execute("UPDATE cards SET due='other'",[]).unwrap();
        let (second,other,_)=card_header(&c,1).unwrap().unwrap();
        assert_eq!(first,second);
        assert_ne!(state.finalize().to_vec(),other.finalize().to_vec());
    }
}

// Native pinned scans reuse these exact query implementations on the adapter's
// already established read transaction. This seam never opens/selects a path.
#[cfg(meguri_native_server)]
pub(super) fn scan_read(backend: &Backend, c: &Connection, ctx: &Context, name: &str, args: &Value) -> Result<Value> {
    match name {
        "search_notes" => bulk::search(backend, c, ctx, args),
        "audit_cards" => bulk::audit(backend, c, ctx, args),
        "search_cards" => super::card_search::query(backend, c, ctx, name, args),
        _ => Err(invalid()),
    }
}
