// SPDX-License-Identifier: MIT
use super::*;
use meguri_model::proto::BlobMessage;
use meguri_model::{notetype::{Notetype,NotetypeField,NotetypeTemplate},
    proto::{notetype::{NotetypeConfig,FieldConfig,TemplateConfig},deck::DeckKind}};
use unicode_normalization::UnicodeNormalization;
use unicase::UniCase;
use std::collections::{BTreeMap,BTreeSet};

#[path = "append_fields.rs"] mod append_fields;

const MAX_AUTHORED_TEMPLATES: usize=50;
const MAX_GENERATION_SCAN: usize=10_000;
const MAX_GENERATION_FRONT_BYTES: usize=100*1024*1024;
fn field_properties() -> Value {
    json!({"name":string_schema(1024),"sticky":bool_schema(),"rtl":bool_schema(),
        "font_name":string_schema(1024),"font_size":integer_schema(1,1000),
        "description":string_schema(MAX_TEXT),"plain_text":bool_schema(),
        "collapsed":bool_schema(),"exclude_from_search":bool_schema()})
}
fn template_properties() -> Value {
    json!({"name":string_schema(1024),"front":string_schema(MAX_TEXT),"back":string_schema(MAX_TEXT),
        "browser_front":string_schema(MAX_TEXT),"browser_back":string_schema(MAX_TEXT),
        "deck_id":id_schema(),"clear_deck_override":bool_schema(),
        "browser_font_name":string_schema(1024),"browser_font_size":integer_schema(0,1000)})
}
pub(super) fn descriptors() -> Vec<(&'static str,&'static str,Value)> {
    let mut field_patch=field_properties();field_patch["ordinal"]=integer_schema(0,255);
    let mut template_patch=template_properties();template_patch["ordinal"]=integer_schema(0,499);
    let mut field_update=schema(field_patch,&["ordinal"]);field_update["minProperties"]=json!(2);
    let mut template_update=schema(template_patch,&["ordinal"]);template_update["minProperties"]=json!(2);
    let mut update=schema(json!({"note_type_id":id_schema(),"name":string_schema(1024),"css":string_schema(MAX_TEXT),
        "fields":list_schema(field_update,super::super::MAX_FIELDS),
        "append_fields":list_schema(schema(field_properties(),&["name"]),super::super::MAX_FIELDS),
        "full_sync_ok":{"type":"boolean","const":true},
        "templates":list_schema(template_update,MAX_AUTHORED_TEMPLATES)}),&["note_type_id"]);
    update["anyOf"]=json!([
        {"required":["append_fields","full_sync_ok"],"properties":{"name":false,"fields":false}},
        {"properties":{"append_fields":false,"full_sync_ok":false},
            "anyOf":[{"required":["name"]},{"required":["css"]},{"required":["fields"]},{"required":["templates"]}]}
    ]);
    vec![
        ("create_note_type","Preview/apply creation from custom fields/templates or clone source_note_type_id. Custom mode requires kind, fields, templates and CSS (inert strings). Clone accepts name and source_note_type_id only. Up to 256 fields, 50 templates, 64 KiB per text and 512 KiB per aggregate. No schema stamp/full sync; unknown clone data survives.",
            schema(json!({"name":string_schema(1024),"source_note_type_id":id_schema(),
                "kind":{"type":"string","enum":["standard","cloze"]},"css":string_schema(MAX_TEXT),
                "fields":list_schema(schema(field_properties(),&["name"]),super::super::MAX_FIELDS),
                "templates":list_schema(schema(template_properties(),&["name","front","back"]),MAX_AUTHORED_TEMPLATES)}),&["name"])),
        ("update_note_type","Preview/apply incremental name, CSS, field-name/options and template text/options patches by distinct stored ordinal. Preserves IDs, order, opaque data, template row stamps and existing scheduling. append_fields accepts creation field options and requires full_sync_ok:true; only CSS and existing-ordinal template patches may accompany it, and template name patches are unavailable alongside append_fields. Appends trailing empty note values, requires full sync and never generates or changes cards, even with template edits. At most 256 resulting fields, 150000 matching notes and 128 MiB of field work; management image limits also apply. Other front changes scan at most 10000 notes; only notes actually requiring missing cards count toward the 200-note generation cap. Skips cardless and complete standard notes. Up to 1000 missing cards, 2048 siblings per note, 4096 siblings total, 2 MiB candidate text and 100 MiB evaluated standard front text (no front cost for cloze). Never remove existing cards. expected_revision accepts only a collection revision, not the note type's readback.revision; omit it to capture the current collection revision in the preview. Other layout/kind/sort changes and deletion are unavailable.",
            update),
    ]
}
fn patch_field(v: &Value, f: &mut NotetypeField, creating: bool) -> Result<()> {
    let m=object(v,&["ordinal","name","sticky","rtl","font_name","font_size","description","plain_text","collapsed","exclude_from_search"])?;
    if creating && m.contains_key("ordinal") { return Err(invalid()); }
    if m.keys().all(|k|k=="ordinal") { return Err(invalid()); }
    for (key,v) in m {
        match key.as_str() {
            "ordinal"=>(), "name"=>f.name=name_text(v)?.to_owned(),
            "sticky"=>f.config.sticky=boolean(v)?,"rtl"=>f.config.rtl=boolean(v)?,
            "font_name"=>f.config.font_name=name_text(v)?.to_owned(),
            "font_size"=>f.config.font_size=uint(v,1,1000)? as u32,
            "description"=>f.config.description=text(v,MAX_TEXT)?.to_owned(),
            "plain_text"=>f.config.plain_text=boolean(v)?, "collapsed"=>f.config.collapsed=boolean(v)?,
            "exclude_from_search"=>f.config.exclude_from_search=boolean(v)?,
            _=>return Err(invalid()),
        }
    }
    Ok(())
}
fn patch_template(c: &Connection,v: &Value,t: &mut NotetypeTemplate,creating: bool) -> Result<()> {
    let m=object(v,&["ordinal","name","front","back","browser_front","browser_back","deck_id","clear_deck_override","browser_font_name","browser_font_size"])?;
    if creating && m.contains_key("ordinal") { return Err(invalid()); }
    if m.keys().all(|k|k=="ordinal") { return Err(invalid()); }
    if m.contains_key("deck_id") && m.contains_key("clear_deck_override") { return Err(invalid()); }
    for (key,v) in m {
        match key.as_str() {
            "ordinal"=>(), "name"=>t.name=name_text(v)?.to_owned(),
            "front"=>t.config.q_format=text(v,MAX_TEXT)?.to_owned(),
            "back"=>t.config.a_format=text(v,MAX_TEXT)?.to_owned(),
            "browser_front"=>t.config.q_format_browser=text(v,MAX_TEXT)?.to_owned(),
            "browser_back"=>t.config.a_format_browser=text(v,MAX_TEXT)?.to_owned(),
            "browser_font_name"=>t.config.browser_font_name=text(v,1024)?.to_owned(),
            "browser_font_size"=>t.config.browser_font_size=uint(v,0,1000)? as u32,
            "clear_deck_override"=>{ if !boolean(v)? { return Err(invalid()); }t.config.target_deck_id=0; },
            "deck_id"=>{
                let id=id(v)?;
                let d=read::deck(c,id)?.ok_or_else(||Error::new("not_found"))?;
                if !matches!(&d.kind.kind,DeckKind::Normal(_)) { return Err(invalid()); }
                t.config.target_deck_id=id;
            },
            _=>return Err(invalid()),
        }
    }
    Ok(())
}
fn normalize(c: &Connection,nt: &mut Notetype) -> Result<()> {
    if nt.fields.is_empty() || nt.templates.is_empty() || !matches!(nt.config.kind,0|1)
        || nt.config.sort_field_idx as usize>=nt.fields.len() { return Err(invalid()); }
    let mut names=Vec::<String>::new();
    for f in &mut nt.fields {
        f.name=f.name.nfc().filter(|c|!matches!(c,':'|'{'|'}'|'"')).collect::<String>().trim().trim_start_matches(|c:char|matches!(c,'#'|'/'|'^') || c.is_whitespace()).to_owned();
        if f.name.is_empty() { return Err(invalid()); }
        while names.iter().any(|n|UniCase::new(n)==UniCase::new(&f.name)) { f.name.push('+'); }
        if f.name.len()>1024 { return Err(invalid()); }
        names.push(f.name.clone());
    }
    names.clear();
    for t in &mut nt.templates {
        t.name=t.name.replace('"',"").nfc().collect();
        if t.name.is_empty() { return Err(invalid()); }
        while names.iter().any(|n|UniCase::new(n)==UniCase::new(&t.name)) { t.name.push('+'); }
        if t.name.len()>1024 { return Err(invalid()); }
        names.push(t.name.clone());
    }
    normalize_name(c,nt)
}
fn normalize_name(c: &Connection,nt: &mut Notetype) -> Result<()> {
    nt.name=nt.name.replace('"',"").nfc().collect();
    if nt.name.is_empty() { return Err(invalid()); }
    // Indexed equality probes, bounded even under adversarial name collisions.
    for _ in 0..=MAX_TARGETS {
        if nt.name.len()>1024 { return Err(invalid()); }
        let other:Option<i64>=c.query_row("SELECT id FROM notetypes WHERE name=?1 COLLATE unicase AND id!=?2 LIMIT 1",params![nt.name,nt.id.0],|r|r.get(0)).optional().map_err(sql_error)?;
        if other.is_none() { return aggregate_size(nt); }
        nt.name.push('+');
    }
    Err(too_large())
}
fn aggregate_size(nt: &Notetype) -> Result<()> {
    let mut bytes=nt.name.len()+nt.config.to_bytes().len();
    for f in &nt.fields { bytes+=f.name.len()+f.config.to_bytes().len(); }
    for t in &nt.templates { bytes+=t.name.len()+t.config.to_bytes().len(); }
    if bytes>super::super::MAX_OBJECT_BYTES { return Err(Error::too_large(bytes as u64,super::super::MAX_OBJECT_BYTES as u64,"bytes")); } Ok(())
}
fn load(c: &Connection,id: i64) -> Result<Notetype> { exists(c,"notetypes",id)?;read::notetype(c,id) }
fn same(old: &Notetype,nt: &Notetype) -> bool {
    old.name==nt.name && old.config.same_content(&nt.config)
        && old.fields.len()==nt.fields.len() && old.templates.len()==nt.templates.len()
        && old.fields.iter().zip(&nt.fields).all(|(a,b)|a.name==b.name && a.config.same_content(&b.config))
        && old.templates.iter().zip(&nt.templates).all(|(a,b)|a.name==b.name && a.config.same_content(&b.config))
}
fn save(c: &Connection,old: Option<&Notetype>,nt: &Notetype,s: &Stamp) -> Result<()> {
    if old.is_some() {
        c.execute("UPDATE notetypes SET name=?1,mtime_secs=?2,usn=?3,config=?4 WHERE id=?5",
            params![nt.name,s.seconds(),s.usn,nt.config.to_bytes().as_ref(),nt.id.0]).map_err(sql_error)?;
    } else {
        c.execute("INSERT INTO notetypes(id,name,mtime_secs,usn,config) VALUES(?1,?2,?3,?4,?5)",
            params![nt.id.0,nt.name,s.seconds(),s.usn,nt.config.to_bytes().as_ref()]).map_err(sql_error)?;
    }
    // Delete only changed rows, before any inserts, so simultaneous name swaps
    // do not transiently collide with the per-type unique name indexes.
    for f in &nt.fields {
        if old.and_then(|o|o.fields.get(f.ord as usize)).is_some_and(|before|before.name!=f.name || !before.config.same_content(&f.config)) {
            c.execute("DELETE FROM fields WHERE ntid=?1 AND ord=?2",params![nt.id.0,f.ord]).map_err(sql_error)?;
        }
    }
    for f in &nt.fields {
        if old.and_then(|o|o.fields.get(f.ord as usize)).is_none_or(|before|before.name!=f.name || !before.config.same_content(&f.config)) {
            c.execute("INSERT INTO fields(ntid,ord,name,config) VALUES(?1,?2,?3,?4)",params![nt.id.0,f.ord,f.name,f.config.to_bytes().as_ref()]).map_err(sql_error)?;
        }
    }
    for t in &nt.templates {
        if old.is_some_and(|o|o.templates[t.ord as usize].name!=t.name || !o.templates[t.ord as usize].config.same_content(&t.config)) {
            c.execute("DELETE FROM templates WHERE ntid=?1 AND ord=?2",params![nt.id.0,t.ord]).map_err(sql_error)?;
        }
    }
    for t in &nt.templates {
        if old.is_none_or(|o|o.templates[t.ord as usize].name!=t.name || !o.templates[t.ord as usize].config.same_content(&t.config)) {
            c.execute("INSERT INTO templates(ntid,ord,name,mtime_secs,usn,config) VALUES(?1,?2,?3,?4,?5,?6)",
                params![nt.id.0,t.ord,t.name,t.mtime.0,t.usn.0,t.config.to_bytes().as_ref()]).map_err(sql_error)?;
        }
    }
    Ok(())
}
fn readback(b: &Backend,ctx: &Context,nt: &Notetype) -> Result<Value> {
    let fields=nt.fields.iter().map(|f|json!({"ordinal":f.ord,"name":f.name,"field_id":f.config.id.map(|v|v.to_string()),
        "sticky":f.config.sticky,"rtl":f.config.rtl,"font_name":f.config.font_name,"font_size":f.config.font_size,
        "description":f.config.description,"plain_text":f.config.plain_text,"collapsed":f.config.collapsed,
        "exclude_from_search":f.config.exclude_from_search,"protected":f.config.prevent_deletion})).collect::<Vec<_>>();
    let templates=nt.templates.iter().map(|t|json!({"ordinal":t.ord,"name":t.name,"template_id":t.config.id.map(|v|v.to_string()),
        "front":t.config.q_format,"back":t.config.a_format,"browser_front":t.config.q_format_browser,"browser_back":t.config.a_format_browser,
        "deck_id":(t.config.target_deck_id!=0).then(||t.config.target_deck_id.to_string()),
        "browser_font_name":t.config.browser_font_name,"browser_font_size":t.config.browser_font_size})).collect::<Vec<_>>();
    let mut hash=RecordHash::new(b"notetype");
    let mut component=|bytes: &[u8]| hash.part(bytes);
    for v in [nt.id.0,nt.mtime.0,i64::from(nt.usn.0)] { component(&v.to_le_bytes()); }
    component(nt.name.as_bytes());component(&nt.config.to_bytes());
    component(&(nt.fields.len() as u64).to_le_bytes());
    for f in &nt.fields { component(&f.ord.to_le_bytes());component(f.name.as_bytes());component(&f.config.to_bytes()); }
    component(&(nt.templates.len() as u64).to_le_bytes());
    for t in &nt.templates { component(&t.ord.to_le_bytes());component(t.name.as_bytes());component(&t.mtime.0.to_le_bytes());component(&t.usn.0.to_le_bytes());component(&t.config.to_bytes()); }
    let revision=hash.finish(b,ctx)?;
    Ok(json!({"note_type_id":nt.id.0.to_string(),"name":nt.name,"kind":if nt.config.kind==0 {"standard"} else {"cloze"},
        "sort_field_ordinal":nt.config.sort_field_idx,"css":nt.config.css,"fields":fields,"templates":templates,"revision":revision}))
}
pub(super) fn execute(b: &Backend,c: &Connection,ctx: &Context,name: &str,args: &Value,runtime: &impl WriteRuntime,s: &Stamp) -> Result<Value> {
    match name {
        "create_note_type"=>create(b,c,ctx,args,runtime,s),
        "update_note_type"=>update(b,c,ctx,args,runtime,s),
        _=>Err(Error::new("unknown_tool")),
    }
}
fn create(b: &Backend,c: &Connection,ctx: &Context,args: &Value,runtime: &impl WriteRuntime,s: &Stamp) -> Result<Value> {
    let m=object(args,&["name","source_note_type_id","kind","css","fields","templates"])?;
    let name=name_text(required(m,"name")?)?.to_owned();
    let mut nt=if let Some(source)=m.get("source_note_type_id") {
        object(args,&["name","source_note_type_id"])?;
        let mut nt=load(c,id(source)?)?;
        if nt.templates.len()>MAX_AUTHORED_TEMPLATES { return Err(too_large()); }
        nt.config.original_id=None;
        for t in &mut nt.templates { t.mtime.0=0;t.usn.0=0; }
        nt
    } else {
        let kind=match text(required(m,"kind")?,16)? { "standard"=>0,"cloze"=>1,_=>return Err(invalid()) };
        let mut config=NotetypeConfig::default(); config.kind=kind;
        config.css=text(required(m,"css")?,MAX_TEXT)?.to_owned(); config.original_stock_kind=1;
        config.latex_pre="\\documentclass[12pt]{article}\n\\special{papersize=3in,5in}\n\\usepackage[utf8]{inputenc}\n\\usepackage{amssymb,amsmath}\n\\pagestyle{empty}\n\\setlength{\\parindent}{0in}\n\\begin{document}\n".into();
        config.latex_post="\\end{document}".into();
        let mut fields=Vec::new();
        for (ord,v) in array(required(m,"fields")?,super::super::MAX_FIELDS)?.iter().enumerate() {
            let mut cfg=FieldConfig::default();cfg.font_name="Arial".into();cfg.font_size=20;cfg.id=Some(runtime.guid_random_u64()? as i64);
            let mut f=NotetypeField { ord:ord as u32,name:String::new(),config:ProtoBlob::new(cfg),prior_ord:None };
            let fm=v.as_object().ok_or_else(invalid)?;required(fm,"name")?;
            patch_field(v,&mut f,true)?;fields.push(f);
        }
        let mut templates=Vec::new();
        for (ord,v) in array(required(m,"templates")?,MAX_AUTHORED_TEMPLATES)?.iter().enumerate() {
            let mut cfg=TemplateConfig::default();cfg.id=Some(runtime.guid_random_u64()? as i64);
            let mut t=NotetypeTemplate { ord:ord as u32,name:String::new(),mtime:meguri_model::time::EpochSecs(0),usn:meguri_model::usn::Usn(0),config:ProtoBlob::new(cfg),prior_ord:None };
            let tm=v.as_object().ok_or_else(invalid)?;for key in ["name","front","back"] { required(tm,key)?; }
            patch_template(c,v,&mut t,true)?;templates.push(t);
        }
        Notetype { id:0.into(),name:String::new(),mtime:meguri_model::time::EpochSecs(0),usn:meguri_model::usn::Usn(0),config:ProtoBlob::new(config),fields,templates }
    };
    nt.id=write::allocate(c,"notetypes",s.now)?.into();nt.name=name;
    // A new aggregate must not revive dangling references from a foreign file.
    // Force the indexed note probe; fields/templates use their ntid PK prefix.
    require_binary_index(c,"idx_notes_mid","mid")?;
    let orphan:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM notes INDEXED BY idx_notes_mid WHERE mid=?1) OR EXISTS(SELECT 1 FROM fields WHERE ntid=?1) OR EXISTS(SELECT 1 FROM templates WHERE ntid=?1)",
        [nt.id.0],|r|r.get(0)).map_err(sql_error)?;
    if orphan {return Err(unsupported());}
    if m.contains_key("source_note_type_id") {
        // N7 preserves inherited names verbatim, including synced names that
        // have never gone through N4. Only the new aggregate name is normalized.
        if nt.fields.is_empty() || nt.templates.is_empty() { return Err(invalid()); }
        normalize_name(c,&mut nt)?;
    } else { normalize(c,&mut nt)?; }
    syntax::validate(&nt)?;syntax::requirements(&mut nt)?;aggregate_size(&nt)?;
    save(c,None,&nt,s)?;
    set_config(c,"curModel",&json!(nt.id.0),s)?;
    let live=load(c,nt.id.0)?;
    Ok(outcome(1,0,json!({"note_type_ids":[nt.id.0.to_string()],"config_keys":["curModel"]}),json!({"note_types_created":1,"fields_created":nt.fields.len(),"templates_created":nt.templates.len(),"cards_created":0}),readback(b,ctx,&live)?))
}
fn update(b: &Backend,c: &Connection,ctx: &Context,args: &Value,runtime: &impl WriteRuntime,s: &Stamp) -> Result<Value> {
    if args.get("append_fields").is_some() { return append_fields::execute(b,c,ctx,args,runtime,s); }
    let m=object(args,&["note_type_id","name","css","fields","templates"])?;
    if m.len()==1 { return Err(invalid()); }
    let id=id(required(m,"note_type_id")?)?;
    let old=load(c,id)?;let mut nt=old.clone();
    if let Some(v)=m.get("name") { nt.name=name_text(v)?.to_owned(); }
    if let Some(v)=m.get("css") { nt.config.css=text(v,MAX_TEXT)?.to_owned(); }
    if let Some(v)=m.get("fields") {
        let mut seen=BTreeSet::new();
        for v in array(v,super::super::MAX_FIELDS)? {
            let fm=v.as_object().ok_or_else(invalid)?;
            let ord=uint(required(fm,"ordinal")?,0,255)? as usize;
            if !seen.insert(ord) { return Err(invalid()); }
            patch_field(v,nt.fields.get_mut(ord).ok_or_else(invalid)?,false)?;
        }
    }
    if let Some(v)=m.get("templates") {
        let mut seen=BTreeSet::new();
        for v in array(v,MAX_AUTHORED_TEMPLATES)? {
            let tm=v.as_object().ok_or_else(invalid)?;
            let ord=uint(required(tm,"ordinal")?,0,499)? as usize;
            if !seen.insert(ord) { return Err(invalid()); }
            patch_template(c,v,nt.templates.get_mut(ord).ok_or_else(invalid)?,false)?;
        }
    }
    normalize(c,&mut nt)?;
    let renames=old.fields.iter().zip(&nt.fields).filter(|(a,b)|a.name!=b.name).map(|(a,b)|(a.name.clone(),b.name.clone())).collect::<BTreeMap<_,_>>();
    if !renames.is_empty() {
        let first=nt.fields[0].name.clone();let cloze=nt.config.kind==1;
        for t in &mut nt.templates {
            t.config.q_format=syntax::rewrite(&t.config.q_format,&renames,true,cloze,&first)?;
            t.config.a_format=syntax::rewrite(&t.config.a_format,&renames,false,cloze,&first)?;
            if !t.config.q_format_browser.is_empty() { t.config.q_format_browser=syntax::rewrite(&t.config.q_format_browser,&renames,true,cloze,&first)?; }
            if !t.config.a_format_browser.is_empty() { t.config.a_format_browser=syntax::rewrite(&t.config.a_format_browser,&renames,false,cloze,&first)?; }
        }
    }
    // Field-editor-only changes are unchecked; combined saves and pin edits use
    // V1's checked mode. Invalid pre-existing browser formats stay inert.
    let sticky=m.get("fields").and_then(Value::as_array).is_some_and(|a|a.iter().any(|v|v.get("sticky").is_some()));
    if m.contains_key("name") || m.contains_key("css") || m.contains_key("templates") || sticky { syntax::validate(&nt)?; }
    let fronts=old.templates.iter().zip(&nt.templates).any(|(a,b)|a.config.q_format!=b.config.q_format);
    if fronts || !renames.is_empty() { syntax::requirements(&mut nt)?; }
    aggregate_size(&nt)?;
    if same(&old,&nt) {
        return Ok(outcome(0,1,json!({"note_type_ids":[id.to_string()],"card_ids":[]}),json!({"note_types_changed":0,"cards_created":0,"notes_examined":0}),readback(b,ctx,&old)?));
    }
    let (notes,examined)=if fronts { generation_notes(c,&nt)? } else { (Vec::new(),0) };
    save(c,Some(&old),&nt,s)?;
    let mut created=Vec::new();
    for (note,before) in &notes {
        super::super::generation::generate(c,note.id,&nt,&note.fields,&note.tags,None,s.now,s.usn,runtime)?;
        let after=card_ids(c,note.id)?;
        created.extend(after.into_iter().filter(|id|!before.contains(id)).map(|id|id.to_string()));
        if created.len()>1000 { return Err(Error::too_large(created.len() as u64,1000,"cards")); }
    }
    Ok(outcome(1,0,json!({"note_type_ids":[id.to_string()],"card_ids":created}),json!({"note_types_changed":1,"cards_created":created.len(),"notes_examined":examined,"notes_changed":0,"cards_removed":0}),readback(b,ctx,&load(c,id)?)?))
}
fn card_ids(c: &Connection,nid: i64) -> Result<BTreeSet<i64>> {
    let q=super::super::generation::prepare_siblings(c)?;
    // The generation helper validates the index and bounds scheduling reads.
    drop(q);
    let mut q=c.prepare("SELECT id FROM cards INDEXED BY ix_cards_nid WHERE nid=?1 ORDER BY id LIMIT 2049").map_err(sql_error)?;
    let out=q.query_map([nid],|r|r.get::<_,i64>(0)).map_err(sql_error)?.collect::<std::result::Result<BTreeSet<_>,_>>().map_err(sql_error)?;
    if out.len()>2048 { return Err(Error::too_large(out.len() as u64,2048,"cards")); } Ok(out)
}
fn generation_notes(c: &Connection,nt: &Notetype) -> Result<(Vec<(read::StoredNote,BTreeSet<i64>)>,usize)> {
    require_binary_index(c,"idx_notes_mid","mid")?;
    let mut q=c.prepare("SELECT id FROM notes INDEXED BY idx_notes_mid WHERE mid=?1 ORDER BY id LIMIT ?2").map_err(sql_error)?;
    let ids=q.query_map(params![nt.id.0,(MAX_GENERATION_SCAN+1) as i64],|r|r.get::<_,i64>(0)).map_err(sql_error)?.collect::<std::result::Result<Vec<_>,_>>().map_err(sql_error)?;
    if ids.len()>MAX_GENERATION_SCAN { return Err(Error::too_large(ids.len() as u64,MAX_GENERATION_SCAN as u64,"notes")); }
    let examined=ids.len();
    let mut candidates=Vec::new();let mut siblings=0usize;
    for id in ids {
        let cards=card_ids(c,id)?;siblings+=cards.len();
        if siblings>4096 { return Err(Error::too_large(siblings as u64,4096,"cards")); }
        // G9.2 takes equal-card-count standard notes as complete before fields
        // are read, even when a foreign writer left unexpected ordinals.
        if cards.is_empty() || (nt.config.kind==0 && cards.len()==nt.templates.len()) { continue; }
        candidates.push((id,cards));
    }
    let front_bytes=if nt.config.kind==1 {0} else {nt.templates.iter().map(|t|t.config.q_format.len()).sum::<usize>()};
    let mut out=Vec::new();let mut bytes=0usize;let mut evaluated=0usize;
    let mut generating=0usize;let mut planned_creations=0usize;
    for (id,cards) in candidates {
        // The reader measures individual record/content bounds before loading.
        // Charge every evaluated candidate, including notes requiring no cards.
        let note=read::stored_note(c,id)?.ok_or_else(unsupported)?;
        bytes+=note.fields.len()+note.tags.len();
        if bytes>super::super::MAX_PAGE_WORK_BYTES { return Err(Error::too_large(bytes as u64,super::super::MAX_PAGE_WORK_BYTES as u64,"bytes")); }
        if note.fields.split('\u{1f}').count()!=nt.fields.len() { return Err(unsupported()); }
        evaluated+=front_bytes;
        if evaluated>MAX_GENERATION_FRONT_BYTES { return Err(Error::too_large(evaluated as u64,MAX_GENERATION_FRONT_BYTES as u64,"bytes")); }
        let siblings=super::super::generation::siblings(c,id)?;
        let existing=siblings.iter().map(|s|s.ord).collect::<BTreeSet<_>>();
        let missing=syntax::missing_cards(nt,&note.fields,&note.tags,&existing)?;
        if missing==0 { continue; }
        generating+=1;planned_creations+=missing;
        if planned_creations>1000 { return Err(Error::too_large(planned_creations as u64,1000,"cards")); }
        // Continue counting for an exact bounded refusal, but retain at most
        // the allowed generation set. No writes occur until all checks pass.
        if generating<=MAX_TARGETS { out.push((note,cards)); }
    }
    if generating>MAX_TARGETS { return Err(Error::too_large(generating as u64,MAX_TARGETS as u64,"notes")); }
    Ok((out,examined))
}

#[cfg(test)]
mod orphan_tests {
    use super::*;
    struct Fixed;
    impl WriteRuntime for Fixed {
        fn now_millis(&self)->Result<i64> {Ok(100_000)}
        fn guid_random_u64(&self)->Result<u64> {Ok(17)}
        fn random_position(&self,_:u32)->Result<u32> {Ok(1)}
    }
    #[test]
    fn new_and_cloned_types_refuse_all_three_orphan_reference_kinds_before_insert() {
        for clone in [false,true] {
            for table in ["notes","fields","templates"] {
                let c=Connection::open_in_memory().unwrap();
                super::super::super::super::unicase::register(&c).unwrap();
                c.execute_batch(include_str!("../../schema.sql")).unwrap();
                let c=c.unchecked_transaction().unwrap();
                c.execute("INSERT INTO col VALUES(1,1,1,1,18,0,0,0,'','','','','')",[]).unwrap();
                let draft=json!({"name":"Generated source","kind":"standard","css":"",
                    "fields":[{"name":"Front"}],"templates":[{"name":"Generated template","front":"{{Front}}","back":"{{Front}}"}]});
                let b=Backend::new([12;32]);let ctx=Context {account:"generated-orphans".into(),publication:"generated-publication".into()};
                let args=if clone {
                    let source=super::super::execute(&b,&c,&ctx,"create_note_type",&draft,&Fixed).unwrap();
                    json!({"name":"Generated clone","source_note_type_id":source["readback"]["note_type_id"]})
                } else {draft};
                let candidate=if clone {100_001} else {100_000};
                match table {
                    "notes"=>{c.execute("INSERT INTO notes VALUES(1,'generated-orphan',?1,0,0,'','generated','generated',0,0,'opaque')",[candidate]).unwrap();},
                    "fields"=>{c.execute("INSERT INTO fields VALUES(?1,0,'Generated orphan',X'')",[candidate]).unwrap();},
                    "templates"=>{c.execute("INSERT INTO templates VALUES(?1,0,'Generated orphan',0,0,X'')",[candidate]).unwrap();},
                    _=>unreachable!(),
                }
                let before=c.total_changes();
                let error=super::super::execute(&b,&c,&ctx,"create_note_type",&args,&Fixed).unwrap_err();
                assert_eq!(error.code,"unsupported_collection","{table}, clone={clone}");
                assert_eq!(c.total_changes(),before,"refusal must precede every write");
                assert_eq!(c.query_row("SELECT count(*) FROM notetypes WHERE id=?1",[candidate],|r|r.get::<_,i64>(0)).unwrap(),0);
            }
        }
    }
}
