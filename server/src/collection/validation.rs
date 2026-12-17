// SPDX-License-Identifier: MIT
//! Portable uploaded-schema validation. No filesystem or platform clock access.
use crate::Result;
use rusqlite::Connection;
use super::schema::{TABLES, invalid};

pub fn validate(c: &Connection) -> Result<()> {
    let mut q=c.prepare("PRAGMA table_list")?;
    let mut list=q.query([])?;
    while let Some(row)=list.next()? {
        if matches!(row.get::<_,String>(2)?.as_str(),"virtual"|"shadow") {return Err(invalid());}
    }
    let mut objects = c.prepare("SELECT type,name,sql FROM sqlite_schema")?;
    let mut rows = objects.query([])?;
    let mut tables = std::collections::BTreeSet::new();
    while let Some(row) = rows.next()? {
        let kind: String = row.get(0)?;
        let name: String = row.get(1)?;
        let sql: Option<String> = row.get(2)?;
        if kind == "table" {
            // Virtual modules are executable schema, not ordinary preserved data.
            let sql = sql.unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase();
            if sql.starts_with("CREATE VIRTUAL") { return Err(invalid()); }
            tables.insert(name);
        }
    }
    if TABLES.iter().any(|name| !tables.contains(*name)) { return Err(invalid()); }
    // Generated columns and expression/foreign partial indexes can run stored
    // expressions during integrity checking or stamp mutation. Retain ordinary
    // foreign objects, but refuse these executable forms before table scans.
    for table in &tables {
        let quoted=table.replace('"',"\"\"");
        let mut q=c.prepare(&format!("PRAGMA table_xinfo(\"{quoted}\")"))?;
        let mut columns=q.query([])?;
        while let Some(row)=columns.next()? {
            if row.get::<_,i64>(6)?!=0 { return Err(invalid()); }
        }
        let mut q=c.prepare(&format!("PRAGMA index_list(\"{quoted}\")"))?;
        let mut indexes=q.query([])?;
        while let Some(row)=indexes.next()? {
            let name:String=row.get(1)?;
            if row.get::<_,bool>(4)? {
                let sql:String=c.query_row("SELECT sql FROM sqlite_schema WHERE type='index' AND name=?1",[&name],|r|r.get(0))?;
                let normalized=sql.chars().filter(|c|!c.is_ascii_whitespace()).collect::<String>().to_ascii_uppercase();
                if name!="idx_cards_odid" || normalized!="CREATEINDEXIDX_CARDS_ODIDONCARDS(ODID)WHEREODID!=0" { return Err(invalid()); }
            }
            let escaped=name.replace('"',"\"\"");
            let mut q=c.prepare(&format!("PRAGMA index_xinfo(\"{escaped}\")"))?;
            let mut terms=q.query([])?;
            while let Some(row)=terms.next()? {
                if row.get::<_,i64>(1)? == -2 { return Err(invalid()); }
            }
        }
    }
    let mut q = c.prepare("PRAGMA integrity_check")?;
    let mut rows = q.query([])?;
    if rows.next()?.ok_or_else(invalid)?.get::<_,String>(0)? != "ok" || rows.next()?.is_some() { return Err(invalid()); }
    let count: i64 = c.query_row("SELECT count(*) FROM col", [], |r| r.get(0))?;
    let (id,ver): (i64,i64) = c.query_row("SELECT id,ver FROM col", [], |r| Ok((r.get(0)?,r.get(1)?)))?;
    if count != 1 || id != 1 || ver != 18 { return Err(invalid()); }
    super::model_adapter::validate(c)?;
    Ok(())
}
