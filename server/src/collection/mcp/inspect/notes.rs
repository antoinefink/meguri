// SPDX-License-Identifier: MIT
use super::*;
use sha1::Sha1;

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
        let limit=input::limit(args["limit"].as_u64().map(|n|n as usize))?;
        let shape=tokens::shape(&normalized_page(args)?)?;
        let after=self.name_page(args["cursor"].as_str(),ctx,"find_duplicates",&shape)?;
        let field=args["field"].as_str().ok_or_else(invalid)?;
        let mid=args["note_type_id"].as_str().map(input::id).transpose()?;
        let mut q=c.prepare(if mid.is_some() {"SELECT id FROM notes INDEXED BY idx_notes_mid WHERE mid=?1 ORDER BY id LIMIT 201"}else{"SELECT id FROM notes WHERE ?1 IS NULL ORDER BY id LIMIT 201"}).map_err(sql_error)?;
        let ids=q.query_map([mid],|r|r.get::<_,i64>(0)).map_err(sql_error)?.collect::<rusqlite::Result<Vec<_>>>().map_err(sql_error)?;
        // Group completeness needs the whole bounded scope, not a truncated page.
        if ids.len()>MAX_CANDIDATES {return Err(too_large());}
        let mut groups=BTreeMap::<String,Vec<String>>::new();let mut work=0;
        let mut types=BTreeMap::new();
        for id in ids {
            work+=note_work(c,id,false)?;if work>MAX_PAGE_WORK_BYTES {return Err(too_large());}
            let note=read::stored_note(c,id)?.ok_or_else(unsupported)?;
            if let std::collections::btree_map::Entry::Vacant(entry)=types.entry(note.mid) {
                let nt=read::notetype(c,note.mid)?;work+=notetype_work(&nt);
                if work>MAX_PAGE_WORK_BYTES {return Err(too_large());}entry.insert(nt);
            }
            let nt=types.get(&note.mid).ok_or_else(unsupported)?;
            let values=note.fields.split('\u{1f}').collect::<Vec<_>>();if values.len()!=nt.fields.len() {return Err(unsupported());}
            let Some(ord)=nt.fields.iter().position(|f|f.name==field) else {continue;};
            let stripped=super::super::super::notes::comparison_text(values[ord]);
            let key=simple_fold(&stripped.split_whitespace().collect::<Vec<_>>().join(" "))?;
            if !key.is_empty() {groups.entry(key).or_default().push(id.to_string());}
        }
        let mut out=Vec::new();let mut bytes=0;let mut last=None;let mut more=false;let mut found=after.is_none();
        for (key,ids) in groups.into_iter().filter(|(_,ids)|ids.len()>1) {
            if !found {found=Some(self.name_binding(ctx,"find_duplicates",&shape,&key)?)==after;continue;}
            if out.len()==limit {more=true;break;}
            let v=json!({"key":key,"note_ids":ids});if !fits(&out,&v,bytes)? {more=true;break;}
            push(&mut out,v,&mut bytes)?;last=Some(key);
        }
        if !found {return Err(conflict());}
        Ok(json!({"groups":out,"next_cursor":if more {Some(self.name_page_token(ctx,"find_duplicates",&shape,last.as_deref().ok_or_else(unsupported)?)?)}else{None}}))
    }
}
fn simple_fold(text:&str)->Result<String> {
    use regex_syntax::hir::{ClassUnicode,ClassUnicodeRange};
    text.chars().map(|c|{
        let mut class=ClassUnicode::new([ClassUnicodeRange::new(c,c)]);
        class.try_case_fold_simple().map_err(|_|unsupported())?;
        class.iter().next().map(|r|r.start()).ok_or_else(unsupported)
    }).collect()
}
