// SPDX-License-Identifier: MIT
//! Full-snapshot append publication under the existing account guards.
use super::*;
use mcp::Authority as _;

// An uncertain manifest switch closes native admission until restart. Keep its
// prepared account fence intact: runtime management must not reconcile it away.
pub(super) fn check_open(service:&Service)->Result<()> {
    match service.native_ingress.enter() {
        Err(e) if e.code=="admission_closed"=>Err(Error::new("storage_unavailable")),
        _=>Ok(()),
    }
}
pub(super) fn apply(service:&Arc<Service>,backend:&Backend,path:&Path,a:&CollectionAuthority,
    journal:&Journal,binding:&Binding,id:&str,request:&str)->Result<Value>
{
    let guard=a.admit(false).map_err(mg::uncertain_error)?;
    let replay=|mut op:mg::journal::Operation|->Result<Value> {
        if op.plan_id!=id {return Err(Error::new("conflict"));}
        if op.status=="prepared" {
            backend.transaction(path,a,false,|c|mg::reconcile_at(backend,c,journal,&mut op,&binding.context))
                .map_err(mg::uncertain_error)?;
        }
        a.recheck(&guard).map_err(mg::uncertain_error)?;
        op.receipt()
    };
    if let Some(op)=journal.replay(binding,request).map_err(mg::uncertain_error)? {
        return replay(op);
    }
    // A published generation may still have an old-keyed prepared receipt if
    // its final journal update failed. Recover moved intents after an exact miss.
    if journal.unresolved(&binding.context.account).map_err(mg::uncertain_error)?.iter()
        .any(|op|mg::append::needs_reconciliation(op,&binding.context)) {
        backend.transaction(path,a,false,|c|mg::reconcile_current(backend,c,journal,&binding.context))
            .map_err(mg::uncertain_error)?;
        if let Some(op)=journal.replay(binding,request).map_err(mg::uncertain_error)? {
            return replay(op);
        }
    }
    drop(guard);
    let hint=journal.plan(binding,id)?;
    if !mg::append::requested(&hint.action,&hint.arguments) {
        return backend.apply_management(path,a,journal,binding,id,request);
    }
    let guard=a.admit(true)?; // Never retire a retained native writer.
    let root=&a.held.root;
    let source=schema::open_mcp(path,false)?;
    source.execute_batch("BEGIN DEFERRED")?;
    let version:i64=source.query_row("SELECT ver FROM col WHERE id=1",[],|r|r.get(0))?;
    if version!=18 {return Err(Error::new("unsupported_collection"));}
    mg::reconcile_account(backend,&source,journal,&binding.context)?;
    let mut plan=hint;
    if plan.binding!=*binding || plan.expires<=crate::accounts::now() || !mg::append::allowed(&plan)
        || !mg::DESTRUCTIVE_RECOVERY_QUALIFIED {return Err(Error::new("conflict"));}
    if mg::expected_revision(backend,&source,&binding.context)?!=plan.expected_revision
        || plan.dependencies.len()!=43 || mg::dependencies(&mg::images::metadata(&source)?)?!=plan.dependencies {
        return Err(Error::new("conflict"));
    }
    mg::append::check_before(&source,&plan)?;
    mg::images::check(&source,&plan.changes,false)?;
    mg::images::recoverable_size(&source)?;
    a.verify_safety(&plan.safety.as_ref().ok_or_else(||Error::new("conflict"))?.point_id)?;
    let _capacity=service.mcp_exports.capacity.clone().try_acquire_owned().map_err(|_|mcp::busy())?;
    let page_size:i64=source.pragma_query_value(None,"page_size",|r|r.get(0))?;
    // Reserve room for the entire resulting recoverable DB, its WAL and images,
    // including append growth beyond the current committed file's page count.
    let cap=mcp::safety::MAX_COLLECTION_BYTES as i64;
    if page_size<=0 || page_size>cap {return Err(Error::new("storage_unavailable"));}
    let pages=cap.checked_add(page_size-1)
        .map(|n|n/page_size).ok_or_else(||Error::new("storage_unavailable"))?;
    let _snapshot=service.temp.reserve(schema::snapshot_reservation_bytes(pages,page_size)
        .ok_or_else(||Error::new("storage_unavailable"))?)?;
    let _memory=service.temp.reserve(cap as u64*4+mg::MAX_IMAGE_BYTES as u64*4)?;
    let generation=root.stage_collection(a.original.account_id())?;
    let post=Context {account:binding.context.account.clone(),
        publication:a.original.publication_context(generation.name())};
    schema::snapshot(&source,&generation.path)?;
    drop(source);
    let mut staged=schema::open_mcp(&generation.path,true)?;
    staged.pragma_update(None,"max_page_count",cap/page_size)?;
    let post_revision=mg::append::replay(backend,&mut staged,&mut plan,&post)?;
    let usn:i32=staged.query_row("SELECT usn FROM col WHERE id=1",[],|r|r.get(0))?;
    schema::checkpoint(&staged)?;
    staged.pragma_update(None,"journal_mode","DELETE")?;
    if staged.pragma_query_value::<String,_>(None,"journal_mode",|r|r.get(0))?!="delete" {
        return Err(Error::new("storage_unavailable"));
    }
    drop(staged);
    let size=generation.writer()?.metadata()?.len();
    if size>cap as u64 {return Err(Error::too_large(size,cap as u64,"bytes"));}
    generation.set_schema_floor(usn)?;
    generation.durable()?;
    a.recheck(&guard)?;
    mg::promote_safety(&mut plan,a,crate::accounts::now)?;
    plan.post_revision=post_revision;
    let mut op=journal.prepare_publication(binding,id,request,plan,post).map_err(mg::uncertain_error)?;
    struct Publication {service:Arc<Service>,may_have_switched:bool}
    impl Drop for Publication {
        fn drop(&mut self) {if self.may_have_switched {self.service.native_ingress.close();}}
    }
    let mut publication=Publication {service:service.clone(),may_have_switched:false};
    let switched=(|| {
        // Validate the post-context receipt before entering the switch boundary.
        let mut committed=op.clone();committed.status="committed".into();
        let receipt=committed.receipt()?;
        a.recheck(&guard)?;
        generation.activate_notifying(||publication.may_have_switched=true)?;
        Ok(receipt)
    })();
    let receipt=match switched {
        Ok(receipt)=>receipt,
        Err(e)=>{
            if !publication.may_have_switched {let _=journal.status(&mut op,"not_committed");}
            return Err(mg::uncertain_error(e));
        },
    };
    // Successful activation proves the manifest durable. A failed journal
    // update keeps a recoverable prepared fence, without closing admission.
    publication.may_have_switched=false;
    let _=journal.status(&mut op,"committed");
    let _=root.cleanup_collection_generations(a.original.account_id());
    Ok(receipt)
}
