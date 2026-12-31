// SPDX-License-Identifier: MIT
//! Applications that identify themselves (meguri-collection-mcp M19). Their
//! documents come from a loopback server; no real host or DNS is contacted.
#![cfg(feature = "test-hooks")]
use crate::{api_keys, support::*};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use meguri_sync_server::{Config, crypto};
use reqwest::{Client, Response, redirect::Policy};
use serde_json::{Value, json};
use std::{net::{IpAddr, SocketAddr}, sync::{Arc, Mutex}, time::{Duration, Instant}};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const HOST: &str = "workbook.example.test";
const ID: &str = "https://workbook.example.test/oauth/sync.json";
const CALLBACK: &str = "https://workbook.example.test/oauth/sync/callback";
const PUBLIC: &str = "8.8.8.8";
const DOCUMENT: &str = r#"{"client_id":"https://workbook.example.test/oauth/sync.json","client_name":"Example workbook","client_uri":"https://workbook.example.test","grant_types":["authorization_code","refresh_token"],"redirect_uris":["https://workbook.example.test/oauth/sync/callback"],"response_types":["code"],"scope":"collection:read collection:write","token_endpoint_auth_method":"none"}"#;

/// The application's web server: one raw answer for every request.
struct Site { address: SocketAddr, answer: Arc<Mutex<(Vec<u8>, Duration)>>, requests: Arc<Mutex<Vec<String>>> }
impl Site {
    async fn new() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let site = Self { address:listener.local_addr().unwrap(), answer:Default::default(), requests:Default::default() };
        let (answer, requests) = (site.answer.clone(), site.requests.clone());
        tokio::spawn(async move {
            while let Ok((mut stream,_)) = listener.accept().await {
                let (answer, requests) = (answer.clone(), requests.clone());
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    while !head.ends_with(b"\r\n\r\n") {
                        let mut byte = [0];
                        if stream.read(&mut byte).await.unwrap_or(0) == 0 { return; }
                        head.push(byte[0]);
                    }
                    requests.lock().unwrap().push(String::from_utf8(head).unwrap());
                    let (bytes, pause) = answer.lock().unwrap().clone();
                    // The headers always come at once; only the body may wait.
                    let body = bytes.windows(4).position(|w| w == b"\r\n\r\n").map_or(0,|n| n+4);
                    if stream.write_all(&bytes[..body]).await.is_err() { return; }
                    tokio::time::sleep(pause).await;
                    let _ = stream.write_all(&bytes[body..]).await;
                });
            }
        });
        site.document(DOCUMENT);
        site
    }
    fn raw(&self, bytes: impl Into<Vec<u8>>) { *self.answer.lock().unwrap() = (bytes.into(), Duration::ZERO); }
    fn document(&self, body: &str) {
        self.raw(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",body.len()));
    }
    fn count(&self) -> usize { self.requests.lock().unwrap().len() }
    fn publish(&self, h: &Harness) { h.service.hooks.client_documents(HOST,&[ip(PUBLIC)],self.address); }
}
fn ip(value: &str) -> IpAddr { value.parse().unwrap() }
fn config() -> Config { Config::new(ORIGIN,"127.0.0.1:0".parse().unwrap()).unwrap() }
fn browser() -> Client { Client::builder().no_proxy().redirect(Policy::none()).build().unwrap() }

async fn authorize(h: &Harness, verifier: &str, changes: &[(&str,&str)]) -> Response {
    let challenge = URL_SAFE_NO_PAD.encode(crypto::digest(verifier.as_bytes()));
    let resource = format!("{ORIGIN}/mcp");
    let mut fields = vec![("response_type","code"),("client_id",ID),("redirect_uri",CALLBACK),("resource",&resource),
        ("scope","collection:read collection:write"),("code_challenge_method","S256"),("code_challenge",&challenge),("state","opaque state")];
    for (name,value) in changes { fields.iter_mut().find(|f| f.0 == *name).unwrap().1 = value; }
    let query = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(fields).finish();
    browser().get(format!("{}/oauth/authorize?{query}",h.base)).send().await.unwrap()
}
async fn status(h: &Harness) -> u16 { authorize(h,&crypto::random_token().unwrap(),&[]).await.status().as_u16() }
/// A refusal is a local page: no redirect, and nothing of the request in it.
async fn refused(response: Response, expected: u16) {
    assert_eq!(response.status(),expected);
    assert!(response.headers().get("location").is_none());
    assert_eq!(response.headers()["cache-control"],"no-store");
    let page = response.text().await.unwrap();
    assert!(page.contains("Authorization unavailable") && !page.contains("example.test") && !page.contains("opaque"),"{page}");
}
async fn token(h: &Harness, fields: &[(&str,&str)]) -> (u16, Value) {
    let resource = format!("{ORIGIN}/mcp");
    let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(fields).append_pair("resource",&resource).finish();
    let r = browser().post(format!("{}/oauth/token",h.base)).header("content-type","application/x-www-form-urlencoded").body(body).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap())
}
async fn pending(h: &Harness, verifier: &str) -> String {
    let r = authorize(h,verifier,&[]).await;
    assert_eq!(r.status(),302);
    r.headers()["location"].to_str().unwrap().split_once("#request=").unwrap().1.to_owned()
}
async fn data(r: Response) -> Value { assert_eq!(r.status(),200); r.json::<Value>().await.unwrap()["data"].take() }
async fn code(h: &Harness, cookie: &str, handle: &str) -> String {
    let consent = data(h.post("/api/mcp/authorization/read",json!({"request":handle}),Some(cookie)).await).await;
    assert_eq!(consent,json!({"username":"root.admin","client_name":"Example workbook","client_host":HOST,"redirect_host":HOST,
        "access_options":["read","read_write"],"permission_version":2}));
    let decision = data(h.post("/api/mcp/authorization/decide",json!({"request":handle,"decision":"read_write","permission_version":2}),Some(cookie)).await).await;
    let redirect = url::Url::parse(decision["redirect_to"].as_str().unwrap()).unwrap();
    assert!(redirect.as_str().starts_with(&format!("{CALLBACK}?code=")));
    let value = |name: &str| redirect.query_pairs().find(|(k,_)| k == name).unwrap().1.into_owned();
    assert_eq!((value("iss").as_str(),value("state").as_str()),(ORIGIN,"opaque state"));
    value("code")
}
async fn exchange(h: &Harness, code: &str, verifier: &str) -> (u16, Value) {
    token(h,&[("grant_type","authorization_code"),("client_id",ID),("redirect_uri",CALLBACK),("code",code),("code_verifier",verifier)]).await
}
async fn connect(h: &Harness, cookie: &str) -> (String,String) {
    let verifier = crypto::random_token().unwrap();
    let handle = pending(h,&verifier).await;
    let (status, tokens) = exchange(h,&code(h,cookie,&handle).await,&verifier).await;
    assert_eq!((status,&tokens["scope"]),(200,&json!("collection:read collection:write")));
    secrets(&tokens)
}
fn secrets(tokens: &Value) -> (String,String) {
    (tokens["access_token"].as_str().unwrap().into(), tokens["refresh_token"].as_str().unwrap().into())
}
async fn refresh(h: &Harness, value: &str) -> (u16, Value) {
    token(h,&[("grant_type","refresh_token"),("client_id",ID),("refresh_token",value)]).await
}
async fn works(h: &Harness, bearer: &str) -> bool {
    let r = h.client.post(format!("{}/api/v1/get_deck_tree",h.base)).bearer_auth(bearer).json(&json!({})).send().await.unwrap();
    assert!(matches!(r.status().as_u16(),200|401));
    r.status() == 200
}
async fn grants(h: &Harness, cookie: &str) -> Vec<Value> {
    data(h.get("/api/me/mcp-grants",Some(cookie)).await).await["grants"].as_array().unwrap().clone()
}

#[tokio::test]
async fn an_unknown_application_connects_survives_restarts_and_ends_on_revocation_or_switch_off() {
    let site = Site::new().await;
    let h = Harness::new().await; h.setup().await;
    let cookie = h.login("root.admin",PASSWORD).await;
    site.publish(&h);
    let verifier = crypto::random_token().unwrap();
    let handle = pending(&h,&verifier).await;
    // One plain request without anything about the user or the authorization.
    let request = site.requests.lock().unwrap()[0].to_ascii_lowercase();
    assert!(request.starts_with("get /oauth/sync.json http/1.1\r\n") && request.contains("accept: application/json\r\n"),"{request}");
    for absent in ["cookie","authorization","referer","forwarded","user-agent","state"] { assert!(!request.contains(absent),"{request}"); }
    let preview = data(h.post("/api/mcp/authorization/preview",json!({"request":handle}),None).await).await;
    assert_eq!(preview,json!({"client_name":"Example workbook","client_host":HOST}));
    // From here the document is gone: only the bound copy counts.
    site.raw("HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n");
    let h = Harness::reopen(h.stop().await).await;
    let code = code(&h,&cookie,&handle).await;
    let h = Harness::reopen(h.stop().await).await;
    for (field,value) in [("client_id","https://workbook.example.test/oauth/other.json"),("redirect_uri","https://workbook.example.test/oauth/sync/callback/")] {
        let mut fields = vec![("grant_type","authorization_code"),("client_id",ID),("redirect_uri",CALLBACK),("code",code.as_str()),("code_verifier",verifier.as_str())];
        fields.iter_mut().find(|f| f.0 == field).unwrap().1 = value;
        assert_eq!(token(&h,&fields).await,(400,json!({"error":"invalid_grant"})));
    }
    let (status, tokens) = exchange(&h,&code,&verifier).await;
    assert_eq!((status,tokens["expires_in"].as_i64().is_some_and(|s| (1..=900).contains(&s))),(200,true));
    let (first, first_refresh) = secrets(&tokens);
    assert!(works(&h,&first).await);
    let (status, tokens) = refresh(&h,&first_refresh).await;
    assert_eq!(status,200);
    let (first, first_refresh) = secrets(&tokens);
    assert_eq!(site.count(),1);
    let listed = grants(&h,&cookie).await;
    assert_eq!((listed.len(),&listed[0]["client_name"],&listed[0]["client_host"],&listed[0]["access"]),(1,&json!("Example workbook"),&json!(HOST),&json!("read_write")));

    // Registering and removing the same client leaves connections it made itself.
    let registered = config().with_operator_clients(&json!({"reviewed":true,"clients":[{"id":ID,"redirect":CALLBACK,"name":"Registered"}]}).to_string()).unwrap();
    let h = Harness::reopen_with_config(h.stop().await,registered).await;
    assert!(works(&h,&first).await);
    assert_eq!(grants(&h,&cookie).await[0]["client_name"],"Example workbook");
    // A registered client is never fetched: nothing is published for its host.
    assert_eq!(self::status(&h).await,302);
    let h = Harness::reopen(h.stop().await).await;
    assert!(works(&h,&first).await);

    site.document(DOCUMENT); site.publish(&h);
    let (second, second_refresh) = connect(&h,&cookie).await;
    let id = listed[0]["id"].as_str().unwrap();
    data(h.post(&format!("/api/me/mcp-grants/{id}/revoke"),json!({}),Some(&cookie)).await).await;
    assert!(!works(&h,&first).await && works(&h,&second).await);
    assert_eq!(refresh(&h,&first_refresh).await,(400,json!({"error":"invalid_grant"})));

    // Switched off: nothing is fetched and what such applications had is deleted.
    let (key,_) = api_keys::create(&h,&cookie,"Beside OAuth","read_write").await;
    let handle = pending(&h,&verifier).await;
    let count = site.count();
    let mut off = config(); off.unknown_clients = false;
    let h = Harness::reopen_with_config(h.stop().await,off).await;
    site.publish(&h);
    refused(authorize(&h,&verifier,&[]).await,400).await;
    assert_eq!(site.count(),count);
    assert!(!works(&h,&second).await && works(&h,&key).await);
    assert_eq!(token(&h,&[("grant_type","authorization_code"),("client_id",ID),("code",&second),("code_verifier",&verifier)]).await,(400,json!({"error":"invalid_client"})));
    assert_eq!(h.post("/api/mcp/authorization/preview",json!({"request":handle}),None).await.status(),403);
    let discovery: Value = h.get("/.well-known/oauth-authorization-server",None).await.json().await.unwrap();
    assert_eq!(discovery["client_id_metadata_document_supported"],true);
    let builtin = [("client_id","https://chatgpt.com/oauth/client.json"),("redirect_uri","https://chatgpt.com/connector_platform_oauth_redirect")];
    assert_eq!(authorize(&h,&verifier,&builtin).await.status(),302);
    // Nothing is left that a release without this feature could not read.
    let temp = h.stop().await;
    let db = rusqlite::Connection::open(temp.path().join("owner/state/accounts.sqlite")).unwrap();
    let count: i64 = db.query_row("SELECT (SELECT count(*) FROM oauth_client_documents)+(SELECT count(*) FROM oauth_grants)+(SELECT count(*) FROM oauth_pending WHERE request LIKE '%workbook%')",[],|r|r.get(0)).unwrap();
    assert_eq!(count,0);
    drop(db);
    let h = Harness::reopen(temp).await;
    assert_eq!(refresh(&h,&second_refresh).await.0,400);
    h.stop().await;
}

#[tokio::test]
async fn requests_that_cannot_qualify_never_cause_a_fetch() {
    let site = Site::new().await;
    let h = Harness::new().await;
    for host in [HOST,"other.example.test","sync.example.test","chatgpt.com","claude.ai","workbook.example.test.evil.test"] {
        h.service.hooks.client_documents(host,&[ip(PUBLIC)],site.address);
    }
    let verifier = crypto::random_token().unwrap();
    for changes in [
        vec![("redirect_uri","https://other.example.test/oauth/sync/callback")],
        vec![("redirect_uri","https://workbook.example.test:8443/oauth/sync/callback")],
        vec![("redirect_uri","http://workbook.example.test/oauth/sync/callback")],
        vec![("redirect_uri","https://user@workbook.example.test/oauth/sync/callback")],
        vec![("redirect_uri","https://workbook.example.test/oauth/sync/callback#x")],
        vec![("redirect_uri",ID)],
        vec![("client_id","http://workbook.example.test/oauth/sync.json")],
        vec![("client_id","https://workbook.example.test:443/oauth/sync.json")],
        vec![("client_id","https://workbook.example.test/oauth/../sync.json")],
        vec![("client_id","https://workbook.example.test/oauth/sync.json?x=1")],
        vec![("client_id","https://workbook.example.test/")],
        vec![("client_id","https://WORKBOOK.example.test/oauth/sync.json")],
        vec![("client_id","https://127.0.0.1/sync.json"),("redirect_uri","https://127.0.0.1/callback")],
        vec![("client_id","https://localhost/sync.json"),("redirect_uri","https://localhost/callback")],
        vec![("client_id","https://sync.example.test/client.json"),("redirect_uri","https://sync.example.test/callback")],
        vec![("client_id","https://claude.ai/other.json"),("redirect_uri","https://claude.ai/other")],
        vec![("client_id","https://workbook.example.test.evil.test/oauth/sync.json")],
        vec![("code_challenge_method","plain")],
        vec![("scope","collection:write")],
        vec![("resource","https://sync.example.test/mcp/")],
        vec![("response_type","token")],
    ] {
        refused(authorize(&h,&verifier,&changes).await,400).await;
    }
    assert_eq!(site.count(),0);
    // Refusals above did not use up the attempts for real requests.
    assert_eq!(status(&h).await,302);
    h.stop().await;
}

#[tokio::test]
async fn only_a_complete_matching_public_document_is_accepted() {
    let site = Site::new().await;
    let h = Harness::new().await;
    site.publish(&h);
    let original: Value = serde_json::from_str(DOCUMENT).unwrap();
    let with = |field: &str, value: Value| { let mut v = original.clone(); v[field] = value; v.to_string() };
    for body in [
        with("client_id",json!("https://workbook.example.test/oauth/sync.json/")),
        with("redirect_uris",json!(["https://workbook.example.test/oauth/sync"])),
        with("token_endpoint_auth_method",json!("client_secret_basic")),
        with("client_name",json!("Claude")),
        with("client_name",json!(7)),
        "[]".into(),
        format!("{DOCUMENT}{}"," ".repeat(5*1024)),
    ] {
        site.document(&body);
        refused(authorize(&h,&crypto::random_token().unwrap(),&[]).await,400).await;
    }
    let head = "content-type: application/json\r\ncontent-length: ";
    for answer in [
        // The target of the redirect would qualify; it is never requested.
        format!("HTTP/1.1 302 Found\r\nlocation: http://{HOST}:{}/oauth/sync.json\r\ncontent-length: 0\r\n\r\n",site.address.port()),
        format!("HTTP/1.1 404 Not Found\r\n{head}{}\r\n\r\n{DOCUMENT}",DOCUMENT.len()),
        format!("HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\n\r\n{DOCUMENT}",DOCUMENT.len()),
        format!("HTTP/1.1 200 OK\r\ncontent-encoding: gzip\r\n{head}{}\r\n\r\n{DOCUMENT}",DOCUMENT.len()),
        // Oversized without a length: refused while it streams.
        format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n{DOCUMENT}{}"," ".repeat(6*1024)),
    ] {
        site.raw(answer); let count = site.count();
        refused(authorize(&h,&crypto::random_token().unwrap(),&[]).await,400).await;
        assert_eq!(site.count(),count+1);
    }
    // A failure is not remembered.
    site.document(DOCUMENT);
    assert_eq!(status(&h).await,302);
    h.stop().await;
}

#[tokio::test]
async fn private_addresses_slow_answers_and_repeated_requests_are_refused() {
    let site = Site::new().await;
    let h = Harness::new().await;
    let verifier = crypto::random_token().unwrap();
    for answers in [vec!["127.0.0.1"],vec!["10.0.0.7"],vec!["169.254.169.254"],vec!["::1"],vec!["fd00::1"],vec!["::ffff:10.0.0.7"],vec![PUBLIC,"192.168.1.1"],vec![]] {
        let answers: Vec<IpAddr> = answers.into_iter().map(ip).collect();
        h.service.hooks.client_documents(HOST,&answers,site.address);
        refused(authorize(&h,&verifier,&[]).await,503).await;
    }
    assert_eq!(site.count(),0);
    // The whole read ends after five seconds, also when the headers came in
    // time. A second attempt of the same address does not wait for the first.
    site.publish(&h);
    site.answer.lock().unwrap().1 = Duration::from_secs(60);
    let start = Instant::now();
    let second = async {
        while site.count() < 1 { tokio::time::sleep(Duration::from_millis(5)).await; }
        (authorize(&h,&verifier,&[]).await, start.elapsed())
    };
    let (slow,(second,turned_away)) = tokio::join!(authorize(&h,&verifier,&[]),second);
    assert!(turned_away < Duration::from_secs(5) && start.elapsed() >= Duration::from_secs(5));
    for response in [slow,second] { refused(response,503).await; }
    assert_eq!(site.count(),1);
    site.raw("HTTP/1.1 502 Bad Gateway\r\ncontent-length: 0\r\n\r\n");
    refused(authorize(&h,&verifier,&[]).await,503).await;
    // Ten attempts so far; twenty in five minutes for one address.
    site.document(DOCUMENT);
    for _ in 10..20 { assert_eq!(status(&h).await,302); }
    let limited = authorize(&h,&verifier,&[]).await;
    let wait: u64 = limited.headers()["retry-after"].to_str().unwrap().parse().unwrap();
    assert!((1..=300).contains(&wait));
    refused(limited,429).await;
    assert_eq!(site.count(),12);
    let builtin = [("client_id","https://chatgpt.com/oauth/client.json"),("redirect_uri","https://chatgpt.com/connector_platform_oauth_redirect")];
    assert_eq!(authorize(&h,&verifier,&builtin).await.status(),302);
    h.stop().await;
}
