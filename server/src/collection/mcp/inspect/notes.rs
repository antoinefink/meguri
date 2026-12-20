// SPDX-License-Identifier: MIT
use super::*;
use sha1::Sha1;
#[cfg(not(target_arch = "wasm32"))]
use std::time::{Duration, Instant};

#[cfg(meguri_native_server)]
pub(super) const DUPLICATE_SCOPE: usize = 100_000;
#[cfg(not(meguri_native_server))]
pub(super) const DUPLICATE_SCOPE: usize = MAX_CANDIDATES;
#[cfg(meguri_native_server)]
pub(super) const DUPLICATE_WORK_BYTES: usize = 128 * 1024 * 1024;
#[cfg(not(meguri_native_server))]
pub(super) const DUPLICATE_WORK_BYTES: usize = MAX_PAGE_WORK_BYTES;
#[cfg(meguri_native_server)]
pub(super) const DUPLICATE_MEMORY_BYTES: usize = 32 * 1024 * 1024;
#[cfg(not(meguri_native_server))]
pub(super) const DUPLICATE_MEMORY_BYTES: usize = MAX_PAGE_WORK_BYTES;

// Only compact field positions survive a type load. In particular, CSS and
// template bodies never accumulate in this cache or get decoded for each note.
#[derive(Clone, Copy)]
struct DuplicateField { count: usize, ordinal: Option<usize> }
struct DuplicateGroup { ids: Vec<i64>, record_bytes: usize }
struct DuplicateBudget {
    work: usize, memory: usize,
    #[cfg(not(target_arch = "wasm32"))]
    started: Instant,
}
impl DuplicateBudget {
    fn new() -> Self {
        Self { work: 0, memory: 0, #[cfg(not(target_arch = "wasm32"))] started: Instant::now() }
    }
    fn check(&self) -> Result<()> {
        if self.work > DUPLICATE_WORK_BYTES || self.memory > DUPLICATE_MEMORY_BYTES { return Err(too_large()); }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let millis = if cfg!(meguri_native_server) { 12_000 } else { 500 };
            if self.started.elapsed() >= Duration::from_millis(millis) { return Err(too_large()); }
        }
        Ok(())
    }
    fn work(&mut self, n: usize) -> Result<()> {
        self.work = self.work.checked_add(n).ok_or_else(too_large)?;
        self.check()
    }
    fn memory(&mut self, n: usize) -> Result<()> {
        self.memory = self.memory.checked_add(n).ok_or_else(too_large)?;
        self.check()
    }
}

impl Backend {
    pub(super) fn export_notes(&self,c:&Connection,ctx:&Context,args:&Value)->Result<Value> {
        let (limit,shape,mut after)=self.start_page(ctx,"export_notes",args)?;
        let mid=args["note_type_id"].as_str().map(input::id).transpose()?;
        let mut q=c.prepare(if mid.is_some() {"SELECT id FROM notes INDEXED BY idx_notes_mid WHERE id>?1 AND mid=?2 ORDER BY id LIMIT 201"}else{"SELECT id FROM notes WHERE id>?1 AND ?2 IS NULL ORDER BY id LIMIT 201"}).map_err(sql_error)?;
        let ids=q.query_map(params![after,mid],|r|r.get::<_,i64>(0)).map_err(sql_error)?.collect::<rusqlite::Result<Vec<_>>>().map_err(sql_error)?;
        let mut out=Vec::new();let mut bytes=0;let mut work=0;let mut more=false;let mut examined=0;let mut fit_stop=false;
        for id in ids {
            if examined==MAX_CANDIDATES || out.len()==limit {more=true;break;}
            let n=note_work(c,id,true)?;
            if n>MAX_PAGE_WORK_BYTES {return Err(too_large());}
            if work+n>MAX_PAGE_WORK_BYTES {more=true;break;}
            examined+=1;work+=n;
            let note=read::stored_note(c,id)?.ok_or_else(unsupported)?;
            let nt=read::notetype(c,note.mid)?;
            let value=serde_json::to_value(self.note_result(ctx,&note,&nt)?).map_err(|_|unsupported())?;
            if !fits(&out,&value,bytes)? {more=true;fit_stop=true;break;}
            push(&mut out,value,&mut bytes)?;after=id;
        }
        let incomplete=more && out.len()<limit && !fit_stop;
        self.finish_page(ctx,"export_notes",&shape,after,"notes",out,more,incomplete)
    }
    pub(super) fn validate_notes(&self,c:&Connection,_ctx:&Context,args:&Value,previews:&mut previews::Batch)->Result<Value> {
        let mut out=Vec::new();let mut bytes=0;let mut work=0;let mut candidates=0;
        let config_bytes:i64=c.query_row("SELECT coalesce((SELECT octet_length(val) FROM config WHERE key='normalize_note_text' AND typeof(val)='blob' AND octet_length(val)<=524288),0)",[],|r|r.get(0)).map_err(sql_error)?;
        work+=usize::try_from(config_bytes).map_err(|_|too_large())?;
        let normalize=objects::typed_config(c,"normalize_note_text")?.and_then(|v|v.as_bool()).unwrap_or(true);
        let mut types=BTreeMap::new();let mut decks=BTreeMap::new();
        for (index,proposal) in args["notes"].as_array().ok_or_else(invalid)?.iter().enumerate() {
            let id=arg_id(proposal,"note_type_id")?;
            if !record(c,"notetypes",id,"name,config")? {return Err(Error::new("not_found"));}
            if let std::collections::btree_map::Entry::Vacant(entry)=types.entry(id) {
                let nt=read::notetype(c,id)?;generation::validate_type(&nt)?;
                work+=notetype_work(&nt);if work>MAX_PAGE_WORK_BYTES {return Err(too_large());}entry.insert(nt);
            }
            let nt=types.get(&id).ok_or_else(unsupported)?;
            let deck_id=arg_id(proposal,"deck_id")?;
            if let std::collections::btree_map::Entry::Vacant(entry)=decks.entry(deck_id) {
                let n:Option<i64>=c.query_row("SELECT coalesce(octet_length(name),0)+coalesce(octet_length(common),0)+coalesce(octet_length(kind),0) FROM decks WHERE id=?1",[deck_id],|r|r.get(0)).optional().map_err(sql_error)?;
                work+=usize::try_from(n.ok_or_else(||Error::new("not_found"))?).map_err(|_|too_large())?;
                if work>MAX_PAGE_WORK_BYTES {return Err(too_large());}
                let deck=read::deck(c,deck_id)?.ok_or_else(||Error::new("not_found"))?;
                if !matches!(&deck.kind.kind,DeckKind::Normal(_)) {return Err(invalid());}entry.insert(deck);
            }
            let fields:Fields=serde_json::from_value(proposal["fields"].clone()).map_err(|_|invalid())?;
            let saved=write::patch_fields_normalized(nt,None,&fields,&[],normalize)?;
            let tags:Vec<String>=proposal.get("tags").map(|v|serde_json::from_value(v.clone())).transpose().map_err(|_|invalid())?.unwrap_or_default();
            let (tags,_)=write::canonical_tags(c,&tags)?;
            let mut ordinals=generation::required(nt,&saved,&tags);
            let fallback=ordinals.is_empty();if fallback {ordinals.insert(0);}
            let raw=saved.split('\u{1f}').next().unwrap_or("");
            let comparison=super::super::super::notes::comparison_text(raw);
            let digest=Sha1::digest(comparison.as_bytes());let checksum=u32::from_be_bytes(digest[..4].try_into().map_err(|_|unsupported())?);
            let mut q=c.prepare("SELECT id,mid FROM notes INDEXED BY ix_notes_csum WHERE csum=?1 ORDER BY id LIMIT ?2").map_err(sql_error)?;
            let ids=q.query_map(params![checksum,(MAX_CANDIDATES-candidates+1) as i64],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).map_err(sql_error)?.collect::<rusqlite::Result<Vec<_>>>().map_err(sql_error)?;
            let mut duplicates=Vec::new();candidates+=ids.len();if candidates>MAX_CANDIDATES {return Err(too_large());}
            work+=ids.len()*16;if work>MAX_PAGE_WORK_BYTES {return Err(too_large());}
            for (note_id,mid) in ids {
                if mid!=id {continue;}
                work+=note_work(c,note_id,false)?;if work>MAX_PAGE_WORK_BYTES {return Err(too_large());}
                let other=read::stored_note(c,note_id)?.ok_or_else(unsupported)?;
                let first=other.fields.split('\u{1f}').next().unwrap_or("");
                if super::super::super::notes::comparison_text(first)==comparison {duplicates.push(note_id.to_string());}
            }
            let mut issues=Vec::new();if comparison.trim().is_empty() {issues.push("empty_first_field");}
            if !duplicates.is_empty() {issues.push("duplicate_first_field");}
            if fallback {issues.push("fallback_card");}
            for &ordinal in &ordinals {
                previews.draft(nt,&saved,&tags,index,ordinal);
            }
            push(&mut out,json!({"index":index,"note_type_id":id.to_string(),"deck_id":proposal["deck_id"],
                "issues":issues,"duplicate_note_ids":duplicates,"generated_template_ordinals":ordinals,
                "canonical_tags":read::tag_list(&tags)}),&mut bytes)?;
        }
        Ok(json!({"notes":out,"writes":false}))
    }
    pub(super) fn duplicates(&self,c:&Connection,ctx:&Context,args:&Value)->Result<Value> {
        self.duplicates_with_budget(c,ctx,args,DuplicateBudget::new())
    }
    fn duplicates_with_budget(&self,c:&Connection,ctx:&Context,args:&Value,mut budget:DuplicateBudget)->Result<Value> {
        let limit=input::limit(args["limit"].as_u64().map(|n|n as usize))?;
        let shape=tokens::shape(&normalized_page(args)?)?;
        let after=self.name_page(args["cursor"].as_str(),ctx,"find_duplicates",&shape)?;
        let field=args["field"].as_str().ok_or_else(invalid)?;
        let mid=args["note_type_id"].as_str().map(input::id).transpose()?;
        for table in ["notes","notetypes","fields","templates"] {
            super::super::integrity::table_keys(c,table,matches!(table,"fields"|"templates"))?;
        }
        if mid.is_some() { super::super::integrity::note_scope_index(c)?; }
        // Stream primary-key order, with only one lookahead. Both length checks
        // happen in SQLite before any text is materialized, including NULs.
        // Do not load/hash full notes or trust stored checksums for grouping.
        let source=if mid.is_some() {"notes INDEXED BY idx_notes_mid WHERE mid=?1"}else{"notes NOT INDEXED WHERE ?1 IS NULL"};
        let raw="coalesce(octet_length(guid),0)+coalesce(octet_length(tags),0)+coalesce(octet_length(flds),0)+coalesce(octet_length(sfld),0)+coalesce(octet_length(data),0)";
        let content="octet_length(flds)+octet_length(tags)";
        let sql=format!("SELECT id,CASE WHEN typeof(mid)='integer' THEN mid END,CASE WHEN typeof(mod)='integer' THEN mod END,{raw},{content},
            CASE WHEN {raw}<=?2 AND {content}<=?3 THEN flds END,
            CASE WHEN {raw}<=?2 AND {content}<=?3 THEN tags END
            FROM {source} ORDER BY id LIMIT ?4");
        let mut q=c.prepare(&sql).map_err(sql_error)?;
        let mut rows=q.query(params![mid,MAX_OBJECT_BYTES as i64,MAX_RECORD_BYTES as i64,(DUPLICATE_SCOPE+1) as i64]).map_err(sql_error)?;
        let mut groups=BTreeMap::<String,DuplicateGroup>::new();
        let mut types=BTreeMap::<i64,DuplicateField>::new();
        let mut examined=0;
        while let Some(row)=rows.next().map_err(sql_error)? {
            budget.check()?;
            if examined==DUPLICATE_SCOPE {return Err(too_large());}
            examined+=1;
            let raw=usize::try_from(row.get::<_,i64>(3).map_err(sql_error)?).map_err(|_|too_large())?;
            let content=usize::try_from(row.get::<_,i64>(4).map_err(sql_error)?).map_err(|_|too_large())?;
            if raw>MAX_OBJECT_BYTES || content>MAX_RECORD_BYTES {return Err(too_large());}
            budget.work(raw+80)?;
            let id=row.get::<_,i64>(0).map_err(sql_error)?;
            let mid=row.get::<_,i64>(1).map_err(sql_error)?;
            if id<=0 || mid<=0 {return Err(unsupported());}
            let _modified=row.get::<_,i64>(2).map_err(sql_error)?;
            let fields=row.get_ref(5).map_err(sql_error)?.as_str().map_err(|_|unsupported())?;
            let _tags=row.get_ref(6).map_err(sql_error)?.as_str().map_err(|_|unsupported())?;
            if let std::collections::btree_map::Entry::Vacant(entry)=types.entry(mid) {
                // read::notetype validates raw sizes and bounded children before
                // decoding. Charge that work once, then discard the full type.
                let nt=read::notetype(c,mid)?;
                budget.work(notetype_work(&nt))?;
                budget.memory(128)?;
                entry.insert(DuplicateField {count:nt.fields.len(),ordinal:nt.fields.iter().position(|f|f.name==field)});
            }
            let layout=types.get(&mid).ok_or_else(unsupported)?;
            if fields.split('\u{1f}').count()!=layout.count {return Err(unsupported());}
            let Some(ord)=layout.ordinal else {continue;};
            let value=fields.split('\u{1f}').nth(ord).ok_or_else(unsupported)?;
            let stripped=super::super::super::notes::comparison_text(value);
            let mut collapsed=String::with_capacity(stripped.len());
            for word in stripped.split_whitespace() {
                if !collapsed.is_empty() {collapsed.push(' ');}
                collapsed.push_str(word);
            }
            let key=simple_fold(&collapsed)?;
            budget.check()?;
            if key.is_empty() {continue;}
            budget.memory(32)?;
            let group=match groups.entry(key) {
                std::collections::btree_map::Entry::Occupied(entry)=>entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry)=> {
                    // Conservative accounting covers nodes, key capacity and
                    // Vec growth. Transient normalization is bounded by the
                    // single content record, independently of retained groups.
                    budget.memory(entry.key().len().checked_mul(2).and_then(|n|n.checked_add(256)).ok_or_else(too_large)?)?;
                    let record_bytes=serde_json::to_string(entry.key()).map_err(|_|unsupported())?.len()+"{\"key\":,\"note_ids\":[]}".len();
                    entry.insert(DuplicateGroup {ids:Vec::new(),record_bytes})
                }
            };
            group.record_bytes+=id.to_string().len()+if group.ids.is_empty() {2}else{3};
            group.ids.push(id);
            if group.ids.len()>1 && group.record_bytes>MAX_RECORD_BYTES {return Err(too_large());}
        }
        budget.check()?;
        let mut out=Vec::new();let mut bytes=0;let mut last=None;let mut more=false;let mut found=after.is_none();
        for (key,group) in groups.into_iter().filter(|(_,group)|group.ids.len()>1) {
            budget.check()?;
            if !found {found=Some(self.name_binding(ctx,"find_duplicates",&shape,&key)?)==after;continue;}
            if out.len()==limit {more=true;break;}
            let ids=group.ids.into_iter().map(|id|id.to_string()).collect::<Vec<_>>();
            let v=json!({"key":key,"note_ids":ids});if !fits(&out,&v,bytes)? {more=true;break;}
            push(&mut out,v,&mut bytes)?;last=Some(key);
        }
        budget.check()?;
        if !found {return Err(conflict());}
        Ok(json!({"groups":out,"next_cursor":if more {Some(self.name_page_token(ctx,"find_duplicates",&shape,last.as_deref().ok_or_else(unsupported)?)?)}else{None}}))
    }
}
pub(super) fn simple_fold(text:&str)->Result<String> {
    use regex_syntax::hir::{ClassUnicode,ClassUnicodeRange};
    text.chars().map(|c|{
        // ASCII's simple-fold representative is its uppercase code point,
        // including K/S whose equivalence classes also contain non-ASCII.
        if c.is_ascii() {return Ok(c.to_ascii_uppercase());}
        let mut class=ClassUnicode::new([ClassUnicodeRange::new(c,c)]);
        class.try_case_fold_simple().map_err(|_|unsupported())?;
        class.iter().next().map(|r|r.start()).ok_or_else(unsupported)
    }).collect()
}


#[cfg(all(test, not(target_arch = "wasm32")))]
mod duplicate_budget_tests {
    use super::*;
    use meguri_model::proto::{ProtoBlob,notetype::{NotetypeConfig,FieldConfig,TemplateConfig}};

    #[test]
    fn duplicates_reject_nonpositive_note_and_note_type_ids() {
        for (id,mid) in [(0,10),(-1,10),(1,0),(1,-1),(1,10)] {
            let c=Connection::open_in_memory().unwrap();
            crate::collection::unicase::register(&c).unwrap();
            c.execute_batch(include_str!("../../schema.sql")).unwrap();
            c.execute("INSERT INTO notetypes VALUES(?1,'Generated',0,0,?2)",
                params![mid,ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned()]).unwrap();
            c.execute("INSERT INTO fields VALUES(?1,0,'Front',?2)",
                params![mid,ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();
            c.execute("INSERT INTO templates VALUES(?1,0,'Generated',0,0,?2)",
                params![mid,ProtoBlob::new(TemplateConfig::default()).to_bytes().into_owned()]).unwrap();
            c.execute("INSERT INTO notes VALUES(?1,'generated',?2,0,0,'','pair','',0,0,'')",params![id,mid]).unwrap();
            let b=Backend::new([67;32]);
            let ctx=Context {account:"generated".into(),publication:"generated".into()};
            let result=b.duplicates(&c,&ctx,&json!({"field":"Front"}));
            if id>0 && mid>0 {
                assert_eq!(result.unwrap()["groups"],json!([]));
            } else {
                assert_eq!(result.unwrap_err().code,"unsupported_collection","id={id}, mid={mid}");
            }
        }
    }

    #[test]
    fn exhausted_work_memory_and_elapsed_budgets_discard_complete_prefix_groups() {
        let c=Connection::open_in_memory().unwrap();
        crate::collection::unicase::register(&c).unwrap();
        c.execute_batch(include_str!("../../schema.sql")).unwrap();
        c.execute("INSERT INTO notetypes VALUES(10,'Generated',0,0,?1)",
            [ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned()]).unwrap();
        c.execute("INSERT INTO fields VALUES(10,0,'Front',?1)",
            [ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();
        c.execute("INSERT INTO templates VALUES(10,0,'Generated',0,0,?1)",
            [ProtoBlob::new(TemplateConfig::default()).to_bytes().into_owned()]).unwrap();
        for id in 1..=3 {
            let field=format!("{}{}",if id==3 {"other"}else{"pair"},"x".repeat(40_000));
            c.execute("INSERT INTO notes VALUES(?1,'generated',10,0,0,'',?2,'',0,0,'')",params![id,field]).unwrap();
        }
        let b=Backend::new([67;32]);
        let ctx=Context {account:"generated".into(),publication:"generated".into()};
        let args=json!({"field":"Front"});
        let result=b.duplicates(&c,&ctx,&args).unwrap();
        assert_eq!(result["groups"].as_array().unwrap().len(),1);
        assert_eq!(result["groups"][0]["note_ids"],json!(["1","2"]));
        // Both charged limits allow the first pair and fail on the final row.
        for dimension in ["work","memory","elapsed"] {
            let mut budget=DuplicateBudget::new();
            match dimension {
                "work"=>budget.work=DUPLICATE_WORK_BYTES-100_000,
                "memory"=>budget.memory=DUPLICATE_MEMORY_BYTES-100_000,
                _=>budget.started=Instant::now()-Duration::from_secs(13),
            }
            assert_eq!(b.duplicates_with_budget(&c,&ctx,&args,budget).unwrap_err().code,"result_too_large","{dimension}");
        }
    }

    #[test]
    fn ascii_fast_path_keeps_simple_unicode_fold_equivalence() {
        assert_eq!(simple_fold("aZ kKsS 012_éΣςσKſ").unwrap(),"AZ KKSS 012_ÉΣΣΣKS");
    }
}
