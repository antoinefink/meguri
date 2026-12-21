// SPDX-License-Identifier: MIT
//! Generated disposable OAuth accounts, private collections and the production
//! dispatcher. No private collection, hosted endpoint or oracle is involved.
mod startup;
mod collection_scale;
mod delete_notes;
mod append_fields;
use super::*;
use crate::collection::mcp::management::{self as mg,journal::{Binding,Journal}};
use crate::mcp_transport::{self as transport,Backend as _,ToolCall,ToolOutput,DispatchFailure,ToolFailure};
use serde_json::{Value,json};
use std::collections::BTreeMap;
use meguri_model::proto::{ProtoBlob, deck::{DeckCommon,DeckKind,DeckKindMessage,NormalDeck},
    deck_config::DeckConfigMessage, notetype::{NotetypeConfig,FieldConfig,TemplateConfig}};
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
        let common=ProtoBlob::new(DeckCommon::default()).to_bytes().into_owned();
        let mut normal=NormalDeck::default();normal.config_id=1;
        let kind=ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned();
        c.execute("INSERT INTO decks VALUES(1,'Generated deck',0,0,?1,?2)",rusqlite::params![common,kind]).unwrap();
        c.execute("INSERT INTO deck_config VALUES(1,'Generated preset',0,0,?1)",[ProtoBlob::new(DeckConfigMessage::builtin_defaults()).to_bytes().into_owned()]).unwrap();
        c.execute("INSERT INTO notetypes VALUES(10,'Generated type',0,0,?1)",[ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned()]).unwrap();
        c.execute("INSERT INTO fields VALUES(10,0,'action',?1)",[ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();
        let mut template=TemplateConfig::default();template.q_format="{{action}}".into();template.a_format="{{FrontSide}}".into();
        c.execute("INSERT INTO templates VALUES(10,0,'Generated card',0,0,?1)",[ProtoBlob::new(template).to_bytes().into_owned()]).unwrap();
        c.execute("INSERT INTO config VALUES('nextPos',0,0,?1)",[b"2".as_slice()]).unwrap();
        Self {_dir:dir,service,browser,token,path}
    }
    async fn call(&self,name:&str,args:Value)->std::result::Result<Value,DispatchFailure> {
        self.call_as(&self.token,name,args).await
    }
    async fn call_as(&self,token:&str,name:&str,args:Value)->std::result::Result<Value,DispatchFailure> {
        let registry=transport::descriptors::descriptors();
        let descriptor=registry.iter().find(|d|d["name"]==name).expect("must be advertised by the production registry");
        assert_eq!(descriptor["inputSchema"]["type"],"object");
        let a=self.service.mcp_authority(token,false).await.unwrap();
        let call=transport::inputs::parse(name,args.as_object().unwrap().clone()).unwrap();assert_eq!(call.access(),transport::Access::Manage);
        let out=McpService::new(self.service.clone()).dispatch(a,call).await?;
        match out {ToolOutput::Management(v)=>{Backend::result_json(&v).unwrap();Ok(v)},_=>panic!("management must have one bounded object result")}
    }
    fn state(&self)->String {
        let c=crate::collection::schema::open(&self.path,false).unwrap();
        mcp::tokens::shape(&mg::images::capture(&c).unwrap()).unwrap()
    }
    async fn revision(&self)->String {
        // Collection revisions include the authoritative generation, epoch and
        // publication, rather than a note/type/preset's entity revision.
        let a=self.service.mcp_authority(&self.token,false).await.unwrap();
        let path=self.service.metadata.owner().collection_path(a.account_id()).unwrap();
        let ctx=Context {account:a.account_id().into(),publication:a.publication_context(path.parent().unwrap().file_name().unwrap().to_str().unwrap())};
        let c=crate::collection::schema::open(&path,false).unwrap();
        mg::expected_revision(&Backend::new(self.service.mcp_key),&c,&ctx).unwrap()
    }
    async fn preview(&self,name:&str,mut args:Value)->Value {
        let before=self.state();let revision=self.revision().await;
        args["expected_revision"]=json!(revision);
        let out=self.call(name,args).await.ok().expect("named domain preview must succeed");
        assert_eq!(out["status"],"preview");assert_eq!(out["expected_revision"],revision);
        assert_eq!(out["apply_allowed"],true);assert_eq!(out["backup_retained"],false);
        assert_eq!(self.state(),before,"preview must leave the entire collection unchanged");out
    }
    async fn preview_action(&self,name:&str,args:Value)->Value {
        let before=self.state();let revision=self.revision().await;
        let out=self.call("preview_changes",json!({"action":name,"arguments":args,"expected_revision":revision})).await.ok().expect("typed action preview must succeed");
        assert_eq!(out["status"],"preview");assert_eq!(out["expected_revision"],revision);
        assert_eq!(out["apply_allowed"],true);assert_eq!(self.state(),before);out
    }
    async fn commit(&self,preview:&Value,request:&str)->Value {
        let args=json!({"plan_id":preview["plan_id"],"request_id":request});
        let receipt=self.call("apply_changes",args.clone()).await.ok().expect("domain apply must succeed");
        assert_eq!(receipt["status"],"committed");assert_eq!(receipt["committed"],true);
        assert_eq!(receipt["effects"],preview["effects"]);assert_eq!(receipt["expected_revision"],self.revision().await);
        let state=self.state();
        assert_eq!(self.call("apply_changes",args).await.ok().unwrap(),receipt);
        assert_eq!(self.state(),state,"replay must not repeat effects or advance stamps");
        assert_eq!(self.call("get_operation",json!({"operation_id":receipt["operation_id"]})).await.ok().unwrap(),receipt);
        receipt
    }
    async fn read(&self,name:&str,args:Value)->Value {
        let a=self.service.mcp_authority(&self.token,false).await.unwrap();
        let call=transport::inputs::parse(name,args.as_object().unwrap().clone()).unwrap();assert_eq!(call.access(),transport::Access::Read);
        let out=McpService::new(self.service.clone()).dispatch(a,call).await.ok().unwrap();
        serde_json::to_value(out).unwrap()
    }
    // Exercise actual native round admission, row snapshotting and outgoing
    // framing. Abort afterwards so inspection cannot advance collection stamps.
    async fn native_outgoing(&self)->std::result::Result<Value,String> {
        async fn exchange(client:&reqwest::Client,base:&str,key:&str,method:&str,body:Value)->std::result::Result<Value,String> {
            let response=client.post(format!("{base}/sync/{method}"))
                .header("content-type","application/octet-stream")
                .header("anki-sync",json!({"v":11,"k":key,"c":"synthetic","s":"management-readback"}).to_string())
                .body(zstd::stream::encode_all(serde_json::to_vec(&body).unwrap().as_slice(),0).unwrap())
                .timeout(std::time::Duration::from_secs(15)).send().await.unwrap();
            if response.status()!=200 {return Err(response.text().await.unwrap());}
            let size:usize=response.headers()["anki-original-size"].to_str().unwrap().parse().unwrap();
            let bytes=zstd::stream::decode_all(response.bytes().await.unwrap().as_ref()).unwrap();assert_eq!(bytes.len(),size);
            Ok(serde_json::from_slice(&bytes).unwrap())
        }
        let (_,key)=self.service.native_login("127.0.0.1".parse().unwrap(),"generated.admin","generated management password".into()).await.unwrap();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let base=format!("http://{}",listener.local_addr().unwrap());
        let (stop,stopped)=tokio::sync::oneshot::channel();let service=self.service.clone();
        let server=tokio::spawn(async move {
            axum::serve(listener,crate::httpapi::router(service).into_make_service_with_connect_info::<std::net::SocketAddr>())
                .with_graceful_shutdown(async {let _=stopped.await;}).await.unwrap();
        });
        let client=reqwest::Client::builder().no_proxy().build().unwrap();let before=self.state();
        exchange(&client,&base,&key,"start",json!({"minUsn":0,"lnewer":false,"graves":null})).await.unwrap();
        exchange(&client,&base,&key,"applyChanges",json!({"changes":{"models":[],"decks":[[],[]],"tags":[]}})).await.unwrap();
        let result=exchange(&client,&base,&key,"chunk",json!({})).await;
        if let Ok(chunk)=&result {
            assert_eq!(chunk["done"],true,"generated readback fits one native chunk");
            exchange(&client,&base,&key,"abort",json!({})).await.unwrap();
        }
        stop.send(()).unwrap();server.await.unwrap();assert_eq!(self.state(),before);result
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
        let plan=mg::journal::Plan {binding:binding.clone(),action:"set_card_flags".into(),arguments:json!({"fixture":"generated"}),expected_revision:expected,post_revision:mg::expected_revision(&backend,&c,&ctx).unwrap(),tape:mg::Tape {now,random:vec![],positions:vec![]},changes,result:json!({"changed":1,"unchanged":0,"affected":["1"],"counts":{"cards":1},"losses":[],"readback":{"flags":4}}),expires:crate::accounts::now()+600,dependencies:mg::dependencies(&before).unwrap(),undo:None,safety:None};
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

#[tokio::test]
async fn real_organization_and_batch_actions_preview_apply_read_back_replay_and_undo() {
    let f=Fixture::new(true).await;
    // A real flag operation may retain high bits and future columns. Keep data
    // valid so this test isolates flags rather than damaged-JSON normalization.
    let c=crate::collection::schema::open(&f.path,true).unwrap();
    c.execute("UPDATE cards SET flags=128,data='{}' WHERE id=1",[]).unwrap();drop(c);
    let deck=f.preview("create_deck",json!({"name":"Generated child"})).await;
    assert_eq!(deck["effects"]["counts"]["decks_created"],1);
    let did=deck["effects"]["results"][0]["deck_id"].as_str().unwrap().to_owned();
    f.commit(&deck,"generated-create-deck").await;
    let catalog=f.read("list_decks_and_note_types",json!({})).await;
    assert!(catalog["decks"].as_array().unwrap().iter().any(|d|d["deck_id"]==did && d["name"]=="Generated child"));

    // These are user field values, despite their operation-like spelling.
    let notes=f.preview_action("create_notes",json!({"notes":[
        {"deck_id":did,"note_type_id":"10","fields":{"action":"delete"}},
        {"deck_id":did,"note_type_id":"10","fields":{"action":"merge"}}
    ]})).await;
    assert_eq!(notes["effects"]["changed"],2);assert_eq!(notes["effects"]["counts"]["notes_created"],2);
    assert_eq!(notes["effects"]["generated_card_ids"].as_array().unwrap().len(),2);
    f.commit(&notes,"generated-create-notes").await;
    for (index,text) in ["delete","merge"].into_iter().enumerate() {
        let note_id=&notes["effects"]["affected_note_ids"][index];
        let read=f.read("search_notes",json!({"note_id":note_id})).await;
        assert_eq!(read["notes"][0]["fields"]["action"],text);
        assert_eq!(read["notes"][0]["revision"],notes["effects"]["readback"][index]["note"]["revision"]);
    }
    let flags=f.preview("set_card_flags",json!({"card_ids":["1"],"flag":4})).await;
    assert_eq!(flags["effects"]["affected"]["card_ids"],json!(["1"]));
    assert_eq!(flags["effects"]["readback"]["cards"][0]["flags"],132);
    assert_eq!(flags["effects"]["readback"]["cards"][0]["modified_at"],0);
    let receipt=f.commit(&flags,"generated-real-flags").await;
    let undo=f.call("undo_operation",json!({"operation_id":receipt["operation_id"]})).await.ok().unwrap();
    assert_eq!(undo["effects"]["affected"],json!([{"kind":"cards","id":"1"}]));
    f.commit(&undo,"generated-real-undo").await;
    let c=crate::collection::schema::open(&f.path,false).unwrap();
    assert_eq!(c.query_row("SELECT flags,future FROM cards WHERE id=1",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,Vec<u8>>(1)?))).unwrap(),(128,vec![0,255]));
    assert_eq!(c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    assert_eq!(c.query_row("SELECT count(*) FROM notes",[],|r|r.get::<_,i64>(0)).unwrap(),3);
}

#[tokio::test]
async fn management_refuses_unsyncable_cards_atomically_then_supported_flags_reach_native_outgoing() {
    let f=Fixture::new(true).await;
    let deck=f.preview("create_deck",json!({"name":"Generated outgoing destination"})).await;
    let receipt=f.commit(&deck,"generated-outgoing-deck").await;
    let did=receipt["effects"]["results"][0]["deck_id"].as_str().unwrap();
    let future=r#"{"generated_future":{"retain":[1, 2],"large":1e400}}"#;
    let c=crate::collection::schema::open(&f.path,true).unwrap();
    c.execute_batch("UPDATE cards SET flags=128,data='{}' WHERE id=1; INSERT INTO cards SELECT 2,nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,0,data,future FROM cards WHERE id=1;").unwrap();
    c.execute("UPDATE cards SET data=?1 WHERE id=2",[future]).unwrap();drop(c);
    let before=f.state();
    assert_eq!(f.native_outgoing().await.unwrap_err(),"unsupported_normal_case");
    for (name,args) in [
        ("set_card_flags",json!({"card_ids":["1","2"],"flag":2})),
        ("set_card_state",json!({"card_ids":["1","2"],"state":"suspend"})),
        ("move_cards",json!({"card_ids":["1","2"],"deck_id":did})),
    ] {
        assert!(matches!(f.call(name,args.clone()).await,Err(DispatchFailure::Tool(ToolFailure::UnsupportedCollection))),"{name}");
        assert!(matches!(f.call("preview_changes",json!({"action":name,"arguments":args})).await,Err(DispatchFailure::Tool(ToolFailure::UnsupportedCollection))),"{name}");
        assert_eq!(f.state(),before,"refusal must retain flags, opaque SQL columns, history, unknown JSON and stamps");
    }
    let noop=f.preview("set_card_flags",json!({"card_ids":["2"],"flag":0})).await;
    f.commit(&noop,"generated-unknown-noop").await;assert_eq!(f.state(),before);
    // An untouched future card cannot block an independently sendable write.
    let supported=f.preview("set_card_flags",json!({"card_ids":["1"],"flag":2})).await;
    f.commit(&supported,"generated-supported-sibling").await;
    let c=crate::collection::schema::open(&f.path,true).unwrap();
    assert_eq!(c.query_row("SELECT data FROM cards WHERE id=2",[],|r|r.get::<_,String>(0)).unwrap(),future);
    c.execute("UPDATE cards SET data='{}' WHERE id=2",[]).unwrap();drop(c);
    let supported=f.preview("set_card_flags",json!({"card_ids":["1","2"],"flag":4})).await;
    f.commit(&supported,"generated-supported-flags").await;
    let chunk=f.native_outgoing().await.unwrap();
    let cards:Vec<crate::collection::chunks::Card>=serde_json::from_value(chunk["cards"].clone()).unwrap();
    assert_eq!(cards.iter().map(|card|(card.0,card.16,card.17.as_str())).collect::<Vec<_>>(),vec![(1,132,"{}"),(2,4,"{}")]);
    assert_eq!(chunk["revlog"][0],json!([1,1,0,3,7,3,2500,100,1]));
    let c=crate::collection::schema::open(&f.path,false).unwrap();
    assert_eq!(c.query_row("SELECT count(*) FROM cards WHERE future=X'00FF'",[],|r|r.get::<_,i64>(0)).unwrap(),2);
    assert_eq!(c.query_row("SELECT data FROM notes WHERE id=1",[],|r|r.get::<_,String>(0)).unwrap(),"opaque-note");
}

#[tokio::test]
async fn real_authoring_type_and_preset_edits_use_collection_revision_and_persist() {
    let f=Fixture::new(true).await;
    let created=f.preview("create_note_type",json!({"name":"Generated custom type","kind":"standard","css":".card { color: navy; }",
        "fields":[{"name":"action"},{"name":"mode"},{"name":"operation"},{"name":"kind"},{"name":"op"}],"templates":[{"name":"Generated template","front":"{{action}}","back":"{{FrontSide}}"}]})).await;
    let mid=created["effects"]["readback"]["note_type_id"].as_str().unwrap().to_owned();
    f.commit(&created,"generated-create-type").await;
    let before=f.state();
    // The entity revision looks like a handle but is not expected_revision.
    assert_ne!(created["effects"]["readback"]["revision"],f.revision().await);
    for wrapper in [false,true] {
        let arguments=json!({"note_type_id":mid,"css":".card { color: green; }"});
        let (name,mut args)=if wrapper {("preview_changes",json!({"action":"update_note_type","arguments":arguments}))} else {("update_note_type",arguments)};
        args["expected_revision"]=created["effects"]["readback"]["revision"].clone();
        assert!(matches!(f.call(name,args).await,Err(DispatchFailure::Tool(ToolFailure::CollectionRevisionConflict))));
        assert_eq!(f.state(),before);
    }
    let edited=f.preview("update_note_type",json!({"note_type_id":mid,"name":"Generated edited type","css":".card { color: green; }"})).await;
    assert_eq!(edited["effects"]["counts"]["note_types_changed"],1);
    f.commit(&edited,"generated-edit-type").await;
    let data=json!({"action":"delete","mode":"remove","operation":"merge","kind":"forget","op":"delete"});
    let notes=f.preview("create_notes",json!({"notes":[{"deck_id":"1","note_type_id":mid,"fields":data}]})).await;
    f.commit(&notes,"generated-control-field-names").await;
    let read=f.read("search_notes",json!({"note_id":notes["effects"]["affected_note_ids"][0]})).await;
    assert_eq!(read["notes"][0]["fields"],data);
    let preset=f.preview("manage_presets",json!({"mode":"create","name":"Generated custom preset"})).await;
    let pid=preset["effects"]["readback"]["preset_id"].as_str().unwrap().to_owned();
    f.commit(&preset,"generated-create-preset").await;
    let settings=f.preview_action("manage_presets",json!({"mode":"update","preset_id":pid,"settings":{"new_per_day":37,"bury_new":true}})).await;
    assert_eq!(settings["effects"]["counts"]["presets_changed"],1);
    f.commit(&settings,"generated-edit-preset").await;
    let c=crate::collection::schema::open(&f.path,false).unwrap();
    let raw:Vec<u8>=c.query_row("SELECT config FROM notetypes WHERE id=?1",[&mid],|r|r.get(0)).unwrap();
    assert_eq!(ProtoBlob::<NotetypeConfig>::decode(&raw).unwrap().css,".card { color: green; }");
    let raw:Vec<u8>=c.query_row("SELECT config FROM deck_config WHERE id=?1",[&pid],|r|r.get(0)).unwrap();
    let config=ProtoBlob::<DeckConfigMessage>::decode(&raw).unwrap();assert_eq!(config.new_per_day,37);assert!(config.bury_new);
    drop(c);
    let catalog=f.read("list_decks_and_note_types",json!({"kind":"note_type"})).await;
    assert!(catalog["note_types"].as_array().unwrap().iter().any(|nt|nt["note_type_id"]==mid && nt["name"]=="Generated edited type"));
}

#[tokio::test]
async fn studied_deck_retention_override_set_and_clear_recompute_only_memory() {
    let f=studied_retention_fixture().await;
    let history=retention_rows(&f,"revlog");
    for (args,retention,source,request) in [
        (json!({"deck_id":"1","scope":"deck","settings":{"desired_retention":0.92}}),0.92,"deck","generated-retention-set"),
        (json!({"deck_id":"1","scope":"deck","clear":["desired_retention"]}),0.9,"preset","generated-retention-clear"),
    ] {
        if source=="preset" {
            // The set already recalculated memory; clearing must do so again.
            let c=crate::collection::schema::open(&f.path,true).unwrap();
            assert_eq!(c.execute("UPDATE cards SET data=json_set(data,'$.s',99.0,'$.d',9.0,'$.decay',0.5) WHERE id=1",[]).unwrap(),1);
        }
        let cards=retention_rows(&f,"cards");
        let preview=f.preview("update_deck_options",args).await;
        assert_eq!(preview["effects"]["readback"]["desired_retention"],if source=="deck" {json!(0.92)} else {Value::Null});
        f.commit(&preview,request).await;
        assert_retention_memory(&f,&cards,&history,&[(1,retention)],"decks");
        let options=f.read("get_deck_options",json!({"deck_id":"1"})).await;
        assert_eq!(options["values"]["desired_retention"]["value"],json!(retention));
        assert_eq!(options["values"]["desired_retention"]["source"],source);
        let c=crate::collection::schema::open(&f.path,false).unwrap();
        let raw:Vec<u8>=c.query_row("SELECT kind FROM decks WHERE id=1",[],|r|r.get(0)).unwrap();
        let kind=ProtoBlob::<DeckKindMessage>::decode(&raw).unwrap();
        let DeckKind::Normal(normal)=&kind.kind else {panic!("normal deck must remain normal")};
        assert_eq!(normal.desired_retention,if source=="deck" {Some(0.92)} else {None});
    }
}

#[tokio::test]
async fn studied_preset_retention_readbacks_survive_journal_and_receipt_replay() {
    for manage in [false,true] {
        let f=studied_retention_fixture().await;
        let (tool,args)=if manage {
            ("manage_presets",json!({"mode":"update","preset_id":"1","settings":{"desired_retention":0.92,"historical_retention":0.92}}))
        } else {
            ("update_deck_options",json!({"deck_id":"1","scope":"preset","preset_id":"1","settings":{"desired_retention":0.92,"historical_retention":0.92}}))
        };
        let preview=f.preview(tool,args).await;
        for field in ["desired_retention","historical_retention"] {
            assert_eq!(preview["effects"]["readback"]["settings"][field],json!(0.92));
            assert_eq!(serde_json::to_string(&preview["effects"]["readback"]["settings"][field]).unwrap(),"0.92");
        }
        f.commit(&preview,"generated-decimal-retention-preset").await;
    }
}

#[tokio::test]
async fn studied_shared_preset_retention_recomputes_home_cards_and_fences_a_later_review() {
    let f=studied_retention_fixture().await;
    let cards=retention_rows(&f,"cards");let history=retention_rows(&f,"revlog");
    let preview=f.preview("manage_presets",json!({"mode":"update","preset_id":"1","settings":{"desired_retention":0.94}})).await;
    f.commit(&preview,"generated-shared-retention").await;
    // Both normal home decks participate, including a suspended Relearning
    // card temporarily in a filtered deck. The third deck's override wins.
    assert_retention_memory(&f,&cards,&history,&[(1,0.94),(2,0.94),(7,0.94)],"deck_config");
    let c=crate::collection::schema::open(&f.path,false).unwrap();
    let raw:Vec<u8>=c.query_row("SELECT config FROM deck_config WHERE id=1",[],|r|r.get(0)).unwrap();
    let mut expected=DeckConfigMessage::builtin_defaults();expected.desired_retention=0.94;
    assert_eq!(raw.as_slice(),ProtoBlob::new(expected).to_bytes().as_ref());drop(c);
    for (id,retention,source) in [(1,0.94,"preset"),(2,0.94,"preset"),(3,0.87,"deck"),(4,0.9,"preset")] {
        let options=f.read("get_deck_options",json!({"deck_id":id.to_string()})).await;
        assert_eq!(options["values"]["desired_retention"]["value"],json!(retention));
        assert_eq!(options["values"]["desired_retention"]["source"],source);
    }

    let stale=f.preview("manage_presets",json!({"mode":"update","preset_id":"1","settings":{"desired_retention":0.93}})).await;
    let c=crate::collection::schema::open(&f.path,true).unwrap();
    // A generated subsequent review changes the actual history and card,
    // deliberately without advancing col stamps. Apply must recheck inputs.
    c.execute_batch("BEGIN IMMEDIATE;
        INSERT INTO revlog VALUES(1770086401000,1,0,3,7,-600,224,1200,1);
        UPDATE cards SET type=2,queue=2,reps=reps+1,due=42,ivl=7,left=0,
            data=json_set(data,'$.lrt',1770086401) WHERE id=1;
        COMMIT;").unwrap();drop(c);
    let after_review=f.state();
    assert!(matches!(f.call("apply_changes",json!({"plan_id":stale["plan_id"],"request_id":"generated-retention-stale-review"})).await,
        Err(DispatchFailure::Tool(ToolFailure::Conflict))));
    assert_eq!(f.state(),after_review,"stale retention apply must preserve the later review and preset");
}

async fn studied_retention_fixture()->Fixture {
    let f=Fixture::new(true).await;
    let c=crate::collection::schema::open(&f.path,true).unwrap();
    c.execute_batch("DELETE FROM cards; DELETE FROM revlog;
        INSERT INTO deck_config SELECT 2,'Generated separate preset',0,0,config FROM deck_config WHERE id=1;").unwrap();
    let common=ProtoBlob::new(DeckCommon::default()).to_bytes().into_owned();
    for (id,preset,retention) in [(2,1,None),(3,1,Some(0.87)),(4,2,None)] {
        let mut normal=NormalDeck::default();normal.config_id=preset;normal.desired_retention=retention;
        let kind=ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned();
        c.execute("INSERT INTO decks VALUES(?1,?2,0,0,?3,?4)",rusqlite::params![id,format!("Generated retention {id}"),common,kind]).unwrap();
    }
    let filtered=ProtoBlob::new(DeckKindMessage::new(DeckKind::Filtered(Default::default()))).to_bytes().into_owned();
    c.execute("INSERT INTO decks VALUES(5,'Generated retention filtered',0,0,?1,?2)",rusqlite::params![common,filtered]).unwrap();
    // Every history is generated here: one actual Good Learning row. Stored
    // memory is deliberately wrong so a retention-only data patch cannot pass.
    for (id,did,odid,kind,queue,has_history) in [
        (1,1,0,1,1,true),(2,2,0,2,2,true),(3,3,0,2,2,true),(4,4,0,2,2,true),
        (5,1,0,0,0,true),(6,1,0,2,2,false),(7,5,2,3,-1,true),(8,1,4,2,2,true),
    ] {
        let reviewed=1_770_000_000_i64+id;
        let data=json!({"s":99.0,"d":9.0,"dr":0.8,"decay":0.5,"pos":id,"lrt":reviewed,"cd":"{ \"generated\": true }"}).to_string();
        c.execute("INSERT INTO cards(id,nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data)
            VALUES(?1,1,?2,0,123,0,?3,?4,1900000000,3,2500,1,0,1001,17,?5,5,?6)",
            rusqlite::params![id,did,kind,queue,odid,data]).unwrap();
        if has_history {
            c.execute("INSERT INTO revlog VALUES(?1,?2,0,3,-600,0,224,1200,0)",rusqlite::params![reviewed*1000,id]).unwrap();
        }
    }
    for (key,value) in [("creationOffset","0"),("localOffset","0"),("rollover","4"),("fsrs","true")] {
        c.execute("INSERT INTO config VALUES(?1,0,0,?2)",rusqlite::params![key,value.as_bytes()]).unwrap();
    }
    drop(c);f
}

fn retention_rows(f:&Fixture,table:&str)->Vec<Vec<rusqlite::types::Value>> {
    assert!(matches!(table,"cards"|"revlog"));
    let c=crate::collection::schema::open(&f.path,false).unwrap();
    let mut q=c.prepare(&format!("SELECT * FROM {table} ORDER BY id")).unwrap();
    let rows=q.query_map([],|r|(0..r.as_ref().column_count()).map(|i|r.get(i)).collect()).unwrap();
    rows.map(|r|r.unwrap()).collect()
}

fn assert_retention_memory(f:&Fixture,before:&[Vec<rusqlite::types::Value>],history:&[Vec<rusqlite::types::Value>],changed:&[(i64,f64)],stamp_table:&str) {
    use rusqlite::types::Value as SqlValue;
    assert!(matches!(stamp_table,"decks"|"deck_config"));
    let c=crate::collection::schema::open(&f.path,false).unwrap();
    let (modified,usn):(i64,i64)=c.query_row(&format!("SELECT mtime_secs,usn FROM {stamp_table} WHERE id=1"),[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    let active_usn:i64=c.query_row("SELECT usn-1 FROM col WHERE id=1",[],|r|r.get(0)).unwrap();
    assert!(modified>0);assert!(usn>=0);assert_eq!(usn,active_usn);
    let after=retention_rows(f,"cards");assert_eq!(after.len(),before.len());
    for (old,new) in before.iter().zip(&after) {
        let SqlValue::Integer(id)=old[0] else {panic!("integer card id")};
        if let Some((_,retention))=changed.iter().find(|(cid,_)|*cid==id) {
            let SqlValue::Text(old_data)=&old[17] else {panic!("text card data")};
            let SqlValue::Text(new_data)=&new[17] else {panic!("text card data")};
            let mut expected:Value=serde_json::from_str(old_data).unwrap();
            // Built-in FSRS 6.6.2: a single Good Learning history gives
            // (2.3065, 2.118104), persisted at four/three decimal places.
            expected["s"]=json!(2.3065);expected["d"]=json!(2.118);
            expected["dr"]=json!(retention);expected["decay"]=json!(0.154);
            assert_eq!(serde_json::from_str::<Value>(new_data).unwrap(),expected,"card {id} memory and unrelated data");
            assert_eq!(new[4],SqlValue::Integer(modified),"card {id} modification time must match {stamp_table}");
            assert_ne!(new[4],SqlValue::Integer(123),"card {id} must replace the fixture modification sentinel");
            assert_eq!(new[5],SqlValue::Integer(usn),"card {id} must use the active server usn");
            let mut scheduling=new.clone();
            for i in [4,5,17] {scheduling[i]=old[i].clone();}
            assert_eq!(&scheduling,old,"card {id}: only memory data and write stamps may change");
        } else {
            assert_eq!(new,old,"card {id} outside the recompute set must keep its entire row");
        }
    }
    assert_eq!(retention_rows(f,"revlog"),history,"memory recomputation never changes history");
}

#[tokio::test]
async fn real_manual_actions_preserve_noop_stamps_and_commit_scheduling_and_history_once() {
    let f=Fixture::new(true).await;
    let before=f.state();let revision=f.revision().await;
    // The shared fixture deliberately contains opaque, non-JSON card data.
    // Manual scheduling must refuse it rather than silently discard it.
    for (name,args) in [
        ("reposition_cards",json!({"card_ids":["1"],"start":17,"expected_revision":revision})),
        ("set_due_date",json!({"card_ids":["1"],"days":"2!","context":"browser","expected_revision":revision})),
    ] {
        assert!(matches!(f.call(name,args).await,Err(DispatchFailure::Tool(ToolFailure::UnsupportedCollection))));
        assert_eq!(f.state(),before,"refused manual preview must preserve the entire collection");
    }
    assert_eq!(f.call("list_operations",json!({})).await.ok().unwrap()["operations"],json!([]));
    let unknown=r#"{"label":"keep","values":[1, 2]}"#;
    let future_data=format!(r#"{{"generated_future":{unknown}}}"#);
    let c=crate::collection::schema::open(&f.path,true).unwrap();
    c.execute("UPDATE cards SET data=?1 WHERE id=1",[&future_data]).unwrap();
    // Supply explicit UTC day-clock inputs as well as a normal home deck and
    // preset (already seeded by Fixture), as required by Set Due Date.
    for (key,value) in [("creationOffset",b"0".as_slice()),("rollover",b"4".as_slice())] {
        c.execute("INSERT INTO config VALUES(?1,0,0,?2)",rusqlite::params![key,value]).unwrap();
    }
    drop(c);
    let before=f.state();
    assert_eq!(f.native_outgoing().await.unwrap_err(),"unsupported_normal_case");
    for (name,args) in [
        ("reposition_cards",json!({"card_ids":["1"],"start":17})),
        ("set_due_date",json!({"card_ids":["1"],"days":"2!","context":"browser"})),
    ] {
        assert!(matches!(f.call(name,args).await,Err(DispatchFailure::Tool(ToolFailure::UnsupportedCollection))));
        assert_eq!(f.state(),before,"future JSON must be retained by refusing the complete scheduling write");
    }
    assert_eq!(f.call("list_operations",json!({})).await.ok().unwrap()["operations"],json!([]));
    // Opaque custom scheduling data is a supported native string member.
    let supported_data=json!({"cd":unknown}).to_string();
    let c=crate::collection::schema::open(&f.path,true).unwrap();
    c.execute("UPDATE cards SET data=?1,flags=132 WHERE id=1",[&supported_data]).unwrap();drop(c);
    let positions=f.preview("reposition_cards",json!({"card_ids":["1"],"start":17})).await;
    assert_eq!(positions["effects"]["card_ids"],json!(["1"]));assert_eq!(positions["effects"]["readback"]["cards"][0]["due"],17);
    f.commit(&positions,"generated-reposition").await;
    let c=crate::collection::schema::open(&f.path,false).unwrap();
    assert_eq!(c.query_row("SELECT data FROM cards WHERE id=1",[],|r|r.get::<_,String>(0)).unwrap(),supported_data);
    drop(c);
    let before=f.state();
    let noop=f.preview("reposition_cards",json!({"card_ids":["1"],"start":17})).await;
    assert_eq!(noop["effects"]["changed"],0);assert_eq!(noop["effects"]["unchanged"],1);
    f.commit(&noop,"generated-noop-reposition").await;assert_eq!(f.state(),before);
    let due=f.preview_action("set_due_date",json!({"card_ids":["1"],"days":"2!","context":"browser"})).await;
    assert_eq!(due["effects"]["counts"]["review_log_rows"],1);
    assert_eq!(due["effects"]["losses"][0]["replaced_scheduling"],true);
    assert_eq!(due["effects"]["day"]["unit"],"days");
    let receipt=f.commit(&due,"generated-set-due").await;
    let c=crate::collection::schema::open(&f.path,false).unwrap();
    let row:(i64,i64,i64,Vec<u8>)=c.query_row("SELECT type,queue,due,future FROM cards WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap();
    assert_eq!(row,(2,2,receipt["effects"]["readback"]["cards"][0]["due"].as_i64().unwrap(),vec![0,255]));
    assert_eq!(row.2,(receipt["effects"]["day"]["today"].as_u64().unwrap() as u32).wrapping_add(2) as i32 as i64);
    let data:String=c.query_row("SELECT data FROM cards WHERE id=1",[],|r|r.get(0)).unwrap();
    let data:BTreeMap<String,Box<serde_json::value::RawValue>>=serde_json::from_str(&data).unwrap();
    assert_eq!(data["pos"].get(),"17");assert_eq!(serde_json::from_str::<String>(data["cd"].get()).unwrap(),unknown);
    assert_eq!(c.query_row("SELECT count(*) FROM revlog WHERE cid=1",[],|r|r.get::<_,i64>(0)).unwrap(),2);
    assert_eq!(c.query_row("SELECT count(*) FROM revlog WHERE id=1 AND ease=3 AND ivl=7 AND lastIvl=3 AND factor=2500 AND time=100 AND type=1",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    assert_eq!(c.query_row("SELECT count(*) FROM revlog WHERE cid=1 AND ease=0 AND ivl=0 AND lastIvl=0 AND factor=2500 AND time=0 AND type=4",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    let remembered:Vec<u8>=c.query_row("SELECT val FROM config WHERE key='setDueBrowser'",[],|r|r.get(0)).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&remembered).unwrap(),"2!");
    assert_eq!(c.query_row("SELECT flags FROM cards WHERE id=1",[],|r|r.get::<_,i64>(0)).unwrap(),132);drop(c);
    let chunk=f.native_outgoing().await.unwrap();
    let cards:Vec<crate::collection::chunks::Card>=serde_json::from_value(chunk["cards"].clone()).unwrap();
    assert_eq!(cards.len(),1);let card=&cards[0];
    assert_eq!((card.0,card.6,card.7,card.16),(1,2,2,132));
    assert_eq!(card.8.0,receipt["effects"]["readback"]["cards"][0]["due"].as_i64().unwrap());
    let native_data:Value=serde_json::from_str(&card.17).unwrap();
    assert_eq!(native_data["pos"],17);assert_eq!(native_data["cd"],unknown);
    assert_eq!(chunk["revlog"].as_array().unwrap().len(),2);
}

#[tokio::test]
async fn front_edits_on_225_complete_notes_preview_and_persist_without_projection_bypass() {
    let f=Fixture::new(true).await;
    let c=crate::collection::schema::open(&f.path,true).unwrap();
    c.execute_batch("WITH RECURSIVE ids(n) AS (VALUES(2) UNION ALL SELECT n+1 FROM ids WHERE n<225)
        INSERT INTO notes SELECT n,'generated-front-'||n,mid,mod,usn,tags,flds,sfld,csum,flags,data FROM ids,notes WHERE notes.id=1;
        INSERT INTO cards(id,nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data)
        SELECT id,id,1,0,0,0,0,0,id,0,0,0,0,0,0,0,0,'opaque-card' FROM notes WHERE id>1;").unwrap();drop(c);
    for wrapper in [false,true] {
        let front=format!("{{{{action}}}}{}",(if wrapper {"b"} else {"a"}).repeat(490));assert_eq!(front.len(),500);
        let arguments=json!({"note_type_id":"10","templates":[{"ordinal":0,"front":front}]});
        assert!(!mg::projection::eligible("update_note_type",&arguments),"front edits must retain full generation dependencies");
        let (name,args)=if wrapper {("preview_changes",json!({"action":"update_note_type","arguments":arguments}))} else {("update_note_type",arguments)};
        let before=f.state();let revision=f.revision().await;
        let preview=f.call(name,args.clone()).await.ok().unwrap();
        assert_eq!(preview["effects"]["counts"]["notes_examined"],225);
        assert_eq!(preview["effects"]["counts"]["cards_created"],0);assert_eq!(f.state(),before);
        // A raw dependency change without a collection stamp still refuses.
        let c=crate::collection::schema::open(&f.path,true).unwrap();
        c.execute("UPDATE fields SET name='Generated changed dependency' WHERE ntid=10 AND ord=0",[]).unwrap();drop(c);
        assert_eq!(f.revision().await,revision);let changed=f.state();
        assert!(matches!(f.call("apply_changes",json!({"plan_id":preview["plan_id"],"request_id":format!("generated-front-dependency-{wrapper}")})).await,
            Err(DispatchFailure::Tool(ToolFailure::Conflict))));
        assert_eq!(f.state(),changed);
        let c=crate::collection::schema::open(&f.path,true).unwrap();
        c.execute("UPDATE fields SET name='action' WHERE ntid=10 AND ord=0",[]).unwrap();drop(c);
        assert_eq!(f.state(),before);
        let preview=f.call(name,args).await.ok().unwrap();
        let receipt=f.commit(&preview,&format!("generated-front-225-{wrapper}")).await;
        assert_eq!(receipt["effects"]["readback"]["templates"][0]["front"],front);
        let c=crate::collection::schema::open(&f.path,false).unwrap();
        let raw:Vec<u8>=c.query_row("SELECT config FROM templates WHERE ntid=10 AND ord=0",[],|r|r.get(0)).unwrap();
        assert_eq!(ProtoBlob::<TemplateConfig>::decode(&raw).unwrap().q_format,front);
        assert_eq!(c.query_row("SELECT count(*) FROM cards WHERE data='opaque-card' AND future=X'00FF'",[],|r|r.get::<_,i64>(0)).unwrap(),225);
    }
    assert_eq!(f.service.temp.used(),0);
}

#[tokio::test]
async fn front_edits_on_225_optional_reverse_or_cloze_notes_without_missing_cards_succeed() {
    for cloze in [false,true] {
        let f=Fixture::new(true).await;seed_225_generation_notes(&f,cloze,false);
        for wrapper in [false,true] {
            let front=format!("{}{}",if cloze {"{{cloze:action}}"} else {"{{#reverse}}{{action}}{{/reverse}}"},if wrapper {"!!"} else {"!"});
            let arguments=json!({"note_type_id":"10","templates":[{"ordinal":if cloze {0} else {1},"front":front}]});
            assert!(!mg::projection::eligible("update_note_type",&arguments));
            let (name,args)=if wrapper {("preview_changes",json!({"action":"update_note_type","arguments":arguments}))} else {("update_note_type",arguments)};
            let before=f.state();let preview=f.call(name,args).await.ok().unwrap();
            assert_eq!(preview["effects"]["counts"]["notes_examined"],225);
            assert_eq!(preview["effects"]["counts"]["cards_created"],0);assert_eq!(f.state(),before);
            let receipt=f.commit(&preview,&format!("generated-no-missing-{cloze}-{wrapper}")).await;
            assert_eq!(receipt["effects"]["readback"]["templates"][if cloze {0} else {1}]["front"],front);
            let c=crate::collection::schema::open(&f.path,false).unwrap();
            assert_eq!(c.query_row("SELECT count(*) FROM cards",[],|r|r.get::<_,i64>(0)).unwrap(),225);
            assert_eq!(c.query_row("SELECT count(*) FROM cards WHERE data='opaque-card' AND future=X'00FF'",[],|r|r.get::<_,i64>(0)).unwrap(),225);
            assert_eq!(f.service.temp.used(),0);
        }
    }
}

fn seed_225_generation_notes(f:&Fixture,cloze:bool,missing:bool) {
    let c=crate::collection::schema::open(&f.path,true).unwrap();
    let mut template=TemplateConfig::default();
    if cloze {
        let mut config=NotetypeConfig::default();config.kind=1;
        c.execute("UPDATE notetypes SET config=?1 WHERE id=10",[ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
        template.q_format="{{cloze:action}}".into();template.a_format="{{cloze:action}}".into();
        c.execute("UPDATE templates SET config=?1 WHERE ntid=10 AND ord=0",[ProtoBlob::new(template).to_bytes().into_owned()]).unwrap();
    } else {
        c.execute("INSERT INTO fields VALUES(10,1,'reverse',?1)",[ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();
        template.q_format="{{#reverse}}{{action}}{{/reverse}}".into();template.a_format="{{action}}".into();
        c.execute("INSERT INTO templates VALUES(10,1,'Generated reverse',0,0,?1)",[ProtoBlob::new(template).to_bytes().into_owned()]).unwrap();
    }
    let fields=match (cloze,missing) {
        (true,true)=>"{{c1::generated content}} {{c2::generated extra}}",
        (true,false)=>"{{c1::generated content}}",
        (false,true)=>"generated content\u{1f}yes",
        (false,false)=>"generated content\u{1f}",
    };
    c.execute("UPDATE notes SET flds=?1 WHERE id=1",[fields]).unwrap();
    c.execute_batch("WITH RECURSIVE ids(n) AS (VALUES(2) UNION ALL SELECT n+1 FROM ids WHERE n<225)
        INSERT INTO notes SELECT n,'generated-candidate-'||n,mid,mod,usn,tags,flds,sfld,csum,flags,data FROM ids,notes WHERE notes.id=1;
        INSERT INTO cards(id,nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data)
        SELECT id,id,1,0,0,0,0,0,id,0,0,0,0,0,0,0,0,'opaque-card' FROM notes WHERE id>1;").unwrap();
}

#[tokio::test]
async fn front_edits_refuse_225_generation_candidates_with_exact_measurement_and_no_publication() {
    for cloze in [false,true] {
        let f=Fixture::new(true).await;seed_225_generation_notes(&f,cloze,true);
        let before=f.state();let revision=f.revision().await;
        for wrapper in [false,true] {
            let base=if cloze {"{{cloze:action}}"} else {"{{#reverse}}{{action}}{{/reverse}}"};
            let front=format!("{base}{}","x".repeat(500-base.len()));
            let arguments=json!({"note_type_id":"10","templates":[{"ordinal":if cloze {0} else {1},"front":front}]});
            let (name,args)=if wrapper {("preview_changes",json!({"action":"update_note_type","arguments":arguments}))} else {("update_note_type",arguments)};
            assert!(matches!(f.call(name,args).await,Err(DispatchFailure::Tool(ToolFailure::MeasuredTooLarge {actual:225,limit:200,unit:"notes"}))));
            assert_eq!(f.state(),before);assert_eq!(f.revision().await,revision);assert_eq!(f.service.temp.used(),0);
        }
        assert_eq!(f.call("list_operations",json!({})).await.ok().unwrap()["operations"],json!([]));
    }
}

#[tokio::test]
async fn named_service_preview_without_expected_revision_pins_apply_to_snapshot() {
    let f=Fixture::new(true).await;let before=f.state();let revision=f.revision().await;
    let bridge=McpService::new(f.service.clone());
    let authority=f.service.mcp_authority(&f.token,false).await.unwrap();
    // Exercise the service directly; transport parsing has its own coverage.
    let output=bridge.dispatch(authority,ToolCall::Management {name:"set_card_flags".into(),
        arguments:json!({"card_ids":["1"],"flag":4})}).await.ok().expect("named service preview must accept an omitted expected_revision");
    let ToolOutput::Management(preview)=output else {panic!("management must return one object")};
    Backend::result_json(&preview).unwrap();
    assert_eq!(preview["status"],"preview");assert_eq!(preview["expected_revision"],revision);
    assert_eq!(preview["apply_allowed"],true);assert_eq!(preview["effects"]["changed"],1);
    assert_eq!(f.state(),before,"preview must leave the entire collection unchanged");
    let c=crate::collection::schema::open(&f.path,true).unwrap();
    c.execute("UPDATE col SET mod=mod+1 WHERE id=1",[]).unwrap();drop(c);
    assert_ne!(f.revision().await,revision);
    let before=f.state();
    let result=f.call("apply_changes",json!({"plan_id":preview["plan_id"],"request_id":"generated-service-preview-stale"})).await;
    assert!(matches!(result,Err(DispatchFailure::Tool(ToolFailure::Conflict))));
    assert_eq!(f.state(),before,"omitting the preview revision must not bypass apply's revision check");
}

// Test-only complete-content digest of every row outside the two rows a CSS
// patch may stamp. Unlike production projection, this deliberately scans the
// generated fixture, including all opaque storage classes and unrelated types.
fn css_unrelated_state(path:&std::path::Path)->Vec<u8> {
    use sha2::{Digest,Sha256};
    use rusqlite::types::ValueRef;
    let c=crate::collection::schema::open(path,false).unwrap();let mut hash=Sha256::new();
    for table in crate::collection::schema::TABLES.iter().filter(|t|**t!="col") {
        hash.update(table.as_bytes());
        let predicate=if *table=="notetypes" {" WHERE id!=10"} else {""};
        let mut q=c.prepare(&format!("SELECT * FROM {table}{predicate} ORDER BY 1,2")).unwrap();
        let columns=q.column_count();let mut rows=q.query([]).unwrap();
        while let Some(r)=rows.next().unwrap() {
            hash.update([0xff]);
            for i in 0..columns {
                match r.get_ref(i).unwrap() {
                    ValueRef::Null=>hash.update([0]),
                    ValueRef::Integer(n)=>{hash.update([1]);hash.update(n.to_le_bytes());},
                    ValueRef::Real(n)=>{hash.update([2]);hash.update(n.to_bits().to_le_bytes());},
                    ValueRef::Text(b)|ValueRef::Blob(b)=>{
                        hash.update([if matches!(r.get_ref(i).unwrap(),ValueRef::Text(_)) {3} else {4}]);
                        hash.update((b.len() as u64).to_le_bytes());hash.update(b);
                    },
                }
            }
        }
    }
    hash.finalize().to_vec()
}

#[tokio::test]
async fn css_named_and_wrapper_preview_and_apply_exceed_both_whole_collection_caps() {
    let f=Fixture::new(true).await;
    let c=crate::collection::schema::open(&f.path,true).unwrap();
    c.execute_batch("ALTER TABLE col ADD COLUMN future BLOB DEFAULT X'00FF';
        ALTER TABLE notetypes ADD COLUMN future BLOB DEFAULT X'FF00';
        ALTER TABLE fields ADD COLUMN future BLOB DEFAULT X'0100';
        ALTER TABLE templates ADD COLUMN future BLOB DEFAULT X'0200';
        INSERT INTO notetypes(id,name,mtime_secs,usn,config) SELECT 20,'Generated unrelated',mtime_secs,usn,config FROM notetypes WHERE id=10;
        INSERT INTO fields(ntid,ord,name,config) SELECT 20,ord,name,config FROM fields WHERE ntid=10;
        INSERT INTO templates(ntid,ord,name,mtime_secs,usn,config) SELECT 20,ord,name,mtime_secs,usn,config FROM templates WHERE ntid=10;").unwrap();
    // All generated notes have a corresponding standard card and complete
    // fields. More than 100,000 managed rows and 16 MiB live in native tables,
    // rather than a padding table that would evade the image row gate.
    c.execute("WITH RECURSIVE ids(n) AS (VALUES(2) UNION ALL SELECT n+1 FROM ids WHERE n<50002)
        INSERT INTO notes(id,guid,mid,mod,usn,tags,flds,sfld,csum,flags,data)
        SELECT n,'generated-large-'||n,10,0,0,'',?1,?1,0,0,'' FROM ids",["x".repeat(512)]).unwrap();
    c.execute_batch("INSERT INTO cards(id,nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data)
        SELECT id,id,1,0,0,0,0,0,id,0,0,0,0,0,0,0,0,'' FROM notes WHERE id>1;").unwrap();
    crate::collection::schema::validate(&c).unwrap();
    let bytes:i64=c.query_row("SELECT page_count*page_size FROM pragma_page_count(),pragma_page_size()",[],|r|r.get(0)).unwrap();
    let rows:i64=c.query_row("SELECT (SELECT count(*) FROM notes)+(SELECT count(*) FROM cards)",[],|r|r.get(0)).unwrap();
    assert!(bytes>16*1024*1024);assert!(rows>100_000);
    assert_eq!(mg::images::capture(&c).err().unwrap().code,"result_too_large");
    let original_config:Vec<u8>=c.query_row("SELECT config FROM notetypes WHERE id=10",[],|r|r.get(0)).unwrap();drop(c);
    let unrelated=css_unrelated_state(&f.path);
    for wrapper in [false,true] {
        let css=format!("/* generated {} {} */\r\n.card {{ color: #123456; }}\n",if wrapper {"wrapper"} else {"named"},"λ".repeat(800));
        assert!(css.len()>1600);
        let arguments=json!({"note_type_id":"10","css":css});
        let revision=f.revision().await;
        let (name,args)=if wrapper {("preview_changes",json!({"action":"update_note_type","arguments":arguments,"expected_revision":revision}))}
            else {("update_note_type",arguments)};
        let preview=f.call(name,args.clone()).await.ok().expect("CSS preview must ignore unrelated file/row volume");
        assert_eq!(preview["expected_revision"],revision);assert_eq!(preview["apply_allowed"],true);
        assert_eq!(preview["effects"]["readback"]["css"],css);
        assert_eq!(preview["effects"]["counts"]["notes_examined"],0);
        assert_eq!(preview["effects"]["counts"]["cards_created"],0);
        assert_eq!(f.revision().await,revision);assert_eq!(css_unrelated_state(&f.path),unrelated);
        let c=crate::collection::schema::open(&f.path,true).unwrap();
        let before_css:Vec<u8>=c.query_row("SELECT config FROM notetypes WHERE id=10",[],|r|r.get(0)).unwrap();
        // This unchanged dependency is absent from the changed-row images. It
        // must still invalidate the CSS plan, even without a collection stamp.
        c.execute_batch("UPDATE fields SET future=X'9999' WHERE ntid=10 AND ord=0").unwrap();drop(c);
        assert_eq!(f.revision().await,revision);
        let stale=css_unrelated_state(&f.path);
        let result=f.call("apply_changes",json!({"plan_id":preview["plan_id"],"request_id":format!("generated-large-stale-{wrapper}")})).await;
        assert!(matches!(result,Err(DispatchFailure::Tool(ToolFailure::Conflict))));
        assert_eq!(css_unrelated_state(&f.path),stale);assert_eq!(f.revision().await,revision);
        let c=crate::collection::schema::open(&f.path,true).unwrap();
        assert_eq!(c.query_row("SELECT config FROM notetypes WHERE id=10",[],|r|r.get::<_,Vec<u8>>(0)).unwrap(),before_css);
        c.execute_batch("UPDATE fields SET future=X'0100' WHERE ntid=10 AND ord=0").unwrap();drop(c);
        let preview=f.call(name,args).await.ok().unwrap();
        let apply=json!({"plan_id":preview["plan_id"],"request_id":format!("generated-large-apply-{wrapper}")});
        let receipt=f.call("apply_changes",apply.clone()).await.ok().unwrap();
        assert_eq!(receipt["committed"],true);assert_eq!(receipt["effects"],preview["effects"]);
        assert_eq!(receipt["expected_revision"],f.revision().await);
        assert_eq!(f.call("apply_changes",apply).await.ok().unwrap(),receipt);
        assert_eq!(receipt["expected_revision"],f.revision().await);
        assert_eq!(f.call("get_operation",json!({"operation_id":receipt["operation_id"]})).await.ok().unwrap(),receipt);
        assert_eq!(css_unrelated_state(&f.path),unrelated);
        let c=crate::collection::schema::open(&f.path,false).unwrap();
        let stored:Vec<u8>=c.query_row("SELECT config FROM notetypes WHERE id=10",[],|r|r.get(0)).unwrap();
        let mut expected=ProtoBlob::<NotetypeConfig>::decode(&original_config).unwrap();expected.css=css;
        assert_eq!(stored,expected.to_bytes().as_ref(),"persist the exact CSS and preserve all other config bytes");
        assert_eq!(c.query_row("SELECT future FROM notetypes WHERE id=10",[],|r|r.get::<_,Vec<u8>>(0)).unwrap(),vec![255,0]);
        assert_eq!(c.query_row("SELECT future FROM col WHERE id=1",[],|r|r.get::<_,Vec<u8>>(0)).unwrap(),vec![0,255]);
    }
    assert_eq!(f.service.temp.used(),0);
    // Ordinary actions no longer capture all 100,000 unrelated row images.
    let preview=f.call("set_card_flags",json!({"card_ids":["1"],"flag":2})).await.ok().unwrap();
    assert_eq!(preview["status"],"preview");assert_eq!(preview["effects"]["changed"],1);
}

#[tokio::test]
async fn projected_previews_check_supplied_revision_before_resolving_a_deleted_target() {
    for deleted in [false,true] {
        let f=Fixture::new(true).await;let stale=f.revision().await;
        let c=crate::collection::schema::open(&f.path,true).unwrap();
        c.execute_batch("UPDATE col SET mod=mod+1,usn=usn+1").unwrap();
        if deleted {c.execute_batch("DELETE FROM notetypes WHERE id=10").unwrap();}
        drop(c);
        let current=f.revision().await;assert_ne!(current,stale);
        let before=f.state();
        for wrapper in [false,true] {
            let arguments=json!({"note_type_id":"10","css":"generated revision fence"});
            let (name,mut args)=if wrapper {("preview_changes",json!({"action":"update_note_type","arguments":arguments}))}
                else {("update_note_type",arguments)};
            args["expected_revision"]=json!(stale);
            assert!(matches!(f.call(name,args.clone()).await,Err(DispatchFailure::Tool(ToolFailure::CollectionRevisionConflict))));
            args["expected_revision"]=json!(current);
            let result=f.call(name,args).await;
            if deleted {assert!(matches!(result,Err(DispatchFailure::Tool(ToolFailure::NotFound))));}
            else {assert_eq!(result.ok().unwrap()["expected_revision"],current);}
            assert_eq!(f.state(),before);assert_eq!(f.service.temp.used(),0);
        }
        if deleted {assert_eq!(f.call("list_operations",json!({})).await.ok().unwrap()["operations"],json!([]));}
    }
}

#[tokio::test]
async fn real_actions_refuse_stale_targets_and_mid_batch_failure_without_partial_publication() {
    let f=Fixture::new(true).await;let before=f.state();
    // Import writes its first staged row before detecting this duplicate in the
    // second row. No part of the failed batch may escape to the live collection.
    let result=f.call("preview_changes",json!({"action":"import_notes","arguments":{"deck_id":"1","note_type_id":"10",
        "field_mapping":{"action":"action"},"duplicate_policy":"reject","rows":[
            {"values":{"action":"delete"},"tags":[]},{"values":{"action":"delete"},"tags":[]}]}})).await;
    assert!(matches!(result,Err(DispatchFailure::Tool(ToolFailure::Conflict))));assert_eq!(f.state(),before);
    assert_eq!(f.call("list_operations",json!({})).await.ok().unwrap()["operations"],json!([]));
    let plan=f.preview("set_card_flags",json!({"card_ids":["1"],"flag":2})).await;
    let c=crate::collection::schema::open(&f.path,true).unwrap();
    c.execute("UPDATE cards SET flags=7 WHERE id=1",[]).unwrap();drop(c);
    // Exact row checking must catch an equal-count swap with unchanged col stamps.
    assert_eq!(f.revision().await,plan["expected_revision"]);
    let before=f.state();let result=f.call("apply_changes",json!({"plan_id":plan["plan_id"],"request_id":"generated-stale-real"})).await;
    assert!(matches!(result,Err(DispatchFailure::Tool(ToolFailure::Conflict))));assert_eq!(f.state(),before);
}

#[tokio::test]
async fn real_plan_receipt_and_replay_require_the_original_live_managed_grant() {
    let f=Fixture::new(true).await;
    let preview=f.preview("create_deck",json!({"name":"Generated private plan"})).await;
    let args=json!({"plan_id":preview["plan_id"],"request_id":"generated-private-plan"});
    let unmanaged=grant(&f.service,&f.browser,false).await;
    let other=grant(&f.service,&f.browser,true).await;let before=f.state();
    assert!(matches!(f.call_as(&unmanaged,"apply_changes",args.clone()).await,Err(DispatchFailure::Challenge(_))));
    assert!(matches!(f.call_as(&other,"apply_changes",args.clone()).await,Err(DispatchFailure::Tool(ToolFailure::NotFound))));
    assert_eq!(f.state(),before);
    let receipt=f.commit(&preview,"generated-private-plan").await;
    assert!(matches!(f.call_as(&other,"get_operation",json!({"operation_id":receipt["operation_id"]})).await,Err(DispatchFailure::Tool(ToolFailure::NotFound))));
    assert_eq!(f.call_as(&other,"list_operations",json!({})).await.ok().unwrap()["operations"],json!([]));
    let a=f.service.mcp_authority(&f.token,false).await.unwrap();
    let replay=transport::inputs::parse("apply_changes",args.as_object().unwrap().clone()).unwrap();
    f.service.oauth_revoke(f.browser.clone(),a.grant_id().into()).await.unwrap();
    let before=f.state();
    assert!(matches!(McpService::new(f.service.clone()).dispatch(a,replay).await,Err(DispatchFailure::Challenge(_))));
    assert_eq!(f.state(),before);
}

#[tokio::test]
async fn real_apply_rolls_back_when_its_grant_is_revoked_before_commit() {
    use std::sync::atomic::{AtomicBool,Ordering};
    let f=Fixture::new(true).await;
    let preview=f.preview("set_card_flags",json!({"card_ids":["1"],"flag":3})).await;
    let a=f.service.mcp_authority(&f.token,false).await.unwrap();
    let database=f.service.metadata.owner().database();let grant_id=a.grant_id().to_owned();
    let revoked=Arc::new(AtomicBool::new(false));let observed=revoked.clone();
    let bridge=McpService::new(f.service.clone()).with_test_probe(Arc::new(move |boundary| {
        if boundary==TestBoundary::BeforeCompletion && !observed.swap(true,Ordering::SeqCst) {
            let c=storage::open(database.clone(),false).unwrap();
            assert_eq!(c.execute("UPDATE oauth_grants SET revoked=1 WHERE id=?1",[&grant_id]).unwrap(),1);
        }
    }));
    let before=f.state();
    let args=json!({"plan_id":preview["plan_id"],"request_id":"generated-revoke-at-commit"});
    let call=transport::inputs::parse("apply_changes",args.as_object().unwrap().clone()).unwrap();
    assert!(matches!(bridge.dispatch(a,call).await,Err(DispatchFailure::Challenge(_))));
    assert!(revoked.load(Ordering::SeqCst));assert_eq!(f.state(),before);
    let c=crate::collection::schema::open(&f.path,false).unwrap();
    assert_eq!(c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),1);
}

#[tokio::test]
async fn real_registry_keeps_strict_types_limits_duplicates_and_destructive_gates() {
    let f=Fixture::new(true).await;let before=f.state();let revision=f.revision().await;
    for (name,args) in [
        ("create_deck",json!({"name":"Generated","expected_revision":1})),
        ("create_deck",json!({"name":"Generated","expected_revision":revision,"account_id":"other"})),
        ("set_card_flags",json!({"card_ids":["1"],"flag":1.0,"expected_revision":revision})),
        ("set_card_flags",json!({"card_ids":["1"],"flag":8,"expected_revision":revision})),
        ("set_card_flags",json!({"card_ids":["1","1"],"flag":1,"expected_revision":revision})),
        ("create_notes",json!({"notes":[{"deck_id":"1","note_type_id":"10","fields":{"action":null}}],"expected_revision":revision})),
        ("create_notes",json!({"notes":vec![json!({"deck_id":"1","note_type_id":"10","fields":{"action":"delete"}});1001],"expected_revision":revision})),
        ("manage_presets",json!({"mode":"remove","preset_id":"1","expected_revision":revision})),
        ("preview_changes",json!({"action":"delete_notes","arguments":{"notes":[]}})),
        ("preview_changes",json!({"action":"manage_tags","arguments":{"mode":"remove","notes":[],"tags":[]}})),
        ("preview_changes",json!({"action":"find_and_replace","arguments":{"notes":[],"find":"x","replacement":"y","regular_expression":false,"match_case":true,"target":{"mode":"delete"}}})),
    ] {
        assert!(transport::inputs::parse(name,args.as_object().unwrap().clone()).is_err(),"{name} must reject malformed or gated input");
    }
    let args=json!({"notes":vec![json!({"deck_id":"1","note_type_id":"10","fields":{"action":"delete"}});1000],"expected_revision":revision});
    assert!(transport::inputs::parse("create_notes",args.as_object().unwrap().clone()).is_ok());
    // Distinct JSON spellings of the same identity pass uniqueItems but must
    // still fail the domain's numeric duplicate check, without partial writes.
    let duplicate=f.call("preview_changes",json!({"action":"set_card_flags","arguments":{"card_ids":["1","01"],"flag":1}})).await;
    assert!(matches!(duplicate,Err(DispatchFailure::Tool(ToolFailure::InvalidInput))));
    let missing=f.call("preview_changes",json!({"action":"set_card_flags","arguments":{"card_ids":["1","999"],"flag":1}})).await;
    assert!(matches!(missing,Err(DispatchFailure::Tool(ToolFailure::NotFound))));
    let ordinals=f.call("preview_changes",json!({"action":"update_note_type","arguments":{"note_type_id":"10","fields":[{"ordinal":0,"name":"one"},{"ordinal":0,"name":"two"}]}})).await;
    assert!(matches!(ordinals,Err(DispatchFailure::Tool(ToolFailure::InvalidInput))));
    assert_eq!(f.state(),before);
}

impl Fixture {
    fn seed_deletion_type(&self) {
        use meguri_model::proto::{ProtoBlob,notetype::{NotetypeConfig,FieldConfig,TemplateConfig}};
        let c=crate::collection::schema::open(&self.path,true).unwrap();
        c.execute("INSERT OR IGNORE INTO notetypes VALUES(10,'Generated safety type',0,0,?1)",[ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned()]).unwrap();
        c.execute("INSERT OR IGNORE INTO fields VALUES(10,0,'Generated',?1)",[ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();
        let mut template=TemplateConfig::default();template.q_format="{{Generated}}".into();template.a_format="{{Generated}}".into();
        c.execute("INSERT OR IGNORE INTO templates VALUES(10,0,'Generated',0,0,?1)",[ProtoBlob::new(template).to_bytes().into_owned()]).unwrap();drop(c);
    }
    async fn deletion_preview(&self)->Value {
        self.seed_deletion_type();
        let before=self.state();
        let a=self.service.mcp_authority(&self.token,false).await.unwrap();
        let note=McpService::new(self.service.clone()).search_notes(a,serde_json::from_value(json!({"note_id":"1"})).unwrap()).await.unwrap().notes.remove(0);
        let preview=self.call("preview_changes",json!({"action":"delete_notes","arguments":{"notes":[{"note_id":"1","revision":note.revision,"card_ids":["1"]}]}})).await.ok().unwrap();
        assert_eq!(self.state(),before,"deletion preview must preserve the seeded collection");preview
    }
    async fn safety_path(&self)->(PathBuf,String) {
        let a=self.service.mcp_authority(&self.token,false).await.unwrap();
        (self.path.parent().unwrap().parent().unwrap().parent().unwrap().join("mcp-safety/safety.sqlite"),a.account_id().into())
    }
    async fn safety_media(&self,bytes:&[u8]) {
        use std::io::Write;
        use sha2::Digest;
        let a=self.service.mcp_authority(&self.token,false).await.unwrap();let root=self.service.metadata.owner();
        let blob=format!("blob-{}",crypto::random_token().unwrap());
        let directory=root.media_directory(a.account_id()).unwrap();
        let mut file=crate::storage::owned::open(&directory,&blob,false,true).unwrap();file.write_all(bytes).unwrap();file.sync_all().unwrap();directory.sync_all().unwrap();
        let mut c=crate::storage::open(root.database(),false).unwrap();let tx=c.transaction().unwrap();
        let content=crate::media::blobs::Content {blob,size:u64::try_from(bytes.len()).unwrap(),sha1:crate::media::blobs::hex(&sha1::Sha1::digest(bytes)),sha256:sha2::Sha256::digest(bytes).to_vec()};
        crate::media::index::apply(&tx,a.account_id(),&[("generated.bin".into(),Some(content))],&[true]).unwrap();tx.commit().unwrap();
    }
}

#[tokio::test]
async fn destructive_dispatch_captures_unmodified_snapshot_and_complete_media_then_operator_recovers() {
    let f=Fixture::new(true).await;
    f.safety_media(b"generated original media").await;
    let preview_started=crate::accounts::now();
    let preview=f.deletion_preview().await;
    let preview_finished=crate::accounts::now();
    assert_eq!(preview["backup_required"],true);assert_eq!(preview["backup_retained"],true);assert_eq!(preview["apply_allowed"],true);
    let point=preview["recovery"]["point_id"].as_str().unwrap().to_owned();
    assert_eq!(preview["recovery"],json!({"point_id":point,"expires_at":preview["expires_at"],
        "retention_seconds":mcp::safety::RETENTION_SECONDS,"retention_starts_at":"apply",
        "restore":"authenticated_local_operator_service_stopped"}));
    let provisional_deadline=preview["expires_at"].as_str().unwrap();
    assert!(provisional_deadline>=mg::expires_at(preview_started+mg::PLAN_SECONDS).unwrap().as_str());
    assert!(provisional_deadline<=mg::expires_at(preview_finished+mg::PLAN_SECONDS).unwrap().as_str());
    let (safety_path,account)=f.safety_path().await;
    let safety=rusqlite::Connection::open(&safety_path).unwrap();
    let stored:(i64,i64,i64)=safety.query_row("SELECT expires-created,(SELECT count(*) FROM media WHERE point=?1),expires FROM points WHERE id=?1",[&point],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!((stored.0,stored.1),(mcp::safety::RETENTION_SECONDS,1));
    let reservations:Vec<(String,i64)>=safety.prepare("SELECT point,too_old FROM preview_points").unwrap().query_map([],|r|Ok((r.get(0)?,r.get(1)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
    assert_eq!(reservations.len(),1);assert_eq!(reservations[0].0,point);
    assert!(mg::expires_at(reservations[0].1).unwrap().as_str()>=provisional_deadline);
    assert!(reservations[0].1<=preview_finished+mg::PLAN_SECONDS);
    assert!(stored.2>reservations[0].1);drop(safety);
    assert_eq!(f.service.temp.used(),0);
    let c=crate::collection::schema::open(&f.path,false).unwrap();assert_eq!(c.query_row("SELECT count(*) FROM notes",[],|r|r.get::<_,i64>(0)).unwrap(),1);drop(c);
    let args=json!({"plan_id":preview["plan_id"],"request_id":"generated-delete-and-recover"});
    let apply_started=crate::accounts::now();
    let receipt=f.call("apply_changes",args.clone()).await.ok().unwrap();assert_eq!(receipt["committed"],true);assert_eq!(receipt["backup_retained"],true);
    let safety=rusqlite::Connection::open(&safety_path).unwrap();
    let retained:(i64,i64)=safety.query_row("SELECT expires,(SELECT count(*) FROM media WHERE point=?1) FROM points WHERE id=?1",[&point],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert!(retained.0>=stored.2);assert!(retained.0>=apply_started+mcp::safety::RETENTION_SECONDS);assert_eq!(retained.1,1);
    assert_eq!(safety.query_row("SELECT count(*) FROM preview_points",[],|r|r.get::<_,i64>(0)).unwrap(),0);drop(safety);
    // Promotion changes only the deadline and removes the provisional marker.
    let mut recovery=preview["recovery"].clone();
    recovery.as_object_mut().unwrap().remove("retention_starts_at");
    recovery["expires_at"]=json!(mg::expires_at(retained.0).unwrap());
    assert_eq!(receipt["recovery"],recovery);
    assert_eq!(f.call("apply_changes",args).await.ok().unwrap(),receipt);
    assert_eq!(f.call("get_operation",json!({"operation_id":receipt["operation_id"]})).await.ok().unwrap(),receipt);
    let c=crate::collection::schema::open(&f.path,false).unwrap();
    assert_eq!(c.query_row("SELECT count(*) FROM notes",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(c.query_row("SELECT count(*) FROM cards",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    assert_eq!(c.query_row("SELECT count(*) FROM graves WHERE oid=1 AND type IN (0,1)",[],|r|r.get::<_,i64>(0)).unwrap(),2);drop(c);
    // Later media is deliberately changed; the point must hold original bytes.
    f.safety_media(b"generated later media").await;
    let generation=f.path.parent().unwrap().file_name().unwrap().to_str().unwrap().to_owned();
    let Fixture {_dir:dir,service,browser:_,token:_,path:_}=f;
    drop(service); // Offline command must acquire exclusive root ownership.
    let owner=dir.path().join("owner");let root=DataRoot::acquire(&owner,false).unwrap();
    let target=account.clone();
    tokio::task::spawn_blocking(move ||mcp::safety::operator(root,account,"generated management password".into(),mcp::safety::OperatorRequest::Restore {account:target,point,current_generation:generation})).await.unwrap().unwrap();
    let root=DataRoot::acquire(&owner,false).unwrap();
    let metadata=crate::storage::inspect(root.database()).unwrap();
    let account:String=metadata.query_row("SELECT id FROM accounts WHERE username='generated.admin'",[],|r|r.get(0)).unwrap();
    let c=crate::collection::schema::open(&root.collection_path(&account).unwrap(),false).unwrap();
    assert_eq!(c.query_row("SELECT flds,data FROM notes WHERE id=1",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).unwrap(),("generated content".into(),"opaque-note".into()));
    assert_eq!(c.query_row("SELECT data,future FROM cards WHERE id=1",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Vec<u8>>(1)?))).unwrap(),("opaque-card".into(),vec![0,255]));
    let media=crate::storage::backups::media(&metadata,&account,None).unwrap();
    use std::io::Read;let mut bytes=Vec::new();root.media_blob(&account,&media["generated.bin"].blob).unwrap().read_to_end(&mut bytes).unwrap();assert_eq!(bytes,b"generated original media");
    assert_eq!(metadata.query_row("SELECT epoch FROM account_data_epochs WHERE account_id=?1",[&account],|r|r.get::<_,i64>(0)).unwrap(),1);
}

#[tokio::test]
async fn destructive_apply_rechecks_real_point_but_committed_replay_outlives_retention() {
    let f=Fixture::new(true).await;let preview=f.deletion_preview().await;
    let (path,_)=f.safety_path().await;let safety=rusqlite::Connection::open(path).unwrap();
    safety.execute("UPDATE points SET expires=0",[]).unwrap();
    let args=json!({"plan_id":preview["plan_id"],"request_id":"generated-expired-point"});
    assert!(matches!(f.call("apply_changes",args.clone()).await,Err(DispatchFailure::Tool(ToolFailure::Conflict))));
    let c=crate::collection::schema::open(&f.path,false).unwrap();assert_eq!(c.query_row("SELECT count(*) FROM notes",[],|r|r.get::<_,i64>(0)).unwrap(),1);drop(c);
    safety.execute("UPDATE points SET expires=created+?1",[mcp::safety::RETENTION_SECONDS]).unwrap();
    let receipt=f.call("apply_changes",args.clone()).await.ok().unwrap();
    safety.execute("DELETE FROM media",[]).unwrap();safety.execute("DELETE FROM points",[]).unwrap();drop(safety);
    assert_eq!(f.call("apply_changes",args).await.ok().unwrap(),receipt);
}

#[tokio::test]
async fn destructive_apply_refuses_media_baseline_change_without_deleting_notes() {
    let f=Fixture::new(true).await;f.safety_media(b"generated baseline").await;
    let preview=f.deletion_preview().await;f.safety_media(b"generated concurrent change").await;
    assert!(matches!(f.call("apply_changes",json!({"plan_id":preview["plan_id"],"request_id":"generated-media-conflict"})).await,Err(DispatchFailure::Tool(ToolFailure::Conflict))));
    let c=crate::collection::schema::open(&f.path,false).unwrap();assert_eq!(c.query_row("SELECT count(*) FROM notes",[],|r|r.get::<_,i64>(0)).unwrap(),1);

}

#[tokio::test]
async fn destructive_dispatch_preserves_large_media_manifest_through_preview_apply_and_replay() {
    use std::io::Read;
    use sha2::Digest;
    const TOMBSTONES:i32=36_500;
    let f=Fixture::new(true).await;
    let original=b"generated large-library media";
    f.safety_media(original).await;
    let (safety_path,account)=f.safety_path().await;let root=f.service.metadata.owner();
    {
        let mut metadata=crate::storage::open(root.database(),false).unwrap();
        let tx=metadata.transaction().unwrap();let baseline=crate::media::index::cursor(&tx,&account).unwrap();
        {
            let mut insert=tx.prepare("INSERT INTO media_names(account_id,name,usn,blob) VALUES(?1,?2,?3,NULL)").unwrap();
            for index in 1..=TOMBSTONES {
                insert.execute(rusqlite::params![account,format!("generated-archived-study-audio-{index:05}.mp3"),baseline+index]).unwrap();
            }
        }
        tx.execute("UPDATE accounts SET media_usn=?2 WHERE id=?1",rusqlite::params![account,baseline+TOMBSTONES]).unwrap();
        tx.commit().unwrap();
    }
    let media_state=|| {
        let metadata=crate::storage::open(root.database(),false).unwrap();
        let mut query=metadata.prepare("SELECT name,usn,blob FROM media_names WHERE account_id=?1 ORDER BY name").unwrap();
        let rows=query.query_map([&account],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i32>(1)?,r.get::<_,Option<String>>(2)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
        (crate::media::index::cursor(&metadata,&account).unwrap(),rows)
    };
    let media_bytes=|| {
        let metadata=crate::storage::open(root.database(),false).unwrap();
        let media=crate::storage::backups::media(&metadata,&account,None).unwrap();assert_eq!(media.len(),1);
        let mut bytes=Vec::new();root.media_blob(&account,&media["generated.bin"].blob).unwrap().read_to_end(&mut bytes).unwrap();bytes
    };
    f.seed_deletion_type();
    let before=f.state();let before_media=media_state();
    assert_eq!(before_media.0,TOMBSTONES+1);assert_eq!(before_media.1.len(),TOMBSTONES as usize+1);
    assert!(before_media.1.len()>1024);
    assert!(before_media.1.iter().map(|(name,_,_)|name.len()).sum::<usize>()>1024*1024);
    assert_eq!(media_bytes(),original);
    let preview=f.deletion_preview().await;
    assert_eq!(preview["status"],"preview");assert_eq!(preview["apply_allowed"],true);
    assert_eq!(preview["backup_required"],true);assert_eq!(preview["backup_retained"],true);
    assert_eq!(f.state(),before);assert_eq!(media_state(),before_media);assert_eq!(media_bytes(),original);
    let point=preview["recovery"]["point_id"].as_str().unwrap();
    let retained=|| {
        let safety=rusqlite::Connection::open(&safety_path).unwrap();
        assert_eq!(safety.pragma_query_value::<i64,_>(None,"user_version",|r|r.get(0)).unwrap(),2);
        assert_eq!(safety.query_row("SELECT point FROM referenced_points WHERE point=?1",[point],|r|r.get::<_,String>(0)).unwrap(),point);
        assert_eq!(safety.query_row("SELECT count(*) FROM media WHERE point=?1",[point],|r|r.get::<_,i64>(0)).unwrap(),0);
        safety.query_row("SELECT manifest,collection,digest,size FROM points WHERE id=?1",[point],|r|Ok((r.get::<_,Vec<u8>>(0)?,r.get::<_,Vec<u8>>(1)?,r.get::<_,Vec<u8>>(2)?,r.get::<_,i64>(3)?))).unwrap()
    };
    let immutable=retained();
    {
        let (encoded,collection,digest,size)=&immutable;
        assert_eq!(*digest,sha2::Sha256::digest(encoded).to_vec());
        assert_eq!(*size,i64::try_from(encoded.len()+collection.len()).unwrap());
        assert!(encoded.len()>1024*1024);
        let manifest:Value=serde_json::from_slice(encoded).unwrap();let media=manifest["media"].as_array().unwrap();
        assert_eq!(manifest["referenced"],true);assert_eq!(manifest["account"],account);
        assert_eq!(manifest["collection_digest"],json!(sha2::Sha256::digest(collection).to_vec()));
        assert_eq!(media.len(),before_media.1.len());assert_eq!(manifest["state"]["media_usn"],before_media.0);
        for (entry,(name,usn,blob)) in media.iter().zip(&before_media.1) {
            assert_eq!(entry["name"],name.as_str());assert_eq!(entry["usn"],*usn);assert_eq!(entry["blob"],json!(blob));
            if blob.is_some() {
                assert_eq!(name,"generated.bin");assert_eq!(entry["size"],original.len());
                assert_eq!(entry["sha1"],crate::media::blobs::hex(&sha1::Sha1::digest(original)));
                assert_eq!(entry["sha256"],json!(sha2::Sha256::digest(original).to_vec()));
            } else {
                assert_eq!(entry["size"],0);assert_eq!(entry["sha1"],"");assert_eq!(entry["sha256"],json!([]));
            }
        }
        use std::{io::Write,os::unix::fs::OpenOptionsExt};
        let backup_path=f._dir.path().join("generated-large-library-backup.sqlite");
        let mut backup_file=std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&backup_path).unwrap();
        backup_file.write_all(collection).unwrap();
        let backup=crate::collection::schema::open(&backup_path,false).unwrap();
        assert_eq!(mcp::tokens::shape(&mg::images::capture(&backup).unwrap()).unwrap(),before);
    }
    assert_eq!(f.service.temp.used(),0);
    let args=json!({"plan_id":preview["plan_id"],"request_id":"generated-large-media-delete"});
    let receipt=f.call("apply_changes",args.clone()).await.ok().expect("large media manifest must allow destructive apply");
    assert_eq!(receipt["status"],"committed");assert_eq!(receipt["committed"],true);assert_eq!(receipt["backup_retained"],true);
    assert_eq!(receipt["recovery"]["point_id"],point);
    let after=f.state();assert_ne!(after,before);
    assert_eq!(retained(),immutable);assert_eq!(media_state(),before_media);assert_eq!(media_bytes(),original);
    assert_eq!(f.call("apply_changes",args).await.ok().unwrap(),receipt);assert_eq!(f.state(),after);
    assert_eq!(f.call("get_operation",json!({"operation_id":receipt["operation_id"]})).await.ok().unwrap(),receipt);
    let c=crate::collection::schema::open(&f.path,false).unwrap();
    assert_eq!(c.query_row("SELECT count(*) FROM notes",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(c.query_row("SELECT count(*) FROM cards",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    let graves:Vec<(i64,i64)>=c.prepare("SELECT oid,type FROM graves ORDER BY type,oid").unwrap().query_map([],|r|Ok((r.get(0)?,r.get(1)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
    assert_eq!(graves,vec![(1,0),(1,1)]);
    assert_eq!(media_state(),before_media);assert_eq!(media_bytes(),original);
    assert_eq!(retained(),immutable);assert_eq!(f.service.temp.used(),0);
}
