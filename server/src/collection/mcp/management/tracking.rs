// SPDX-License-Identifier: MIT
//! Trusted TEMP triggers on private staging only. No uploaded trigger or view
//! is enabled. Record the first preimage of each touched key; old revlog never
//! enters a plan. Ordinary previews retain only targets and dependencies.
use super::*;
use rusqlite::{config::DbConfig,OptionalExtension};

// TEMP identity must agree with the source primary key. CTAS discards
// collation, so reject foreign tag-key semantics before installing triggers.
pub(super) fn tag_key(c:&Connection)->Result<()> {
    let valid:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM pragma_index_list('tags') i WHERE i.origin='pk' AND i.\"unique\"=1 AND i.partial=0 AND (SELECT count(*) FROM pragma_index_xinfo(i.name) WHERE key=1)=1 AND EXISTS(SELECT 1 FROM pragma_index_xinfo(i.name) WHERE key=1 AND seqno=0 AND name='tag' AND coll='unicase' COLLATE NOCASE))",[],|r|r.get(0)).map_err(sql_error)?;
    if !valid {return Err(unsupported());}Ok(())
}

pub(crate) struct Tracking {layouts:Vec<images::Layout>,programs:Vec<String>}
impl Tracking {
    pub(crate) fn install(c:&Connection)->Result<Self> {
        if !c.is_autocommit() {return Err(unsupported());}
        tag_key(c)?;
        let temp:i64=c.pragma_query_value(None,"temp_store",|r|r.get(0)).map_err(sql_error)?;
        if temp!=2 {c.pragma_update(None,"temp_store",2).map_err(sql_error)?;}
        c.execute_batch("PRAGMA temp.max_page_count=8192").map_err(sql_error)?;
        // This function is called exclusively on a disposable private stage.
        // Main schema isolation must itself roll back: this same original
        // stage may be retained as a complete destructive safety backup.
        c.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER,false).map_err(sql_error)?;
        let mut q=c.prepare("SELECT name FROM main.sqlite_schema WHERE type='trigger' LIMIT 1025").map_err(sql_error)?;
        let names=q.query_map([],|r|r.get::<_,String>(0)).map_err(sql_error)?.collect::<rusqlite::Result<Vec<_>>>().map_err(sql_error)?;
        if names.len()>1024 {return Err(Error::too_large(names.len() as u64,1024,"rows"));}drop(q);
        c.execute_batch("CREATE TEMP TABLE __mg_budget(n INTEGER NOT NULL,bytes INTEGER NOT NULL); INSERT INTO __mg_budget VALUES(0,0);").map_err(sql_error)?;
        let mut layouts=vec![];
        for name in super::super::super::schema::TABLES {
            let l=images::layout(c,name)?;
            if l.columns.iter().any(|s|s.starts_with("__mg_")) {return Err(unsupported());}
            let old=images::quote(&format!("__mg_before_{name}"));
            c.execute_batch(&format!("CREATE TEMP TABLE {old} AS SELECT 0 AS __mg_present,{} FROM main.{} WHERE 0",l.columns.iter().map(|n|images::quote(n)).collect::<Vec<_>>().join(","),images::quote(name))).map_err(sql_error)?;
            c.execute_batch(&format!("CREATE INDEX temp.{} ON {old} ({})",images::quote(&format!("__mg_key_{name}")),l.keys.iter().map(|i|if *name=="tags" {format!("{} COLLATE unicase",images::quote(&l.columns[*i]))}else{images::quote(&l.columns[*i])}).collect::<Vec<_>>().join(","))).map_err(sql_error)?;
            for (event,alias,present) in [("INSERT","NEW",false),("UPDATE","OLD",true),("DELETE","OLD",true)] {
                let trigger=images::quote(&format!("__mg_{name}_{event}"));
                let body=if *name=="revlog" && event!="INSERT" {
                    "SELECT RAISE(FAIL,'mg_history_immutable');".into()
                } else {
                    let exists=l.keys.iter().map(|i|format!("{}{} IS {alias}.{}",images::quote(&l.columns[*i]),if *name=="tags" {" COLLATE unicase"}else{""},images::quote(&l.columns[*i]))).collect::<Vec<_>>().join(" AND ");
                    let sizes=l.columns.iter().map(|n|format!("CASE WHEN typeof({alias}.{}) IN ('text','blob') THEN octet_length({alias}.{}) ELSE 8 END",images::quote(n),images::quote(n))).collect::<Vec<_>>().join("+");
                    let values=l.columns.iter().enumerate().map(|(i,n)|if present || l.keys.contains(&i) {format!("{alias}.{}",images::quote(n))}else{"NULL".into()}).collect::<Vec<_>>().join(",");
                    format!("UPDATE __mg_budget SET n=n+1,bytes=bytes+({sizes}) WHERE NOT EXISTS(SELECT 1 FROM {old} WHERE {exists});
                        SELECT CASE WHEN (SELECT n FROM __mg_budget)>{MAX_CHANGES} OR (SELECT bytes FROM __mg_budget)>{MAX_IMAGE_BYTES} THEN RAISE(FAIL,'mg_change_limit') END;
                        INSERT INTO {old} SELECT {},{values} WHERE NOT EXISTS(SELECT 1 FROM {old} WHERE {exists});",i32::from(present))
                };
                c.execute_batch(&format!("CREATE TEMP TRIGGER {trigger} AFTER {event} ON main.{} BEGIN {body} END",images::quote(name))).map_err(sql_error)?;
            }
            // Domain actions preserve primary keys. Refuse a hidden key change
            // rather than omit its new identity from the durable journal.
            let equal=l.keys.iter().map(|i|format!("OLD.{} COLLATE BINARY IS NEW.{} COLLATE BINARY",images::quote(&l.columns[*i]),images::quote(&l.columns[*i]))).collect::<Vec<_>>().join(" AND ");
            c.execute_batch(&format!("CREATE TEMP TRIGGER {} BEFORE UPDATE ON main.{} WHEN NOT ({equal}) BEGIN SELECT RAISE(FAIL,'mg_key_changed'); END",images::quote(&format!("__mg_key_guard_{name}")),images::quote(name))).map_err(sql_error)?;
            layouts.push(l);
        }
        Ok(Self {layouts,programs:names})
    }
    pub(crate) fn isolate(&self,c:&Connection)->Result<()> {
        if c.is_autocommit() {return Err(unsupported());}
        for name in &self.programs {c.execute_batch(&format!("DROP TRIGGER main.{}",images::quote(name))).map_err(sql_error)?;}
        c.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER,true).map_err(sql_error)?;
        Ok(())
    }
    pub(crate) fn deactivate(&self,c:&Connection)->Result<()> {
        c.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER,false).map_err(sql_error)?;Ok(())
    }
    pub(crate) fn error(&self,c:&Connection,e:Error)->Error {
        if let Ok((rows,bytes))=c.query_row("SELECT n,bytes FROM temp.__mg_budget",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))) {
            let (Ok(rows),Ok(bytes))=(u64::try_from(rows),u64::try_from(bytes)) else {return unsupported();};
            if rows>MAX_CHANGES as u64 {return Error::too_large(rows,MAX_CHANGES as u64,"rows");}
            if bytes>MAX_IMAGE_BYTES as u64 {return Error::too_large(bytes,MAX_IMAGE_BYTES as u64,"bytes");}
        }e
    }
    pub(crate) fn changes(&self,c:&Connection)->Result<Vec<images::Change>> {
        let mut changes=vec![];let mut bytes=0;let mut encoded=0;
        for l in &self.layouts {
            let mut q=c.prepare(&format!("SELECT * FROM temp.{}",images::quote(&format!("__mg_before_{}",l.table)))).map_err(sql_error)?;
            let mut rows=q.query([]).map_err(sql_error)?;
            while let Some(r)=rows.next().map_err(sql_error)? {
                let present:bool=r.get(0).map_err(sql_error)?;
                let old=(0..l.columns.len()).map(|i|images::atom(r.get_ref(i+1).map_err(sql_error)?,&mut bytes)).collect::<Result<Vec<_>>>()?;
                let key=l.keys.iter().map(|i|old[*i].clone()).collect::<Vec<_>>();
                let sql=format!("SELECT {} FROM main.{} WHERE {}",l.columns.iter().map(|n|images::quote(n)).collect::<Vec<_>>().join(","),images::quote(&l.table),l.keys.iter().map(|i|format!("{} IS ?",images::quote(&l.columns[*i]))).collect::<Vec<_>>().join(" AND "));
                let predicate=l.keys.iter().map(|i|format!("{} IS ?",images::quote(&l.columns[*i]))).collect::<Vec<_>>().join(" AND ");
                let sizes=l.columns.iter().map(|n|format!("CASE WHEN typeof({}) IN ('text','blob') THEN octet_length({}) ELSE 8 END",images::quote(n),images::quote(n))).collect::<Vec<_>>().join("+");
                let measured:Option<i64>=c.query_row(&format!("SELECT {sizes} FROM main.{} WHERE {predicate}",images::quote(&l.table)),rusqlite::params_from_iter(key.iter()),|r|r.get(0)).optional().map_err(sql_error)?;
                if let Some(size)=measured {if size<0 {return Err(unsupported());}
                    if size as u64>MAX_IMAGE_BYTES as u64 {return Err(Error::too_large(size as u64,MAX_IMAGE_BYTES as u64,"bytes"));}}
                let mut after_q=c.prepare(&sql).map_err(sql_error)?;let mut after_rows=after_q.query(rusqlite::params_from_iter(key.iter())).map_err(sql_error)?;
                let after=after_rows.next().map_err(sql_error)?.map(|r|(0..l.columns.len()).map(|i|images::atom(r.get_ref(i).map_err(sql_error)?,&mut bytes)).collect::<Result<Vec<_>>>()).transpose()?;
                let before=present.then_some(old);
                if before==after {continue;}
                let change=images::Change {layout:l.clone(),key,before,after};
                encoded+=size(&change)?;
                changes.push(change);
                if changes.len()>MAX_CHANGES {return Err(Error::too_large(changes.len() as u64,MAX_CHANGES as u64,"rows"));}
                if encoded>MAX_IMAGE_BYTES {return Err(Error::too_large(encoded as u64,MAX_IMAGE_BYTES as u64,"bytes"));}
            }
        }Ok(changes)
    }
    pub(crate) fn remove(self,c:&Connection)->Result<()> {
        c.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER,false).map_err(sql_error)?;
        for l in self.layouts {
            for event in ["INSERT","UPDATE","DELETE"] {c.execute_batch(&format!("DROP TRIGGER IF EXISTS temp.{}",images::quote(&format!("__mg_{}_{event}",l.table)))).map_err(sql_error)?;}
            c.execute_batch(&format!("DROP TRIGGER IF EXISTS temp.{}; DROP TABLE temp.{}",images::quote(&format!("__mg_key_guard_{}",l.table)),images::quote(&format!("__mg_before_{}",l.table)))).map_err(sql_error)?;
        }
        c.execute_batch("DROP TABLE temp.__mg_budget").map_err(sql_error)?;Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fixed;
    impl WriteRuntime for Fixed {
        fn now_millis(&self)->Result<i64> {Ok(1_800_000_000_000)}
        fn guid_random_u64(&self)->Result<u64> {panic!("flag changes allocate no randomness")}
        fn random_position(&self,_:u32)->Result<u32> {panic!("flag changes allocate no position")}
    }
    #[test]
    fn rolled_back_isolation_preserves_uploaded_trigger_bytes_for_safety_capture() {
        let mut c=Connection::open_in_memory().unwrap();
        crate::collection::unicase::register(&c).unwrap();
        c.execute_batch(include_str!("../../schema.sql")).unwrap();
        c.execute_batch("INSERT INTO col VALUES(1,0,1,1,18,0,0,0,'','','','','');
            INSERT INTO cards VALUES(10,100,1,0,0,0,0,0,1,0,0,0,0,0,0,0,0,'{}');
            CREATE TABLE generated_effect(value INTEGER);
            CREATE TRIGGER generated_uploaded AFTER UPDATE ON cards BEGIN INSERT INTO generated_effect VALUES(1); END;").unwrap();
        let ddl:String=c.query_row("SELECT sql FROM sqlite_schema WHERE name='generated_uploaded'",[],|r|r.get(0)).unwrap();
        let binding=journal::Binding {context:Context {account:"generated".into(),publication:"generated".into()},grant:"generated".into()};
        let plan=super::super::prepare(&Backend::new([2;32]),&mut c,binding,"set_card_flags".into(),json!({"card_ids":["10"],"flag":2}),None,&Fixed).unwrap();
        assert_eq!(plan.changes.iter().filter(|ch|ch.layout.table=="cards").count(),1);
        assert_eq!(c.query_row("SELECT sql FROM sqlite_schema WHERE name='generated_uploaded'",[],|r|r.get::<_,String>(0)).unwrap(),ddl);
        assert_eq!(c.query_row("SELECT count(*) FROM generated_effect",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        assert_eq!(c.query_row("SELECT flags FROM cards WHERE id=10",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    }
}

#[cfg(test)]
#[path="tracking_regressions.rs"]
mod regressions;
