// SPDX-License-Identifier: MIT
//! Approved append-only structural changes. Never enters card generation.
use super::*;
use super::super::super::{MAX_FIELDS,MAX_RECORD_BYTES,MAX_OBJECT_BYTES};

const MAX_APPEND_NOTES: usize=150_000;
const MAX_APPEND_BYTES: usize=128*1024*1024;

fn name_keys<'a>(names: impl Iterator<Item=&'a str>) -> Result<BTreeSet<UniCase<String>>> {
    let mut keys=BTreeSet::new();
    for name in names {
        let canonical:String=name.nfc().collect();
        if canonical.trim().is_empty() || !keys.insert(UniCase::new(canonical)) { return Err(unsupported()); }
    }
    Ok(keys)
}

fn field_name(value: &Value) -> Result<String> {
    let name:String=name_text(value)?.nfc().collect();
    let generated=name.strip_prefix('c').is_some_and(|s| {
        let s=s.strip_prefix('+').unwrap_or(s);
        !s.is_empty() && s.bytes().all(|b|b.is_ascii_digit()) && s.parse::<u32>().is_ok()
    });
    // Refuse invalid spelling instead of silently stripping characters or
    // suffixing duplicates. Only newly authored names are NFC-normalized.
    if name.len()>1024 || name.trim()!=name || name.starts_with(['#','/','^'])
        || ["FrontSide","Card","CardFlag","Deck","Subdeck","Tags","Type","CardID"].contains(&name.as_str()) || generated
        || name.chars().any(|c|c.is_control() || matches!(c,':'|'{'|'}'|'"')) {
        return Err(invalid());
    }
    Ok(name)
}

pub(super) fn execute(b: &Backend,c: &Connection,ctx: &Context,args: &Value,runtime: &impl WriteRuntime,s: &Stamp) -> Result<Value> {
    let m=object(args,&["note_type_id","append_fields","full_sync_ok","templates","css"])?;
    if !boolean(required(m,"full_sync_ok")?)? { return Err(invalid()); }
    let id=id(required(m,"note_type_id")?)?;
    let additions=array(required(m,"append_fields")?,MAX_FIELDS)?;
    let old=load(c,id)?;
    if old.fields.len().checked_add(additions.len()).ok_or_else(too_large)?>MAX_FIELDS { return Err(invalid()); }
    if old.fields.is_empty() || old.templates.is_empty() || !matches!(old.config.kind,0|1)
        || old.config.sort_field_idx as usize>=old.fields.len()
        || old.fields.iter().enumerate().any(|(i,f)|f.ord as usize!=i)
        || old.templates.iter().enumerate().any(|(i,t)|t.ord as usize!=i) { return Err(unsupported()); }
    let mut names=name_keys(old.fields.iter().map(|f|f.name.as_str()))?;
    name_keys(old.templates.iter().map(|t|t.name.as_str()))?;
    let mut identities=BTreeSet::new();
    for identity in old.fields.iter().filter_map(|f|f.config.id) {
        if !identities.insert(identity) { return Err(unsupported()); }
    }
    let mut nt=old.clone();
    for value in additions {
        let fm=value.as_object().ok_or_else(invalid)?;
        let name=field_name(required(fm,"name")?)?;
        if !names.insert(UniCase::new(name.clone())) { return Err(invalid()); }
        let mut cfg=FieldConfig::default();cfg.font_name="Arial".into();cfg.font_size=20;
        let mut field=NotetypeField { ord:nt.fields.len() as u32,name:String::new(),config:ProtoBlob::new(cfg),prior_ord:None };
        patch_field(value,&mut field,true)?;field.name=name;
        // Existing identities (including absent legacy IDs) remain untouched.
        // A broken random source must refuse within a fixed number of probes.
        let mut identity=None;
        for _ in 0..=MAX_FIELDS {
            let candidate=runtime.guid_random_u64()? as i64;
            if candidate!=0 && identities.insert(candidate) { identity=Some(candidate);break; }
        }
        field.config.id=Some(identity.ok_or_else(unsupported)?);
        nt.fields.push(field);
    }
    if let Some(value)=m.get("css") { nt.config.css=text(value,MAX_TEXT)?.to_owned(); }
    if let Some(value)=m.get("templates") {
        let mut seen=BTreeSet::new();
        for value in array(value,MAX_AUTHORED_TEMPLATES)? {
            let tm=value.as_object().ok_or_else(invalid)?;
            if tm.contains_key("name") { return Err(invalid()); }
            let ord=uint(required(tm,"ordinal")?,0,499)? as usize;
            if !seen.insert(ord) { return Err(invalid()); }
            let template=nt.templates.get_mut(ord).ok_or_else(invalid)?;
            patch_template(c,value,template,false)?;
        }
    }
    syntax::validate(&nt)?;
    syntax::requirements(&mut nt)?;
    aggregate_size(&nt)?;
    // Preflight every matching row before the first write. Management owns the
    // full before/after image budget upstream; this streaming work bound does
    // not apply the incremental card-generation or 200-note target caps.
    let examined=extend_notes(c,id,old.fields.len(),additions.len(),s,false)?;
    save_append(c,&old,&nt,s)?;
    let changed=extend_notes(c,id,old.fields.len(),additions.len(),s,true)?;
    if changed!=examined { return Err(unsupported()); }
    let mut result=outcome(1,0,json!({"note_type_ids":[id.to_string()],"card_ids":[]}),
        json!({"note_types_changed":1,"fields_appended":additions.len(),"notes_examined":examined,
            "notes_changed":changed,"cards_created":0,"cards_changed":0,"cards_removed":0}),
        readback(b,ctx,&load(c,id)?)?);
    result["requires_full_sync"]=json!(true);
    Ok(result)
}

fn save_append(c: &Connection,old: &Notetype,nt: &Notetype,s: &Stamp) -> Result<()> {
    c.execute("UPDATE notetypes SET mtime_secs=?1,usn=?2,config=?3 WHERE id=?4",
        params![s.seconds(),s.usn,nt.config.to_bytes().as_ref(),nt.id.0]).map_err(sql_error)?;
    for field in &nt.fields[old.fields.len()..] {
        c.execute("INSERT INTO fields(ntid,ord,name,config) VALUES(?1,?2,?3,?4)",
            params![nt.id.0,field.ord,field.name,field.config.to_bytes().as_ref()]).map_err(sql_error)?;
    }
    // Keep imported columns and row stamps, including on edited templates.
    for (before,template) in old.templates.iter().zip(&nt.templates) {
        if !before.config.same_content(&template.config) {
            c.execute("UPDATE templates SET config=?1 WHERE ntid=?2 AND ord=?3",
                params![template.config.to_bytes().as_ref(),nt.id.0,template.ord]).map_err(sql_error)?;
        }
    }
    Ok(())
}

fn extend_notes(c: &Connection,mid: i64,old_count: usize,appended: usize,s: &Stamp,apply: bool) -> Result<usize> {
    require_binary_index(c,"idx_notes_mid","mid")?;
    // The equality index streams by rowid only when id aliases that rowid.
    // A separate PK index also catches INTEGER PRIMARY KEY DESC and WITHOUT
    // ROWID tables, whose id order does not satisfy this bounded scan.
    let rowid_alias:bool=c.query_row("SELECT (SELECT count(*)=1 FROM pragma_table_info('notes') WHERE pk>0) AND EXISTS(SELECT 1 FROM pragma_table_info('notes') WHERE name='id' AND upper(type)='INTEGER' AND pk=1) AND NOT EXISTS(SELECT 1 FROM pragma_index_list('notes') WHERE origin='pk')",[],|r|r.get(0)).map_err(sql_error)?;
    if !rowid_alias { return Err(unsupported()); }
    // A composite or partial replacement could sort an unbounded equality
    // range before LIMIT. The single-column index streams by rowid directly.
    let indexed:bool=c.query_row("SELECT (SELECT count(*)=1 FROM pragma_index_list('notes') WHERE name='idx_notes_mid' AND partial=0) AND (SELECT count(*)=1 FROM pragma_index_xinfo('idx_notes_mid') WHERE key=1)",[],|r|r.get(0)).map_err(sql_error)?;
    if !indexed { return Err(unsupported()); }
    let mut query=c.prepare("SELECT id,octet_length(flds)+octet_length(tags),coalesce(octet_length(guid),0)+coalesce(octet_length(tags),0)+coalesce(octet_length(flds),0)+coalesce(octet_length(sfld),0)+coalesce(octet_length(data),0),CASE WHEN typeof(flds)='text' AND octet_length(flds)<=?3 THEN flds END,typeof(mid)='integer' AND typeof(id)='integer' AND id>0 AND typeof(flds)='text' AND typeof(tags)='text' AND typeof(guid)='text' FROM notes INDEXED BY idx_notes_mid WHERE mid=?1 ORDER BY id LIMIT ?2").map_err(sql_error)?;
    let mut rows=query.query(params![mid,(MAX_APPEND_NOTES+1) as i64,MAX_RECORD_BYTES as i64]).map_err(sql_error)?;
    let mut update=c.prepare("UPDATE notes SET flds=?1,mod=?2,usn=?3 WHERE id=?4 AND mid=?5").map_err(sql_error)?;
    let suffix="\u{1f}".repeat(appended);
    let mut count=0usize;let mut bytes=0usize;
    while let Some(row)=rows.next().map_err(sql_error)? {
        count+=1;
        if count>MAX_APPEND_NOTES { return Err(Error::too_large(count as u64,MAX_APPEND_NOTES as u64,"notes")); }
        if !row.get::<_,bool>(4).map_err(sql_error)? { return Err(unsupported()); }
        let content=usize::try_from(row.get::<_,i64>(1).map_err(sql_error)?).map_err(|_|too_large())?;
        let object=usize::try_from(row.get::<_,i64>(2).map_err(sql_error)?).map_err(|_|too_large())?;
        let content=content.checked_add(appended).ok_or_else(too_large)?;
        let object=object.checked_add(appended).ok_or_else(too_large)?;
        if content>MAX_RECORD_BYTES { return Err(Error::too_large(content as u64,MAX_RECORD_BYTES as u64,"bytes")); }
        if object>MAX_OBJECT_BYTES { return Err(Error::too_large(object as u64,MAX_OBJECT_BYTES as u64,"bytes")); }
        let mut fields=row.get::<_,Option<String>>(3).map_err(sql_error)?.ok_or_else(unsupported)?;
        bytes=bytes.checked_add(fields.len()+appended).ok_or_else(too_large)?;
        if bytes>MAX_APPEND_BYTES { return Err(Error::too_large(bytes as u64,MAX_APPEND_BYTES as u64,"bytes")); }
        if fields.split('\u{1f}').count()!=old_count { return Err(unsupported()); }
        if apply {
            fields.push_str(&suffix);
            let id:i64=row.get(0).map_err(sql_error)?;
            if update.execute(params![fields,s.seconds(),s.usn,id,mid]).map_err(sql_error)?!=1 { return Err(unsupported()); }
        }
    }
    Ok(count)
}
