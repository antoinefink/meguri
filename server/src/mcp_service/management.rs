// SPDX-License-Identifier: MIT
//! Native management staging. Copy, scan, diff and serialization happen off the
//! publication barrier. Only bounded target checks and domain writes run on the
//! live collection, in the existing FIFO/publication/state lock order.
use super::*;
use crate::{collection::{mcp::management::{self as mg, journal::{Binding,Journal}},schema},limits::TempReservation,storage::collection::Generation};
use serde_json::{Value,json};
use tokio::sync::OwnedSemaphorePermit;
mod publication;
struct Source {c:rusqlite::Connection,_pin:ReadPin,path:PathBuf,_root:Arc<DataRoot>}
struct Stage {partial:bool,generation:Generation,media_usn:i32,_budget:Vec<TempReservation>,_capacity:OwnedSemaphorePermit,_root:Arc<DataRoot>}

// Only the safety-preview worker uses this mapping: no live change or apply
// intent has been attempted. Admission conflicts, busy and measured limits keep
// their established outcomes; storage causes remain opaque.
fn safety_preview_error(error:Error)->Error {
    match error.code {
        "conflict"|"busy"|"result_too_large"=>error,
        _=>Error::new("safety_unavailable"),
    }
}

fn operation_metadata(receipt:Value)->Result<Value> {
    // Receipt metadata has fixed-size server-owned fields. Effects may contain
    // full readback values; leave those available through get_operation only.
    let mut metadata=serde_json::Map::new();
    let receipt=receipt.as_object().ok_or_else(||Error::new("storage_unavailable"))?;
    for key in ["operation_id","status","committed","action","created_at","retry_until",
        "expected_revision","undo_supported","undo_expires_at","backup_retained","recovery","backup_recovery_required",
        "safety_capture_required","backup_required","recovery_source","requires_full_sync","warning"] {
        if let Some(value)=receipt.get(key) {metadata.insert(key.into(),value.clone());}
    }
    metadata.insert("effects_omitted".into(),json!(true));
    metadata.insert("effects_tool".into(),json!("get_operation"));
    Ok(Value::Object(metadata))
}

impl McpService {
    pub(crate) async fn management(&self,original:oauth::Authority,name:String,args:Value)->Result<Value> {
        mg::validate(&name,&args)?;
        if !original.can_manage() {return Err(Error::new("insufficient_scope"));}
        if matches!(name.as_str(),"apply_changes"|"get_operation"|"list_operations") {
            let write=mg::writes(&name);
            let apply=name=="apply_changes";
            let service=self.service.clone();
            let result=self.execute_scoped(original,write,true,None,move |backend,path,a| {
                publication::check_open(&service)?;
                let binding=Binding {context:a.context.clone(),grant:a.original.grant_id().into()};
                a.check()?;
                let journal=Journal::open(&a.held.root.state().join("mcp-operations.sqlite"))?;
                mg::retire_superseded(&journal,&a.held.root.state().join("mcp-operations.sqlite"),&binding.context)?;
                // Only the backend can prove that request replay was ruled out
                // and no durable intent/commit was attempted. Keep its outcome
                // separate from admission and journal-open errors below.
                if name=="apply_changes" {return Ok(publication::apply(&service,backend,path,a,&journal,&binding,args["plan_id"].as_str().ok_or_else(||Error::new("invalid_input"))?,args["request_id"].as_str().ok_or_else(||Error::new("invalid_input"))?));}
                backend.transaction(path,a,false,|c| {
                    mg::reconcile_current(backend,c,&journal,&binding.context)?;
                    if name=="get_operation" {
                        let mut op=journal.operation(&binding,args["operation_id"].as_str().ok_or_else(||Error::new("invalid_input"))?)?;
                        mg::reconcile_at(backend,c,&journal,&mut op,&binding.context)?;return op.receipt();
                    }
                    // Account-wide recovery above releases only proven fences;
                    // the journal still pages this exact grant and context.
                    let limit=args["limit"].as_u64().unwrap_or(20) as usize;
                    let shape=mcp::tokens::shape(&binding.grant)?;
                    let after=backend.page(args["cursor"].as_str(),&binding.context,"list_operations",&shape)?.map_or(0,|p|p.after);
                    let records=journal.list(&binding,after,limit+1)?;let count=records.len();let mut operations=vec![];
                    let mut page=json!({"operations":[],"next_cursor":null});
                    for (index,(seq,receipt)) in records.into_iter().take(limit).enumerate() {
                        if receipt.is_null() {break;}
                        let cursor=if index+1<count {Some(backend.page_token(&binding.context,"list_operations",&shape,0,seq)?)} else {None};
                        operations.push(receipt);
                        let mut candidate=json!({"operations":&operations,"next_cursor":&cursor});
                        // Measure the actual envelope and cursor. A receipt can
                        // fit get_operation while leaving no room for a list.
                        if serde_json::to_vec(&candidate).map_err(|_|Error::new("storage_unavailable"))?.len()>mcp::MAX_RESULT_BYTES {
                            let receipt=operations.pop().ok_or_else(||Error::new("storage_unavailable"))?;
                            if !operations.is_empty() {break;}
                            operations.push(operation_metadata(receipt)?);
                            candidate=json!({"operations":&operations,"next_cursor":&cursor});
                            Backend::result_json(&candidate)?;
                        }
                        page=candidate;
                    }
                    Ok(page)
                }).map(Ok)
            }).await;
            // Even a queue timeout can precede lookup of a past commit. Preserve
            // the diagnostic phase, but never certify committed=false on apply.
            return if apply {result.map_err(mg::uncertain_error)?} else {result?};
        }
        let supplied_revision=args["expected_revision"].as_str().map(str::to_owned);
        let undo_id=if name=="undo_operation" {args["operation_id"].as_str().map(str::to_owned)} else {None};
        let (action,arguments)=if name=="preview_changes" {(args["action"].as_str().ok_or_else(||Error::new("invalid_input"))?.to_owned(),args["arguments"].clone())}
            else {
                let mut arguments=args;
                arguments.as_object_mut().ok_or_else(||Error::new("invalid_input"))?.remove("expected_revision");
                (name,arguments)
            };
        let append=mg::append::requested(&action,&arguments);
        let targeted=!append && undo_id.is_none() && mg::targeted::eligible(&action,&arguments) && !mg::targeted::mandatory_backup(&action,&arguments);
        let projected=!append && undo_id.is_none() && mg::projection::eligible(&action,&arguments);
        let budget=self.service.temp.clone();let capacity=self.service.mcp_exports.capacity.clone();
        let service=self.service.clone();
        let (source,stage,binding,undo)=self.execute_scoped(original.clone(),false,true,None,move |backend,path,a| {
            publication::check_open(&service)?;
            a.check()?;
            let binding=Binding {context:a.context.clone(),grant:a.original.grant_id().into()};
            let journal_path=a.held.root.state().join("mcp-operations.sqlite");
            let journal=Journal::open(&journal_path)?;
            mg::retire_superseded(&journal,&journal_path,&binding.context)?;
            backend.transaction(path,a,false,|c|mg::reconcile_current(backend,c,&journal,&binding.context))?;
            let undo=if let Some(id)=undo_id {
                let journal=Journal::open(&a.held.root.state().join("mcp-operations.sqlite"))?;
                let mut op=journal.operation(&binding,&id)?;
                backend.transaction(path,a,false,|c|mg::reconcile_at(backend,c,&journal,&mut op,&binding.context))?;
                if op.status!="committed" || op.created+mg::PLAN_SECONDS<=crate::accounts::now() || !mg::images::undoable(&op.plan.changes) {return Err(Error::new("conflict"));}
                Some(op.plan)
            } else {None};
            let capacity=capacity.try_acquire_owned().map_err(|_|mcp::busy())?;
            let pin=a.held.root.pin_collection(path)?;let c=schema::open_mcp(path,false)?;
            c.execute_batch("BEGIN DEFERRED")?;c.query_row("SELECT mod FROM col WHERE id=1",[],|r|r.get::<_,i64>(0))?;
            let metadata=storage::inspect(a.held.root.database())?;
            metadata.busy_timeout(Duration::ZERO)?;
            let media_usn=crate::media::index::cursor(&metadata,a.original.account_id())?;
            drop(metadata);
            // Scoped stages reserve their scratch budget without inspecting
            // or capping the size of unrelated source collection content.
            let targeted_stage=targeted || undo.as_ref().is_some_and(mg::targeted::undo_eligible);
            let partial=projected || targeted_stage;
            let (pages,page_size)=if targeted_stage {(256*1024*1024/4096,4096)} else if projected {(64*1024*1024/4096,4096)} else {
                (c.pragma_query_value(None,"page_count",|r|r.get::<_,i64>(0))?,c.pragma_query_value(None,"page_size",|r|r.get::<_,i64>(0))?)
            };
            let bytes=pages.checked_mul(page_size).filter(|n|*n>0).ok_or_else(||Error::new("storage_unavailable"))? as u64;
            if bytes>mg::MAX_SNAPSHOT_BYTES {return Err(Error::too_large(bytes,mg::MAX_SNAPSHOT_BYTES,"bytes"));}
            let reservation=budget.reserve(schema::snapshot_reservation_bytes(pages,page_size).ok_or_else(||Error::new("storage_unavailable"))?)?;
            let memory=budget.reserve(bytes*4+mg::MAX_IMAGE_BYTES as u64*4)?;
            let root=a.held.root.clone();let generation=root.stage_collection(a.original.account_id())?;
            generation.writer()?;
            Ok((Source {c,_pin:pin,path:path.into(),_root:root.clone()},Stage {partial,generation,media_usn,_budget:vec![reservation,memory],_capacity:capacity,_root:root},binding,undo))
        }).await?;
        let backend=self.backend.clone();
        let (mut plan,stage,path)=tokio::task::spawn_blocking(move ||->Result<_> {
            let mut source=source;
            if let Some(revision)=supplied_revision {
                if mg::expected_revision(&backend,&source.c,&binding.context)?!=revision {return Err(mg::collection_revision_conflict());}
            }
            let undo_dependencies=if let Some(old)=undo.as_ref().filter(|old|mg::targeted::undo_eligible(old)) {Some(mg::targeted::stage_undo(&mut source.c,&stage.generation.path,old)?)}else{None};
            let targeted_dependencies=if targeted {Some(mg::targeted::stage(&mut source.c,&stage.generation.path,&action,&arguments,Runtime.now_millis()?)?)}else{None};
            if targeted || undo_dependencies.is_some() {} else if projected {mg::projection::stage(&mut source.c,&stage.generation.path,&arguments)?;}
            else {schema::snapshot(&source.c,&stage.generation.path)?;}
            let path=source.path.clone();drop(source);
            let mut c=schema::open_mcp(&stage.generation.path,true)?;
            if undo_dependencies.is_none() {if let Some(old)=&undo {
                if !mg::targeted::check_undo(&c,old)? && mg::dependencies(&mg::images::metadata(&c)?)?!=old.dependencies {return Err(Error::new("conflict"));}
            }}
            let plan=if let Some(dependencies)=undo_dependencies {mg::targeted::prepare_undo(&backend,&mut c,binding,arguments,undo.ok_or_else(||Error::new("conflict"))?,dependencies,&Runtime)?}
                else if let Some(dependencies)=targeted_dependencies {mg::targeted::prepare(&backend,&mut c,binding,action,arguments,dependencies,&Runtime)?}
                else if projected {mg::projection::prepare(&backend,&mut c,binding,action,arguments,&Runtime)?}
                else {mg::prepare(&backend,&mut c,binding,action,arguments,undo.map(|p|p.changes),&Runtime)?};
            drop(c);Ok((plan,stage,path))
        }).await.map_err(|_|Error::new("storage_unavailable"))??;
        // The private executor has rolled back and its connection is closed.
        // Media work is acquired with no queue/publication/writer ownership and
        // retained by the blocking worker through capture and cancellation.
        if mg::images::structural(&plan.changes) && !mg::append::allowed(&plan) {return Err(Error::new("conflict"));}
        if plan.destructive() {
            // A trusted projection is never a collection recovery image.
            // Refuse before capture, retention or any backup claim.
            if stage.partial {return Err(Error::new("conflict"));}
            if !mg::DESTRUCTIVE_RECOVERY_QUALIFIED {return Err(Error::new("conflict"));}
            let barrier=self.service.mcp_publication_barrier(&original).await?;
            let media_work=barrier.media_work().await;
            let budget=self.service.temp.clone();
            plan=tokio::task::spawn_blocking(move ||->Result<_> {
                let _media_work=media_work;
                let file=stage.generation.writer()?;
                use std::io::Read;
                let size=file.metadata()?.len();
                if size>mcp::safety::MAX_COLLECTION_BYTES as u64 {
                    return Err(Error::too_large(size,mcp::safety::MAX_COLLECTION_BYTES as u64,"bytes"));
                }
                let reservation=mcp::safety::reserve_preview(&budget,size)?;
                let mut bytes=Vec::new();
                file.take(mcp::safety::MAX_COLLECTION_BYTES as u64+1).read_to_end(&mut bytes)?;
                if bytes.is_empty() {return Err(Error::new("storage_unavailable"));}
                if bytes.len()>mcp::safety::MAX_COLLECTION_BYTES {
                    return Err(Error::too_large(bytes.len() as u64,mcp::safety::MAX_COLLECTION_BYTES as u64,"bytes"));
                }
                let root=&stage._root;let ctx=&plan.binding.context;
                let point=mcp::safety::capture_reserved_preview(root,&ctx.account,&ctx.publication,&bytes,stage.media_usn,&reservation)?;
                let expires=mcp::safety::expires(root,&ctx.account,&point)?;
                plan.safety=Some(mg::journal::SafetyPoint {point_id:point,expires});
                // Generation cleanup must finish outside final admission.
                drop(stage);
                Ok(plan)
            }).await.map_err(|_|Error::new("safety_unavailable"))?.map_err(safety_preview_error)?;
        } else {
            tokio::task::spawn_blocking(move ||drop(stage)).await
                .map_err(|_|Error::new("storage_unavailable"))?;
        }
        let service=self.service.clone();
        self.execute_scoped(original,false,true,None,move |backend,current,a| {
            publication::check_open(&service)?;
            if path!=current || plan.binding.context!=a.context {return Err(Error::new("conflict"));}
            let journal=Journal::open(&a.held.root.state().join("mcp-operations.sqlite"))?;
            backend.transaction(current,a,false,|c| {
                if mg::expected_revision(backend,c,&a.context)?!=plan.expected_revision {return Err(Error::new("conflict"));}
                mg::projection::check_plan(c,&plan)?;
                if mg::append::requested(&plan.action,&plan.arguments) {mg::append::check_before(c,&plan)?;}
                // Targeted membership and raw dependency hashing were bound
                // on the pinned source off-barrier. Revision fences concurrent
                // supported writers here; apply rechecks full identity under
                // its live writer before replaying any effects.
                mg::images::check(c,&plan.changes,false)?;
                if plan.destructive() {
                    use mcp::Authority as _;
                    a.verify_safety(&plan.safety.as_ref().ok_or_else(||Error::new("conflict"))?.point_id)?;
                }
                a.check()?;
                if plan.expires<=crate::accounts::now() {return Err(Error::new("conflict"));}
                let id=journal.insert_plan(&plan)?;
                plan.preview(&id)
            })
        }).await
    }
}

#[cfg(test)]
mod admission_regressions {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn safety_preview_mapping_keeps_conflicts_busy_and_limits_and_erases_storage_causes() {
        for error in [mg::collection_revision_conflict(),mcp::busy().with_mcp_detail(Detail::PublicationGate),
            Error::too_large(225,200,"bytes")] {
            assert_eq!(safety_preview_error(error.clone()),error);
        }
        for error in [Error::new("safety_unavailable"),Error::new("safety_conflict"),
            Error::from(rusqlite::Error::InvalidQuery),
            Error::from(std::io::Error::other("generated private backup path"))
                .with_mcp_detail(Detail::CollectionStorage)] {
            assert_eq!(safety_preview_error(error),Error::new("safety_unavailable"));
        }
    }

    async fn fixture()->(tempfile::TempDir,Arc<Service>,oauth::Authority) {
        fixture_with_temp(2*1024*1024*1024).await
    }
    async fn fixture_with_temp(temp_bytes:u64)->(tempfile::TempDir,Arc<Service>,oauth::Authority) {
        let dir=tempfile::tempdir().unwrap();let origin="https://generated-retry.example.test";
        let mut root=DataRoot::acquire(&dir.path().join("owner"),true).unwrap();root.init().unwrap();
        let setup=std::fs::read_to_string(root.setup_file()).unwrap().trim().to_owned();
        let mut config=crate::Config::new(origin,"127.0.0.1:0".parse().unwrap()).unwrap();
        config.temp_bytes=std::num::NonZeroU64::new(temp_bytes).unwrap();
        let service=Service::open(root,config).await.unwrap();
        let ip="127.0.0.1".parse().unwrap();
        service.claim(ip,"setup",setup,"generated.admin","generated retry password".into()).await.unwrap();
        let (_,session)=service.browser_login(ip,"generated.admin","generated retry password".into()).await.unwrap();
        let browser=service.browser_authority(&session).await.unwrap();
        let verifier=crypto::random_token().unwrap();
        let challenge=base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD,crypto::digest(verifier.as_bytes()));
        let p:BTreeMap<String,String>=[("response_type","code".into()),("client_id","https://chatgpt.com/oauth/client.json".into()),
            ("redirect_uri","https://chatgpt.com/connector_platform_oauth_redirect".into()),("resource",format!("{origin}/mcp")),
            ("scope","collection:read collection:write collection:manage".into()),("code_challenge_method","S256".into()),("code_challenge",challenge)]
            .into_iter().map(|(k,v)|(k.into(),v)).collect();
        let redirect=service.oauth_begin(oauth::Authorization::parse(origin,&p).unwrap()).await.unwrap();
        let handle=redirect.split_once("#request=").unwrap().1;
        service.oauth_consent_read(browser.clone(),handle).await.unwrap();
        let redirect=service.oauth_consent_decide(browser,handle,"manage").await.unwrap();
        let code=url::Url::parse(&redirect).unwrap().query_pairs().find(|(k,_)|k=="code").unwrap().1.into_owned();
        let p=[("grant_type","authorization_code".into()),("client_id","https://chatgpt.com/oauth/client.json".into()),
            ("code",code),("code_verifier",verifier),("resource",format!("{origin}/mcp"))].into_iter().map(|(k,v)|(k.into(),v)).collect();
        let token=serde_json::to_value(service.oauth_token(p).await.unwrap()).unwrap()["access_token"].as_str().unwrap().to_owned();
        let a=service.mcp_authority(&token,true).await.unwrap();
        (dir,service,a)
    }

    #[tokio::test]
    async fn oversized_list_receipt_projects_metadata_and_cursor_reaches_following_small_receipt() {
        let (_dir,service,a)=fixture().await;let root=service.metadata.owner();
        let path=root.collection_path(a.account_id()).unwrap();let c=schema::open_mcp(&path,false).unwrap();
        let binding=Binding {context:Context {account:a.account_id().into(),publication:a.publication_context(path.parent().unwrap().file_name().unwrap().to_str().unwrap())},grant:a.grant_id().into()};
        let backend=Backend::new(service.mcp_key);let revision=mg::expected_revision(&backend,&c,&binding.context).unwrap();drop(c);
        let plan=mg::journal::Plan {binding:binding.clone(),action:"generated-list-fixture".into(),arguments:json!({}),
            expected_revision:revision.clone(),post_revision:revision,tape:mg::Tape {now:1,random:vec![],positions:vec![]},changes:vec![],
            result:json!({"generated_readback":""}),expires:crate::accounts::now()+600,dependencies:String::new(),undo:None,safety:None};
        let journal=Journal::open(&root.state().join("mcp-operations.sqlite")).unwrap();
        let id=journal.insert_plan(&plan).unwrap();
        let mut large=journal.complete_noop(&binding,&id,"generated-large-list",plan.clone()).unwrap();
        // Generate a valid individual receipt at the byte cap: even the list
        // envelope alone cannot fit, and a following row also needs a cursor.
        let padding=mcp::MAX_RESULT_BYTES-Backend::result_json(&large.receipt().unwrap()).unwrap().len();
        large.plan.result["generated_readback"]=json!("x".repeat(padding));
        journal.status(&mut large,"committed").unwrap();
        let full=large.receipt().unwrap();
        assert_eq!(Backend::result_json(&full).unwrap().len(),mcp::MAX_RESULT_BYTES);
        // Projection must also preserve uncertain outcomes without certifying
        // that an ambiguous write did not commit.
        for (status,committed) in [("prepared",Value::Null),("indeterminate",Value::Null),("not_committed",json!(false)),("committed",json!(true))] {
            let mut receipt=full.clone();receipt["status"]=json!(status);receipt["committed"]=committed.clone();
            let metadata=operation_metadata(receipt).unwrap();
            assert_eq!(metadata["status"],status);assert_eq!(metadata["committed"],committed);
            assert_eq!(metadata["operation_id"],full["operation_id"]);
            for key in ["undo_supported","undo_expires_at","backup_retained","recovery",
                "backup_recovery_required","safety_capture_required","backup_required","recovery_source"] {
                assert_eq!(metadata[key],full[key]);
            }
        }
        let id=journal.insert_plan(&plan).unwrap();
        let small=journal.complete_noop(&binding,&id,"generated-small-list",plan).unwrap().receipt().unwrap();drop(journal);
        let bridge=McpService::new(service);
        for args in [json!({"limit":1}),json!({})] {
            let first=bridge.management(a.clone(),"list_operations".into(),args.clone()).await.unwrap();
            assert!(Backend::result_json(&first).unwrap().len()<=mcp::MAX_RESULT_BYTES);
            assert_eq!(first["operations"].as_array().unwrap().len(),1);
            let metadata=&first["operations"][0];
            assert_eq!(metadata["operation_id"],full["operation_id"]);
            assert_eq!(metadata["status"],"committed");assert_eq!(metadata["committed"],true);
            assert_eq!(metadata["expected_revision"],full["expected_revision"]);
            assert!(metadata.get("effects").is_none());assert_eq!(metadata["effects_omitted"],true);
            assert_eq!(metadata["effects_tool"],"get_operation");assert!(first["next_cursor"].is_string());
            let mut next_args=args;next_args["cursor"]=first["next_cursor"].clone();
            let next=bridge.management(a.clone(),"list_operations".into(),next_args).await.unwrap();
            assert_eq!(next["operations"],json!([&small]));assert!(next["next_cursor"].is_null());
            assert!(Backend::result_json(&next).unwrap().len()<=mcp::MAX_RESULT_BYTES);
        }
        assert_eq!(bridge.management(a,"get_operation".into(),json!({"operation_id":full["operation_id"]})).await.unwrap(),full);
    }

    #[tokio::test]
    async fn lost_apply_response_queue_timeout_and_gate_busy_never_certify_no_commit() {
        let (_dir,service,a)=fixture().await;let root=service.metadata.owner();
        let path=root.collection_path(a.account_id()).unwrap();let c=schema::open_mcp(&path,false).unwrap();
        let binding=Binding {context:Context {account:a.account_id().into(),publication:a.publication_context(path.parent().unwrap().file_name().unwrap().to_str().unwrap())},grant:a.grant_id().into()};
        let backend=Backend::new(service.mcp_key);let revision=mg::expected_revision(&backend,&c,&binding.context).unwrap();drop(c);
        // A terminal no-op models an acknowledged COMMIT whose response was lost.
        let plan=mg::journal::Plan {binding:binding.clone(),action:"generated-queue-fixture".into(),arguments:json!({}),
            expected_revision:revision.clone(),post_revision:revision,tape:mg::Tape {now:1,random:vec![],positions:vec![]},changes:vec![],
            result:json!({"changed":0,"unchanged":1,"affected":[],"counts":{},"losses":[],"readback":{}}),
            expires:crate::accounts::now()+600,dependencies:String::new(),undo:None,safety:None};
        let journal=Journal::open(&root.state().join("mcp-operations.sqlite")).unwrap();let id=journal.insert_plan(&plan).unwrap();
        let receipt=journal.complete_noop(&binding,&id,"lost-response",plan).unwrap().receipt().unwrap();drop(journal);
        let args=json!({"plan_id":id,"request_id":"lost-response"});let bridge=McpService::new(service.clone());
        let gate=service.mcp_publication_barrier(&a).await.unwrap();let queue=gate.enter_mcp().await;
        let error=bridge.management(a.clone(),"apply_changes".into(),args.clone()).await.unwrap_err();
        assert_eq!(error.code,"storage_unavailable");assert_eq!(error.mcp_detail,Some(Detail::McpQueue));drop(queue);
        let publication=gate.enter().await;
        let error=bridge.management(a.clone(),"apply_changes".into(),args.clone()).await.unwrap_err();
        assert_eq!(error.code,"storage_unavailable");assert_eq!(error.mcp_detail,Some(Detail::PublicationGate));drop(publication);
        assert_eq!(bridge.management(a,"apply_changes".into(),args).await.unwrap(),receipt);
    }

    #[tokio::test]
    async fn named_and_generic_previews_capture_revision_and_refuse_stale_apply() {
        let (_dir,service,a)=fixture().await;let root=service.metadata.owner();
        let path=root.collection_path(a.account_id()).unwrap();let bridge=McpService::new(service);
        for generic in [false,true] {
            let name=if generic {"preview_changes"} else {"create_deck"};
            let arguments=json!({"name":if generic {"Generated generic deck"} else {"Generated named deck"}});
            let args=if generic {json!({"action":"create_deck","arguments":arguments})} else {arguments};
            let c=schema::open_mcp(&path,false).unwrap();
            let before:i64=c.query_row("SELECT count(*) FROM decks",[],|r|r.get(0)).unwrap();drop(c);
            let preview=bridge.management(a.clone(),name.into(),args.clone()).await.unwrap();
            assert_eq!(preview["status"],"preview");assert_eq!(preview["expected_revision"].as_str().unwrap().len(),43);
            let c=schema::open_mcp(&path,true).unwrap();
            assert_eq!(c.query_row("SELECT count(*) FROM decks",[],|r|r.get::<_,i64>(0)).unwrap(),before);
            c.execute("UPDATE col SET mod=mod+1,usn=usn+1",[]).unwrap();drop(c);
            let mut explicit=args.clone();explicit["expected_revision"]=preview["expected_revision"].clone();
            assert_eq!(bridge.management(a.clone(),name.into(),explicit).await.unwrap_err().code,"conflict");
            let apply=json!({"plan_id":preview["plan_id"],"request_id":format!("generated-stale-{generic}")});
            assert_eq!(bridge.management(a.clone(),"apply_changes".into(),apply.clone()).await.unwrap_err().code,"conflict");
            let journal=Journal::open(&root.state().join("mcp-operations.sqlite")).unwrap();
            let binding=Binding {context:Context {account:a.account_id().into(),publication:a.publication_context(path.parent().unwrap().file_name().unwrap().to_str().unwrap())},grant:a.grant_id().into()};
            assert!(journal.replay(&binding,apply["request_id"].as_str().unwrap()).unwrap().is_none());drop(journal);
            let fresh=bridge.management(a.clone(),name.into(),args.clone()).await.unwrap();
            let mut explicit=args;explicit["expected_revision"]=fresh["expected_revision"].clone();
            let matching=bridge.management(a.clone(),name.into(),explicit).await.unwrap();
            assert_eq!(matching["expected_revision"],fresh["expected_revision"]);
            let receipt=bridge.management(a.clone(),"apply_changes".into(),json!({"plan_id":fresh["plan_id"],"request_id":format!("generated-fresh-{generic}")})).await.unwrap();
            assert_eq!(receipt["status"],"committed");
            let c=schema::open_mcp(&path,false).unwrap();
            assert_eq!(c.query_row("SELECT count(*) FROM decks",[],|r|r.get::<_,i64>(0)).unwrap(),before+1);
        }
    }

    #[tokio::test]
    async fn fresh_apply_busy_is_retryable_only_after_receipt_lookup_and_replay_stays_first() {
        let (_dir,service,a)=fixture().await;let root=service.metadata.owner();
        let path=root.collection_path(a.account_id()).unwrap();let bridge=McpService::new(service);
        let preview=bridge.management(a.clone(),"create_deck".into(),json!({"name":"Generated busy deck"})).await.unwrap();
        let args=json!({"plan_id":preview["plan_id"],"request_id":"generated-safe-busy"});
        let lock=schema::open_mcp(&path,true).unwrap();lock.execute_batch("BEGIN IMMEDIATE").unwrap();
        let error=bridge.management(a.clone(),"apply_changes".into(),args.clone()).await.unwrap_err();
        assert_eq!(error.code,"busy");assert_eq!(error.mcp_detail,Some(Detail::SqliteAccessBusy));
        lock.execute_batch("ROLLBACK").unwrap();
        let receipt=bridge.management(a.clone(),"apply_changes".into(),args.clone()).await.unwrap();
        assert_eq!(receipt["status"],"committed");
        lock.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert_eq!(bridge.management(a,"apply_changes".into(),args).await.unwrap(),receipt);
        lock.execute_batch("ROLLBACK").unwrap();
    }
    #[tokio::test]
    async fn small_destructive_preview_and_apply_fit_one_gib_without_leaking_budget() {
        use meguri_model::proto::{ProtoBlob,notetype::{NotetypeConfig,FieldConfig,TemplateConfig}};
        let (_dir,service,a)=fixture_with_temp(1024*1024*1024).await;
        let root=service.metadata.owner();let path=root.collection_path(a.account_id()).unwrap();
        let c=schema::open_mcp(&path,true).unwrap();
        c.execute("INSERT INTO notetypes VALUES(10,'Generated',0,0,?1)",[ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned()]).unwrap();
        c.execute("INSERT INTO fields VALUES(10,0,'Generated',?1)",[ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();
        c.execute("INSERT INTO templates VALUES(10,0,'Generated',0,0,?1)",[ProtoBlob::new(TemplateConfig::default()).to_bytes().into_owned()]).unwrap();
        c.execute_batch("INSERT INTO notes VALUES(1,'generated-note',10,0,0,' Generated ','generated',0,0,0,''); INSERT INTO cards VALUES(1,1,1,0,0,0,0,0,1,0,0,0,0,0,0,0,0,'');").unwrap();
        drop(c);
        let bridge=McpService::new(service.clone());
        let preview=bridge.management(a.clone(),"manage_tags".into(),json!({"search":{"search":"cid:1"},"mode":"remove","tags":["Generated"]})).await.unwrap();
        assert_eq!(preview["status"],"preview");assert_eq!(preview["backup_required"],true);
        assert_eq!(service.temp.used(),0);
        let receipt=bridge.management(a,"apply_changes".into(),json!({"plan_id":preview["plan_id"],"request_id":"generated-small-safety"})).await.unwrap();
        assert_eq!(receipt["status"],"committed");assert_eq!(service.temp.used(),0);
        let c=schema::open_mcp(&path,false).unwrap();
        assert_eq!(c.query_row("SELECT tags FROM notes WHERE id=1",[],|r|r.get::<_,String>(0)).unwrap(),"");
    }

    #[tokio::test]
    async fn safety_reservation_and_capture_failures_leave_collection_and_plan_journal_unchanged() {
        use meguri_model::proto::{ProtoBlob,notetype::{NotetypeConfig,FieldConfig,TemplateConfig}};
        for capture_failure in [false,true] {
            let (_dir,service,a)=fixture_with_temp(if capture_failure {1024*1024*1024} else {256*1024*1024}).await;
            let root=service.metadata.owner();let path=root.collection_path(a.account_id()).unwrap();
            let c=schema::open_mcp(&path,true).unwrap();
            c.execute("INSERT INTO notetypes VALUES(10,'Generated',0,0,?1)",[ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned()]).unwrap();
            c.execute("INSERT INTO fields VALUES(10,0,'Generated',?1)",[ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();
            c.execute("INSERT INTO templates VALUES(10,0,'Generated',0,0,?1)",[ProtoBlob::new(TemplateConfig::default()).to_bytes().into_owned()]).unwrap();
            c.execute_batch("INSERT INTO notes VALUES(1,'generated-note',10,0,0,' Generated ','generated',0,0,0,''); INSERT INTO cards VALUES(1,1,1,0,0,0,0,0,1,0,0,0,0,0,0,0,0,'');").unwrap();
            let before=mcp::tokens::shape(&mg::images::capture(&c).unwrap()).unwrap();drop(c);
            if capture_failure {
                let directory=root.stores(a.account_id()).unwrap().directory.join("mcp-safety");
                std::fs::create_dir(&directory).unwrap();
                std::fs::create_dir(directory.join("safety.sqlite")).unwrap();
            }
            let bridge=McpService::new(service.clone());
            let error=bridge.management(a.clone(),"manage_tags".into(),json!({"search":{"search":"cid:1"},"mode":"remove","tags":["Generated"]})).await.unwrap_err();
            assert_eq!(error,Error::new("safety_unavailable"));assert_eq!(service.temp.used(),0);
            let c=schema::open_mcp(&path,false).unwrap();
            assert_eq!(mcp::tokens::shape(&mg::images::capture(&c).unwrap()).unwrap(),before);drop(c);
            let operations=bridge.management(a,"list_operations".into(),json!({})).await.unwrap();
            assert_eq!(operations["operations"],json!([]));
            let journal=rusqlite::Connection::open(root.state().join("mcp-operations.sqlite")).unwrap();
            assert_eq!(journal.query_row("SELECT count(*) FROM mcp_plans",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        }
    }

    #[tokio::test]
    async fn safety_expiry_lookup_failure_uses_the_preview_error_mapping() {
        let (_dir,service,a)=fixture().await;let root=service.metadata.owner();
        let error=mcp::safety::expires(&root,a.account_id(),"generated-missing-point").unwrap_err();
        assert_eq!(safety_preview_error(error),Error::new("safety_unavailable"));
        assert_eq!(service.temp.used(),0);
    }

}
