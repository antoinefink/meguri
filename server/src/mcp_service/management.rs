// SPDX-License-Identifier: MIT
//! Native management staging. Copy, scan, diff and serialization happen off the
//! publication barrier. Only bounded target checks and domain writes run on the
//! live collection, in the existing FIFO/publication/state lock order.
use super::*;
use crate::{collection::{mcp::management::{self as mg, journal::{Binding,Journal}},schema},limits::TempReservation,storage::collection::Generation};
use serde_json::{Value,json};
use tokio::sync::OwnedSemaphorePermit;
struct Source {c:rusqlite::Connection,_pin:ReadPin,path:PathBuf,_root:Arc<DataRoot>}
struct Stage {generation:Generation,_budget:Vec<TempReservation>,_capacity:OwnedSemaphorePermit,_root:Arc<DataRoot>}
impl McpService {
    pub(crate) async fn management(&self,original:oauth::Authority,name:String,args:Value)->Result<Value> {
        mg::validate(&name,&args)?;
        if !original.can_manage() {return Err(Error::new("insufficient_scope"));}
        if matches!(name.as_str(),"apply_changes"|"get_operation"|"list_operations") {
            let write=mg::writes(&name);
            return self.execute_scoped(original,write,true,None,move |backend,path,a| {
                let binding=Binding {context:a.context.clone(),grant:a.original.grant_id().into()};
                a.check()?;
                let journal=Journal::open(&a.held.root.state().join("mcp-operations.sqlite"))?;
                if name=="apply_changes" {return backend.apply_management(path,a,&journal,&binding,args["plan_id"].as_str().ok_or_else(||Error::new("invalid_input"))?,args["request_id"].as_str().ok_or_else(||Error::new("invalid_input"))?);}
                backend.transaction(path,a,false,|c| {
                    if name=="get_operation" {
                        let mut op=journal.operation(&binding,args["operation_id"].as_str().ok_or_else(||Error::new("invalid_input"))?)?;
                        mg::reconcile(backend,c,&journal,&mut op)?;return op.receipt();
                    }
                    // Reconcile before publishing a page of statuses. Other
                    // grants' receipts remain private even though account-wide
                    // unresolved intents fence every writer.
                    for mut op in journal.unresolved(&binding.context.account)? {
                        if op.plan.binding==binding {mg::reconcile(backend,c,&journal,&mut op)?;}
                    }
                    let limit=args["limit"].as_u64().unwrap_or(20) as usize;
                    let shape=mcp::tokens::shape(&binding.grant)?;
                    let after=backend.page(args["cursor"].as_str(),&binding.context,"list_operations",&shape)?.map_or(0,|p|p.after);
                    let records=journal.list(&binding,after,limit+1)?;let mut operations=vec![];let mut last=after;
                    let more=records.len()>limit || records.last().is_some_and(|(_,v)|v.is_null());
                    for (seq,receipt) in records.into_iter().take(limit) {
                        if receipt.is_null() {break;}
                        // Leave room for the cursor and enclosing result. Never
                        // discard an unreturned record when the byte cap fills.
                        if serde_json::to_vec(&operations).map_err(|_|Error::new("storage_unavailable"))?.len()+serde_json::to_vec(&receipt).map_err(|_|Error::new("storage_unavailable"))?.len()>mcp::MAX_RESULT_BYTES-8192 {
                            if operations.is_empty() {return Err(Error::new("result_too_large"));}
                            return Ok(json!({"operations":operations,"next_cursor":backend.page_token(&binding.context,"list_operations",&shape,0,last)?}));
                        }
                        operations.push(receipt);last=seq;
                    }
                    Ok(json!({"operations":operations,"next_cursor":if more {Some(backend.page_token(&binding.context,"list_operations",&shape,0,last)?)} else {None}}))
                })
            }).await;
        }
        let supplied_revision=args["expected_revision"].as_str().map(str::to_owned);
        let undo_id=if name=="undo_operation" {args["operation_id"].as_str().map(str::to_owned)} else {None};
        let (action,arguments)=if name=="preview_changes" {(args["action"].as_str().ok_or_else(||Error::new("invalid_input"))?.to_owned(),args["arguments"].clone())}
            else {
                let mut arguments=args;
                arguments.as_object_mut().ok_or_else(||Error::new("invalid_input"))?.remove("expected_revision");
                (name,arguments)
            };
        let budget=self.service.temp.clone();let capacity=self.service.mcp_exports.capacity.clone();
        let (source,stage,binding,undo)=self.execute_scoped(original.clone(),false,true,None,move |backend,path,a| {
            a.check()?;
            let binding=Binding {context:a.context.clone(),grant:a.original.grant_id().into()};
            let undo=if let Some(id)=undo_id {
                let journal=Journal::open(&a.held.root.state().join("mcp-operations.sqlite"))?;
                let mut op=journal.operation(&binding,&id)?;
                backend.transaction(path,a,false,|c|mg::reconcile(backend,c,&journal,&mut op))?;
                if op.status!="committed" || op.created+mg::PLAN_SECONDS<=crate::accounts::now() || !mg::images::undoable(&op.plan.changes) {return Err(Error::new("conflict"));}
                Some(op.plan)
            } else {None};
            let capacity=capacity.try_acquire_owned().map_err(|_|mcp::busy())?;
            let pin=a.held.root.pin_collection(path)?;let c=schema::open_mcp(path,false)?;
            c.execute_batch("BEGIN DEFERRED")?;c.query_row("SELECT mod FROM col WHERE id=1",[],|r|r.get::<_,i64>(0))?;
            let pages:i64=c.pragma_query_value(None,"page_count",|r|r.get(0))?;let page_size:i64=c.pragma_query_value(None,"page_size",|r|r.get(0))?;
            let bytes=pages.checked_mul(page_size).filter(|n|*n>0 && *n as u64<=mg::MAX_SNAPSHOT_BYTES).ok_or_else(||Error::new("result_too_large"))? as u64;
            let reservation=budget.reserve(schema::snapshot_reservation_bytes(pages,page_size).ok_or_else(||Error::new("storage_unavailable"))?)?;
            let memory=budget.reserve(bytes*4+mg::MAX_IMAGE_BYTES as u64*4)?;
            let root=a.held.root.clone();let generation=root.stage_collection(a.original.account_id())?;
            generation.writer()?;
            Ok((Source {c,_pin:pin,path:path.into(),_root:root.clone()},Stage {generation,_budget:vec![reservation,memory],_capacity:capacity,_root:root},binding,undo))
        }).await?;
        let backend=self.backend.clone();
        let (plan,stage,path)=tokio::task::spawn_blocking(move ||->Result<_> {
            schema::snapshot(&source.c,&stage.generation.path)?;let path=source.path.clone();drop(source);
            let mut c=schema::open_mcp(&stage.generation.path,true)?;
            if supplied_revision.as_ref().is_some_and(|r|mg::expected_revision(&backend,&c,&binding.context).as_ref().ok()!=Some(r)) {return Err(Error::new("conflict"));}
            if let Some(old)=&undo {
                let image=mg::images::capture(&c)?;
                if mg::dependencies(&image)?!=old.dependencies {return Err(Error::new("conflict"));}
            }
            let plan=mg::prepare(&backend,&mut c,binding,action,arguments,undo.map(|p|p.changes),&Runtime)?;
            drop(c);Ok((plan,stage,path))
        }).await.map_err(|_|Error::new("storage_unavailable"))??;
        self.execute_scoped(original,false,true,None,move |backend,current,a| {
            let _stage=stage;
            if path!=current || plan.binding.context!=a.context {return Err(Error::new("conflict"));}
            let journal=Journal::open(&a.held.root.state().join("mcp-operations.sqlite"))?;
            backend.transaction(current,a,false,|c| {
                if mg::expected_revision(backend,c,&a.context)?!=plan.expected_revision {return Err(Error::new("conflict"));}
                mg::images::check(c,&plan.changes,false)?;
                a.check()?;
                let id=journal.insert_plan(&plan)?;
                plan.preview(&id)
            })
        }).await
    }
}
