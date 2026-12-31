// SPDX-License-Identifier: MIT
//! Generated accounts, real bridge and loopback HTTP only. Boundary mutations
//! simulate invalidation/clock expiry; they are not lifecycle barrier proofs.
use super::*;
use crate::media;
use crate::mcp_transport::{self as transport, Access, AuthorizationRequest, Authorizer, BoxFuture};
use axum::response::Response;
use meguri_model::proto::{ProtoBlob, notetype::{FieldConfig, NotetypeConfig, TemplateConfig}};
use serde_json::json;
use sha2::Digest as _;
use std::collections::BTreeMap;

#[path = "search_tests.rs"]
mod search_tests;
mod attachment_store_tests;
mod feedback_tests;
#[cfg(feature="test-hooks")]
mod queue_tests;

const ORIGIN: &str = "https://mcp-generated.example.test";
struct Fixture { _temp: tempfile::TempDir, service: Arc<Service>, token: String, path: PathBuf }
impl Fixture {
    async fn new(write: bool) -> Self { Self::at(write,crate::config::LogLevel::Off).await }
    async fn at(write: bool, level: crate::config::LogLevel) -> Self {
        let temp=tempfile::tempdir().unwrap();
        let mut root=DataRoot::acquire(&temp.path().join("owner"),true).unwrap();root.init().unwrap();
        let setup=std::fs::read_to_string(root.setup_file()).unwrap().trim().to_owned();
        let mut config=crate::Config::new(ORIGIN,"127.0.0.1:0".parse().unwrap()).unwrap();
        config.log_level=level;
        let service=Service::open(root,config).await.unwrap();
        let ip="127.0.0.1".parse().unwrap();
        service.claim(ip,"setup",setup,"generated.admin","generated MCP password".into()).await.unwrap();
        let (_,session)=service.browser_login(ip,"generated.admin","generated MCP password".into()).await.unwrap();
        let browser=service.browser_authority(&session).await.unwrap();
        let verifier=crypto::random_token().unwrap();
        let challenge=base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, sha2::Sha256::digest(verifier.as_bytes()));
        let p:BTreeMap<String,String>=[("response_type","code".into()),("client_id","https://chatgpt.com/oauth/client.json".into()),
            ("redirect_uri","https://chatgpt.com/connector_platform_oauth_redirect".into()),("resource",format!("{ORIGIN}/mcp")),
            ("scope",oauth::scopes(write).into()),("code_challenge_method","S256".into()),("code_challenge",challenge)]
            .into_iter().map(|(k,v)|(k.into(),v)).collect();
        let redirect=service.oauth_begin(oauth::Authorization::parse(ORIGIN,&p).unwrap()).await.unwrap();
        let handle=redirect.split_once("#request=").unwrap().1;
        service.oauth_consent_read(browser.clone(),handle).await.unwrap();
        let redirect=service.oauth_consent_decide(browser,handle,if write {"read_write"} else {"read"}).await.unwrap();
        let url=url::Url::parse(&redirect).unwrap();
        let code=url.query_pairs().find(|(k,_)|k=="code").unwrap().1.into_owned();
        let p=[("grant_type","authorization_code".into()),("client_id","https://chatgpt.com/oauth/client.json".into()),
            ("code",code),("code_verifier",verifier),("resource",format!("{ORIGIN}/mcp"))]
            .into_iter().map(|(k,v)|(k.into(),v)).collect();
        let token=serde_json::to_value(service.oauth_token(p).await.unwrap()).unwrap()["access_token"].as_str().unwrap().to_owned();
        let a=service.mcp_authority(&token,false).await.unwrap();
        let path=service.metadata.owner().collection_path(a.account_id()).unwrap();
        let db=crate::collection::schema::open(&path,true).unwrap();
        db.execute("INSERT INTO notetypes VALUES(10,'Generated',0,0,?1)",[ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned()]).unwrap();
        db.execute("INSERT INTO fields VALUES(10,0,'Front',?1)",[ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();
        let mut template=TemplateConfig::default();template.q_format="{{Front}}".into();
        db.execute("INSERT INTO templates VALUES(10,0,'Generated',0,0,?1)",[ProtoBlob::new(template).to_bytes().into_owned()]).unwrap();
        db.execute_batch("INSERT INTO notes VALUES(1,'generated',10,0,0,'','original',0,0,0,''); INSERT INTO cards VALUES(1,1,1,0,0,0,0,0,1,0,0,0,0,0,0,0,0,'{}')").unwrap();
        Self {_temp:temp,service,token,path}
    }
    fn snapshot(&self) -> (String,i64,i64,i64,i64,i64) {
        let db=crate::collection::schema::open(&self.path,false).unwrap();
        db.query_row("SELECT flds,notes.mod,notes.usn,col.mod,col.usn,(SELECT count(*) FROM cards) FROM notes CROSS JOIN col WHERE notes.id=1",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))).unwrap()
    }
}

/// `/api/v1` answers for a grant that ends after it was admitted.
#[tokio::test]
async fn an_api_call_of_a_late_ended_grant_gets_its_challenge_and_changes_nothing() {
    use transport::{Backend as _, backend::ApiRefusal};
    let f=Fixture::new(true).await;
    let bridge=McpService::new(f.service.clone());
    let headers=|token: &str| axum::http::HeaderMap::from_iter([("authorization".parse().unwrap(),format!("Bearer {token}").parse().unwrap())]);
    let authority=bridge.authorize_api(&headers(&f.token),Access::Write).await.unwrap();
    // This writer was approved without management.
    assert!(matches!(bridge.authorize_api(&headers(&f.token),Access::Manage).await,Err(ApiRefusal::InsufficientScope(v)) if v.contains("Reconnect Meguri")));
    let before=f.snapshot();
    f.service.metadata.run(|c|{c.execute("UPDATE oauth_grants SET revoked=1",[])?;Ok(())}).await.unwrap();
    let edit=transport::inputs::parse("create_note",json!({"deck_id":"1","note_type_id":"10","fields":{"Front":"late"}}).as_object().unwrap().clone()).unwrap();
    let Err(transport::DispatchFailure::Challenge(response))=bridge.dispatch(authority.clone(),edit).await else {panic!("late grant wrote")};
    assert!(matches!(bridge.refuse_api(&authority,response.status(),Access::Write),ApiRefusal::InvalidToken(v) if v.contains("invalid_token")));
    assert!(matches!(bridge.authorize_api(&headers(&f.token),Access::Read).await,Err(ApiRefusal::InvalidToken(_))));
    assert!(matches!(bridge.authorize_api(&headers("meguri_wrong"),Access::Read).await,Err(ApiRefusal::InvalidKey)));
    assert_eq!(f.snapshot(),before);
}

#[cfg(feature="test-hooks")]
#[tokio::test]
async fn overlapping_same_account_read_only_searches_wait_and_both_return_the_note() {
    let f=Fixture::new(false).await;
    let authority=f.service.mcp_authority(&f.token,false).await.unwrap();
    let gate=f.service.mcp_publication_barrier(&authority).await.unwrap();
    let (admitted,admission)=tokio::sync::oneshot::channel();
    let (release,released)=std::sync::mpsc::sync_channel(1);
    let admitted=std::sync::Mutex::new(Some(admitted));
    let released=std::sync::Mutex::new(released);
    let first_bridge=McpService::new(f.service.clone()).with_test_probe(Arc::new(move |boundary| {
        if boundary==TestBoundary::Admitted {
            admitted.lock().unwrap().take().unwrap().send(()).unwrap();
            // Dropping the sender on any failure also unblocks this worker.
            released.lock().unwrap().recv_timeout(Duration::from_secs(10))
                .expect("first search must be released");
        }
    }));
    let first_authority=authority.clone();
    let first=tokio::spawn(async move {
        first_bridge.search_notes(first_authority,SearchInput {note_id:Some("1".into()),..Default::default()}).await
    });
    tokio::time::timeout(Duration::from_secs(5),admission).await
        .expect("first search must reach admission").unwrap();

    let second_bridge=McpService::new(f.service.clone());
    let second=second_bridge.search_notes(authority,SearchInput {note_id:Some("1".into()),..Default::default()});
    tokio::pin!(second);
    // The baseline completes with busy. A waiting implementation must actually
    // poll the shared lock before we release the first search; no start sleeps.
    let observed=tokio::time::timeout(Duration::from_secs(5),async {
        tokio::select! {
            result=&mut second => Some(result),
            _=gate.mcp_waiter_pending() => None,
        }
    }).await;
    // Release before inspecting any outcome, including an ordering timeout.
    release.send(()).unwrap();
    let first=tokio::time::timeout(Duration::from_secs(5),first).await
        .expect("first search must finish after release").unwrap().unwrap();
    let second=match observed.expect("second search must complete or join the lock wait") {
        Some(result)=>result,
        None=>tokio::time::timeout(Duration::from_secs(5),&mut second).await
            .expect("second search must finish after release"),
    }.expect("overlapping read-only search must wait instead of returning busy");
    for result in [first,second] {
        assert_eq!(result.notes.len(),1);
        assert_eq!(result.notes[0].note_id,"1");
        assert_eq!(result.notes[0].fields["Front"],"original");
    }
}

#[tokio::test]
async fn held_gate_bounds_reads_but_writes_refuse_immediately() {
    use transport::Backend as _;
    // A write-capable grant still receives read-oriented busy for a read call.
    let f=Fixture::new(true).await;
    let bridge=McpService::new(f.service.clone());
    let authority=f.service.mcp_authority(&f.token,true).await.unwrap();
    let gate=f.service.mcp_publication_barrier(&authority).await.unwrap();
    let held=gate.enter().await;
    for (name,args,write) in [
        ("search_notes",json!({"note_id":"1"}),false),
        ("list_decks_and_note_types",json!({}),false),
        ("edit_note",json!({"note_id":"1","revision":"stale","fields":{"Front":"changed"}}),true),
    ] {
        let call=transport::inputs::parse(name,args.as_object().unwrap().clone()).unwrap();
        let start=std::time::Instant::now();
        let result=bridge.dispatch(authority.clone(),call);
        #[cfg(feature="test-hooks")]
        let result=async {
            if write {
                tokio::select! {
                    result=result => result,
                    _=gate.waiter_pending() => panic!("writes must never join the read wait"),
                }
            } else {
                tokio::pin!(result);
                tokio::select! {
                    _=&mut result => panic!("held-gate read must wait before timing out"),
                    _=gate.waiter_pending() => {},
                }
                result.await
            }
        };
        let result=tokio::time::timeout(Duration::from_secs(5),result).await.unwrap();
        assert!(matches!(result,Err(transport::DispatchFailure::Diagnosed {
            failure:transport::ToolFailure::Busy,detail:Detail::PublicationGate
        })));
        if !write { assert!(start.elapsed()>=Duration::from_millis(500)); }
        assert!(gate.try_enter().is_none(),"independent holder must remain held");
    }
    drop(held);
    assert_eq!(f.snapshot().0,"original");
}

#[cfg(feature="test-hooks")]
#[tokio::test]
async fn queued_reads_release_worker_capacity_and_recheck_authorities() {
    use transport::Backend as _;
    for (mcp_queue,name) in [
        (false,"search_notes"),(false,"list_decks_and_note_types"),
        (true,"search_notes"),(true,"list_decks_and_note_types"),
    ] {
        for mutation in [None,Some("UPDATE oauth_grants SET revoked=1"),Some("UPDATE oauth_tokens SET expires_at=1")] {
            let f=Fixture::new(false).await;
            let bridge=McpService::new(f.service.clone());
            let authority=f.service.mcp_authority(&f.token,false).await.unwrap();
            let gate=f.service.mcp_publication_barrier(&authority).await.unwrap();
            let held=if mcp_queue {gate.enter_mcp().await} else {gate.enter().await};
            let args=if name=="search_notes" {json!({"note_id":"1"})} else {json!({})};
            let call=transport::inputs::parse(name,args.as_object().unwrap().clone()).unwrap();
            let queued=bridge.dispatch(authority,call);
            tokio::pin!(queued);
            tokio::time::timeout(Duration::from_secs(5),async {
                tokio::select! {
                    _=&mut queued => panic!("read must join the held gate"),
                    _=async { if mcp_queue {gate.mcp_waiter_pending().await} else {gate.waiter_pending().await} } => {},
                }
            }).await.unwrap();
            // All metadata/files permits are available during the gate wait.
            let capacity=f.service.metadata.test_hold_capacity();
            drop(capacity);
            if let Some(sql)=mutation {
                // Deliberate boundary invalidation, as in the existing late
                // revocation fixtures; production invalidation takes the gate.
                f.service.metadata.run(move |c| { c.execute(sql,[])?;Ok(()) }).await.unwrap();
            }
            drop(held);
            let result=tokio::time::timeout(Duration::from_secs(5),&mut queued).await.unwrap();
            if mutation.is_some() {
                assert!(matches!(result,Err(transport::DispatchFailure::Challenge(_))));
            } else {
                match result.ok().expect("queued read must succeed after release") {
                    transport::ToolOutput::Notes {notes,..} => assert_eq!(notes[0].fields["Front"],"original"),
                    transport::ToolOutput::Catalog {note_types,..} => assert_eq!(note_types[0].note_type_id,"10"),
                    _ => panic!("unexpected read result"),
                }
            }
        }
    }
}

struct Admission {
    bridge: Arc<McpService>,
    invalidate: Option<&'static str>,
    scope_probe: bool,
}
impl Authorizer<oauth::Authority> for Admission {
    fn authorize<'a>(&'a self, mut request: AuthorizationRequest<'a>) -> BoxFuture<'a,std::result::Result<oauth::Authority,Response>> {
        Box::pin(async move {
            // The scope-only probe deliberately supplies read authority to a
            // write dispatch, testing its defense after the HTTP seam.
            if self.scope_probe { request.required=Access::Read; }
            let authority=self.bridge.authorize(request).await?;
            if let Some(sql)=self.invalidate {
                self.bridge.service.metadata.run(move |c| { c.execute(sql,[])?;Ok(()) }).await.unwrap();
            }
            Ok(authority)
        })
    }
}

#[tokio::test]
async fn late_oauth_failures_challenge_without_releasing_stale_reads_or_committing() {
    for (sql,completion,scope_probe) in [
        (Some("UPDATE oauth_grants SET revoked=1"),false,false),
        (Some("UPDATE oauth_tokens SET expires_at=1"),false,false),
        (Some("UPDATE oauth_tokens SET expires_at=1"),true,false),
        (None,false,true),
    ] {
        for write in [false,true] {
            if scope_probe && !write {continue;}
            let f=Fixture::new(!scope_probe).await;
            let bridge=McpService::new(f.service.clone());
            let authority=f.service.mcp_authority(&f.token,false).await.unwrap();
            let read=bridge.search_notes(authority,SearchInput {note_id:Some("1".into()),..Default::default()}).await.unwrap();
            assert_eq!(read.notes[0].fields["Front"],"original");
            let revision=read.notes[0].revision.clone();
            let before=f.snapshot();
            let bridge=if completion {
                let database=f.service.metadata.owner().database().to_path_buf();
                bridge.with_test_probe(Arc::new(move |boundary| {
                    if boundary==TestBoundary::BeforeCompletion {
                        let db=storage::open(database.clone(), false).unwrap();
                        db.execute(sql.unwrap(),[]).unwrap();
                    }
                }))
            } else {bridge};
            let bridge=Arc::new(bridge);
            let admission=Arc::new(Admission {bridge:bridge.clone(),invalidate:if completion {None} else {sql},scope_probe});
            let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address=listener.local_addr().unwrap();
            let config=crate::Config::new(ORIGIN,address).unwrap();
            let (router,control)=transport::router(&config,admission,bridge);
            let (stop,stopped)=tokio::sync::oneshot::channel();
            let server=tokio::spawn(async move {axum::serve(listener,router).with_graceful_shutdown(async {let _=stopped.await;}).await.unwrap();});
            let (name,arguments)=if write {("edit_note",json!({"note_id":"1","revision":revision,"fields":{"Front":"changed"}}))}
                else {("search_notes",json!({"note_id":"1"}))};
            let response=reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).build().unwrap()
                .post(format!("http://{address}/mcp")).bearer_auth(&f.token).header("mcp-protocol-version","2025-11-25")
                .json(&json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":name,"arguments":arguments}})).send().await.unwrap();
            assert_eq!(response.status(),if scope_probe {403} else {401});
            let challenge=response.headers()["www-authenticate"].to_str().unwrap();
            assert!(challenge.contains(if scope_probe {"insufficient_scope"} else {"invalid_token"}));
            assert!(challenge.contains(&format!("{ORIGIN}/.well-known/oauth-protected-resource/mcp")));
            let body=response.text().await.unwrap();
            assert!(body.is_empty(),"must not release a tool result: {body}");
            assert_eq!(f.snapshot(),before);
            control.close();stop.send(()).unwrap();server.await.unwrap();control.idle().await;
        }
    }
}

fn generated_audio() -> Vec<u8> {
    // Two complete MPEG-1 layer III frames with fixture-owned payloads.
    let mut bytes=vec![0;834];
    for at in [0,417] { bytes[at..at+4].copy_from_slice(&[0xff,0xfb,0x90,0]); }
    bytes
}
fn media_type(f: &Fixture) {
    use meguri_model::proto::{deck::{DeckCommon,DeckKind,DeckKindMessage,NormalDeck},deck_config::DeckConfigMessage};
    let db=crate::collection::schema::open(&f.path,true).unwrap();
    let common=ProtoBlob::new(DeckCommon::default()).to_bytes().into_owned();
    let mut normal=NormalDeck::default();normal.config_id=1;
    let kind=ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned();
    db.execute("INSERT OR REPLACE INTO decks VALUES(1,'Generated deck',0,0,?1,?2)",rusqlite::params![common,kind]).unwrap();
    db.execute("INSERT OR REPLACE INTO deck_config VALUES(1,'Generated preset',0,0,?1)",[ProtoBlob::new(DeckConfigMessage::default()).to_bytes().into_owned()]).unwrap();
    db.execute("INSERT INTO fields VALUES(10,1,'Back',?1)",[ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();
    db.execute("UPDATE notes SET flds='original'||char(31)||'kept' WHERE id=1",[]).unwrap();
}
async fn mapped(bridge: &McpService, f: &Fixture, name: &str, args: serde_json::Value) -> std::result::Result<transport::ToolOutput,transport::DispatchFailure> {
    use transport::Backend as _;
    let authority=f.service.mcp_authority(&f.token,true).await.unwrap();
    bridge.dispatch(authority,transport::inputs::parse(name,args.as_object().unwrap().clone()).unwrap()).await
}
fn media_counts(f: &Fixture) -> (i64,i64,usize) {
    let root=f.service.metadata.owner();
    let db=storage::inspect(root.database()).unwrap();
    let usn=db.query_row("SELECT media_usn FROM accounts",[],|r|r.get(0)).unwrap();
    let rows=db.query_row("SELECT count(*) FROM media_names",[],|r|r.get(0)).unwrap();
    let a: String=db.query_row("SELECT id FROM accounts",[],|r|r.get(0)).unwrap();
    let durable=std::fs::read_dir(root.stores(&a).unwrap().media).unwrap().filter(|e|e.as_ref().unwrap().file_name().to_string_lossy().starts_with("blob-")).count();
    (usn,rows,durable)
}
#[tokio::test]
async fn direct_mapping_reuses_bytes_and_stale_or_invalid_notes_leave_no_durable_blobs() {
    let f=Fixture::new(true).await;media_type(&f);
    let mut bridge=McpService::new(f.service.clone());
    let fetched=Arc::new(std::sync::atomic::AtomicUsize::new(0));let count=fetched.clone();
    bridge.direct_fixture=Some(Arc::new(move |url| {
        assert_eq!(url,"https://files.oaiusercontent.com/generated?secret=synthetic");
        count.fetch_add(1,std::sync::atomic::Ordering::SeqCst);Ok(generated_audio())
    }));
    let files=json!([{"download_url":"https://files.oaiusercontent.com/generated?secret=synthetic","file_id":"fixture-secret","file_name":"untrusted.png","mime_type":"image/png"}]);
    let created=mapped(&bridge,&f,"create_note",json!({"deck_id":"1","note_type_id":"10","fields":{"Front":"question"},"files":files,"file_fields":["Back"]})).await;
    let transport::ToolOutput::Changed {note_id,revision}=created.ok().unwrap() else {panic!()};
    let a=f.service.mcp_authority(&f.token,true).await.unwrap();
    let read=bridge.search_notes(a,SearchInput {note_id:Some(note_id.clone()),..Default::default()}).await.unwrap();
    assert_eq!(read.notes[0].fields["Front"],"question");
    let reference=read.notes[0].fields["Back"].clone();
    assert!(reference.starts_with("[sound:meguri-"));assert!(reference.ends_with(".mp3]"));
    assert_eq!(media_counts(&f),(1,1,1));
    // Supplied replacements are the base text. Omitted fields keep stored text.
    let edited=mapped(&bridge,&f,"edit_note",json!({"note_id":note_id,"revision":revision,"fields":{"Back":"answer"},"files":files,"file_fields":["Back"]})).await;
    let transport::ToolOutput::Changed {revision:new_revision,..}=edited.ok().unwrap() else {panic!()};
    assert_ne!(new_revision,revision);assert_eq!(media_counts(&f),(1,1,1));
    let noop=mapped(&bridge,&f,"edit_note",json!({"note_id":note_id,"revision":new_revision,"files":files,"file_fields":["Back"]})).await;
    let transport::ToolOutput::Changed {revision:unchanged,..}=noop.ok().unwrap() else {panic!()};
    assert_eq!(unchanged,new_revision);assert_eq!(media_counts(&f),(1,1,1));
    let stale=mapped(&bridge,&f,"edit_note",json!({"note_id":note_id,"revision":revision,"files":files,"file_fields":["Front"]})).await;
    assert!(matches!(stale,Err(transport::DispatchFailure::Tool(transport::ToolFailure::Conflict))));
    // Different valid bytes need a new temporary, but invalid fields cannot publish it.
    bridge.direct_fixture=Some(Arc::new(|_| {let mut bytes=generated_audio();bytes[50]=1;Ok(bytes)}));
    let invalid=mapped(&bridge,&f,"create_note",json!({"deck_id":"1","note_type_id":"10","fields":{},"files":files,"file_fields":["Unknown"]})).await;
    assert!(matches!(invalid,Err(transport::DispatchFailure::Tool(transport::ToolFailure::InvalidInput))));
    let stale=mapped(&bridge,&f,"edit_note",json!({"note_id":note_id,"revision":revision,"files":files,"file_fields":["Front"]})).await;
    assert!(matches!(stale,Err(transport::DispatchFailure::Tool(transport::ToolFailure::Conflict))));
    assert_eq!(media_counts(&f),(1,1,1));
    // A no-op note can still need its previously referenced media installed.
    bridge.direct_fixture=Some(Arc::new(|_| Ok(generated_audio())));
    let db=storage::open(f.service.metadata.owner().database(),false).unwrap();
    db.execute("UPDATE media_names SET blob=NULL",[]).unwrap();drop(db);
    let again=mapped(&bridge,&f,"edit_note",json!({"note_id":note_id,"revision":new_revision,"files":files,"file_fields":["Back"]})).await;
    let transport::ToolOutput::Changed { revision:installed,.. }=again.ok().unwrap() else {panic!()};
    assert_eq!(installed,new_revision);
    assert_eq!(media_counts(&f),(2,1,2));
    assert_eq!(fetched.load(std::sync::atomic::Ordering::SeqCst),4);
}
#[tokio::test]
async fn direct_refusals_and_late_revocation_or_expiry_never_publish() {
    for mutation in ["UPDATE oauth_grants SET revoked=1","UPDATE oauth_tokens SET expires_at=1"] {
        let f=Fixture::new(true).await;
        let mut bridge=McpService::new(f.service.clone());
        let database=f.service.metadata.owner().database();
        // Grant and token changes occur after the request pin, during acquisition.
        bridge.direct_fixture=Some(Arc::new(move |_| {
            let db=storage::open(database.clone(),false).unwrap();db.execute(mutation,[]).unwrap();Ok(generated_audio())
        }));
        let before=f.snapshot();
        let result=mapped(&bridge,&f,"edit_note",json!({"note_id":"1","revision":"stale","files":[{"download_url":"https://files.oaiusercontent.com/generated","file_id":"f"}],"file_fields":["Front"]})).await;
        assert!(matches!(result,Err(transport::DispatchFailure::Challenge(_))));
        assert_eq!(f.snapshot(),before);assert_eq!(media_counts(&f),(0,0,0));
    }
    let f=Fixture::new(true).await;
    let mut bridge=McpService::new(f.service.clone());
    bridge.direct_fixture=Some(Arc::new(|_| panic!("a refused URL must not reach the fixture")));
    let before=f.snapshot();
    for (url,expected) in [
        ("https://files.oaiusercontent.com/generated\n",Detail::AttachmentUrlCharacters),
        ("https://files.oaiusercontent.com/\\generated",Detail::AttachmentUrlCharacters),
        ("not a URL",Detail::AttachmentUrlParse),
        ("http://files.oaiusercontent.com/generated",Detail::AttachmentUrlScheme),
        ("https://untrusted.example.test/generated",Detail::AttachmentUrlHost),
        ("https://files.oaiusercontent.com:444/generated",Detail::AttachmentUrlPort),
        ("https://user@files.oaiusercontent.com/generated",Detail::AttachmentUrlUserinfo),
        ("https://:secret@files.oaiusercontent.com/generated",Detail::AttachmentUrlUserinfo),
        ("https://@files.oaiusercontent.com/generated",Detail::AttachmentUrlRawAt),
        ("https://files.oaiusercontent.com?secret=@fixture",Detail::AttachmentUrlRawAt),
        ("https://files.oaiusercontent.com/generated#fragment",Detail::AttachmentUrlFragment),
    ] {
        for (name,args) in [
            ("edit_note",json!({"note_id":"1","revision":"stale"})),
            ("create_note",json!({"deck_id":"1","note_type_id":"10","fields":{}})),
        ] {
            let mut args=args;
            args["files"]=json!([{"download_url":url,"file_id":"f"}]);
            args["file_fields"]=json!(["Front"]);
            let result=mapped(&bridge,&f,name,args).await;
            assert!(matches!(result,Err(transport::DispatchFailure::Diagnosed {
                failure:transport::ToolFailure::AttachmentUnavailable,detail,
            }) if detail==expected));
        }
    }
    assert_eq!(f.snapshot(),before);
    assert_eq!(media_counts(&f),(0,0,0));
}

#[tokio::test]
async fn upload_expiry_is_generic_and_never_publishes_media() {
    let f=Fixture::new(true).await;
    let bridge=McpService::new(f.service.clone());
    let a=f.service.mcp_authority(&f.token,true).await.unwrap();
    let (id,_,_)=bridge.prepare_media_upload(a).await.unwrap();
    f.service.mcp_uploads.expire_fixture(&id);
    let result=mapped(&bridge,&f,"edit_note",json!({"note_id":"1","revision":"irrelevant","uploads":[{"upload_id":id,"field":"Front"}]})).await;
    assert!(matches!(result,Err(transport::DispatchFailure::Tool(transport::ToolFailure::AttachmentUnavailable))));
    assert_eq!(media_counts(&f),(0,0,0));
}
#[tokio::test]
async fn occupied_generated_media_names_compare_actual_bytes_before_coordination() {
    use std::io::Write;
    let f=Fixture::new(true).await;
    let root=f.service.metadata.owner();let a=f.service.mcp_authority(&f.token,true).await.unwrap();
    let value=Arc::new(attachments::Validated::new(generated_audio()).unwrap());
    // Deliberately occupy the generated name through ordinary media storage with
    // different valid bytes and matching metadata for those different bytes.
    let mut other=generated_audio();other[50]=1;
    let mut temp=media::blobs::Temporary::create(&root,a.account_id(),f.service.temp.clone()).unwrap();temp.write_all(&other).unwrap();
    let content=media::blobs::Content {blob:temp.publish().unwrap(),size:other.len() as u64,
        sha1:media::blobs::hex(&sha1::Sha1::digest(&other)),sha256:sha2::Sha256::digest(&other).to_vec()};
    let mut db=storage::open(root.database(),false).unwrap();let tx=db.transaction().unwrap();
    media::index::apply(&tx,a.account_id(),&[(value.name.clone(),Some(content))],&[true]).unwrap();tx.commit().unwrap();drop(db);
    let result=media::prepare_insert(&root,a.account_id(),vec![value],f.service.temp.clone());
    assert!(matches!(result,Err(Error {code:"attachment_conflict",..})));assert_eq!(media_counts(&f),(1,1,1));
}
#[cfg(feature="test-hooks")]
#[tokio::test]
async fn media_blob_durability_failure_rolls_back_note_before_metadata_commit() {
    let f=Fixture::new(true).await;media_type(&f);
    let original=f.service.mcp_authority(&f.token,true).await.unwrap();
    let root=f.service.metadata.owner();
    let value=Arc::new(attachments::Validated::new(generated_audio()).unwrap());
    let mut prepared=media::prepare_insert(&root,original.account_id(),vec![value],f.service.temp.clone()).unwrap();
    let barrier=f.service.mcp_publication_barrier(&original).await.unwrap();
    let queue=barrier.enter_mcp().await;let guard=barrier.try_enter().unwrap();
    let before=f.snapshot();
    let path=f.path.clone();let sessions=f.service.normal_sessions.clone();let backend=Backend::new(f.service.mcp_key);
    let result=f.service.metadata.files(move |_| {
        let pin=root.pin_collection(&path)?;
        let publication=path.parent().unwrap().file_name().unwrap().to_str().unwrap().to_owned();
        let context=Context {account:original.account_id().to_owned(),publication:original.publication_context(&publication)};
        let held=Arc::new(HeldPublication {root:root.clone(),path:path.clone(),_pin:pin,_barrier:barrier,_guard:guard,_queue:queue});
        let authority=CollectionAuthority {original,context,held,sessions,write:true,manage:false,probe:None};
        let mut install=||crate::test_hooks::storage_failure("media_before_blob_durability",||media::install_insert(&root,&authority.original,&mut prepared));
        backend.create_note_with_media(&path,&authority,CreateInput {deck_id:"1".into(),note_type_id:"10".into(),
            fields:mcp::Fields(BTreeMap::from([("Front".into(),"new question".into())])),tags:None},&Runtime,&[],Some(&mut install))
    }).await;
    assert!(result.is_err());assert_eq!(f.snapshot(),before);assert_eq!(media_counts(&f),(0,0,0));
    let db=crate::collection::schema::open(&f.path,false).unwrap();
    assert_eq!(db.query_row::<i64,_,_>("SELECT count(*) FROM notes",[],|r|r.get(0)).unwrap(),1);
}

use crate::mcp_service::attachment_formats as expanded_fixtures;
#[tokio::test]
async fn direct_expanded_types_ignore_metadata_and_keep_immutable_media_on_reuse() {
    let f=Fixture::new(true).await; media_type(&f);
    let mut bridge=McpService::new(f.service.clone());
    let files=json!([{"download_url":"https://files.oaiusercontent.com/generated","file_id":"fixture","file_name":"misleading.svg","mime_type":"text/html"}]);
    for (index,(ext,bytes,template)) in [
        ("gif",expanded_fixtures::gif(),"<img src=\"NAME\">"),
        ("wav",expanded_fixtures::wav(),"[sound:NAME]"),
        ("ogg",expanded_fixtures::ogg(true),"<audio controls src=\"NAME\"></audio>"),
        ("pdf",expanded_fixtures::pdf(),"<a href=\"NAME\">Open PDF</a><object data=\"NAME\" hidden></object>"),
    ].into_iter().enumerate() {
        let digest=crypto::digest(&bytes); let source=bytes.clone();
        bridge.direct_fixture=Some(Arc::new(move |_|Ok(source.clone())));
        let result=mapped(&bridge,&f,"create_note",json!({"deck_id":"1","note_type_id":"10","fields":{"Front":"question"},"files":files,"file_fields":["Back"]})).await;
        let transport::ToolOutput::Changed {note_id,revision}=result.ok().unwrap() else {panic!()};
        let authority=f.service.mcp_authority(&f.token,true).await.unwrap();
        let read=bridge.search_notes(authority,SearchInput {note_id:Some(note_id.clone()),..Default::default()}).await.unwrap();
        let name=format!("meguri-{}.{ext}",media::blobs::hex(&digest));
        assert_eq!(read.notes[0].fields["Back"],template.replace("NAME",&name));
        let expected=(index as i64+1,index as i64+1,index+1); assert_eq!(media_counts(&f),expected);
        let noop=mapped(&bridge,&f,"edit_note",json!({"note_id":note_id,"revision":revision,"files":files,"file_fields":["Back"]})).await;
        let transport::ToolOutput::Changed {revision:unchanged,..}=noop.ok().unwrap() else {panic!()};
        assert_eq!(unchanged,revision); assert_eq!(media_counts(&f),expected);
    }
    for bytes in [b"<html>active</html>".to_vec(),expanded_fixtures::pdf_with(b"/JS (active)")] {
        bridge.direct_fixture=Some(Arc::new(move |_|Ok(bytes.clone())));
        let result=mapped(&bridge,&f,"create_note",json!({"deck_id":"1","note_type_id":"10","fields":{},"files":files,"file_fields":["Front"]})).await;
        assert!(matches!(result,Err(transport::DispatchFailure::Tool(transport::ToolFailure::AttachmentInvalid))));
        assert_eq!(media_counts(&f),(4,4,4));
    }
}

#[cfg(feature="test-hooks")]
async fn export_browser(f: &Fixture) -> crate::accounts::BrowserAuthority {
    let (_, secret)=f.service.browser_login("127.0.0.1".parse().unwrap(),"generated.admin","generated MCP password".into()).await.unwrap();
    f.service.browser_authority(&secret).await.unwrap()
}
async fn export_ticket(f: &Fixture) -> String {
    let bridge=McpService::new(f.service.clone());
    let a=f.service.mcp_authority(&f.token,false).await.unwrap();
    let (url,token,_)=bridge.download_collection(a).await.unwrap();
    assert!(url.ends_with("/api/mcp/collection-download"));
    assert!(!url.contains(&token));
    token
}
#[tokio::test]
async fn export_expiry_and_ticket_limit_are_bounded_and_lazily_reclaimed() {
    let f=Fixture::new(false).await;
    let mut tickets=Vec::new();for _ in 0..8 {tickets.push(export_ticket(&f).await);}
    let bridge=McpService::new(f.service.clone());
    let a=f.service.mcp_authority(&f.token,false).await.unwrap();
    assert_eq!(bridge.download_collection(a.clone()).await.unwrap_err().code,"busy");
    f.service.mcp_exports.expire_fixture(&tickets[0]);
    assert_eq!(f.service.redeem_collection(&tickets[0]).await.err().unwrap().code,"capability_invalid");
    bridge.download_collection(a).await.unwrap();
}
#[cfg(feature="test-hooks")]
#[tokio::test]
async fn export_failed_preparation_retains_ticket_and_replay_is_atomic() {
    use axum::body::to_bytes;
    let f=Fixture::new(false).await;
    let ticket=export_ticket(&f).await;
    let full=f.service.temp.reserve(f.service.config.temp_bytes.get()).unwrap();
    assert_eq!(f.service.redeem_collection(&ticket).await.err().unwrap().code,"storage_unavailable");
    assert_eq!(f.service.temp.used(),f.service.config.temp_bytes.get());
    drop(full);assert_eq!(f.service.temp.used(),0);
    let ready=f.service.hooks.arm("collection_export_ready");
    let owner=f.service.clone();let original_ticket=ticket.clone();
    let mut first=tokio::spawn(async move {owner.redeem_collection(&original_ticket).await});
    tokio::time::timeout(Duration::from_secs(10),async {
        tokio::select! {
            _=ready.arrived()=>{},
            _=&mut first=>panic!("first redemption completed before export ready"),
        }
    }).await.unwrap();
    // The first copy has closed its source. Let the second consume the ticket
    // before the first reaches its final atomic replay check.
    let second=tokio::time::timeout(Duration::from_secs(5),f.service.redeem_collection(&ticket)).await;
    ready.resume();
    let first=tokio::time::timeout(Duration::from_secs(5),first).await.unwrap().unwrap();
    let response=second.unwrap().unwrap();
    assert_eq!(first.err().unwrap().code,"capability_invalid");
    assert!(to_bytes(response.into_body(),1024*1024).await.unwrap().starts_with(b"SQLite format 3\0"));
    assert_eq!(f.service.temp.used(),0);
}
#[cfg(feature="test-hooks")]
#[tokio::test]
async fn export_completion_rechecks_authority_and_publication_after_copy() {
    for mutation in ["revoke","expiry","publication","reset"] {
        let f=Fixture::new(false).await;
        let a=f.service.mcp_authority(&f.token,false).await.unwrap();
        let ticket=export_ticket(&f).await;
        let ready=f.service.hooks.arm("collection_export_ready");
        let owner=f.service.clone();let original_ticket=ticket.clone();
        let work=tokio::spawn(async move {owner.redeem_collection(&original_ticket).await});
        tokio::time::timeout(Duration::from_secs(10),ready.arrived()).await.unwrap();
        // A ready export owns staging/capacity, but neither the barrier nor a
        // metadata slot: lifecycle changes can complete before we let it finish.
        match mutation {
            "reset"=>{let browser=export_browser(&f).await;f.service.reset_data(browser,a.account_id().into()).await.unwrap();},
            _=>{
                let gate=f.service.mcp_publication_barrier(&a).await.unwrap();let guard=gate.enter().await;
                let id=a.account_id().to_owned();
                f.service.metadata.files(move |root| {
                    let _held=(gate,guard);
                    if mutation=="revoke" {
                        let db=storage::open(root.database(),false)?;db.execute("UPDATE oauth_grants SET revoked=1",[])?;
                    } else if mutation=="expiry" {
                        let db=storage::open(root.database(),false)?;db.execute("UPDATE oauth_tokens SET expires_at=0",[])?;
                    } else {
                        let stage=root.stage_collection(&id)?;
                        crate::collection::schema::create_blank(&stage.path,123,456)?;stage.activate()?;
                    }
                    Ok(())
                }).await.unwrap();
            }
        }
        ready.resume();assert!(work.await.unwrap().is_err(),"{mutation}");
        assert_eq!(f.service.temp.used(),0);
        if mutation=="publication" {
            // Full replacement leaves the grant alive. Failure consumed no ticket.
            let response=f.service.redeem_collection(&ticket).await.unwrap();
            axum::body::to_bytes(response.into_body(),1024*1024).await.unwrap();
        }
    }
}

#[tokio::test]
async fn export_capacity_and_private_stage_survive_buffering_until_response_drop() {
    use crate::collection::mcp::study::{self, session::{Session, Sessions}};
    let f=Fixture::new(false).await;
    let first=export_ticket(&f).await;let second=export_ticket(&f).await;let third=export_ticket(&f).await;
    let first=f.service.redeem_collection(&first).await.unwrap();
    let second=f.service.redeem_collection(&second).await.unwrap();
    assert!(f.service.temp.used()>0);
    let authority=f.service.mcp_authority(&f.token,false).await.unwrap();
    let account=authority.account_id();
    // Capture a real outgoing review row and record it through the study helpers.
    {
        let mut c=crate::collection::schema::open_mcp(&f.path,true).unwrap();
        let capture=study::Capture::install(&c).unwrap();
        let tx=c.transaction().unwrap();
        tx.execute("INSERT INTO revlog VALUES(1,1,0,3,1,0,2500,1000,0)",[]).unwrap();
        let mut slot=Some(Session::new("generated-export-generation",0,[0;32],json!({"all":true}),0,0).unwrap());
        let old=slot.clone();
        study::record(&mut slot,&old,"answer",capture.changes(&tx).unwrap()).unwrap();
        tx.commit().unwrap();
        let session=slot.unwrap();assert_eq!(session.undo.len(),1);
        Sessions::insert(&mut *f.service.study_sessions.lock().unwrap(),account,session);
    }
    assert_eq!(f.service.redeem_collection(&third).await.err().unwrap().code,"busy");
    assert_eq!(f.service.study_sessions.lock().unwrap()[account].undo.len(),1,"capacity refusal preserves study history");
    drop(first);drop(second);
    tokio::time::timeout(Duration::from_secs(5),f.service.mcp_exports.idle_fixture()).await.unwrap();
    assert_eq!(f.service.temp.used(),0);
    let full=f.service.temp.reserve(f.service.config.temp_bytes.get()).unwrap();
    assert_eq!(f.service.redeem_collection(&third).await.err().unwrap().code,"storage_unavailable");
    assert_eq!(f.service.study_sessions.lock().unwrap()[account].undo.len(),1,"staging admission refusal preserves study history");
    drop(full);
    let bridge=McpService::new(f.service.clone());
    let (_,notes,_,_)=bridge.download_notes(authority.clone(),json!({"format":"csv","fields":["Front"]})).await.unwrap();
    let notes=f.service.redeem_collection(&notes).await.unwrap();
    axum::body::to_bytes(notes.into_body(),1024*1024).await.unwrap();
    assert_eq!(f.service.study_sessions.lock().unwrap()[account].undo.len(),1,"notes export preserves study history");
    let response=f.service.redeem_collection(&third).await.unwrap();
    assert!(f.service.study_sessions.lock().unwrap()[account].undo.is_empty(),"admitted collection snapshot invalidates outgoing study history");
    axum::body::to_bytes(response.into_body(),1024*1024).await.unwrap();
    assert_eq!(f.service.temp.used(),0);
    assert_eq!(std::fs::read_dir(f.path.parent().unwrap().parent().unwrap()).unwrap().count(),1,"all unpublished export stages removed");
}

#[cfg(feature="test-hooks")]
#[tokio::test]
async fn export_prepared_stage_is_fenced_by_reset_and_cancellation_releases_its_lease() {
    for cancel in [false,true] {
        let f=Fixture::new(false).await;
        let a=f.service.mcp_authority(&f.token,false).await.unwrap();
        let ticket=export_ticket(&f).await;
        let pinned=f.service.hooks.arm("collection_export_pinned");
        let owner=f.service.clone();
        let work=tokio::spawn(async move {owner.redeem_collection(&ticket).await});
        tokio::time::timeout(Duration::from_secs(10),pinned.arrived()).await.unwrap();
        let generations=f.path.parent().unwrap().parent().unwrap();
        assert_eq!(std::fs::read_dir(generations).unwrap().count(),2,"stage already created under original guard");
        assert!(f.service.temp.used()>0);
        if cancel {
            work.abort();assert!(work.await.unwrap_err().is_cancelled());pinned.resume();
        } else {
            // Reset can finish while the expensive backup has not started.
            let browser=export_browser(&f).await;
            tokio::time::timeout(Duration::from_secs(10),f.service.reset_data(browser,a.account_id().into())).await.unwrap().unwrap();
            let before=std::fs::read_dir(generations).unwrap().map(|e|e.unwrap().file_name()).collect::<std::collections::BTreeSet<_>>();
            pinned.resume();assert!(work.await.unwrap().is_err());
            let after=std::fs::read_dir(generations).unwrap().map(|e|e.unwrap().file_name()).collect::<std::collections::BTreeSet<_>>();
            assert_eq!(after,before,"old preparation cannot stage in the replacement account");
        }
        tokio::time::timeout(Duration::from_secs(5),f.service.mcp_exports.idle_fixture()).await.unwrap();
        assert_eq!(f.service.temp.used(),0);
        assert_eq!(std::fs::read_dir(generations).unwrap().count(),1,"no unpublished stage remains");
    }
}

#[cfg(feature="test-hooks")]
#[tokio::test]
async fn online_maintenance_keeps_mcp_stages_and_equality_work_without_blocking_native_publication() {
    for reuse in [false,true] {
        let f=Fixture::new(true).await;media_type(&f);
        let mut bridge=McpService::new(f.service.clone());
        bridge.direct_fixture=Some(Arc::new(|_|Ok(generated_audio())));
        let args=json!({"deck_id":"1","note_type_id":"10","fields":{"Front":"question"},
            "files":[{"download_url":"https://files.oaiusercontent.com/generated","file_id":"generated","file_name":"generated.mp3","mime_type":"audio/mpeg"}],"file_fields":["Back"]});
        if reuse {mapped(&bridge,&f,"create_note",args.clone()).await.ok().unwrap();}
        let original=f.service.mcp_authority(&f.token,true).await.unwrap();
        let root=f.service.metadata.owner();let directory=root.stores(original.account_id()).unwrap().media;
        let pause=f.service.hooks.arm("mcp_media_prepared");
        let authority=original.clone();let arguments=args.clone();
        let pending=tokio::spawn(async move {
            use transport::Backend as _;
            bridge.dispatch(authority,transport::inputs::parse("create_note",arguments.as_object().unwrap().clone()).unwrap()).await
        });
        tokio::time::timeout(Duration::from_secs(30),pause.arrived()).await.unwrap();
        let before=std::fs::read_dir(&directory).unwrap().map(|e|e.unwrap().path()).collect::<Vec<_>>();
        assert_eq!(before.len(),1);
        assert!(before[0].file_name().unwrap().to_str().unwrap().starts_with(if reuse {"blob-"} else {"stage-"}));
        let (_,hostkey)=f.service.native_login("127.0.0.1".parse().unwrap(),"generated.admin","generated MCP password".into()).await.unwrap();
        let native=f.service.validate_hostkey(&hostkey).await.unwrap();
        let gate=f.service.publication_barrier(&native).await.unwrap();let work=gate.media_work().await;
        // A deletion changes the observed equality state while the MCP work is
        // paused. Its later install must refuse, preserving the note transaction.
        let name=attachments::Validated::new(generated_audio()).unwrap().name;
        media::upload(f.service.clone(),native,vec![(name,None)],work).await.unwrap();
        for at in [2_000_000_000,2_000_000_000+60*86400] {
            for _ in 0..4 {f.service.maintain_media_at(at).await.unwrap();}
            assert!(before.iter().all(|p|p.exists()));
        }
        pause.resume();let result=tokio::time::timeout(Duration::from_secs(30),pending).await.unwrap().unwrap();
        if reuse {assert!(result.is_err());} else {assert!(result.is_ok());}
        for at in [2_000_000_000+60*86400,2_000_000_000+90*86400] {
            for _ in 0..4 {f.service.maintain_media_at(at).await.unwrap();}
        }
        assert_eq!(media_counts(&f).2,usize::from(!reuse));
    }
}

#[tokio::test]
async fn projected_exports_use_read_authority_fixed_formats_and_shared_single_use_capacity() {
    use axum::body::to_bytes;
    let f=Fixture::new(false).await;let before=f.snapshot();
    let bridge=McpService::new(f.service.clone());
    for (format,content_type,filename) in [("jsonl","application/x-ndjson","notes.jsonl"),("csv","text/csv; charset=utf-8","notes.csv")] {
        let authority=f.service.mcp_authority(&f.token,false).await.unwrap();
        let (url,token,_,revision)=bridge.download_notes(authority,json!({"format":format,"fields":["Front"]})).await.unwrap();
        assert!(!url.contains(&token));assert!(!revision.is_empty());
        let response=f.service.redeem_collection(&token).await.unwrap();
        assert_eq!(response.headers()["content-type"],content_type);
        assert_eq!(response.headers()["content-disposition"],format!("attachment; filename=\"{filename}\""));
        let bytes=to_bytes(response.into_body(),1024*1024).await.unwrap();
        assert!(!bytes.starts_with(b"SQLite format 3\0"));assert_eq!(f.service.temp.used(),0);
        if format=="jsonl" {
            let row:serde_json::Value=serde_json::from_slice(&bytes).unwrap();
            assert_eq!(row,json!({"note_id":"1","note_type_id":"10","fields":{"Front":"original"}}));
        }else {assert!(std::str::from_utf8(&bytes).unwrap().contains("\"original\""));}
        assert_eq!(f.service.redeem_collection(&token).await.err().unwrap().code,"capability_invalid");
    }
    // Collection and projection capabilities consume the same per-account pool.
    let mut tickets=vec![];
    for _ in 0..8 {
        let a=f.service.mcp_authority(&f.token,false).await.unwrap();
        tickets.push(bridge.download_notes(a,json!({"format":"csv","fields":[]})).await.unwrap().1);
    }
    let a=f.service.mcp_authority(&f.token,false).await.unwrap();
    assert_eq!(bridge.download_collection(a).await.unwrap_err().code,"busy");
    f.service.mcp_exports.expire_fixture(&tickets[0]);
    assert_eq!(f.service.redeem_collection(&tickets[0]).await.err().unwrap().code,"capability_invalid");
    assert_eq!(f.snapshot(),before);
}

#[tokio::test]
async fn projected_export_revision_budget_capacity_and_grant_are_rechecked() {
    let f=Fixture::new(false).await;let bridge=McpService::new(f.service.clone());
    let a=f.service.mcp_authority(&f.token,false).await.unwrap();
    let args=json!({"format":"jsonl","fields":["Front"]});
    let (_,ticket,_,_)=bridge.download_notes(a.clone(),args.clone()).await.unwrap();
    let reservation=f.service.temp.reserve(f.service.config.temp_bytes.get()).unwrap();
    assert_eq!(f.service.redeem_collection(&ticket).await.err().unwrap().code,"storage_unavailable");
    drop(reservation);
    // A failed attempt leaves the single-use token unconsumed.
    let response=f.service.redeem_collection(&ticket).await.unwrap();
    axum::body::to_bytes(response.into_body(),1024*1024).await.unwrap();
    let (_,stale,_,_)=bridge.download_notes(a.clone(),args.clone()).await.unwrap();
    let db=crate::collection::schema::open(&f.path,true).unwrap();db.execute_batch("UPDATE col SET mod=mod+1").unwrap();drop(db);
    assert_eq!(f.service.redeem_collection(&stale).await.err().unwrap().code,"conflict");
    assert_eq!(f.service.temp.used(),0);
    let (_,first,_,_)=bridge.download_notes(a.clone(),args.clone()).await.unwrap();
    let (_,second,_,_)=bridge.download_notes(a.clone(),args.clone()).await.unwrap();
    let (_,third,_,_)=bridge.download_notes(a.clone(),args).await.unwrap();
    let first=f.service.redeem_collection(&first).await.unwrap();let second=f.service.redeem_collection(&second).await.unwrap();
    assert_eq!(f.service.redeem_collection(&third).await.err().unwrap().code,"busy");
    drop(first);drop(second);f.service.mcp_exports.idle_fixture().await;
    assert_eq!(f.service.temp.used(),0);
    f.service.metadata.files(|root| {
        let db=storage::open(root.database(),false)?;db.execute("UPDATE oauth_grants SET revoked=1",[])?;Ok(())
    }).await.unwrap();
    assert_eq!(f.service.redeem_collection(&third).await.err().unwrap().code,"invalid_token");
    assert_eq!(f.service.temp.used(),0);
}

#[cfg(feature="test-hooks")]
#[tokio::test]
async fn projected_export_generation_releases_publication_and_rechecks_after_generation() {
    let f=Fixture::new(false).await;let bridge=McpService::new(f.service.clone());
    let a=f.service.mcp_authority(&f.token,false).await.unwrap();
    let (_,ticket,_,_)=bridge.download_notes(a.clone(),json!({"format":"csv","fields":["Front"]})).await.unwrap();
    let ready=f.service.hooks.arm("collection_export_ready");
    let service=f.service.clone();let work=tokio::spawn(async move {service.redeem_collection(&ticket).await});
    tokio::time::timeout(Duration::from_secs(10),ready.arrived()).await.unwrap();
    let gate=f.service.mcp_publication_barrier(&a).await.unwrap();
    let guard=tokio::time::timeout(Duration::from_secs(5),gate.enter()).await.unwrap();
    f.service.metadata.files(move |root| {
        let _held=(gate,guard);let db=storage::open(root.database(),false)?;
        db.execute("UPDATE oauth_grants SET revoked=1",[])?;Ok(())
    }).await.unwrap();
    ready.resume();assert!(work.await.unwrap().is_err());assert_eq!(f.service.temp.used(),0);
}

#[tokio::test]
async fn projected_exports_reject_invalid_selectors_before_consuming_ticket_capacity() {
    let f=Fixture::new(false).await;
    let bridge=McpService::new(f.service.clone());
    let a=f.service.mcp_authority(&f.token,false).await.unwrap();
    for args in [json!({"format":"csv","fields":[],"search":"is:unsupported"}),
        json!({"format":"jsonl","fields":["Front"],"deck_id":"999"}),
        json!({"format":"jsonl","fields":["Front"],"field_regex":[{"field":"Front","pattern":"["}]})] {
        assert!(bridge.download_notes(a.clone(),args).await.is_err());
    }
    for _ in 0..8 {
        bridge.download_notes(a.clone(),json!({"format":"csv","fields":[]})).await.unwrap();
    }
    assert_eq!(bridge.download_collection(a).await.unwrap_err().code,"busy");
}

#[tokio::test]
async fn failed_projected_export_never_streams_sqlite_and_success_starts_with_csv_header() {
    let f=Fixture::new(false).await;
    let bridge=McpService::new(f.service.clone());
    let a=f.service.mcp_authority(&f.token,false).await.unwrap();
    let (_,ticket,_,_)=bridge.download_notes(a,json!({"format":"csv","fields":["Front"]})).await.unwrap();
    let db=crate::collection::schema::open(&f.path,true).unwrap();
    db.execute("UPDATE notes SET flds=?1",["x".repeat(512*1024+1)]).unwrap();
    assert_eq!(f.service.redeem_collection(&ticket).await.err().unwrap().code,"result_too_large");
    assert_eq!(f.service.temp.used(),0);
    db.execute("UPDATE notes SET flds='<b>MiXeD</b>'",[]).unwrap();
    drop(db);
    let response=f.service.redeem_collection(&ticket).await.unwrap();
    assert_eq!(response.headers()["content-type"],"text/csv; charset=utf-8");
    let bytes=axum::body::to_bytes(response.into_body(),1024*1024).await.unwrap();
    assert_eq!(bytes.as_ref(),b"\"note_id\",\"note_type_id\",\"Front\"\r\n\"1\",\"10\",\"MiXeD\"\r\n");
    assert_eq!(f.service.redeem_collection(&ticket).await.err().unwrap().code,"capability_invalid");
}
