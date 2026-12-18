// SPDX-License-Identifier: MIT
//! Generated disposable OAuth accounts, private collections and the production
//! dispatcher. No private collection, hosted endpoint or oracle is involved.
use super::*;
use crate::collection::mcp::management::{self as mg,journal::{Binding,Journal}};
use crate::mcp_transport::{self as transport,Backend as _,ToolCall,ToolOutput,DispatchFailure,ToolFailure};
use serde_json::{Value,json};
use std::{collections::BTreeMap};
const ORIGIN:&str="https://generated-management.example.test";
struct Fixture {_dir:tempfile::TempDir,service:Arc<Service>,browser:crate::accounts::BrowserAuthority,token:String,path:PathBuf}
impl Fixture {
    async fn new(manage:bool)->Self {
        let dir=tempfile::tempdir().unwrap();let mut root=DataRoot::acquire(&dir.path().join("owner"),true).unwrap();root.init().unwrap();
        let setup=std::fs::read_to_string(root.setup_file()).unwrap().trim().to_owned();
        let service=Service::open(root,crate::Config::new(ORIGIN,"127.0.0.1:0".parse().unwrap()).unwrap()).await.unwrap();
        let ip="127.0.0.1".parse().unwrap();service.claim(ip,"setup",setup,"generated.admin","generated management password".into()).await.unwrap();
        let (_,session)=service.browser_login(ip,"generated.admin","generated management password".into()).await.unwrap();
        let browser=service.browser_authority(&session).await.unwrap();
        let token=grant(&service,&browser,manage).await;
        let authority=service.mcp_authority(&token,true).await.unwrap();let path=service.metadata.owner().collection_path(authority.account_id()).unwrap();
        let c=crate::collection::schema::open(&path,true).unwrap();
        c.execute_batch("INSERT INTO notes VALUES(1,'generated-note',10,0,0,'','generated content',0,0,0,'opaque-note'); INSERT INTO cards VALUES(1,1,1,0,0,0,0,0,1,0,0,0,0,0,0,0,0,'opaque-card'); INSERT INTO revlog VALUES(1,1,0,3,7,3,2500,100,1); ALTER TABLE cards ADD COLUMN future BLOB DEFAULT X'00FF';").unwrap();
        Self {_dir:dir,service,browser,token,path}
    }
    async fn call(&self,name:&str,args:Value)->std::result::Result<Value,DispatchFailure> {
        let a=self.service.mcp_authority(&self.token,false).await.unwrap();
        let call=transport::inputs::parse(name,args.as_object().unwrap().clone()).unwrap();assert_eq!(call.access(),transport::Access::Manage);
        let out=McpService::new(self.service.clone()).dispatch(a,call).await?;
        match out {ToolOutput::Management(v)=>Ok(v),_=>panic!("management must have one bounded object result")}
    }
    async fn seed_committed_flag_change(&self)->(String,String) {
        let original=self.service.mcp_authority(&self.token,true).await.unwrap();
        let path=self.path.clone();let root=self.service.metadata.owner();let ctx=Context {account:original.account_id().into(),publication:original.publication_context(path.parent().unwrap().file_name().unwrap().to_str().unwrap())};
        let binding=Binding {context:ctx.clone(),grant:original.grant_id().into()};
        let c=crate::collection::schema::open(&path,true).unwrap();let backend=Backend::new(self.service.mcp_key);
        let before=mg::images::capture(&c).unwrap();let expected=mg::expected_revision(&backend,&c,&ctx).unwrap();
        c.execute_batch("BEGIN IMMEDIATE").unwrap();
        let now=Runtime.now_millis().unwrap();c.execute("UPDATE cards SET flags=4,mod=?1,usn=(SELECT usn FROM col) WHERE id=1",[now/1000]).unwrap();
        c.execute("UPDATE col SET mod=max(mod+1,?1),usn=usn+1",[now]).unwrap();c.execute_batch("COMMIT").unwrap();
        let after=mg::images::capture(&c).unwrap();let changes=mg::images::diff(&before,&after).unwrap();
        let plan=mg::journal::Plan {binding:binding.clone(),action:"set_card_flags".into(),arguments:json!({"fixture":"generated"}),expected_revision:expected,post_revision:mg::expected_revision(&backend,&c,&ctx).unwrap(),tape:mg::Tape {now,random:vec![],positions:vec![]},changes,result:json!({"changed":1,"unchanged":0,"affected":["1"],"counts":{"cards":1},"losses":[],"readback":{"flags":4}}),expires:crate::accounts::now()+600,dependencies:mg::dependencies(&before).unwrap(),undo:None};
        let j=Journal::open(&root.state().join("mcp-operations.sqlite")).unwrap();let id=j.insert_plan(&plan).unwrap();let mut op=j.prepare(&binding,&id,"generated-original",plan).unwrap();j.status(&mut op,"committed").unwrap();(id,op.operation_id)
    }
}
async fn grant(service:&Arc<Service>,browser:&crate::accounts::BrowserAuthority,manage:bool)->String {
    let verifier=crypto::random_token().unwrap();
    let challenge=base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD,crypto::digest(verifier.as_bytes()));
    let p:BTreeMap<String,String>=[("response_type","code".into()),("client_id","https://chatgpt.com/oauth/client.json".into()),("redirect_uri","https://chatgpt.com/connector_platform_oauth_redirect".into()),("resource",format!("{ORIGIN}/mcp")),("scope",if manage {"collection:read collection:write collection:manage"} else {"collection:read collection:write"}.into()),("code_challenge_method","S256".into()),("code_challenge",challenge)].into_iter().map(|(k,v)|(k.into(),v)).collect();
    let redirect=service.oauth_begin(oauth::Authorization::parse(ORIGIN,&p).unwrap()).await.unwrap();let handle=redirect.split_once("#request=").unwrap().1;
    service.oauth_consent_read(browser.clone(),handle).await.unwrap();
    let redirect=service.oauth_consent_decide(browser.clone(),handle,if manage {"manage"} else {"read_write"}).await.unwrap();
    let code=url::Url::parse(&redirect).unwrap().query_pairs().find(|(k,_)|k=="code").unwrap().1.into_owned();
    let p=[("grant_type","authorization_code".into()),("client_id","https://chatgpt.com/oauth/client.json".into()),("code",code),("code_verifier",verifier),("resource",format!("{ORIGIN}/mcp"))].into_iter().map(|(k,v)|(k.into(),v)).collect();
    serde_json::to_value(service.oauth_token(p).await.unwrap()).unwrap()["access_token"].as_str().unwrap().to_owned()
}
#[tokio::test]
async fn production_dispatcher_previews_compensates_replays_and_keeps_history_and_opaque_columns() {
    let f=Fixture::new(true).await;let (_,operation)=f.seed_committed_flag_change().await;
    let before=crate::collection::schema::open(&f.path,false).unwrap().query_row("SELECT mod,usn FROM col",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).unwrap();
    let preview=f.call("undo_operation",json!({"operation_id":operation})).await.ok().unwrap();assert_eq!(preview["status"],"preview");assert_eq!(preview["effects"]["changed"],1);
    let c=crate::collection::schema::open(&f.path,false).unwrap();assert_eq!(c.query_row("SELECT flags FROM cards",[],|r|r.get::<_,i64>(0)).unwrap(),4);assert_eq!(c.query_row("SELECT mod,usn FROM col",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).unwrap(),before);drop(c);
    let args=json!({"plan_id":preview["plan_id"],"request_id":"generated-undo"});
    let receipt=f.call("apply_changes",args.clone()).await.ok().unwrap();assert_eq!(receipt["status"],"committed");
    assert_eq!(f.call("apply_changes",args).await.ok().unwrap(),receipt);
    let c=crate::collection::schema::open(&f.path,false).unwrap();let flags:(i64,String,Vec<u8>)=c.query_row("SELECT flags,data,future FROM cards",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();assert_eq!(flags,(0,"opaque-card".into(),vec![0,255]));assert_eq!(c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    assert_eq!(f.call("get_operation",json!({"operation_id":receipt["operation_id"]})).await.ok().unwrap(),receipt);
    let list=f.call("list_operations",json!({"limit":1})).await.ok().unwrap();assert_eq!(list["operations"].as_array().unwrap().len(),1);assert!(list["next_cursor"].is_string());
    let next=f.call("list_operations",json!({"limit":1,"cursor":list["next_cursor"]})).await.ok().unwrap();assert_eq!(next["operations"][0]["operation_id"],receipt["operation_id"]);assert!(next["next_cursor"].is_null());
    let other=grant(&f.service,&f.browser,true).await;let authority=f.service.mcp_authority(&other,false).await.unwrap();let bridge=McpService::new(f.service.clone());
    let result=bridge.dispatch(authority,ToolCall::Management {name:"get_operation".into(),arguments:json!({"operation_id":receipt["operation_id"]})}).await;
    assert!(matches!(result,Err(DispatchFailure::Tool(ToolFailure::NotFound))));
}
#[tokio::test]
async fn management_requires_managed_grant_at_dispatch_and_rechecks_revocation() {
    let f=Fixture::new(false).await;
    assert!(matches!(f.call("list_operations",json!({})).await,Err(DispatchFailure::Challenge(_))));
    let managed=grant(&f.service,&f.browser,true).await;let a=f.service.mcp_authority(&managed,true).await.unwrap();assert!(a.can_manage());
    let bridge=McpService::new(f.service.clone());let call=ToolCall::Management {name:"list_operations".into(),arguments:json!({})};
    assert!(bridge.dispatch(a.clone(),call.clone()).await.is_ok());
    f.service.oauth_revoke(f.browser.clone(),a.grant_id().into()).await.unwrap();
    assert!(matches!(bridge.dispatch(a,call).await,Err(DispatchFailure::Challenge(_))));
}

#[tokio::test]
async fn production_dispatcher_refuses_stale_plan_without_changing_history_or_claiming_backup() {
    let f=Fixture::new(true).await;let (_,operation)=f.seed_committed_flag_change().await;
    let preview=f.call("undo_operation",json!({"operation_id":operation})).await.ok().unwrap();
    assert!(preview["expected_revision"].is_string());assert_eq!(preview["backup_retained"],false);
    let c=crate::collection::schema::open(&f.path,true).unwrap();
    // Equal row count and an unchanged col stamp cannot hide a replaced target.
    c.execute("UPDATE cards SET flags=7 WHERE id=1",[]).unwrap();
    let before=mg::images::capture(&c).unwrap();let before=mcp::tokens::shape(&before).unwrap();
    let result=f.call("apply_changes",json!({"plan_id":preview["plan_id"],"request_id":"generated-stale"})).await;
    assert!(matches!(result,Err(DispatchFailure::Tool(ToolFailure::Conflict))));
    assert_eq!(mcp::tokens::shape(&mg::images::capture(&c).unwrap()).unwrap(),before);
}

#[tokio::test]
async fn production_dispatcher_pending_journal_fences_native_and_legacy_mcp_writes_until_inspected() {
    let f=Fixture::new(true).await;let (_,operation)=f.seed_committed_flag_change().await;
    let root=f.service.metadata.owner();let path=root.state().join("mcp-operations.sqlite");
    let j=Journal::open(&path).unwrap();
    // Model a process dying after collection COMMIT but before status publication.
    let c=crate::storage::inspect(root.database()).unwrap();
    let mut journal=rusqlite::Connection::open(&path).unwrap();let tx=journal.transaction().unwrap();
    let raw:String=tx.query_row("SELECT body FROM mcp_operations WHERE id=?1",[&operation],|r|r.get(0)).unwrap();
    let mut op:mg::journal::Operation=serde_json::from_str(&raw).unwrap();op.status="prepared".into();
    tx.execute("UPDATE mcp_operations SET body=?2,status='prepared' WHERE id=?1",rusqlite::params![operation,serde_json::to_string(&op).unwrap()]).unwrap();tx.commit().unwrap();drop(journal);drop(j);
    assert!(mg::journal::check_metadata(&c,&op.plan.binding.context.account).is_err());
    let bridge=McpService::new(f.service.clone());let a=f.service.mcp_authority(&f.token,true).await.unwrap();
    let rejected=bridge.create_note(a,mcp::CreateInput {deck_id:"1".into(),note_type_id:"10".into(),fields:mcp::Fields(BTreeMap::new()),tags:None}).await;
    assert_eq!(rejected.err().unwrap().code,"storage_unavailable");
    let recovered=f.call("get_operation",json!({"operation_id":operation})).await.ok().unwrap();assert_eq!(recovered["status"],"committed");
    mg::journal::check_metadata(&c,&op.plan.binding.context.account).unwrap();
}
