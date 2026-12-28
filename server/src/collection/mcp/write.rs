// SPDX-License-Identifier: MIT
use super::*;
use super::read::{notetype, revision_state, stored_note, tag_list};
use meguri_model::{notetype::Notetype, proto::deck::DeckKind};
use rusqlite::{OptionalExtension, params};
use unicode_normalization::UnicodeNormalization;
use unicase::UniCase;

pub(super) fn config(c: &Connection, key: &str) -> Result<Option<serde_json::Value>> {
    config_bounded(c,key,524288)
}
pub(super) fn config_bounded(c: &Connection, key: &str, limit: usize) -> Result<Option<serde_json::Value>> {
    // Config is typed only for the keys this operation needs. Preserve opaque
    // unrelated entries. A bounded read must not turn an oversized BLOB into
    // a default that a subsequent mutation could silently write over it.
    let value: Option<(bool,bool,Option<Vec<u8>>)> = c.query_row("SELECT typeof(usn)='integer',typeof(val)='blob' AND octet_length(val)>?2,CASE WHEN typeof(val)='blob' AND octet_length(val)<=?2 THEN val END FROM config WHERE key=?1",params![key,limit as i64],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))
        .optional().map_err(sql_error)?;
    let Some((integer_usn,oversized,bytes))=value else {return Ok(None);};
    if !integer_usn {return Err(unsupported());}
    if oversized {return Err(too_large());}
    Ok(bytes.and_then(|b|serde_json::from_slice(&b).ok()))
}
pub(super) fn normalized(c: &Connection, value: &str) -> Result<String> {
    let normalize=config(c,"normalize_note_text")?.and_then(|v|v.as_bool()).unwrap_or(true);
    Ok(normalized_text(normalize,value))
}
fn normalized_text(normalize: bool, value: &str) -> String {
    let text: String = value.chars().filter(|c|!c.is_ascii_control() || matches!(*c,'\t'|'\n')).collect();
    if normalize { text.nfc().collect() } else { text }
}
pub(super) fn patch_fields(c: &Connection, nt: &Notetype, old: Option<&str>, patch: &Fields, references: &[(String, String)]) -> Result<String> {
    let normalize=config(c,"normalize_note_text")?.and_then(|v|v.as_bool()).unwrap_or(true);
    patch_fields_normalized(nt,old,patch,references,normalize)
}
pub(super) fn patch_fields_normalized(nt: &Notetype, old: Option<&str>, patch: &Fields, references: &[(String,String)], normalize: bool) -> Result<String> {
    if patch.0.len() > MAX_FIELDS || patch.0.keys().any(|name|!nt.fields.iter().any(|f|f.name == *name)) { return Err(invalid()); }
    let mut values = match old {
        Some(old) => old.split('\u{1f}').map(str::to_owned).collect::<Vec<_>>(),
        None => vec![String::new();nt.fields.len()],
    };
    if values.len() != nt.fields.len() { return Err(unsupported()); }
    for (i,f) in nt.fields.iter().enumerate() {
        if let Some(value) = patch.0.get(&f.name) { values[i] = normalized_text(normalize,value); }
    }
    for (field, reference) in references {
        let i = nt.fields.iter().position(|f| f.name == *field).ok_or_else(invalid)?;
        if !values[i].contains(reference) {
            if !values[i].is_empty() { values[i].push_str("<br>"); }
            values[i].push_str(reference);
        }
    }
    if !references.is_empty() && values.iter().any(|v| v.len() > 64 * 1024) { return Err(too_large()); }
    let fields = values.join("\u{1f}");
    if fields.len() > MAX_RECORD_BYTES { return Err(too_large()); }
    Ok(fields)
}
pub(super) fn normalize_tag(text: &str) -> String {
    text.split("::").map(|part| {
        let value: String = part.nfc().filter(|c|!c.is_ascii_control() && !matches!(*c,' '|'\u{3000}')).collect();
        let value=value.trim_matches(|c:char|c.is_whitespace());
        if value.is_empty() { "blank".into() } else { value.to_owned() }
    }).collect::<Vec<_>>().join("::")
}
fn same(a: &str, b: &str) -> bool { UniCase::new(a) == UniCase::new(b) }
fn prefix_spelling(text: &str, prefix: &str) -> Option<String> {
    let wanted:Vec<_>=prefix.split("::").collect(); let found:Vec<_>=text.split("::").collect();
    if found.len()<wanted.len() || !wanted.iter().zip(&found).all(|(a,b)|same(a,b)) { return None; }
    Some(found[..wanted.len()].join("::"))
}
fn registry_spelling(c: &Connection, name: &str, pending: &[String]) -> Result<Option<String>> {
    let stored: Option<Option<String>> = c.query_row("SELECT CASE WHEN octet_length(tag)<=1024 THEN tag END FROM tags WHERE tag=?1 COLLATE unicase",[name],|r|r.get(0))
        .optional().map_err(sql_error)?;
    if let Some(value)=stored { return value.map(Some).ok_or_else(too_large); }
    if let Some(tag)=pending.iter().find(|t|same(t,name)) { return Ok(Some(tag.clone())); }
    // Probe one indexed descendant range per ancestor. Tree spelling comes from
    // the first descendant in the registry's collation, including staged tags.
    let parts:Vec<_>=name.split("::").collect();
    for n in (1..=parts.len()).rev() {
        let prefix=parts[..n].join("::");
        let mut candidates=Vec::new();
        let row:Option<Option<String>>=c.query_row("SELECT CASE WHEN octet_length(tag)<=1024 THEN tag END FROM tags WHERE tag>=?1 COLLATE unicase AND tag<?2 COLLATE unicase ORDER BY tag COLLATE unicase LIMIT 1",[format!("{prefix}::"),format!("{prefix}:;")],|r|r.get(0)).optional().map_err(sql_error)?;
        if let Some(row)=row {
            let row=row.ok_or_else(too_large)?;
            if prefix_spelling(&row,&prefix).is_some() { candidates.push(row); }
        }
        // A registered ancestor wins over any descendant spelling.
        let exact:Option<Option<String>>=c.query_row("SELECT CASE WHEN octet_length(tag)<=1024 THEN tag END FROM tags WHERE tag=?1 COLLATE unicase",[&prefix],|r|r.get(0)).optional().map_err(sql_error)?;
        if let Some(row)=exact { candidates=vec![row.ok_or_else(too_large)?]; }
        for tag in pending { if prefix_spelling(tag,&prefix).is_some() { candidates.push(tag.clone()); } }
        candidates.sort_by(|a,b|UniCase::new(a).cmp(&UniCase::new(b)));
        if let Some(tag)=candidates.first() {
            let mut result=prefix_spelling(tag,&prefix).ok_or_else(unsupported)?;
            if n<parts.len() { result.push_str("::");result.push_str(&parts[n..].join("::")); }
            return Ok(Some(result));
        }
    }
    Ok(None)
}
pub(super) fn canonical_tags(c: &Connection, input: &[String]) -> Result<(String,Vec<String>)> {
    input::tag_inputs(input)?;
    let mut pending=Vec::new(); let mut tags=Vec::<String>::new();
    for item in input {
        for text in item.split([' ','\u{3000}']).filter(|s|!s.is_empty()) {
            let name=normalize_tag(text);
            if name.len()>1024 { return Err(invalid()); }
            let name=registry_spelling(c,&name,&pending)?.unwrap_or(name);
            if !tags.iter().any(|t|same(t,&name)) {
                if tags.len()>=MAX_TAGS { return Err(too_large()); }
                tags.push(name.clone());
            }
            if !pending.iter().any(|t|same(t,&name)) { pending.push(name); }
        }
    }
    tags.sort_by(|a,b|UniCase::new(a).cmp(&UniCase::new(b)));
    let text=if tags.is_empty() { String::new() } else { format!(" {} ",tags.join(" ")) };
    Ok((text,pending))
}
/// Study adds its own tag as native does: whatever number of tags the note has,
/// and without respelling the others.
#[cfg(meguri_native_server)]
pub(super) fn append_tag(c: &Connection, old: &str, tag: &str) -> Result<(String,Vec<String>)> {
    let name=registry_spelling(c,tag,&[])?.unwrap_or_else(||tag.to_owned());
    let mut tags=tag_list(old); tags.push(name.clone());
    let mut seen=std::collections::BTreeSet::new();
    tags.retain(|tag|seen.insert(UniCase::new(tag.clone())));
    tags.sort_by(|a,b|UniCase::new(a).cmp(&UniCase::new(b)));
    Ok((format!(" {} ",tags.join(" ")),vec![name]))
}
pub(super) fn edit_tags(c: &Connection, old: &str, add: Option<&[String]>, remove: Option<&[String]>) -> Result<(String,Vec<String>)> {
    if add.is_none() && remove.is_none() { return Ok((old.to_owned(),Vec::new())); }
    let names=|items:&[String]| -> Result<Vec<String>> {
        input::tag_inputs(items)?;
        let names:Vec<_>=items.iter().flat_map(|t|t.split([' ','\u{3000}'])).filter(|s|!s.is_empty()).map(normalize_tag).collect();
        if names.len()>MAX_TAGS { return Err(invalid()); } Ok(names)
    };
    let add=names(add.unwrap_or(&[]))?; let remove=names(remove.unwrap_or(&[]))?;
    if add.iter().any(|a|remove.iter().any(|r|same(a,r))) { return Err(invalid()); }
    let mut tags=tag_list(old);
    if tags.len()>MAX_TAGS { return Err(too_large()); }
    // MCP names exact tags; it does not expose the browser's descendant-removal
    // command. In particular removing a parent does not remove its children.
    tags.retain(|t|!remove.iter().any(|r|same(t,r)));
    tags.extend(add);
    let mut seen=std::collections::BTreeSet::new();
    tags.retain(|tag|seen.insert(UniCase::new(normalize_tag(tag))));
    if tags.len()>MAX_TAGS { return Err(too_large()); }
    canonical_tags(c,&tags)
}
pub(super) fn register_tags(c: &Connection, tags: &[String], usn: i32) -> Result<usize> {
    let mut changed=0;
    for tag in tags {
        changed+=c.execute("INSERT INTO tags(tag,usn,collapsed,config) VALUES(?1,?2,1,NULL) ON CONFLICT(tag) DO NOTHING",params![tag,usn]).map_err(sql_error)?;
    }
    Ok(changed)
}
pub(super) fn allocate(c: &Connection, table: &str, now: i64) -> Result<i64> {
    if now<=0 { return Err(unsupported()); }
    #[cfg(meguri_native_server)]
    let table=if table=="revlog" && c.query_row("SELECT EXISTS(SELECT 1 FROM temp.sqlite_schema WHERE name='__mg_reserved_revlog' AND type='table')",[],|r|r.get::<_,bool>(0)).map_err(sql_error)? {
        "(SELECT id FROM revlog UNION SELECT id FROM temp.__mg_reserved_revlog)"
    }else{table};
    let cap=now.checked_add(86_400_000).ok_or_else(unsupported)?;
    let exists=c.query_row(&format!("SELECT id FROM {table} WHERE id=?1"),[now],|r|r.get::<_,i64>(0)).optional().map_err(sql_error)?.is_some();
    if !exists { return Ok(now); }
    let maximum:i64=c.query_row(&format!("SELECT id FROM {table} ORDER BY id DESC LIMIT 1"),[],|r|r.get(0)).map_err(sql_error)?;
    if let Some(next)=maximum.checked_add(1).filter(|n|*n<=cap) { return Ok(next); }
    let mut candidate=now+1;
    let mut q=c.prepare(&format!("SELECT id FROM {table} WHERE id>?1 AND id<=?2 ORDER BY id LIMIT 4096")).map_err(sql_error)?;
    let mut rows=q.query(params![now,cap]).map_err(sql_error)?;
    let mut count=0;
    while let Some(row)=rows.next().map_err(sql_error)? {
        let id:i64=row.get(0).map_err(sql_error)?;
        if id>candidate { return Ok(candidate); }
        candidate=id+1; count+=1;
    }
    if candidate>cap { return Err(unsupported()); }
    if count==4096 { return Err(busy()); }
    Ok(candidate)
}
fn guid(mut number: u64) -> String {
    const DIGITS:&[u8]=b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789!#$%&()*+,-./:;<=>?@[]^_`{|}~";
    let mut out=Vec::new();
    while number>0 { out.push(DIGITS[(number%91) as usize]);number/=91; }
    out.reverse();String::from_utf8(out).expect("ASCII alphabet")
}
pub(super) struct Stamps { pub(super) usn: i32, next: i32, millis: i64, pub(super) seconds: i64 }
impl Stamps {
    pub(super) fn read(c: &Connection, now: i64) -> Result<Self> {
        let (usn,old):(i32,i64)=c.query_row("SELECT usn,mod FROM col WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?))).map_err(sql_error)?;
        if usn<0 || now<=0 { return Err(unsupported()); }
        Ok(Self { usn,next:usn.checked_add(1).ok_or_else(unsupported)?,millis:now.max(old.checked_add(1).ok_or_else(unsupported)?),seconds:now.div_euclid(1000) })
    }
    pub(super) fn save(&self, c: &Connection) -> Result<()> {
        c.execute("UPDATE col SET usn=?1,mod=?2 WHERE id=1",params![self.next,self.millis]).map_err(sql_error)?; Ok(())
    }
}
impl Backend {
    pub fn create_note<A: Authority>(&self, path: &Path, a: &A, input: CreateInput, runtime: &impl WriteRuntime) -> Result<WriteResult> {
        self.create_note_with_media(path, a, input, runtime, &[], None)
    }
    pub(crate) fn create_note_with_media<A: Authority>(&self, path: &Path, a: &A, input: CreateInput,
        runtime: &impl WriteRuntime, references: &[(String, String)], hook: Option<&mut dyn FnMut() -> Result<()>>) -> Result<WriteResult> {
        input::bounded_input(&input)?;
        input::id(&input.deck_id)?; input::id(&input.note_type_id)?;
        input::tag_inputs(input.tags.as_deref().unwrap_or(&[]))?;
        self.transaction_with_hook(path,a,true,|c| {
            let (result, stamps, _) = self.create_note_in_transaction(c,a.context(),&input,runtime,references)?;
            stamps.save(c)?;
            Ok(result)
        }, hook)
    }
    /// Caller owns the existing transaction and the single collection stamp save.
    pub(super) fn create_note_in_transaction(&self, c: &Connection, context: &Context,
        input: &CreateInput, runtime: &impl WriteRuntime, references: &[(String,String)]) -> Result<(WriteResult,Stamps,usize)> {
        input::bounded_input(input)?;
        let did=input::id(&input.deck_id)?; let mid=input::id(&input.note_type_id)?;
        input::tag_inputs(input.tags.as_deref().unwrap_or(&[]))?;
        let d=read::deck(c,did)?.ok_or_else(invalid)?;
        if !matches!(&d.kind.kind,DeckKind::Normal(_)) { return Err(invalid()); }
        if c.query_row("SELECT id FROM notetypes WHERE id=?1",[mid],|r|r.get::<_,i64>(0)).optional().map_err(sql_error)?.is_none() { return Err(invalid()); }
        let nt=notetype(c,mid)?;
        generation::validate_type(&nt)?;
        let fields=patch_fields(c,&nt,None,&input.fields,references)?;
        let (tags,registered)=canonical_tags(c,input.tags.as_deref().unwrap_or(&[]))?;
        let now=runtime.now_millis()?; let stamps=Stamps::read(c,now)?;
        let id=allocate(c,"notes",now)?;
        let derived=super::super::notes::derive_saved_values(&fields,nt.config.sort_field_idx as usize);
        c.execute("INSERT INTO notes(id,guid,mid,mod,usn,tags,flds,sfld,csum,flags,data) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,0,'')",
            params![id,guid(runtime.guid_random_u64()?),mid,stamps.seconds,stamps.usn,tags,fields,derived.sort_field,derived.checksum]).map_err(sql_error)?;
        let registered=register_tags(c,&registered,stamps.usn)?;
        generation::generate(c,id,&nt,&fields,&tags,Some(did),now,stamps.usn,runtime)?;
        Ok((self.write_result(c,context,id,&nt)?,stamps,registered))
    }
    pub fn edit_note<A: Authority>(&self, path: &Path, a: &A, input: EditInput, runtime: &impl WriteRuntime) -> Result<WriteResult> {
        self.edit_note_with_media(path, a, input, runtime, &[], None)
    }
    pub(crate) fn edit_note_with_media<A: Authority>(&self, path: &Path, a: &A, input: EditInput,
        runtime: &impl WriteRuntime, references: &[(String, String)], hook: Option<&mut dyn FnMut() -> Result<()>>) -> Result<WriteResult> {
        input::bounded_input(&input)?;
        input::id(&input.note_id)?;
        if input.revision.len()>128 || (input.fields.is_none() && input.add_tags.is_none() && input.remove_tags.is_none() && references.is_empty()) { return Err(invalid()); }
        self.transaction_with_hook(path,a,true,|c| {
            let (result, stamps, _) = self.edit_note_in_transaction(c,a.context(),&input,runtime,references)?;
            if let Some(stamps) = stamps { stamps.save(c)?; }
            Ok(result)
        }, hook)
    }
    /// Returns no stamps for a validated no-op. Existing cards stay untouched.
    pub(super) fn edit_note_in_transaction(&self, c: &Connection, context: &Context,
        input: &EditInput, runtime: &impl WriteRuntime, references: &[(String,String)]) -> Result<(WriteResult,Option<Stamps>,usize)> {
        input::bounded_input(input)?;
        let id=input::id(&input.note_id)?;
        if input.revision.len()>128 || (input.fields.is_none() && input.add_tags.is_none() && input.remove_tags.is_none() && references.is_empty()) { return Err(invalid()); }
        let note=stored_note(c,id)?.ok_or_else(||Error::new("not_found"))?;
        let nt=notetype(c,note.mid)?;
        let current=self.revision(context,&revision_state(note.state.clone(),&nt))?;
        if !crypto::same_digest(current.as_bytes(),input.revision.as_bytes()) { return Err(conflict()); }
        let fields=patch_fields(c,&nt,Some(&note.fields),input.fields.as_ref().unwrap_or(&Fields::default()),references)?;
        let (tags,registered)=edit_tags(c,&note.tags,input.add_tags.as_deref(),input.remove_tags.as_deref())?;
        if fields==note.fields && tags==note.tags { return Ok((WriteResult { note_id:id.to_string(),revision:current },None,0)); }
        generation::validate_type(&nt)?;
        let now=runtime.now_millis()?; let stamps=Stamps::read(c,now)?;
        let derived=super::super::notes::derive_saved_values(&fields,nt.config.sort_field_idx as usize);
        c.execute("UPDATE notes SET flds=?1,tags=?2,sfld=?3,csum=?4,mod=?5,usn=?6 WHERE id=?7",params![fields,tags,derived.sort_field,derived.checksum,stamps.seconds,stamps.usn,id]).map_err(sql_error)?;
        let registered=register_tags(c,&registered,stamps.usn)?;
        generation::generate(c,id,&nt,&fields,&tags,None,now,stamps.usn,runtime)?;
        Ok((self.write_result(c,context,id,&nt)?,Some(stamps),registered))
    }
    fn write_result(&self, c: &Connection, context: &Context, id: i64, nt: &Notetype) -> Result<WriteResult> {
        let note=stored_note(c,id)?.ok_or_else(unsupported)?;
        // The row must remain readable with complete fields/tags after saving.
        let result=self.note_result(context,&note,nt)?;
        let single=SearchResult { notes:vec![result],next_cursor:None,scan_incomplete:false };Self::result_json(&single)?;
        Ok(WriteResult { note_id:id.to_string(),revision:single.notes.into_iter().next().ok_or_else(unsupported)?.revision })
    }
}

#[cfg(test)]
mod config_tests {
    use super::*;

    #[test]
    fn config_bounds_distinguish_oversized_blobs_from_missing_typed_values() {
        let c=Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE config(key TEXT PRIMARY KEY,usn INTEGER NOT NULL,val BLOB NOT NULL)").unwrap();
        for limit in [1024,524288] {
            let padded=format!("{}true"," ".repeat(limit-4));
            c.execute("INSERT OR REPLACE INTO config VALUES('generated',4294967297,?1)",[padded.as_bytes()]).unwrap();
            assert_eq!(config_bounded(&c,"generated",limit).unwrap(),Some(serde_json::json!(true)));
            let oversized=format!(" {padded}");
            c.execute("UPDATE config SET val=?1",[oversized.as_bytes()]).unwrap();
            assert_eq!(config_bounded(&c,"generated",limit).unwrap_err().code,"result_too_large");
            // C3: non-BLOB values still act as missing, even above the cap.
            c.execute("UPDATE config SET val=?1",[&oversized]).unwrap();
            assert_eq!(config_bounded(&c,"generated",limit).unwrap(),None);
            assert_eq!(c.query_row("SELECT val FROM config",[],|r|r.get::<_,String>(0)).unwrap(),oversized);
            c.execute("UPDATE config SET val=?1",[b"broken JSON".as_slice()]).unwrap();
            assert_eq!(config_bounded(&c,"generated",limit).unwrap(),None);
        }
        assert_eq!(config(&c,"missing").unwrap(),None);
    }

    #[test]
    fn config_usn_checks_storage_type_without_restricting_integer_range() {
        let c=Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE config(key TEXT PRIMARY KEY,usn INTEGER NOT NULL,val BLOB NOT NULL)").unwrap();
        c.execute("INSERT INTO config VALUES('generated',0,?1)",[b"true".as_slice()]).unwrap();
        for usn in [i64::MIN,i64::MAX,4294967297] {
            c.execute("UPDATE config SET usn=?1",[usn]).unwrap();
            assert_eq!(config(&c,"generated").unwrap(),Some(serde_json::json!(true)));
        }
        for usn in [rusqlite::types::Value::Real(0.5),rusqlite::types::Value::Text("broken".into()),rusqlite::types::Value::Blob(vec![0])] {
            c.execute("UPDATE config SET usn=?1",[usn]).unwrap();
            assert_eq!(config(&c,"generated").unwrap_err().code,"unsupported_collection");
        }
    }
}
