// SPDX-License-Identifier: MIT
//! A trusted projection for everyday card/tag actions and their atomic plans.
//! Source membership is resolved before copying; re-capture under apply binds
//! exact identities, raw target/dependency rows and allocation witnesses.
use super::*;
use rusqlite::OptionalExtension;
const PREFIX:&str="targeted-v1:";
const UNDO_PREFIX:&str="targeted-undo-v1:";
const STAGE_BYTES:usize=128*1024*1024;
const STAGE_CARDS:usize=50_000;
const STAGE_ROWS:usize=200_000;

pub(crate) fn eligible(action:&str,args:&Value)->bool {
    if action=="atomic_plan" {return args["actions"].as_array().is_some_and(|a|a.iter().all(|a|eligible(a["action"].as_str().unwrap_or(""),&a["arguments"])));}
    selection::ACTIONS.contains(&action) || matches!(action,"set_card_flags"|"create_deck"|"update_deck"|"move_decks"|"manage_filtered_deck")
}
#[derive(Clone,Serialize,Deserialize)]
struct Witness {action:String,args:Value,now:i64,digest:String,log_ids:Vec<i64>,cards:Vec<i64>}
#[derive(Serialize,Deserialize)]
struct UndoWitness {original:Witness}
#[derive(Serialize)]
struct Projection {image:images::Image,log_ids:Vec<i64>}
fn actions<'a>(name:&'a str,args:&'a Value)->Result<Vec<(&'a str,&'a Value)>> {
    if name=="atomic_plan" {args["actions"].as_array().ok_or_else(invalid)?.iter().map(|a|Ok((a["action"].as_str().ok_or_else(invalid)?,&a["arguments"]))).collect()}
    else {Ok(vec![(name,args)])}
}
fn rows(c:&Connection,name:&str,predicate:&str,values:&[images::Atom],bytes:&mut usize,count:&mut usize)->Result<images::Table> {
    let l=images::layout(c,name)?;
    if name=="tags" {tracking::tag_key(c)?;}
    if l.columns.iter().any(|n|n.starts_with("__mg_")) {return Err(unsupported());}
    let hidden:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_xinfo(?1) WHERE hidden!=0)",[name],|r|r.get(0)).map_err(sql_error)?;
    if hidden {return Err(unsupported());}
    let names=l.columns.iter().map(|s|images::quote(s)).collect::<Vec<_>>();
    let sizes=names.iter().map(|s|format!("CASE WHEN typeof({s}) IN ('text','blob') THEN octet_length({s}) ELSE 8 END")).collect::<Vec<_>>().join("+");
    let tail=format!("FROM {} WHERE {predicate} ORDER BY {} LIMIT {}",images::quote(name),l.keys.iter().map(|i|names[*i].clone()).collect::<Vec<_>>().join(","),STAGE_ROWS+1);
    let mut q=c.prepare(&format!("SELECT {sizes} {tail}")).map_err(sql_error)?;let mut r=q.query(rusqlite::params_from_iter(values)).map_err(sql_error)?;
    while let Some(row)=r.next().map_err(sql_error)? {
        *count+=1;*bytes=bytes.checked_add(usize::try_from(row.get::<_,i64>(0).map_err(sql_error)?).map_err(|_|too_large())?).ok_or_else(too_large)?;
        if *count>STAGE_ROWS {return Err(Error::too_large(*count as u64,STAGE_ROWS as u64,"rows"));}
        if *bytes>STAGE_BYTES {return Err(Error::too_large(*bytes as u64,STAGE_BYTES as u64,"bytes"));}
    }
    let mut q=c.prepare(&format!("SELECT {} {tail}",names.join(","))).map_err(sql_error)?;let mut rs=q.query(rusqlite::params_from_iter(values)).map_err(sql_error)?;
    let mut rows=BTreeMap::new();let mut copied=0;
    while let Some(r)=rs.next().map_err(sql_error)? {
        let row=(0..l.columns.len()).map(|i|images::atom(r.get_ref(i).map_err(sql_error)?,&mut copied)).collect::<Result<Vec<_>>>()?;
        let key=l.keys.iter().map(|i|row[*i].clone()).collect::<Vec<_>>();
        rows.insert(serde_json::to_string(&key).map_err(|_|unsupported())?,row);
    }
    Ok(images::Table {layout:l,rows})
}
fn capture(c:&Connection,name:&str,args:&Value,now:i64,frozen:Option<&[i64]>)->Result<Projection> {
    let mut cards=frozen.unwrap_or(&[]).iter().copied().collect::<BTreeSet<i64>>();let mut notes=BTreeSet::<i64>::new();let mut tags=BTreeSet::<String>::new();let mut writes_log=false;let mut history_cards=BTreeSet::<i64>::new();
    let mut rated_cards=BTreeMap::<super::super::card_search::RatedHistory,BTreeSet<i64>>::new();
    let mut selector_history=BTreeSet::new();
    for (name,args) in actions(name,args)? {
        if name=="set_due_date" {writes_log=true;}
        if name=="manage_filtered_deck" {
            // Bounded trusted projection: every candidate remains available to
            // the executor after it restores previous filtered membership.
            // Never select a prefix of an eligible set to make staging fit.
            let empty=args["mode"]=="empty";
            let deck=args["deck_id"].as_str().map(input::id).transpose()?;
            let mut q=c.prepare(if empty {"SELECT id FROM cards WHERE did=?1 OR odid=?1 ORDER BY id LIMIT 50001"}else{"SELECT id FROM cards WHERE ?1 IS ?1 ORDER BY id LIMIT 50001"}).map_err(sql_error)?;
            let ids=q.query_map([deck],|r|r.get::<_,i64>(0)).map_err(sql_error)?.collect::<rusqlite::Result<Vec<_>>>().map_err(sql_error)?;
            if ids.len()>STAGE_CARDS {return Err(Error::too_large(ids.len() as u64,STAGE_CARDS as u64,"rows"));}cards.extend(ids);
            if !empty {
                let mut terms=if args["mode"]=="create" {vec![(args["search"].as_str().ok_or_else(invalid)?.to_owned(),1i64,args["limit"].as_u64().unwrap_or(100))]}
                else {
                    let d=super::super::read::deck(c,deck.ok_or_else(invalid)?)?.ok_or_else(||Error::new("not_found"))?;
                    let meguri_model::proto::deck::DeckKind::Filtered(ref f)=d.kind.kind else {return Err(invalid());};
                    f.search_terms.iter().map(|t|(t.search.clone(),i64::from(t.order),u64::from(t.limit))).collect::<Vec<_>>()
                };
                if args.get("search").is_some() || args.get("limit").is_some() || args.get("order").is_some() {
                    if terms.len()!=1 {return Err(invalid());}
                    if let Some(search)=args["search"].as_str() {terms[0].0=search.into();}
                    if let Some(order)=args["order"].as_i64() {terms[0].1=order;}
                    if let Some(limit)=args["limit"].as_u64() {terms[0].2=limit;}
                }
                let timing=super::super::history::Timing::read(c,now.div_euclid(1000))?;
                for (search,order,limit) in terms {
                    // Disabled stored terms are not searches, even if their
                    // retained expression or order is no longer valid.
                    if limit==0 {continue;}
                    let predicates=super::super::card_search::rated_predicates(&search,&timing)?;
                    if !predicates.is_empty() {
                        let mut q=c.prepare("SELECT id FROM cards WHERE (queue>=0 AND odid=0) OR did=?1 ORDER BY id LIMIT 50001").map_err(sql_error)?;
                        let candidates=q.query_map([deck],|r|r.get::<_,i64>(0)).map_err(sql_error)?.collect::<rusqlite::Result<BTreeSet<_>>>().map_err(sql_error)?;
                        if candidates.len()>STAGE_CARDS {return Err(Error::too_large(candidates.len() as u64,STAGE_CARDS as u64,"rows"));}
                        for predicate in predicates {rated_cards.entry(predicate).or_default().extend(&candidates);}
                    }
                    if order!=0 {continue;}
                    let mut p=super::super::card_search::compile(c,&json!({"search":search}),&timing)?;
                    p.sql=format!("({}) AND c.queue>=0 AND c.odid=0",p.sql);
                    let ids=p.ids(c,0,STAGE_CARDS+1,"c.id")?;
                    if ids.len()>STAGE_CARDS {return Err(Error::too_large(ids.len() as u64,STAGE_CARDS as u64,"rows"));}
                    history_cards.extend(ids);
                    // Release can change a prior member's queue/due before
                    // evaluating the search; include each prior witness too.
                    if let Some(deck)=deck {
                        let mut q=c.prepare("SELECT id FROM cards WHERE did=?1 ORDER BY id LIMIT 50001").map_err(sql_error)?;
                        let prior=q.query_map([deck],|r|r.get::<_,i64>(0)).map_err(sql_error)?.collect::<rusqlite::Result<Vec<_>>>().map_err(sql_error)?;
                        if prior.len()>STAGE_CARDS {return Err(Error::too_large(prior.len() as u64,STAGE_CARDS as u64,"rows"));}history_cards.extend(prior);
                    }
                }
            }
        }
        if name!="manage_filtered_deck" {
            if let Some(search)=args["search"]["search"].as_str() {
                let timing=super::super::history::Timing::read(c,now.div_euclid(1000))?;
                selector_history.extend(super::super::card_search::rated_predicates(search,&timing)?);
            }
        }
        if frozen.is_none() && name!="manage_filtered_deck" {if let Some(search)=args.get("search") {cards.extend(super::super::card_search::selection(c,search,now.div_euclid(1000))?);}}
        if let Some(ids)=args["card_ids"].as_array() {for id in ids {cards.insert(input::id(id.as_str().ok_or_else(invalid)?)?);}}
        if let Some(ns)=args["notes"].as_array() {for n in ns {notes.insert(input::id(n["note_id"].as_str().ok_or_else(invalid)?)?);}}
        if let Some(ts)=args["tags"].as_array() {for tag in ts {
            for tag in tag.as_str().ok_or_else(invalid)?.split([' ','\u{3000}']).filter(|s|!s.is_empty()) {
                let tag=super::super::write::normalize_tag(tag);let parts=tag.split("::").collect::<Vec<_>>();
                for n in 1..=parts.len() {tags.insert(parts[..n].join("::"));}
            }
        }}
    }
    for id in &cards {
        let nid:Option<i64>=c.query_row("SELECT nid FROM cards WHERE id=?1",[id],|r|r.get(0)).optional().map_err(sql_error)?;
        if let Some(nid)=nid {notes.insert(nid);}
    }
    // Include siblings because manage_tags' domain checks their exact set.
    let mut mids=BTreeSet::new();
    for id in &notes {
        let mid:Option<i64>=c.query_row("SELECT mid FROM notes WHERE id=?1",[id],|r|r.get(0)).optional().map_err(sql_error)?;
        if let Some(mid)=mid {mids.insert(mid);}
        let mut q=c.prepare("SELECT id FROM cards INDEXED BY ix_cards_nid WHERE nid=?1 ORDER BY id LIMIT 2049").map_err(sql_error)?;
        let ids=q.query_map([id],|r|r.get::<_,i64>(0)).map_err(sql_error)?.collect::<rusqlite::Result<Vec<_>>>().map_err(sql_error)?;
        if ids.len()>2048 {return Err(Error::too_large(ids.len() as u64,2048,"rows"));}cards.extend(ids);
        if cards.len()>STAGE_CARDS {return Err(Error::too_large(cards.len() as u64,STAGE_CARDS as u64,"rows"));}
    }
    if cards.len()>STAGE_CARDS {return Err(Error::too_large(cards.len() as u64,STAGE_CARDS as u64,"rows"));}
    let mut count=0;let mut bytes=0;let mut tables=vec![];
    for table in ["col","decks","deck_config","config"] {tables.push(rows(c,table,"1",&[],&mut bytes,&mut count)?);}
    for (table,key,ids) in [("notes","id",&notes),("cards","id",&cards),("notetypes","id",&mids),("fields","ntid",&mids),("templates","ntid",&mids)] {
        // One JSON array binding avoids SQLite's host-parameter ceiling while
        // retaining indexed equality probes and exact signed-64-bit identities.
        let values=serde_json::to_vec(&ids).map_err(|_|unsupported())?;
        let predicate=format!("{key} IN (SELECT value FROM json_each(?1))");
        tables.push(rows(c,table,&predicate,&[images::Atom::Text(values)],&mut bytes,&mut count)?);
    }
    // Canonical tag spelling consults exact ancestors and first descendants.
    // Include only those indexed witnesses, not the entire registry.
    let mut actual=BTreeSet::new();
    for tag in tags {
        for (sql,values) in [("SELECT octet_length(tag),CASE WHEN octet_length(tag)<=1024 THEN tag END FROM tags WHERE tag=?1 COLLATE unicase",vec![tag.clone()]),("SELECT octet_length(tag),CASE WHEN octet_length(tag)<=1024 THEN tag END FROM tags WHERE tag>=?1 COLLATE unicase AND tag<?2 COLLATE unicase ORDER BY tag COLLATE unicase LIMIT 1",vec![format!("{tag}::"),format!("{tag}:;")])] {
            let row:Option<(i64,Option<String>)>=c.query_row(sql,rusqlite::params_from_iter(values),|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(sql_error)?;
            if let Some((size,name))=row {actual.insert(name.ok_or_else(||Error::too_large(size as u64,1024,"bytes"))?);}
        }
    }
    tables.push(rows(c,"tags","tag IN (SELECT value FROM json_each(?1))",&[images::Atom::Text(serde_json::to_vec(&actual).map_err(|_|unsupported())?)],&mut bytes,&mut count)?);
    // Selectors also re-evaluate over copied siblings during preparation.
    // Preserve each predicate's truth for every projected card, not only the
    // selected set (a missing witness would broaden a negated selector).
    for predicate in selector_history {rated_cards.entry(predicate).or_default().extend(&cards);}
    if !history_cards.is_empty() || !rated_cards.is_empty() {
        let mut ids=BTreeSet::<i64>::new();
        for (predicate,candidates) in rated_cards {
            for card in candidates {if let Some(id)=predicate.witness(c,card)? {ids.insert(id);}}
        }
        let mut q=c.prepare("SELECT id FROM revlog INDEXED BY ix_revlog_cid WHERE cid=?1 ORDER BY id DESC LIMIT 1").map_err(sql_error)?;
        for card in &history_cards {if let Some(id)=q.query_row([card],|r|r.get(0)).optional().map_err(sql_error)? {ids.insert(id);}}
        tables.push(rows(c,"revlog","id IN (SELECT value FROM json_each(?1))",&[images::Atom::Text(serde_json::to_vec(&ids).map_err(|_|unsupported())?)],&mut bytes,&mut count)?);
    }
    let mut log_ids=vec![];
    if writes_log {
        let reserved:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM temp.sqlite_schema WHERE name='__mg_reserved_revlog' AND type='table')",[],|r|r.get(0)).map_err(sql_error)?;
        let source=if reserved {"(SELECT id FROM revlog UNION SELECT id FROM temp.__mg_reserved_revlog)"}else{"revlog"};
        let mut q=c.prepare(&format!("SELECT id FROM {source} WHERE id>=?1 ORDER BY id LIMIT 4097")).map_err(sql_error)?;
        log_ids=q.query_map([now],|r|r.get(0)).map_err(sql_error)?.collect::<rusqlite::Result<Vec<_>>>().map_err(sql_error)?;
        if log_ids.len()>4096 {return Err(Error::too_large(log_ids.len() as u64,4096,"rows"));}
        let max:Option<i64>=c.query_row(&format!("SELECT id FROM {source} ORDER BY id DESC LIMIT 1"),[],|r|r.get(0)).optional().map_err(sql_error)?;
        if let Some(max)=max {log_ids.push(max);}log_ids.sort();log_ids.dedup();
    }
    Ok(Projection {image:images::Image {tables},log_ids})
}
pub(crate) fn stage(source:&mut Connection,path:&Path,action:&str,args:&Value,now:i64)->Result<String> {
    if !eligible(action,args) || mandatory_backup(action,args) {return Err(unsupported());}
    let budget=SourceBudget::install(source)?;
    let projection=capture(budget.c,action,args,now,None);
    if budget.stopped.load(std::sync::atomic::Ordering::Relaxed) {return Err(Error::new("result_too_large"));}
    let projection=projection?;
    drop(budget);
    let witness=Witness {action:action.into(),args:args.clone(),now,digest:tokens::shape(&projection)?,log_ids:projection.log_ids.clone(),cards:projection.image.tables.iter().filter(|t|t.layout.table=="cards").flat_map(|t|t.rows.values()).map(|r|match r.first() {Some(images::Atom::Integer(id))=>Ok(*id),_=>Err(unsupported())}).collect::<Result<Vec<_>>>()?};
    materialize(&projection,path)?;
    Ok(format!("{PREFIX}{}",serde_json::to_string(&witness).map_err(|_|unsupported())?))
}
fn materialize(projection:&Projection,path:&Path)->Result<()> {
    let mut c=super::super::super::schema::open_mcp(path,true)?;
    c.execute_batch(include_str!("../../schema.sql")).map_err(sql_error)?;
    c.pragma_update(None,"max_page_count",(STAGE_BYTES*2/4096) as i64).map_err(sql_error)?;
    for t in &projection.image.tables {
        let trusted=images::layout(&c,&t.layout.table)?;
        if trusted.keys!=t.layout.keys || t.layout.columns.len()<trusted.columns.len() || t.layout.columns[..trusted.columns.len()]!=trusted.columns {return Err(unsupported());}
        for column in t.layout.columns.iter().skip(trusted.columns.len()) {c.execute_batch(&format!("ALTER TABLE {} ADD COLUMN {}",images::quote(&t.layout.table),images::quote(column))).map_err(sql_error)?;}
    }
    let tx=c.transaction().map_err(sql_error)?;
    for t in &projection.image.tables {
        let sql=format!("INSERT INTO {} ({}) VALUES({})",images::quote(&t.layout.table),t.layout.columns.iter().map(|s|images::quote(s)).collect::<Vec<_>>().join(","),vec!["?";t.layout.columns.len()].join(","));
        for row in t.rows.values() {tx.execute(&sql,rusqlite::params_from_iter(row)).map_err(sql_error)?;}
    }
    tx.commit().map_err(sql_error)?;
    // SQLite affinities/defaults must not change opaque storage classes while
    // projecting a foreign layout into the trusted schema.
    let mut count=0;let mut bytes=0;let mut tables=vec![];
    for t in &projection.image.tables {tables.push(rows(&c,&t.layout.table,"1",&[],&mut bytes,&mut count)?);}
    if tokens::shape(&images::Image {tables})?!=tokens::shape(&projection.image)? {return Err(unsupported());}
    Ok(())
}

pub(crate) fn check_plan(c:&Connection,plan:&journal::Plan)->Result<()> {
    if let Some(data)=plan.dependencies.strip_prefix(UNDO_PREFIX) {
        let undo:UndoWitness=serde_json::from_str(data).map_err(|_|conflict())?;
        if plan.action!="undo_operation" {return Err(conflict());}
        return check_undo_witness(c,&undo.original,plan.undo.as_deref().ok_or_else(conflict)?).map_err(|e|if matches!(e.code,"not_found"|"result_too_large"|"unsupported_collection") {conflict()}else{e});
    }
    if let Some(data)=plan.dependencies.strip_prefix(PREFIX) {
        let witness:Witness=serde_json::from_str(data).map_err(|_|conflict())?;
        if witness.action!=plan.action || witness.args!=plan.arguments {return Err(conflict());}
        let current=capture(c,&witness.action,&witness.args,witness.now,None).map_err(|e|if matches!(e.code,"not_found"|"result_too_large"|"unsupported_collection") {conflict()}else{e})?;
        if tokens::shape(&current)?!=witness.digest {return Err(conflict());}
    }Ok(())
}

pub(crate) fn activate(c:&Connection,dependencies:&str)->Result<()> {
    let data=dependencies.strip_prefix(PREFIX).ok_or_else(unsupported)?;
    let witness:Witness=serde_json::from_str(data).map_err(|_|unsupported())?;
    c.pragma_update(None,"temp_store",2).map_err(sql_error)?;
    c.execute_batch("CREATE TEMP TABLE __mg_reserved_revlog(id INTEGER PRIMARY KEY)").map_err(sql_error)?;
    for id in witness.log_ids {c.execute("INSERT INTO temp.__mg_reserved_revlog VALUES(?1)",[id]).map_err(sql_error)?;}
    Ok(())
}
pub(crate) fn mandatory_backup(action:&str,args:&Value)->bool {
    (action=="manage_tags" && args["mode"]=="remove") || (action=="atomic_plan" && args["actions"].as_array().is_some_and(|a|a.iter().any(|a|mandatory_backup(a["action"].as_str().unwrap_or(""),&a["arguments"]))))
}

pub(crate) fn prepare(backend:&Backend,c:&mut Connection,binding:journal::Binding,action:String,args:Value,dependencies:String,runtime:&impl WriteRuntime)->Result<journal::Plan> {
    let witness:Witness=serde_json::from_str(dependencies.strip_prefix(PREFIX).ok_or_else(unsupported)?).map_err(|_|unsupported())?;
    if witness.action!=action || witness.args!=args || mandatory_backup(&action,&args) {return Err(conflict());}
    struct Frozen<'a,R> {source:&'a R,now:i64}
    impl<R:WriteRuntime> WriteRuntime for Frozen<'_,R> {
        fn now_millis(&self)->Result<i64> {Ok(self.now)}
        fn guid_random_u64(&self)->Result<u64> {self.source.guid_random_u64()}
        fn random_position(&self,counter:u32)->Result<u32> {self.source.random_position(counter)}
    }
    activate(c,&dependencies)?;
    let mut plan=super::prepare(backend,c,binding,action,args,None,&Frozen {source:runtime,now:witness.now})?;
    if plan.destructive() {return Err(conflict());}
    plan.dependencies=dependencies;Ok(plan)
}

pub(crate) fn check_undo(c:&Connection,plan:&journal::Plan)->Result<bool> {
    let Some(data)=plan.dependencies.strip_prefix(PREFIX) else {return Ok(false);};
    let witness:Witness=serde_json::from_str(data).map_err(|_|conflict())?;
    if witness.action!=plan.action || witness.args!=plan.arguments {return Err(conflict());}
    check_undo_witness(c,&witness,&plan.changes)?;Ok(true)
}
fn check_undo_witness(c:&Connection,witness:&Witness,changes:&[images::Change])->Result<()> {
    if !images::undoable(changes) {return Err(conflict());}
    let targets=changes.iter().filter(|ch|ch.layout.table!="col").cloned().collect::<Vec<_>>();
    images::check(c,&targets,true)?;
    let mut current=capture(c,&witness.action,&witness.args,witness.now,Some(&witness.cards))?;
    for ch in changes {
        if let Some(t)=current.image.tables.iter_mut().find(|t|t.layout.table==ch.layout.table) {
            let key=serde_json::to_string(&ch.key).map_err(|_|unsupported())?;
            if let Some(before)=&ch.before {t.rows.insert(key,before.clone());}else{t.rows.remove(&key);}
        }
    }
    if tokens::shape(&current)?!=witness.digest {return Err(conflict());}Ok(())
}

// Only the detached source staging connection installs this handler. Live
// apply retains the management writer's own instruction/deadline handler.
struct SourceBudget<'a> {c:&'a mut Connection,stopped:std::sync::Arc<std::sync::atomic::AtomicBool>}
impl<'a> SourceBudget<'a> {
    fn install(c:&'a mut Connection)->Result<Self> {
        let stopped=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));let flag=stopped.clone();
        let start=std::time::Instant::now();let mut ticks=0u32;
        c.progress_handler(1000,Some(move || {
            ticks+=1;let stop=ticks>300_000 || start.elapsed()>std::time::Duration::from_secs(12);
            if stop {flag.store(true,std::sync::atomic::Ordering::Relaxed);}stop
        })).map_err(sql_error)?;Ok(Self {c,stopped})
    }
}
impl Drop for SourceBudget<'_> {fn drop(&mut self) {let _=self.c.progress_handler(0,None::<fn()->bool>);}}

pub(crate) fn selection_revision(c:&Connection,action:&str,args:&Value,now:i64,ids:&[i64])->Result<String> {
    tokens::shape(&capture(c,action,args,now,Some(ids))?)
}

// Check the original post-state against the actual source before staging.
// The undo dependency retains that same check for final admission and replay.
pub(crate) fn undo_eligible(plan:&journal::Plan)->bool {
    plan.dependencies.starts_with(PREFIX) && images::undoable(&plan.changes)
}
pub(crate) fn stage_undo(source:&mut Connection,path:&Path,plan:&journal::Plan)->Result<String> {
    if !undo_eligible(plan) {return Err(unsupported());}
    let budget=SourceBudget::install(source)?;
    let witness:Witness=serde_json::from_str(plan.dependencies.strip_prefix(PREFIX).ok_or_else(conflict)?).map_err(|_|conflict())?;
    let projection=(|| {
        check_undo(budget.c,plan)?;
        capture(budget.c,&witness.action,&witness.args,witness.now,Some(&witness.cards))
    })();
    if budget.stopped.load(std::sync::atomic::Ordering::Relaxed) {return Err(Error::new("result_too_large"));}
    let projection=projection?;
    drop(budget);
    materialize(&projection,path)?;
    Ok(format!("{UNDO_PREFIX}{}",serde_json::to_string(&UndoWitness {original:witness}).map_err(|_|unsupported())?))
}
pub(crate) fn prepare_undo(backend:&Backend,c:&mut Connection,binding:journal::Binding,args:Value,old:journal::Plan,dependencies:String,runtime:&impl WriteRuntime)->Result<journal::Plan> {
    if !undo_eligible(&old) || old.binding!=binding {return Err(conflict());}
    let undo:UndoWitness=serde_json::from_str(dependencies.strip_prefix(UNDO_PREFIX).ok_or_else(conflict)?).map_err(|_|conflict())?;
    if format!("{PREFIX}{}",serde_json::to_string(&undo.original).map_err(|_|conflict())?)!=old.dependencies {return Err(conflict());}
    check_undo(c,&old)?;
    let mut plan=super::prepare(backend,c,binding,"undo_operation".into(),args,Some(old.changes),runtime)?;
    plan.dependencies=dependencies;Ok(plan)
}
#[cfg(test)]
#[path="targeted_regressions.rs"]
mod regressions;
