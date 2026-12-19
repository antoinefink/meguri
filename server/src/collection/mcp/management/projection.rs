// SPDX-License-Identifier: MIT
//! A trusted, bounded scratch collection for non-generating note-type patches.
//! Uploaded DDL is never copied. Complete keyed dependencies, including opaque
//! columns, bind the plan independently of collection stamps.
use super::*;
use rusqlite::OptionalExtension;

const PREFIX:&str="bounded-note-type-v1:";
pub(crate) const MAX_ROWS:usize=2+MAX_FIELDS+MAX_TEMPLATES; // col + type + children
pub(crate) const MAX_BYTES:usize=4*1024*1024;

pub(crate) fn eligible(action:&str,args:&Value)->bool {
    if action!="update_note_type" || super::validate(action,args).is_err() {return false;}
    let Some(m)=args.as_object() else {return false;};
    m.keys().all(|k|matches!(k.as_str(),"note_type_id"|"css"|"fields"|"templates"))
        && m.get("fields").is_none_or(|a|a.as_array().is_some_and(|a|a.iter().all(|p|p.get("name").is_none())))
        && m.get("templates").is_none_or(|a|a.as_array().is_some_and(|a|a.iter().all(|p|
            ["name","front","deck_id"].iter().all(|k|p.get(*k).is_none()))))
}

fn target(args:&Value)->Result<i64> {input::id(args["note_type_id"].as_str().ok_or_else(invalid)?)}

fn checked_layout(c:&Connection,name:&str)->Result<images::Layout> {
    let (columns,keys):(&[&str],&[usize])=match name {
        "col"=>(&["id","crt","mod","scm","ver","dty","usn","ls","conf","models","decks","dconf","tags"],&[0]),
        "notetypes"=>(&["id","name","mtime_secs","usn","config"],&[0]),
        "fields"=>(&["ntid","ord","name","config"],&[0,1]),
        "templates"=>(&["ntid","ord","name","mtime_secs","usn","config"],&[0,1]),
        _=>return Err(unsupported()),
    };
    let l=images::layout(c,name)?;
    if l.keys.as_slice()!=keys || l.columns.len()<columns.len() || l.columns.iter().zip(columns).any(|(a,b)|a.as_str()!=*b) {return Err(unsupported());}
    let mut q=c.prepare("SELECT name,type FROM pragma_table_info(?1) WHERE pk>0 ORDER BY pk").map_err(sql_error)?;
    let types=q.query_map([name],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).map_err(sql_error)?.collect::<rusqlite::Result<Vec<_>>>().map_err(sql_error)?;
    if types.len()!=keys.len() || types.iter().zip(keys).any(|((n,t),i)|n!=&l.columns[*i] || !t.eq_ignore_ascii_case("integer")) {return Err(unsupported());}
    Ok(l)
}

fn capture(c:&Connection,args:&Value)->Result<images::Image> {
    let id=target(args)?;
    let mut tables=vec![];let mut bytes=0usize;let mut count=0usize;
    for (name,key,value,cap) in [("col","id",1,1),("notetypes","id",id,1),("fields","ntid",id,MAX_FIELDS),("templates","ntid",id,MAX_TEMPLATES)] {
        let l=checked_layout(c,name)?;
        // Generated/hidden columns cannot be reconstructed by ALTER ADD COLUMN.
        let hidden:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_xinfo(?1) WHERE hidden!=0)",[name],|r|r.get(0)).map_err(sql_error)?;
        if hidden {return Err(unsupported());}
        let names=l.columns.iter().map(|s|images::quote(s)).collect::<Vec<_>>();
        let lengths=names.iter().map(|s|format!("CASE WHEN typeof({s}) IN ('text','blob') THEN octet_length({s}) ELSE 8 END")).collect::<Vec<_>>().join("+");
        let order=l.keys.iter().map(|i|names[*i].clone()).collect::<Vec<_>>().join(",");
        // Inspect lengths before materializing any TEXT/BLOB; LIMIT bounds the
        // keyed prefix, including one lookahead for malformed oversized layouts.
        let predicate=format!("FROM {} WHERE {}=?1 ORDER BY {order} LIMIT {}",images::quote(name),images::quote(key),cap+1);
        let mut q=c.prepare(&format!("SELECT {lengths} {predicate}")).map_err(sql_error)?;
        let mut rows=q.query([value]).map_err(sql_error)?;let mut n=0usize;
        while let Some(r)=rows.next().map_err(sql_error)? {
            n+=1;count+=1;
            let size=usize::try_from(r.get::<_,i64>(0).map_err(sql_error)?).map_err(|_|too_large())?;
            bytes=bytes.checked_add(size).ok_or_else(too_large)?;
            if n>cap {return Err(Error::too_large(n as u64,cap as u64,"rows"));}
            if count>MAX_ROWS {return Err(Error::too_large(count as u64,MAX_ROWS as u64,"rows"));}
            if bytes>MAX_BYTES {return Err(Error::too_large(bytes as u64,MAX_BYTES as u64,"bytes"));}
        }
        if n==0 && name=="notetypes" {return Err(Error::new("not_found"));}
        if n==0 {return Err(unsupported());}
        let mut q=c.prepare(&format!("SELECT {} {predicate}",names.join(","))).map_err(sql_error)?;
        let mut rs=q.query([value]).map_err(sql_error)?;let mut rows=BTreeMap::new();let mut copied=0;
        while let Some(r)=rs.next().map_err(sql_error)? {
            let row=(0..l.columns.len()).map(|i|images::atom(r.get_ref(i).map_err(sql_error)?,&mut copied)).collect::<Result<Vec<_>>>()?;
            let key=l.keys.iter().map(|i|row[*i].clone()).collect::<Vec<_>>();
            if rows.insert(serde_json::to_string(&key).map_err(|_|unsupported())?,row).is_some() {return Err(unsupported());}
        }
        tables.push(images::Table {layout:l,rows});
    }
    let image=images::Image {tables};
    collision(c,&image)?;
    Ok(image)
}

fn collision(c:&Connection,image:&images::Image)->Result<()> {
    // The executor normalizes every name even for CSS-only input. The scratch
    // has only this type; require the live indexed equality probe to agree.
    let valid:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM pragma_index_list('notetypes') WHERE name='idx_notetypes_name' AND \"unique\"=1 AND partial=0) AND (SELECT count(*) FROM pragma_index_xinfo('idx_notetypes_name') WHERE key=1)=1 AND EXISTS(SELECT 1 FROM pragma_index_xinfo('idx_notetypes_name') WHERE key=1 AND seqno=0 AND name='name' AND coll='unicase' COLLATE NOCASE)",[],|r|r.get(0)).map_err(sql_error)?;
    if !valid {return Err(unsupported());}
    let t=&image.tables[1];let row=t.rows.values().next().ok_or_else(unsupported)?;
    let name=t.layout.columns.iter().position(|s|s=="name").ok_or_else(unsupported)?;
    let id=t.layout.columns.iter().position(|s|s=="id").ok_or_else(unsupported)?;
    let other:Option<i64>=c.query_row("SELECT id FROM notetypes INDEXED BY idx_notetypes_name WHERE name=?1 COLLATE unicase AND id!=?2 LIMIT 1",rusqlite::params![row[name],row[id]],|r|r.get(0)).optional().map_err(sql_error)?;
    if other.is_some() {return Err(unsupported());} Ok(())
}

fn scratch()->Result<Connection> {
    let c=Connection::open_in_memory().map_err(sql_error)?;
    super::super::super::unicase::register(&c)?;
    c.pragma_update(None,"temp_store","MEMORY").map_err(sql_error)?;
    c.pragma_update(None,"page_size",4096).map_err(sql_error)?;
    let max_page_count=i64::try_from(MAX_SNAPSHOT_BYTES/4096).map_err(|_|too_large())?;
    c.pragma_update(None,"max_page_count",max_page_count).map_err(sql_error)?;
    let temp:i64=c.pragma_query_value(None,"temp_store",|r|r.get(0)).map_err(sql_error)?;
    let page:i64=c.pragma_query_value(None,"page_size",|r|r.get(0)).map_err(sql_error)?;
    let max:i64=c.pragma_query_value(None,"max_page_count",|r|r.get(0)).map_err(sql_error)?;
    if temp!=2 || page!=4096 || max!=max_page_count {return Err(unsupported());}
    Ok(c)
}
fn scratch_sql_error(e:rusqlite::Error)->Error {
    if matches!(&e,rusqlite::Error::SqliteFailure(detail,_) if detail.extended_code & 0xff == rusqlite::ffi::SQLITE_FULL) {too_large()}
    else {sql_error(e)}
}

pub(crate) fn stage(source:&mut Connection,path:&Path,args:&Value)->Result<()> {
    let work=WorkBudget::install(source)?;
    // Compare key layout against our schema before issuing any dependency SQL.
    // A foreign table with the right column names must not turn a keyed lookup
    // into a collection scan. Only the trusted schema supplies types/DDL.
    let mut c=scratch()?;
    c.execute_batch(include_str!("../../schema.sql")).map_err(sql_error)?;
    for name in ["col","notetypes","fields","templates"] {
        let expected=images::layout(&c,name)?;let actual=checked_layout(work.0,name)?;
        for column in actual.columns.iter().skip(expected.columns.len()) {
            c.execute_batch(&format!("ALTER TABLE {} ADD COLUMN {}",images::quote(name),images::quote(column))).map_err(sql_error)?;
        }
    }
    let image=capture(work.0,args)?;
    let tx=c.transaction().map_err(sql_error)?;
    for t in &image.tables {
        let sql=format!("INSERT INTO {} ({}) VALUES({})",images::quote(&t.layout.table),t.layout.columns.iter().map(|s|images::quote(s)).collect::<Vec<_>>().join(","),vec!["?";t.layout.columns.len()].join(","));
        for row in t.rows.values() {tx.execute(&sql,rusqlite::params_from_iter(row.iter())).map_err(scratch_sql_error)?;}
    }
    tx.commit().map_err(scratch_sql_error)?;
    if tokens::shape(&capture(&c,args)?)?!=tokens::shape(&image)? {return Err(unsupported());}
    // Backup only our bounded trusted schema, never an uploaded schema program.
    super::super::super::schema::snapshot(&c,path)
}

pub(crate) fn prepare(backend:&Backend,c:&mut Connection,binding:journal::Binding,action:String,args:Value,runtime:&impl WriteRuntime)->Result<journal::Plan> {
    if !eligible(&action,&args) {return Err(unsupported());}
    let baseline=capture(c,&args)?;
    let mut plan=super::prepare(backend,c,binding,action,args,None,runtime)?;
    // Do not admit implicit normalization, row replacement of opaque columns,
    // generation or any effect beyond the explicitly supported patch scope.
    for ch in &plan.changes {
        // The domain replaces edited child rows. Unknown column defaults and
        // constraints are not imported, so even a currently NULL opaque value
        // cannot establish that replacement would preserve it on the live DB.
        if (ch.layout.table=="fields" && ch.layout.columns.len()!=4)
            || (ch.layout.table=="templates" && ch.layout.columns.len()!=6) {return Err(unsupported());}
        let allowed:&[&str]=match ch.layout.table.as_str() {
            "col"=>&["mod","usn"],"notetypes"=>&["mtime_secs","usn","config"],
            "fields"|"templates"=>&["config"],_=>return Err(unsupported()),
        };
        let (Some(a),Some(b))=(&ch.before,&ch.after) else {return Err(unsupported());};
        if a.iter().zip(b).enumerate().any(|(i,(a,b))|a!=b && !allowed.contains(&ch.layout.columns[i].as_str())) {return Err(unsupported());}
    }
    if plan.result["counts"]["cards_created"].as_u64()!=Some(0) || plan.result["counts"]["notes_examined"].as_u64()!=Some(0) {return Err(unsupported());}
    plan.dependencies=format!("{PREFIX}{}",tokens::shape(&baseline)?);
    Ok(plan)
}

pub(crate) fn check_plan(c:&Connection,plan:&journal::Plan)->Result<()> {
    if let Some(expected)=plan.dependencies.strip_prefix(PREFIX) {
        if !eligible(&plan.action,&plan.arguments) {return Err(conflict());}
        // This dependency set fit when the plan was prepared. Outgrowing its
        // bounds is a changed dependency, just like deletion or a layout change.
        let current=capture(c,&plan.arguments).map_err(|e|if matches!(e.code,"not_found"|"result_too_large") || (e.code=="unsupported_collection" && e.mcp_detail.is_none()) {conflict()} else {e})?;
        if tokens::shape(&current)?!=expected {return Err(conflict());}
    }
    Ok(())
}

#[cfg(test)] mod tests;
