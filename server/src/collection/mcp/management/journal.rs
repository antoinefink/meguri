// SPDX-License-Identifier: MIT
//! External write-ahead receipts. Durable intent precedes collection COMMIT.
//! Recovery reconciles exact before/post row images AND monotone collection
//! stamps. An indeterminate intent is never executed again. No transferable DB
//! contains request IDs, grants, plans or recovery bookkeeping.
use super::*;
use rusqlite::{OptionalExtension, OpenFlags, params};
use std::{fs::{File,OpenOptions},os::unix::fs::OpenOptionsExt,path::Path};
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Binding {pub context:Context,pub grant:String}
impl PartialEq for Binding {fn eq(&self,b:&Self)->bool {self.context==b.context && self.grant==b.grant}}
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct SafetyPoint { pub point_id:String, pub expires:i64 }
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Plan {
    pub binding:Binding,pub action:String,pub arguments:Value,pub expected_revision:String,
    pub post_revision:String,pub tape:Tape,pub changes:Vec<images::Change>,pub result:Value,
    pub expires:i64,pub dependencies:String,pub undo:Option<Vec<images::Change>>,
    #[serde(default)] pub safety:Option<SafetyPoint>,
}
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Operation {
    pub plan_id:String,pub request_id:String,pub plan:Plan,pub operation_id:String,
    pub created:i64,pub status:String,
    #[serde(default,skip_serializing_if="Option::is_none")] pub post_context:Option<Context>,
}
impl Plan {
    pub fn destructive(&self)->bool {
        !self.changes.is_empty() && (append::requested(&self.action,&self.arguments) || targeted::mandatory_backup(&self.action,&self.arguments) || destructive_name(&self.action)
            || (self.action=="manage_tags" && self.arguments["mode"]=="remove")
            || self.changes.iter().any(|c|c.after.is_none()))
    }
    fn recovery(&self)->Result<Value> {
        self.safety.as_ref().map(|p|Ok(json!({"point_id":p.point_id,
            "expires_at":expires_at(p.expires)?,"retention_seconds":super::super::safety::RETENTION_SECONDS,
            "restore":"authenticated_local_operator_service_stopped"}))).unwrap_or(Ok(Value::Null))
    }
    fn recovery_source(&self,undo_supported:bool,recovery_needed:bool)->&'static str {
        if !recovery_needed {"none"} else if undo_supported {"undo"}
        else if self.safety.is_some() {"safety_point"} else {"independent_backup"}
    }
    pub fn preview(&self,id:&str)->Result<Value> {
        let structural=images::structural(&self.changes);
        let undo_supported=images::undoable(&self.changes);
        let recovery_source=self.recovery_source(undo_supported,!self.changes.is_empty());
        let mut recovery=self.recovery()?;
        if self.safety.is_some() {
            // Capture is provisional until apply durably promotes the point.
            // Only the plan lifetime is guaranteed by this preview; receipts
            // continue to report the actual promoted safety-point deadline.
            recovery["expires_at"]=json!(expires_at(self.expires)?);
            recovery["retention_starts_at"]=json!("apply");
        }
        let mut out=json!({"status":"preview","plan_id":id,"expires_at":expires_at(self.expires)?,"action":self.action,
            "expected_revision":self.expected_revision,"effects":self.result,"conflicts":[],
            // Mandatory server capture still gates apply independently of
            // guidance to retain a separate backup for non-undoable effects.
            "safety_capture_required":self.destructive(),
            "backup_required":self.destructive(),
            "backup_retained":self.safety.is_some(),"recovery":recovery,"recovery_source":recovery_source,
            "backup_recovery_required":!self.changes.is_empty() && !undo_supported,
            "full_sync_required":structural,"apply_allowed":(safe_changes(&self.changes) || append::allowed(self)) && (!self.destructive() || self.safety.is_some()),
            "undo_supported":undo_supported});
        if append::requested(&self.action,&self.arguments) {append::warn(&mut out);}
        Backend::result_json(&out)?;Ok(out)
    }
}
impl Operation {
    pub fn receipt(&self)->Result<Value> {
        let undo_supported=self.status=="committed" && images::undoable(&self.plan.changes);
        // Uncertain writes may need recovery; a proven rollback or no-op does not.
        let recovery_needed=self.status!="not_committed" && !self.plan.changes.is_empty();
        let recovery_source=self.plan.recovery_source(undo_supported,recovery_needed);
        let mut out=json!({"operation_id":self.operation_id,"status":self.status,"action":self.plan.action,
            "created_at":expires_at(self.created)?,"retry_until":expires_at(self.created+RETRY_SECONDS)?,
            "effects":self.plan.result,"committed":match self.status.as_str() {"committed"=>Some(true),"not_committed"=>Some(false),_=>None},
            "expected_revision":match self.status.as_str() {"committed"=>Some(&self.plan.post_revision),"not_committed"=>Some(&self.plan.expected_revision),_=>None},
            "undo_supported":undo_supported,
            "undo_expires_at":if undo_supported {Some(expires_at(self.created+PLAN_SECONDS)?)}else{None},
            "safety_capture_required":self.plan.destructive(),"backup_required":self.plan.destructive(),
            "backup_retained":self.plan.safety.is_some(),"recovery":self.plan.recovery()?,"recovery_source":recovery_source,
            "backup_recovery_required":recovery_needed && !undo_supported});
        if append::requested(&self.plan.action,&self.plan.arguments) {append::warn(&mut out);}
        Backend::result_json(&out)?;Ok(out)
    }
}
pub(crate) struct Journal {c:Connection}
const MAX_PLANS:i64=1024;
const MAX_ACCOUNT_PLANS:i64=768;
const MAX_PLAN_BYTES:i64=64*1024*1024;
const MAX_ACCOUNT_PLAN_BYTES:i64=48*1024*1024;
const MAX_OPERATIONS:i64=1024;
const MAX_ACCOUNT_OPERATIONS:i64=768;
const MAX_OPERATION_BYTES:i64=64*1024*1024;
const MAX_ACCOUNT_OPERATION_BYTES:i64=48*1024*1024;
impl Journal {
    /// Runs under exclusive startup ownership, before recovery or admission.
    /// A crash before schema commit may leave an empty file; finish it here,
    /// rather than letting that file fence every account until an MCP request.
    /// Returns its connection, attached to the WAL, for the service to park:
    /// while it stays open no other close is the last one, so no close takes
    /// the exclusive lock that checkpoints and removes the WAL, which the
    /// zero-wait fence (`check_account`) would report as `storage_unavailable`.
    pub(crate) fn initialize(path:&Path)->Result<Connection> {
        let (c,_)=Self::connect(path)?;
        Self::create_schema(&c)?;
        // Prepare only: verify the current layout without scanning receipts or
        // migrating unreleased development schemas. Incompatible state fails closed.
        for query in [
            "SELECT id,account,grant_id,publication,expires,body,backup FROM mcp_plans LIMIT 0",
            "SELECT seq,id,account,grant_id,publication,request_id,created,body,summary,status FROM mcp_operations LIMIT 0",
            "SELECT plan_id,operation_id FROM mcp_plan_claims LIMIT 0",
        ] {c.prepare(query).map_err(sql_error)?;}
        // Reading the database attaches this connection to the WAL.
        let _:i64=c.query_row("SELECT count(*) FROM mcp_plan_claims",[],|r|r.get(0)).map_err(sql_error)?;
        Ok(c)
    }
    fn create_schema(c:&Connection)->Result<()> {
        let tx=c.unchecked_transaction().map_err(sql_error)?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS mcp_plans(id TEXT PRIMARY KEY,account TEXT NOT NULL,grant_id TEXT NOT NULL,publication TEXT NOT NULL,expires INTEGER NOT NULL,body TEXT NOT NULL,backup BLOB); CREATE TABLE IF NOT EXISTS mcp_operations(seq INTEGER PRIMARY KEY AUTOINCREMENT,id TEXT NOT NULL UNIQUE,account TEXT NOT NULL,grant_id TEXT NOT NULL,publication TEXT NOT NULL,request_id TEXT NOT NULL,created INTEGER NOT NULL,body TEXT NOT NULL,summary TEXT NOT NULL,status TEXT NOT NULL DEFAULT 'prepared',UNIQUE(account,grant_id,publication,request_id)); CREATE TABLE IF NOT EXISTS mcp_plan_claims(plan_id TEXT PRIMARY KEY,operation_id TEXT NOT NULL UNIQUE);").map_err(sql_error)?;
        tx.commit().map_err(sql_error)
    }
    fn connect(path:&Path)->Result<(Connection,bool)> {
        let created=match OpenOptions::new().write(true).create_new(true).mode(0o600).custom_flags(libc::O_NOFOLLOW|libc::O_CLOEXEC).open(path) {
            Ok(f)=>{f.sync_all()?;File::open(path.parent().ok_or_else(unsupported)?)?.sync_all()?;true},
            Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>false,Err(e)=>return Err(e.into()),
        };
        crate::storage::private_collection_file(path)?;
        let c=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_WRITE|OpenFlags::SQLITE_OPEN_NOFOLLOW|OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(sql_error)?;
        c.busy_timeout(std::time::Duration::ZERO).map_err(sql_error)?;
        c.pragma_update(None,"trusted_schema",false).map_err(sql_error)?;
        // Expiry and receipt updates can detach plaintext overflow pages long
        // before account purge. Scrub them on every journal write connection.
        c.pragma_update(None,"secure_delete",true).map_err(sql_error)?;
        // VACUUM and temporary SQLite work must stay in memory, never spill
        // private before/after images into a host temporary file.
        c.pragma_update(None,"temp_store",2).map_err(sql_error)?;
        c.pragma_update(None,"journal_mode","WAL").map_err(sql_error)?;
        c.pragma_update(None,"synchronous","FULL").map_err(sql_error)?;
        if c.pragma_query_value::<i64,_>(None,"secure_delete",|r|r.get(0)).map_err(sql_error)?!=1
            || c.pragma_query_value::<i64,_>(None,"temp_store",|r|r.get(0)).map_err(sql_error)?!=2
            || c.pragma_query_value::<String,_>(None,"journal_mode",|r|r.get(0)).map_err(sql_error)?!="wal"
            || c.pragma_query_value::<i64,_>(None,"synchronous",|r|r.get(0)).map_err(sql_error)?!=2 {
            return Err(Error::new("storage_unavailable"));
        }
        Ok((c,created))
    }
    pub fn open(path:&Path)->Result<Self> {
        let (c,created)=Self::connect(path)?;
        // Keep first-open support for standalone callers. Existing journals are
        // initialized and checked at service startup, never migrated per request.
        if created {Self::create_schema(&c)?;}
        c.execute("DELETE FROM mcp_plans WHERE expires<=?1",[crate::accounts::now()]).map_err(sql_error)?;
        c.execute("DELETE FROM mcp_operations WHERE created<=?1 AND status IN ('committed','not_committed')",[crate::accounts::now()-RETRY_SECONDS]).map_err(sql_error)?;
        c.execute("DELETE FROM mcp_plan_claims WHERE NOT EXISTS(SELECT 1 FROM mcp_operations o WHERE o.id=mcp_plan_claims.operation_id)",[]).map_err(sql_error)?;
        Ok(Self {c})
    }
    #[cfg(test)]
    pub(super) fn test_connection(&self)->&Connection {&self.c}
    pub fn insert_plan(&self,plan:&Plan)->Result<String> {
        let tx=self.c.unchecked_transaction().map_err(sql_error)?;
        // Account quotas span grants and publications, including backup bytes.
        let (count,grant_count,account_count,bytes,account_bytes):(i64,i64,i64,i64,i64)=tx.query_row(
            "SELECT count(*),coalesce(sum(account=?1 AND grant_id=?2),0),coalesce(sum(account=?1),0),coalesce(sum(octet_length(body)+coalesce(length(backup),0)),0),coalesce(sum(CASE WHEN account=?1 THEN octet_length(body)+coalesce(length(backup),0) ELSE 0 END),0) FROM mcp_plans",
            params![plan.binding.context.account,plan.binding.grant],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).map_err(sql_error)?;
        let body=serde_json::to_string(plan).map_err(|_|unsupported())?;
        let added=body.len() as i64;
        if count>=MAX_PLANS || grant_count>=256 || account_count>=MAX_ACCOUNT_PLANS
            || bytes+added>MAX_PLAN_BYTES || account_bytes+added>MAX_ACCOUNT_PLAN_BYTES {return Err(busy());}
        let id=crypto::random_token()?;
        tx.execute("INSERT INTO mcp_plans VALUES(?1,?2,?3,?4,?5,?6,?7)",params![id,plan.binding.context.account,plan.binding.grant,plan.binding.context.publication,plan.expires,body,rusqlite::types::Null]).map_err(sql_error)?;
        tx.commit().map_err(sql_error)?;Ok(id)
    }
    pub fn plan(&self,b:&Binding,id:&str)->Result<Plan> {
        let body:Option<String>=self.c.query_row("SELECT body FROM mcp_plans WHERE id=?1 AND account=?2 AND grant_id=?3 AND publication=?4",params![id,b.context.account,b.grant,b.context.publication],|r|r.get(0)).optional().map_err(sql_error)?;
        let Some(body)=body else {
            // Consumed plans no longer occupy preview capacity. Preserve the
            // original consumed-plan conflict only for the owning binding.
            let claimed=self.c.prepare("SELECT 1 FROM mcp_plan_claims c JOIN mcp_operations o ON o.id=c.operation_id WHERE c.plan_id=?1 AND o.account=?2 AND o.grant_id=?3 AND o.publication=?4").map_err(sql_error)?
                .exists(params![id,b.context.account,b.grant,b.context.publication]).map_err(sql_error)?;
            return Err(if claimed {conflict()} else {Error::new("not_found")});
        };
        let value:Plan=serde_json::from_str(&body).map_err(|_|unsupported())?;
        if value.binding!=*b {return Err(conflict());}Ok(value)
    }
    pub fn operation(&self,b:&Binding,id:&str)->Result<Operation> {
        let body:Option<String>=self.c.query_row("SELECT body FROM mcp_operations WHERE id=?1 AND account=?2 AND grant_id=?3 AND publication=?4",params![id,b.context.account,b.grant,b.context.publication],|r|r.get(0)).optional().map_err(sql_error)?;
        let value:Operation=serde_json::from_str(&body.ok_or_else(||Error::new("not_found"))?).map_err(|_|unsupported())?;
        if value.plan.binding!=*b {return Err(conflict());}Ok(value)
    }
    pub fn replay(&self,b:&Binding,request:&str)->Result<Option<Operation>> {
        let body:Option<String>=self.c.query_row("SELECT body FROM mcp_operations WHERE account=?1 AND grant_id=?2 AND publication=?3 AND request_id=?4",params![b.context.account,b.grant,b.context.publication,request],|r|r.get(0)).optional().map_err(sql_error)?;
        let op:Option<Operation>=body.map(|b|serde_json::from_str(&b).map_err(|_|unsupported())).transpose()?;
        if op.as_ref().is_some_and(|op|op.plan.binding!=*b) {return Err(conflict());}Ok(op)
    }
    pub fn prepare(&self,b:&Binding,plan_id:&str,request_id:&str,plan:Plan)->Result<Operation> {
        self.record(b,plan_id,request_id,plan,"prepared",None)
    }
    pub fn prepare_publication(&self,b:&Binding,plan_id:&str,request_id:&str,plan:Plan,post:Context)->Result<Operation> {
        if plan.safety.is_none() || !append::allowed(&plan) || !append::valid_context(&b.context,&post) {return Err(conflict());}
        self.record(b,plan_id,request_id,plan,"prepared",Some(post))
    }
    pub fn complete_noop(&self,b:&Binding,plan_id:&str,request_id:&str,plan:Plan)->Result<Operation> {
        if !plan.changes.is_empty() || plan.expected_revision!=plan.post_revision {return Err(unsupported());}
        self.record(b,plan_id,request_id,plan,"committed",None)
    }
    fn record(&self,b:&Binding,plan_id:&str,request_id:&str,plan:Plan,status:&str,post_context:Option<Context>)->Result<Operation> {
        let tx=self.c.unchecked_transaction().map_err(sql_error)?;
        // Request lookup precedes consumption, and the claim and complete intent
        // are one FULL-synchronous transaction outside transferable data.
        if let Some(op)=self.replay(b,request_id)? {
            if op.plan_id!=plan_id {return Err(conflict());}return Ok(op);
        }
        if tx.prepare("SELECT 1 FROM mcp_plan_claims WHERE plan_id=?1").map_err(sql_error)?.exists([plan_id]).map_err(sql_error)? {return Err(conflict());}
        if plan.binding!=*b {return Err(conflict());}
        // Account limits span grants and publications. One account must not
        // exhaust the shared journal or evict another account's retry evidence.
        let (count,account_count,bytes,account_bytes):(i64,i64,i64,i64)=tx.query_row(
            "SELECT count(*),coalesce(sum(account=?1),0),coalesce(sum(octet_length(body)+octet_length(summary)),0),coalesce(sum(CASE WHEN account=?1 THEN octet_length(body)+octet_length(summary) ELSE 0 END),0) FROM mcp_operations",
            [&b.context.account],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).map_err(sql_error)?;
        if count>=MAX_OPERATIONS || account_count>=MAX_ACCOUNT_OPERATIONS {return Err(busy());}
        let op=Operation {plan_id:plan_id.into(),request_id:request_id.into(),plan,operation_id:crypto::random_token()?,created:crate::accounts::now(),status:status.into(),post_context};
        if op.post_context.is_some() {
            // Both recoverable outcomes must fit before intent is durable.
            for status in ["committed","not_committed"] {
                let mut terminal=op.clone();terminal.status=status.into();terminal.receipt()?;
            }
        }
        // Bound total durable receipt storage as well as row count.
        let body=serde_json::to_string(&op).map_err(|_|unsupported())?;
        let summary=Backend::result_json(&op.receipt()?)?;
        let added=(body.len()+summary.len()) as i64;
        if bytes+added>MAX_OPERATION_BYTES || account_bytes+added>MAX_ACCOUNT_OPERATION_BYTES {return Err(busy());}
        tx.execute("INSERT INTO mcp_operations(id,account,grant_id,publication,request_id,created,body,summary,status) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",params![op.operation_id,b.context.account,b.grant,b.context.publication,request_id,op.created,body,summary,status]).map_err(sql_error)?;
        tx.execute("INSERT INTO mcp_plan_claims VALUES(?1,?2)",params![plan_id,op.operation_id]).map_err(sql_error)?;
        // The receipt owns the complete plan now. Release preview row/byte
        // quota atomically with the durable claim, including for no-op intents.
        if tx.execute("DELETE FROM mcp_plans WHERE id=?1 AND account=?2 AND grant_id=?3 AND publication=?4",params![plan_id,b.context.account,b.grant,b.context.publication]).map_err(sql_error)?!=1 {return Err(conflict());}
        tx.commit().map_err(sql_error)?;Ok(op)
    }
    pub fn status(&self,op:&mut Operation,status:&str)->Result<()> {
        let ctx=op.plan.binding.context.clone();
        self.status_at(op,status,&ctx)
    }
    pub fn status_at(&self,op:&mut Operation,status:&str,ctx:&Context)->Result<()> {
        let mut next=op.clone();next.status=status.into();
        if !matches!(status,"committed"|"not_committed"|"indeterminate") {return Err(unsupported());}
        let new_generation=status=="indeterminate" && !same_collection(&op.plan.binding.context,ctx)
            && op.post_context.as_ref().is_some_and(|post|same_collection(post,ctx));
        if status=="committed" || new_generation {if let Some(post)=&next.post_context {
            if op.plan.binding.context!=*post && !append::valid_context(&op.plan.binding.context,post) {return Err(conflict());}
            next.plan.binding.context=post.clone();
        }}
        if self.c.execute("UPDATE mcp_operations SET body=?2,summary=?3,status=?4,publication=?5 WHERE id=?1",params![next.operation_id,serde_json::to_string(&next).map_err(|_|unsupported())?,Backend::result_json(&next.receipt()?)?,status,next.plan.binding.context.publication]).map_err(sql_error)?!=1 {return Err(conflict());}
        *op=next;Ok(())
    }
    pub fn unresolved(&self,account:&str)->Result<Vec<Operation>> {
        let mut q=self.c.prepare("SELECT body FROM mcp_operations WHERE account=?1 AND status IN ('prepared','indeterminate') ORDER BY seq LIMIT 1025").map_err(sql_error)?;
        let bodies=q.query_map([account],|r|r.get::<_,String>(0)).map_err(sql_error)?;
        let mut out=vec![];
        for body in bodies {if out.len()>=1024 {return Err(too_large());}out.push(serde_json::from_str(&body.map_err(sql_error)?).map_err(|_|unsupported())?);}
        Ok(out)
    }
    pub fn list(&self,b:&Binding,after:i64,limit:usize)->Result<Vec<(i64,Value)>> {
        let mut q=self.c.prepare("SELECT rowid,summary,status FROM mcp_operations WHERE account=?1 AND grant_id=?2 AND publication=?3 AND rowid>?4 ORDER BY rowid LIMIT ?5").map_err(sql_error)?;
        let mut rows=q.query(params![b.context.account,b.grant,b.context.publication,after,limit as i64]).map_err(sql_error)?;let mut out=vec![];let mut bytes=0;
        while let Some(r)=rows.next().map_err(sql_error)? {
            let raw=r.get_ref(1).map_err(sql_error)?.as_str().map_err(|_|unsupported())?;
            if raw.len()>MAX_RESULT_BYTES {return Err(too_large());}
            // Return one extra candidate so the caller can emit a progressing
            // cursor before this record, without loading unbounded history.
            if bytes+raw.len()>MAX_RESULT_BYTES-8192 && !out.is_empty() {
                out.push((r.get(0).map_err(sql_error)?,Value::Null));break;
            }
            let mut summary:Value=serde_json::from_str(raw).map_err(|_|unsupported())?;
            // Old summaries encoded uncertain outcomes as false. Normalize on
            // release without rewriting any account's retained journal rows.
            let status=r.get_ref(2).map_err(sql_error)?.as_str().map_err(|_|unsupported())?;
            summary.as_object_mut().ok_or_else(unsupported)?.insert("committed".into(),match status {"committed"=>json!(true),"not_committed"=>json!(false),_=>Value::Null});
            // Older retained summaries may claim an undo deadline even when
            // no compensating undo exists. Normalize output only.
            if status!="committed" || summary["undo_supported"]!=true {
                summary["undo_supported"]=json!(false);summary["undo_expires_at"]=Value::Null;
            }
            if summary.get("recovery_source").is_none() {
                // prepare_using validated this top-level integer against the
                // captured changes. Nested per-target booleans/counts vary by
                // action; absent or unfamiliar effects do not prove a no-op.
                let source=if status=="not_committed" || summary["effects"]["changed"].as_u64()==Some(0) {Some("none")}
                    else if summary["undo_supported"]==true {Some("undo")}
                    else {match summary["backup_retained"].as_bool() {
                        Some(true)=>Some("safety_point"),Some(false)=>Some("independent_backup"),None=>None,
                    }};
                if let Some(source)=source {
                    summary["recovery_source"]=json!(source);
                    summary["backup_recovery_required"]=json!(matches!(source,"safety_point"|"independent_backup"));
                }
            }
            // Normalization can grow old summaries. Account for the returned
            // bytes as well as bounding the stored input, without reading bodies.
            let size=Backend::result_json(&summary)?.len();
            if bytes+size>MAX_RESULT_BYTES-8192 && !out.is_empty() {
                out.push((r.get(0).map_err(sql_error)?,Value::Null));break;
            }
            bytes+=size;out.push((r.get(0).map_err(sql_error)?,summary));
        }
        Ok(out)
    }
}

/// Disk-backed fence is checked under the existing publication barrier by
/// native sync and collection writers. A missing journal means no M12 intent;
/// every other I/O/SQLite error fails closed, including across restart.
/// A WAL reader is busy only while another connection closes (it briefly
/// marks the file locked even when it is not the last); wait that out.
const FENCE_BUSY_WAIT:std::time::Duration=std::time::Duration::from_millis(100);
pub(crate) fn check_account(path:&Path,account:&str)->Result<()> {
    super::super::study::recovery::check(&path.with_file_name("study.sqlite"),account)?;
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(()),
        Err(e)=>return Err(e.into()),Ok(_)=>{},
    }
    crate::storage::private_collection_file(path)?;
    let c=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY|OpenFlags::SQLITE_OPEN_NOFOLLOW|OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|_|Error::new("storage_unavailable"))?;
    c.busy_timeout(FENCE_BUSY_WAIT).map_err(|_|Error::new("storage_unavailable"))?;
    let blocked=c.prepare("SELECT 1 FROM mcp_operations WHERE account=?1 AND status IN ('prepared','indeterminate') LIMIT 1")
        .and_then(|mut q|q.exists([account])).map_err(|_|Error::new("storage_unavailable"))?;
    if blocked {return Err(Error::new("storage_unavailable"));}Ok(())
}

// Journal contention may concern a previously committed request. It cannot be
// classified as collection-write busy, whose wire value certifies no commit.
fn sql_error(_:rusqlite::Error)->Error {Error::new("storage_unavailable")}

pub(crate) fn check_metadata(c:&Connection,account:&str)->Result<()> {
    let metadata=c.path().ok_or_else(||Error::new("storage_unavailable"))?;
    let state=Path::new(metadata).parent().ok_or_else(||Error::new("storage_unavailable"))?;
    check_account(&state.join("mcp-operations.sqlite"),account)
}

#[cfg(test)]
#[path = "journal_tests.rs"]
mod tests;

/// Caller retains the account lifecycle barrier and has already committed the
/// reset/deletion intent. Do not run request expiry here: unrelated accounts'
/// history and unresolved receipts belong to their own lifecycle.
pub(crate) fn purge_account(path:&Path,account:&str)->Result<()> {
    super::super::study::recovery::purge(&path.with_file_name("study.sqlite"),account)?;
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(()),
        Err(e)=>return Err(e.into()),Ok(_)=>{},
    }
    let (mut c,_)=Journal::connect(path)?;
    // Bound SQLite work, including legacy free pages and VACUUM's rebuild.
    // This connection is lifecycle-owned and retains connect's fail-fast busy
    // policy. Any interruption leaves the durable lifecycle intent for retry.
    let started=std::time::Instant::now();let mut ticks=0u32;
    c.progress_handler(1000,Some(move || {
        ticks+=1;ticks>200_000 || started.elapsed()>std::time::Duration::from_secs(5)
    })).map_err(sql_error)?;
    let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(sql_error)?;
    tx.execute("DELETE FROM mcp_plan_claims WHERE operation_id IN (SELECT id FROM mcp_operations WHERE account=?1) OR plan_id IN (SELECT id FROM mcp_plans WHERE account=?1)",[account]).map_err(sql_error)?;
    tx.execute("DELETE FROM mcp_plans WHERE account=?1",[account]).map_err(sql_error)?;
    tx.execute("DELETE FROM mcp_operations WHERE account=?1",[account]).map_err(sql_error)?;
    crate::accounts::phase("mcp_purge_before_commit")?;
    tx.commit().map_err(sql_error)?;
    crate::accounts::phase("mcp_purge_after_commit")?;
    // secure_delete cannot find bytes detached by older insecure expiry or
    // status updates. Rebuild on this same hardened connection, even when a
    // prior attempt already deleted every row. VACUUM preserves the explicit
    // operation sequence and unrelated rows; it does not run request expiry.
    c.execute_batch("VACUUM").map_err(sql_error)?;
    let checkpoint:(i64,i64,i64)=c.query_row("PRAGMA wal_checkpoint(TRUNCATE)",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(sql_error)?;
    // A concurrent journal reader/writer may prevent truncation. Preserve the
    // durable lifecycle intent; retry must finish this even if rows are gone.
    if checkpoint!=(0,0,0) {return Err(Error::new("storage_unavailable"));}
    Ok(())
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;

    #[test]
    fn every_write_connection_uses_verified_private_storage_pragmas() {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("journal.sqlite");
        for expected_created in [true,false] {
            let (c,created)=Journal::connect(&path).unwrap();
            assert_eq!(created,expected_created);
            assert_eq!(c.pragma_query_value::<i64,_>(None,"secure_delete",|r|r.get(0)).unwrap(),1);
            assert_eq!(c.pragma_query_value::<i64,_>(None,"temp_store",|r|r.get(0)).unwrap(),2);
            assert_eq!(c.pragma_query_value::<String,_>(None,"journal_mode",|r|r.get(0)).unwrap(),"wal");
            assert_eq!(c.pragma_query_value::<i64,_>(None,"synchronous",|r|r.get(0)).unwrap(),2);
            // These are per-connection settings. Reopening must harden them
            // again rather than relying on how a previous caller left SQLite.
            c.pragma_update(None,"secure_delete",false).unwrap();
            c.pragma_update(None,"temp_store",1).unwrap();
            c.pragma_update(None,"synchronous","OFF").unwrap();
        }
    }

    #[test]
    fn preview_guarantees_plan_deadline_and_receipt_keeps_promoted_expiry() {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("journal.sqlite");
        let j=Journal::open(&path).unwrap();let mut p=generated_plan();
        p.safety=Some(SafetyPoint {point_id:"generated-provisional-point".into(),expires:p.expires+60});
        let id=j.insert_plan(&p).unwrap();
        let preview=p.preview(&id).unwrap();
        assert_eq!(preview["backup_retained"],true);
        assert_eq!(preview["recovery"],json!({
            "point_id":"generated-provisional-point","expires_at":expires_at(p.expires).unwrap(),
            "retention_seconds":super::super::super::safety::RETENTION_SECONDS,
            "retention_starts_at":"apply","restore":"authenticated_local_operator_service_stopped"
        }));
        let durable=crate::accounts::now()+super::super::super::safety::RETENTION_SECONDS;
        p.safety.as_mut().unwrap().expires=durable;
        let mut op=j.prepare(&p.binding,&id,"generated-promoted-point",p.clone()).unwrap();
        j.status(&mut op,"committed").unwrap();
        let receipt=op.receipt().unwrap();
        assert_eq!(receipt["backup_retained"],true);
        assert_eq!(receipt["recovery"],json!({
            "point_id":"generated-provisional-point","expires_at":expires_at(durable).unwrap(),
            "retention_seconds":super::super::super::safety::RETENTION_SECONDS,
            "restore":"authenticated_local_operator_service_stopped"
        }));
        drop(j);
        let reopened=Journal::open(&path).unwrap();
        assert_eq!(reopened.operation(&p.binding,&op.operation_id).unwrap().receipt().unwrap(),receipt);
        assert_eq!(reopened.list(&p.binding,0,1).unwrap()[0].1,receipt);
        p.safety=None;
        assert_eq!(p.preview("generated-no-point").unwrap()["recovery"],Value::Null);
    }

    fn generated_plan()->Plan {
        Plan {
            binding:Binding {context:Context {account:"generated-account".into(),publication:"generated-publication".into()},grant:"generated-grant".into()},
            action:"generated-no-op".into(),arguments:json!({}),
            expected_revision:"generated-revision".into(),post_revision:"generated-revision".into(),
            tape:Tape {now:1_700_000_000_000,random:vec![],positions:vec![]},changes:vec![],
            result:json!({"changed":0}),expires:crate::accounts::now()+PLAN_SECONDS,
            dependencies:"generated-dependencies".into(),undo:None,safety:None,
        }
    }

    #[test]
    fn uncertain_receipts_keep_committed_null_in_persisted_summaries() {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("journal.sqlite");
        let j=Journal::open(&path).unwrap();let p=generated_plan();
        let id=j.insert_plan(&p).unwrap();
        let mut op=j.prepare(&p.binding,&id,"generated-status",p.clone()).unwrap();
        for (status,committed) in [("prepared",Value::Null),("indeterminate",Value::Null),("not_committed",json!(false)),("committed",json!(true))] {
            if status!="prepared" {j.status(&mut op,status).unwrap();}
            let stored:String=j.c.query_row("SELECT summary FROM mcp_operations WHERE id=?1",[&op.operation_id],|r|r.get(0)).unwrap();
            assert_eq!(serde_json::from_str::<Value>(&stored).unwrap()["committed"],committed);
            if committed.is_null() {
                let mut legacy:Value=serde_json::from_str(&stored).unwrap();legacy["committed"]=json!(false);
                j.c.execute("UPDATE mcp_operations SET summary=?1 WHERE id=?2",params![legacy.to_string(),op.operation_id]).unwrap();
            }
            let reopened=Journal::open(&path).unwrap();
            let receipt=reopened.operation(&p.binding,&op.operation_id).unwrap().receipt().unwrap();
            assert_eq!(receipt["committed"],committed);
            assert_eq!(reopened.list(&p.binding,0,50).unwrap()[0].1,receipt);
            if committed.is_null() {assert!(receipt["expected_revision"].is_null());}
        }
    }

    #[test]
    fn account_operation_count_bounds_all_grants_without_blocking_replay_or_other_accounts() {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("journal.sqlite");
        let j=Journal::open(&path).unwrap();let mut p=generated_plan();let mut first=None;
        for index in 0..MAX_ACCOUNT_OPERATIONS {
            p.binding.grant=format!("generated-grant-{index}");
            p.binding.context.publication=format!("generated-publication-{index}");
            let id=j.insert_plan(&p).unwrap();
            let op=j.complete_noop(&p.binding,&id,&format!("generated-request-{index}"),p.clone()).unwrap();
            if first.is_none() {first=Some(op);}
        }
        let id=j.insert_plan(&p).unwrap();
        assert_eq!(j.complete_noop(&p.binding,&id,"generated-over-quota",p.clone()).err().unwrap().code,"busy");
        j.plan(&p.binding,&id).unwrap();
        assert!(j.replay(&p.binding,"generated-over-quota").unwrap().is_none());
        assert_eq!(j.c.query_row("SELECT count(*) FROM mcp_plan_claims",[],|r|r.get::<_,i64>(0)).unwrap(),MAX_ACCOUNT_OPERATIONS);
        drop(j);let j=Journal::open(&path).unwrap();
        let first=first.unwrap();
        let replay=j.complete_noop(&first.plan.binding,&first.plan_id,&first.request_id,first.plan.clone()).unwrap();
        assert_eq!(replay.receipt().unwrap(),first.receipt().unwrap());
        p.binding.context.account="generated-other-account".into();
        let other=j.insert_plan(&p).unwrap();
        j.complete_noop(&p.binding,&other,"generated-other-request",p.clone()).unwrap();
        assert_eq!(j.operation(&first.plan.binding,&first.operation_id).unwrap().receipt().unwrap(),first.receipt().unwrap());
    }

    #[test]
    fn account_operation_bytes_include_summaries_and_leave_other_account_capacity() {
        let dir=tempfile::tempdir().unwrap();let j=Journal::open(&dir.path().join("journal.sqlite")).unwrap();
        let mut p=generated_plan();
        p.result=json!({"generated_effects":"generated-byte-quota-payload".repeat(9000)});
        let mut rejected=false;
        for index in 0..MAX_ACCOUNT_OPERATIONS {
            let id=j.insert_plan(&p).unwrap();
            match j.complete_noop(&p.binding,&id,&format!("generated-request-{index}"),p.clone()) {
                Ok(_)=>{},
                Err(e)=>{
                    assert_eq!(e.code,"busy");assert!(index>0);assert!(index<MAX_ACCOUNT_OPERATIONS);
                    let (count,bytes,body_bytes):(i64,i64,i64)=j.c.query_row("SELECT count(*),sum(octet_length(body)+octet_length(summary)),sum(octet_length(body)) FROM mcp_operations",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
                    assert_eq!(count,index);assert!(bytes<=MAX_ACCOUNT_OPERATION_BYTES);
                    assert!(bytes+(2*p.result.to_string().len()) as i64>MAX_ACCOUNT_OPERATION_BYTES);
                    assert!(body_bytes+((2*p.result.to_string().len()) as i64)<MAX_ACCOUNT_OPERATION_BYTES);
                    j.plan(&p.binding,&id).unwrap();
                    assert_eq!(j.c.query_row("SELECT count(*) FROM mcp_plan_claims",[],|r|r.get::<_,i64>(0)).unwrap(),count);
                    rejected=true;break;
                },
            }
        }
        assert!(rejected,"byte quota must be reached before the row quota");
        p.binding.context.account="generated-other-account".into();
        let id=j.insert_plan(&p).unwrap();
        j.complete_noop(&p.binding,&id,"generated-other-request",p.clone()).unwrap();
    }

    #[test]
    fn missing_journal_purge_does_not_create_a_database() {
        let dir=tempfile::tempdir().unwrap();
        let path=dir.path().join("journal.sqlite");
        purge_account(&path,"generated-account").unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn purge_removes_large_payloads_detached_by_secure_and_legacy_expiry() {
        for legacy in [false,true] {
        let dir=tempfile::tempdir().unwrap();
        let path=dir.path().join("journal.sqlite");
        let journal=Journal::open(&path).unwrap();
        let markers=["generated-expired-plan-body", "generated-expired-plan-backup",
            "generated-expired-committed-body", "generated-expired-committed-summary",
            "generated-expired-not-committed-body", "generated-expired-not-committed-summary"];
        // Larger than SQLite pages, so expiry must release overflow pages.
        // Bodies are opaque here: ordinary expiry must never parse them.
        let payloads=markers.map(|marker|marker.repeat(8192));
        journal.c.execute("INSERT INTO mcp_plans VALUES('generated-plan','generated-account','generated-grant','generated-publication',0,?1,?2)",params![payloads[0],payloads[1].as_bytes()]).unwrap();
        for (index,status) in ["committed","not_committed"].into_iter().enumerate() {
            let id=format!("generated-operation-{index}");
            journal.c.execute("INSERT INTO mcp_operations(id,account,grant_id,publication,request_id,created,body,summary,status) VALUES(?1,'generated-account','generated-grant','generated-publication',?1,0,?2,?3,?4)",params![id,payloads[2+index*2],payloads[3+index*2],status]).unwrap();
            journal.c.execute("INSERT INTO mcp_plan_claims VALUES(?1,?1)",[id]).unwrap();
        }
        let checkpoint:(i64,i64,i64)=journal.c.query_row("PRAGMA wal_checkpoint(TRUNCATE)",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!(checkpoint.0,0);
        let before=std::fs::read(&path).unwrap();
        for marker in markers {assert!(before.windows(marker.len()).any(|bytes|bytes==marker.as_bytes()));}
        if legacy {
            // Model legacy expiry that predates secure_delete on writer opens.
            journal.c.pragma_update(None,"secure_delete",false).unwrap();
            journal.c.execute_batch("DELETE FROM mcp_plans; DELETE FROM mcp_operations; DELETE FROM mcp_plan_claims;").unwrap();
            let checkpoint:(i64,i64,i64)=journal.c.query_row("PRAGMA wal_checkpoint(TRUNCATE)",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
            assert_eq!(checkpoint.0,0);
            let detached=std::fs::read(&path).unwrap();
            for marker in markers {assert!(detached.windows(marker.len()).any(|bytes|bytes==marker.as_bytes()));}
        }
        drop(journal);

        // Reopening hardens future writes but cannot scrub detached pages.
        let journal=Journal::open(&path).unwrap();
        assert_eq!(journal.c.query_row("PRAGMA secure_delete",[],|r|r.get::<_,i64>(0)).unwrap(),1);
        for table in ["mcp_plans","mcp_operations","mcp_plan_claims"] {
            assert_eq!(journal.c.query_row(&format!("SELECT count(*) FROM {table}"),[],|r|r.get::<_,i64>(0)).unwrap(),0);
        }
        assert!(journal.c.query_row("PRAGMA freelist_count",[],|r|r.get::<_,i64>(0)).unwrap()>0);
        // Purge itself must not run expiry for another account.
        journal.c.execute("INSERT INTO mcp_plans VALUES('other-plan','other-account','other-grant','other-publication',0,'generated unrelated body',NULL)",[]).unwrap();
        purge_account(&path,"generated-account").unwrap();
        purge_account(&path,"generated-account").unwrap();
        assert_eq!(journal.c.query_row("SELECT body FROM mcp_plans WHERE account='other-account'",[],|r|r.get::<_,String>(0)).unwrap(),"generated unrelated body");
        for file in [&path,&path.with_file_name("journal.sqlite-wal")] {
            let bytes=std::fs::read(file).unwrap();
            for marker in markers {assert!(!bytes.windows(marker.len()).any(|bytes|bytes==marker.as_bytes()),"retained {marker} in {}",file.display());}
        }
        }
    }

    #[test]
    fn pinned_wal_keeps_purge_incomplete_until_idempotent_retry() {
        let dir=tempfile::tempdir().unwrap();
        let path=dir.path().join("journal.sqlite");
        let journal=Journal::open(&path).unwrap();
        journal.c.execute("INSERT INTO mcp_plans VALUES('generated-plan','generated-account','generated-grant','generated-publication',?1,?2,?2)",params![crate::accounts::now()+600,"generated private before/after image".repeat(500)]).unwrap();
        let reader=Connection::open(&path).unwrap();
        reader.execute_batch("BEGIN").unwrap();
        assert_eq!(reader.query_row("SELECT count(*) FROM mcp_plans",[],|r|r.get::<_,i64>(0)).unwrap(),1);
        assert_eq!(purge_account(&path,"generated-account").unwrap_err().code,"storage_unavailable");
        assert_eq!(journal.c.query_row("SELECT count(*) FROM mcp_plans",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        // The old plaintext remains visible to this pre-purge snapshot. The
        // lifecycle must not complete while its WAL cannot be discarded.
        assert_eq!(reader.query_row("SELECT count(*) FROM mcp_plans",[],|r|r.get::<_,i64>(0)).unwrap(),1);
        reader.execute_batch("ROLLBACK").unwrap();
        drop(reader);
        purge_account(&path,"generated-account").unwrap();
        purge_account(&path,"generated-account").unwrap();
        assert_eq!(journal.c.query_row("SELECT count(*) FROM mcp_plans",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        let checkpoint:(i64,i64,i64)=journal.c.query_row("PRAGMA wal_checkpoint(TRUNCATE)",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!(checkpoint,(0,0,0));
        let wal=path.with_file_name("journal.sqlite-wal");
        assert!(!wal.exists() || std::fs::metadata(wal).unwrap().len()==0);
    }
}
