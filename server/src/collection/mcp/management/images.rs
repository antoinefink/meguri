// SPDX-License-Identifier: MIT
//! Bounded row images built on a private snapshot, away from publication. Row
//! identity and SQLite storage classes survive opaque/unknown column values.
use super::*;
use rusqlite::{OptionalExtension, types::{ToSql, ToSqlOutput, ValueRef}};
use std::collections::BTreeMap;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Atom { Null, Integer(i64), Real(u64), Text(Vec<u8>), Blob(Vec<u8>) }
impl ToSql for Atom {
    fn to_sql(&self)->rusqlite::Result<ToSqlOutput<'_>> {Ok(ToSqlOutput::Borrowed(match self {
        Self::Null=>ValueRef::Null,Self::Integer(n)=>ValueRef::Integer(*n),Self::Real(n)=>ValueRef::Real(f64::from_bits(*n)),Self::Text(b)=>ValueRef::Text(b),Self::Blob(b)=>ValueRef::Blob(b),
    }))}
}
pub(super) fn atom(v:ValueRef<'_>,bytes:&mut usize)->Result<Atom> {
    let n=match v {ValueRef::Text(b)|ValueRef::Blob(b)=>b.len(),_=>8};
    *bytes=bytes.checked_add(n).ok_or_else(too_large)?;
    if *bytes>MAX_SNAPSHOT_BYTES as usize {return Err(Error::too_large(*bytes as u64,MAX_SNAPSHOT_BYTES,"bytes"));}
    Ok(match v {ValueRef::Null=>Atom::Null,ValueRef::Integer(n)=>Atom::Integer(n),ValueRef::Real(n)=>Atom::Real(n.to_bits()),ValueRef::Text(b)=>Atom::Text(b.to_vec()),ValueRef::Blob(b)=>Atom::Blob(b.to_vec())})
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Layout {pub table:String,pub columns:Vec<String>,pub keys:Vec<usize>}
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Table {pub layout:Layout,pub rows:BTreeMap<String,Vec<Atom>>}
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Image {pub tables:Vec<Table>}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Change {pub layout:Layout,pub key:Vec<Atom>,pub before:Option<Vec<Atom>>,pub after:Option<Vec<Atom>>}
pub(crate) fn quote(s:&str)->String {format!("\"{}\"",s.replace('"',"\"\""))}
pub(super) fn layout(c:&Connection,table:&str)->Result<Layout> {
    if !super::super::super::schema::TABLES.contains(&table) {return Err(unsupported());}
    let mut q=c.prepare(&format!("PRAGMA table_info({})",quote(table))).map_err(sql_error)?;
    let mut rows=q.query([]).map_err(sql_error)?;let mut columns=vec![];let mut keys=vec![];
    while let Some(r)=rows.next().map_err(sql_error)? {
        if columns.len()>=256 {return Err(unsupported());}
        let name:String=r.get(1).map_err(sql_error)?;let pk:i64=r.get(5).map_err(sql_error)?;
        if name.len()>1024 {return Err(unsupported());}
        if pk>0 {keys.push((pk,columns.len()));}columns.push(name);
    }
    keys.sort();if keys.is_empty() {return Err(unsupported());}
    Ok(Layout {table:table.into(),columns,keys:keys.into_iter().map(|(_,i)|i).collect()})
}
fn key(l:&Layout,row:&[Atom])->Vec<Atom> {l.keys.iter().map(|i|row[*i].clone()).collect()}
pub(crate) fn capture(c:&Connection)->Result<Image> {capture_tables(c,super::super::super::schema::TABLES)}
pub(crate) fn metadata(c:&Connection)->Result<Image> {
    capture_tables(c,&["col","deck_config","config","tags","fields","templates","notetypes","decks"])
}
fn capture_tables(c:&Connection,names:&[&str])->Result<Image> {
    let mut tables=vec![];let mut bytes=0;let mut count=0;
    for name in names {
        let l=layout(c,name)?;
        let sql=format!("SELECT {} FROM {} ORDER BY {}",l.columns.iter().map(|s|quote(s)).collect::<Vec<_>>().join(","),quote(name),l.keys.iter().map(|i|quote(&l.columns[*i])).collect::<Vec<_>>().join(","));
        let mut q=c.prepare(&sql).map_err(sql_error)?;let mut rs=q.query([]).map_err(sql_error)?;let mut rows=BTreeMap::new();
        while let Some(r)=rs.next().map_err(sql_error)? {
            count+=1;if count>100_000 {return Err(Error::too_large(count as u64,100_000,"rows"));}
            let row=(0..l.columns.len()).map(|i|atom(r.get_ref(i).map_err(sql_error)?,&mut bytes)).collect::<Result<Vec<_>>>()?;
            let identity=serde_json::to_string(&key(&l,&row)).map_err(|_|unsupported())?;
            if rows.insert(identity,row).is_some() {return Err(unsupported());}
        }
        tables.push(Table {layout:l,rows});
    }
    Ok(Image {tables})
}
pub(crate) fn diff(before:&Image,after:&Image)->Result<Vec<Change>> {
    let mut changes=vec![];let mut bytes=0;
    for (a,b) in before.tables.iter().zip(&after.tables) {
        if a.layout!=b.layout {return Err(unsupported());}
        let keys:std::collections::BTreeSet<_>=a.rows.keys().chain(b.rows.keys()).collect();
        for k in keys {
            let old=a.rows.get(k);let new=b.rows.get(k);if old==new {continue;}
            let ch=Change {layout:a.layout.clone(),key:key(&a.layout,old.or(new).ok_or_else(unsupported)?),before:old.cloned(),after:new.cloned()};
            bytes+=size(&ch)?;if changes.len()>=MAX_CHANGES || bytes>MAX_IMAGE_BYTES {return Err(too_large());}changes.push(ch);
        }
    }
    Ok(changes)
}
pub(crate) fn check(c:&Connection,changes:&[Change],after:bool)->Result<()> {
    let mut bytes=0;
    for ch in changes {
        let l=&ch.layout;if layout(c,&l.table)?!=*l {return Err(conflict());}
        let sql=format!("SELECT {} FROM {} WHERE {}",l.columns.iter().map(|s|quote(s)).collect::<Vec<_>>().join(","),quote(&l.table),l.keys.iter().map(|i|format!("{} IS ?",quote(&l.columns[*i]))).collect::<Vec<_>>().join(" AND "));
        let row=c.query_row(&sql,rusqlite::params_from_iter(ch.key.iter()),|r| {
            (0..l.columns.len()).map(|i|r.get_ref(i).map(|v|match v {ValueRef::Text(b)=>b.len(),ValueRef::Blob(b)=>b.len(),_=>8})).collect::<rusqlite::Result<Vec<_>>>()
        }).optional().map_err(sql_error)?;
        if row.as_ref().is_some_and(|sizes|sizes.iter().any(|n|*n>MAX_IMAGE_BYTES) || sizes.iter().sum::<usize>()>MAX_IMAGE_BYTES) {return Err(too_large());}
        let mut q=c.prepare(&sql).map_err(sql_error)?;let mut rows=q.query(rusqlite::params_from_iter(ch.key.iter())).map_err(sql_error)?;
        let found=rows.next().map_err(sql_error)?.map(|r|(0..l.columns.len()).map(|i|atom(r.get_ref(i).map_err(sql_error)?,&mut bytes)).collect::<Result<Vec<_>>>()).transpose()?;
        if found!=if after {ch.after.clone()} else {ch.before.clone()} {return Err(conflict());}
    }
    Ok(())
}
/// Every surviving changed note, card and review must fit the native outgoing
/// channel. Use its conversion, including typed SQL reads and CardData checks;
/// never normalize the stored row or discard future data to make it sendable.
pub(crate) fn outgoing(c:&Connection,changes:&[Change])->Result<()> {
    for (n,table,sql) in [
        (0,"revlog","SELECT id,cid,usn,ease,CAST(ivl AS INTEGER),CAST(lastIvl AS INTEGER),factor,time,type FROM revlog WHERE id=?1"),
        (1,"notes","SELECT id,guid,mid,mod,usn,tags,flds,sfld,csum,flags,data FROM notes WHERE id=?1"),
        (2,"cards","SELECT id,nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM cards WHERE id=?1"),
    ] {
        let mut q=c.prepare(sql).map_err(sql_error)?;
        for ch in changes.iter().filter(|ch|ch.layout.table==table && ch.after.is_some()) {
            let [Atom::Integer(id)]=ch.key.as_slice() else {return Err(unsupported());};
            let mut rows=q.query([id]).map_err(sql_error)?;
            let row=rows.next().map_err(sql_error)?.ok_or_else(unsupported)?;
            crate::collection::chunks::decode_outgoing_row(n,row).map_err(|_|unsupported())?;
        }
    }
    Ok(())
}
/// Read from the active writer after effects: the main file's metadata can
/// omit WAL growth. Recovery must also be able to retain this resulting state.
pub(crate) fn recoverable_size(c:&Connection)->Result<()> {
    let pages:i64=c.pragma_query_value(None,"page_count",|r|r.get(0)).map_err(sql_error)?;
    let page_size:i64=c.pragma_query_value(None,"page_size",|r|r.get(0)).map_err(sql_error)?;
    let bytes=u64::try_from(pages).ok().filter(|n|*n>0)
        .and_then(|pages|u64::try_from(page_size).ok().filter(|n|*n>0).and_then(|size|pages.checked_mul(size)))
        .ok_or_else(too_large)?;
    if bytes>super::super::safety::MAX_COLLECTION_BYTES as u64 {return Err(Error::too_large(bytes,super::super::safety::MAX_COLLECTION_BYTES as u64,"bytes"));}
    Ok(())
}
fn column_changed(c:&Change,name:&str)->bool {
    c.layout.columns.iter().position(|column|column==name)
        .and_then(|i|c.before.as_ref()?.get(i).zip(c.after.as_ref()?.get(i)))
        .is_none_or(|(a,b)|a!=b)
}
pub(crate) fn structural(changes:&[Change])->bool {
    let added_types:Vec<_>=changes.iter().filter(|c|c.layout.table=="notetypes" && c.before.is_none()).map(|c|&c.key[0]).collect();
    changes.iter().any(|c| match c.layout.table.as_str() {
        "col"=>column_changed(c,"scm"),
        "fields"|"templates"=>!added_types.contains(&&c.key[0]) && (c.before.is_none() || c.after.is_none()),
        "notetypes"=>c.after.is_none(),
        "notes"=>c.before.is_some() && c.after.is_some() && column_changed(c,"mid"),
        "deck_config"=>c.after.is_none(),_=>false,
    })
}
pub(crate) fn undoable(changes:&[Change])->bool {
    !structural(changes) && changes.iter().any(|c|c.layout.table!="col") && changes.iter().all(|c| {
        if c.layout.table=="col" {return true;}
        let allowed:&[&str]=match c.layout.table.as_str() {"notes"=>&["flds","sfld","csum","tags","mod","usn"],"cards"=>&["did","odid","flags","mod","usn"],_=>return false};
        c.before.as_ref().zip(c.after.as_ref()).is_some_and(|(a,b)|a.iter().zip(b).enumerate().all(|(i,(a,b))|a==b || allowed.contains(&c.layout.columns[i].as_str())))
    })
}
// Only project supported domain values. Opaque columns remain in the exact
// images/checks and are restored byte-for-byte, never exposed in the response.
fn undo_values(ch:&Change,row:&[Atom])->Result<Value> {
    let before=ch.before.as_ref().ok_or_else(conflict)?;
    let after=ch.after.as_ref().ok_or_else(conflict)?;
    let mut values=serde_json::Map::new();
    for (i,column) in ch.layout.columns.iter().enumerate() {
        if before.get(i).ok_or_else(unsupported)?==after.get(i).ok_or_else(unsupported)? {continue;}
        let name=match (ch.layout.table.as_str(),column.as_str()) {
            ("notes","flds")=>"fields",("notes","tags")=>"tags",
            ("cards","flags")=>"flags",("cards","did")=>"deck_id",
            ("cards","odid")=>"original_deck_id",_=>continue,
        };
        let value=match (name,row.get(i).ok_or_else(unsupported)?) {
            ("fields"|"tags",Atom::Text(bytes))=> {
                if bytes.len()>MAX_RECORD_BYTES {return Err(too_large());}
                let text=std::str::from_utf8(bytes).map_err(|_|unsupported())?;
                let limit=if name=="fields" {MAX_FIELDS} else {MAX_TAGS};
                let parts:Vec<_>=if name=="fields" {text.split('\u{1f}').take(limit+1).collect()}
                    else {text.split([' ','\u{3000}']).filter(|s|!s.is_empty()).take(limit+1).collect()};
                if parts.len()>limit {return Err(too_large());}
                json!(parts)
            }
            ("flags",Atom::Integer(n)) if (0..=255).contains(n)=>json!(n),
            ("deck_id",Atom::Integer(n)) if *n>0=>json!(n.to_string()),
            ("original_deck_id",Atom::Integer(n)) if *n>=0=>if *n==0 {Value::Null} else {json!(n.to_string())},
            _=>return Err(unsupported()),
        };
        values.insert(name.into(),value);
    }
    Ok(Value::Object(values))
}
pub(crate) fn compensate(c:&Connection,changes:&[Change],now:i64)->Result<Value> {
    if !undoable(changes) {return Err(conflict());}
    let targets:Vec<_>=changes.iter().filter(|ch|ch.layout.table!="col").cloned().collect();
    check(c,&targets,true)?;
    let mut ids=vec![];let mut readback=vec![];let mut bytes=0usize;
    for ch in &targets {
        let id=match ch.key.as_slice() {[Atom::Integer(id)] if *id>0=>id.to_string(),_=>return Err(unsupported())};
        let identity=json!({"kind":ch.layout.table,"id":id});
        let mut item=identity.clone();
        item["current"]=undo_values(ch,ch.after.as_deref().ok_or_else(conflict)?)?;
        item["restored"]=undo_values(ch,ch.before.as_deref().ok_or_else(conflict)?)?;
        let item_bytes=size(&item)?;
        bytes=bytes.checked_add(size(&identity)?).and_then(|n|n.checked_add(item_bytes)).ok_or_else(too_large)?;
        if bytes>MAX_RESULT_BYTES {return Err(too_large());}
        ids.push(identity);readback.push(item);
    }
    let result=json!({"changed":targets.len(),"unchanged":0,"affected":ids,"counts":{"rows":targets.len()},"losses":[],"readback":readback});
    Backend::result_json(&result)?;
    let stamps=super::super::write::Stamps::read(c,now)?;
    for ch in &targets {
        let mut row=ch.before.clone().ok_or_else(conflict)?;let l=&ch.layout;
        for (i,col) in l.columns.iter().enumerate() {if col=="mod" {row[i]=Atom::Integer(now.div_euclid(1000));}else if col=="usn" {row[i]=Atom::Integer(i64::from(stamps.usn));}}
        let sql=format!("UPDATE {} SET {} WHERE {}",quote(&l.table),l.columns.iter().map(|s|format!("{}=?",quote(s))).collect::<Vec<_>>().join(","),l.keys.iter().map(|i|format!("{} IS ?",quote(&l.columns[*i]))).collect::<Vec<_>>().join(" AND "));
        row.extend(ch.key.clone());let n=c.execute(&sql,rusqlite::params_from_iter(row.iter())).map_err(sql_error)?;if n!=1 {return Err(conflict());}
    }
    if !targets.is_empty() {stamps.save(c)?;}
    Ok(result)
}
