// SPDX-License-Identifier: MIT
//! Generated accounts and loopback HTTP only. Redirects are inspected, never
//! followed to any hosted client or configured public HTTPS origin.
#[path = "support/attachment_formats.rs"]
mod attachment_formats;
use crate::support;
#[path = "support/mcp_read_group.rs"]
mod read_group;
#[path = "support/mcp_preview_media.rs"]
mod preview_media;
use support::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use meguri_sync_server::{Config, crypto};
use reqwest::{Client, redirect::Policy};
use serde_json::{Value,json};
use std::collections::BTreeMap;

const CLIENT: &str="https://chatgpt.com/oauth/client.json";
const CALLBACK: &str="https://chatgpt.com/connector_platform_oauth_redirect";
fn local_client() -> Client {Client::builder().no_proxy().redirect(Policy::none()).build().unwrap()}
fn authorization(verifier: &str, write: bool) -> BTreeMap<String,String> {
    [("response_type","code".into()),("client_id",CLIENT.into()),("redirect_uri",CALLBACK.into()),
        ("resource",format!("{ORIGIN}/mcp")),("scope",if write {"collection:read collection:write"} else {"collection:read"}.into()),
        ("code_challenge_method","S256".into()),("code_challenge",URL_SAFE_NO_PAD.encode(crypto::digest(verifier.as_bytes()))),
        ("state","an opaque state + & = / 🦀".into())].into_iter().map(|(k,v)|(k.into(),v)).collect()
}
fn encoded(p: &BTreeMap<String,String>) -> String {
    url::form_urlencoded::Serializer::new(String::new()).extend_pairs(p.iter()).finish()
}
async fn begin(h: &Harness, c: &Client, verifier: &str) -> String {
    let p=authorization(verifier,true);
    let response=c.get(format!("{}/oauth/authorize?{}",h.base,encoded(&p))).send().await.unwrap();
    assert_eq!(response.status(),302);
    assert_eq!(response.headers()["cache-control"],"no-store");
    assert_eq!(response.headers()["referrer-policy"],"no-referrer");
    let location=response.headers()["location"].to_str().unwrap();
    let (page,handle)=location.split_once("#request=").unwrap();
    assert_eq!(page,format!("{ORIGIN}/oauth/consent"));
    handle.into()
}
async fn token(h: &Harness, c: &Client, code: &str, verifier: &str) -> reqwest::Response {
    let p:BTreeMap<String,String>=[("grant_type","authorization_code".into()),("client_id",CLIENT.into()),("code",code.into()),("code_verifier",verifier.into()),("resource",format!("{ORIGIN}/mcp"))]
        .into_iter().map(|(k,v)|(k.into(),v)).collect();
    c.post(format!("{}/oauth/token",h.base)).header("content-type","application/x-www-form-urlencoded").body(encoded(&p)).send().await.unwrap()
}

#[tokio::test]
async fn anonymous_preview_is_name_only_read_only_and_rejects_consumed_or_expired_handles() {
    let h=Harness::new().await;
    let c=local_client();
    h.setup().await;
    let cookie=h.login("root.admin",PASSWORD).await;
    let verifier=crypto::random_token().unwrap();
    let handle=begin(&h,&c,&verifier).await;
    let snapshot=|| {
        let db=rusqlite::Connection::open(h.database()).unwrap();
        let pending:(String,i64,Option<Vec<u8>>,Option<String>,Option<i64>)=db.query_row(
            "SELECT request,expires_at,session,account_id,generation FROM oauth_pending WHERE hash=?1",
            [crypto::digest(handle.as_bytes()).as_slice()],
            |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).unwrap();
        let counts:Vec<i64>=["oauth_pending","oauth_codes","oauth_grants","oauth_tokens"].iter().map(|table|
            db.query_row(&format!("SELECT count(*) FROM {table}"),[],|r| r.get(0)).unwrap()).collect();
        (pending,counts)
    };
    let before=snapshot();
    assert_eq!((before.0.2.clone(),before.0.3.clone(),before.0.4),(None,None,None));
    // Cookies (even malformed ones) neither authorize nor bind this display-only route.
    for cookie in [None,Some("__Host-meguri-session=invalid")] {
        let response=h.post("/api/mcp/authorization/preview",json!({"request":handle}),cookie).await;
        assert_eq!(response.status(),200);
        assert_eq!(response.headers()["cache-control"],"no-store");
        assert_eq!(response.headers()["referrer-policy"],"no-referrer");
        assert!(response.headers().get("set-cookie").is_none());
        assert_eq!(response.json::<Value>().await.unwrap(),json!({"data":{"client_name":"ChatGPT"}}));
        assert_eq!(snapshot(),before);
    }
    assert_eq!(h.post("/api/mcp/authorization/read",json!({"request":handle}),Some(&cookie)).await.status(),200);
    let bound=snapshot();
    assert!(bound.0.2.is_some());
    assert_eq!(h.post("/api/mcp/authorization/preview",json!({"request":handle}),None).await.status(),200);
    assert_eq!(snapshot(),bound);
    assert_eq!(h.post("/api/mcp/authorization/decide",json!({"request":handle,"decision":"deny","permission_version":2}),Some(&cookie)).await.status(),200);
    let consumed=h.post("/api/mcp/authorization/preview",json!({"request":handle}),None).await;
    assert_eq!(consumed.status(),403);
    let failure=consumed.json::<Value>().await.unwrap();
    assert_eq!(failure,json!({"error":{"code":"capability_invalid"}}));
    let expired=begin(&h,&c,&verifier).await;
    let db=rusqlite::Connection::open(h.database()).unwrap();
    db.execute("UPDATE oauth_pending SET expires_at=0 WHERE hash=?1",[crypto::digest(expired.as_bytes()).as_slice()]).unwrap();
    for handle in [expired,crypto::random_token().unwrap(),String::new(),"bad".into()] {
        let response=h.post("/api/mcp/authorization/preview",json!({"request":handle}),None).await;
        assert_eq!(response.status(),403);
        assert_eq!(response.json::<Value>().await.unwrap(),failure);
    }
    let binding:Option<Vec<u8>>=db.query_row("SELECT session FROM oauth_pending WHERE expires_at=0",[],|r|r.get(0)).unwrap();
    assert!(binding.is_none());
    for table in ["oauth_codes","oauth_grants","oauth_tokens"] {
        assert_eq!(db.query_row::<i64,_,_>(&format!("SELECT count(*) FROM {table}"),[],|r|r.get(0)).unwrap(),0);
    }
    drop(db);
    let stale=begin(&h,&c,&verifier).await;
    assert_eq!(h.post("/api/mcp/authorization/read",json!({"request":stale}),Some(&cookie)).await.status(),200);
    assert_eq!(h.post("/api/logout",json!({}),Some(&cookie)).await.status(),200);
    let response=h.post("/api/mcp/authorization/preview",json!({"request":stale}),None).await;
    assert_eq!(response.status(),403);
    assert_eq!(response.json::<Value>().await.unwrap(),failure);
    h.stop().await;
}

#[tokio::test]
async fn anonymous_preview_uses_browser_origin_schema_and_attempt_limits() {
    let h=Harness::new().await;
    let c=local_client();
    let handle=begin(&h,&c,&crypto::random_token().unwrap()).await;
    let path=format!("{}/api/mcp/authorization/preview",h.base);
    for origin in [None,Some("null"),Some("https://untrusted.example.test")] {
        let mut request=c.post(&path).json(&json!({"request":handle}));
        if let Some(value)=origin { request=request.header("origin",value); }
        assert_eq!(request.send().await.unwrap().status(),403);
    }
    let repeated=c.post(&path).header("origin",ORIGIN).header("origin",ORIGIN).json(&json!({"request":handle})).send().await.unwrap();
    assert_eq!(repeated.status(),403);
    for body in [format!(r#"{{"request":"{handle}","request":"{handle}"}}"#),format!(r#"{{"request":"{handle}","client_name":"Untrusted"}}"#),"{}".into()] {
        assert_eq!(c.post(&path).header("origin",ORIGIN).header("content-type","application/json").body(body).send().await.unwrap().status(),400);
    }
    assert_eq!(c.post(&path).header("origin",ORIGIN).header("content-type","text/plain").body("{}").send().await.unwrap().status(),415);
    assert_eq!(c.post(&path).header("origin",ORIGIN).header("content-type","application/json").body(" ".repeat(16*1024+1)).send().await.unwrap().status(),413);
    assert_eq!(h.post("/api/mcp/authorization/preview?client_name=Untrusted",json!({"request":handle}),None).await.status(),400);
    assert_eq!(h.get("/api/mcp/authorization/preview",None).await.status(),404);
    for _ in 0..10 {
        assert_eq!(h.post("/api/mcp/authorization/preview",json!({"request":handle}),None).await.status(),200);
    }
    let exhausted=h.post("/api/mcp/authorization/preview",json!({"request":handle}),None).await;
    assert_eq!(exhausted.status(),429);
    assert!(exhausted.headers().contains_key("retry-after"));
    assert_eq!(exhausted.headers()["cache-control"],"no-store");
    h.stop().await;
}

#[tokio::test]
async fn discovery_authorize_consent_token_listing_and_revoke_over_http() {
    let h=Harness::new().await;
    let c=local_client();
    let resource=c.get(format!("{}/.well-known/oauth-protected-resource/mcp",h.base)).send().await.unwrap();
    assert_eq!(resource.status(),200);
    let resource:Value=resource.json().await.unwrap();
    assert_eq!(resource["resource"],format!("{ORIGIN}/mcp"));
    assert_eq!(resource["authorization_servers"],json!([ORIGIN]));
    let issuer:Value=c.get(format!("{}/.well-known/oauth-authorization-server",h.base)).send().await.unwrap().json().await.unwrap();
    assert_eq!(issuer["issuer"],ORIGIN);
    assert_eq!(issuer["code_challenge_methods_supported"],json!(["S256"]));
    assert_eq!(issuer["token_endpoint_auth_methods_supported"],json!(["none"]));
    assert_eq!(issuer["authorization_response_iss_parameter_supported"],true);
    let verifier=crypto::random_token().unwrap();
    // Signed-out entry creates only a pending request, then normal sign-in.
    let handle=begin(&h,&c,&verifier).await;
    assert_eq!(h.post("/api/mcp/authorization/read",json!({"request":handle}),None).await.status(),401);
    let identity=h.setup().await;
    let cookie=h.login("root.admin",PASSWORD).await;
    let read=h.post("/api/mcp/authorization/read",json!({"request":handle}),Some(&cookie)).await;
    assert_eq!(read.status(),200);
    let read:Value=read.json().await.unwrap();
    assert_eq!(read["data"],json!({"username":"root.admin","client_name":"ChatGPT","redirect_host":"chatgpt.com","permission_version":2,"access_options":["read","read_write"]}));
    let decision=h.post("/api/mcp/authorization/decide",json!({"request":handle,"decision":"read_write","permission_version":2}),Some(&cookie)).await;
    assert_eq!(decision.status(),200);
    let decision:Value=decision.json().await.unwrap();
    let redirect=url::Url::parse(decision["data"]["redirect_to"].as_str().unwrap()).unwrap();
    let p:BTreeMap<_,_>=redirect.query_pairs().into_owned().collect();
    assert_eq!(redirect.host_str(),Some("chatgpt.com"));
    assert_eq!(redirect.path(),"/connector_platform_oauth_redirect");
    assert_eq!(p["iss"],ORIGIN);
    assert_eq!(p["state"],"an opaque state + & = / 🦀");
    let response=token(&h,&c,&p["code"],&verifier).await;
    assert_eq!(response.status(),200);
    assert_eq!(response.headers()["cache-control"],"no-store");
    let tokens:Value=response.json().await.unwrap();
    assert_eq!(tokens["scope"],"collection:read collection:write");
    assert_eq!(tokens["token_type"],"Bearer");
    assert!(tokens["expires_in"].as_i64().is_some_and(|v| v>0 && v<=900));
    let access=tokens["access_token"].as_str().unwrap();
    assert!(h.service.browser_authority(access).await.is_err());
    assert!(h.service.validate_hostkey(access).await.is_err());
    let listing:Value=h.get("/api/me/mcp-grants",Some(&cookie)).await.json().await.unwrap();
    assert_eq!(listing["data"]["account_id"],identity["id"]);
    let grant=listing["data"]["grants"][0]["id"].as_str().unwrap();
    assert_eq!(listing["data"]["grants"][0]["client_name"],"ChatGPT");
    assert_eq!(listing["data"]["grants"][0]["access"],"read_write");
    assert_eq!(listing["data"]["grants"][0]["permission_version"],2);
    for flag in ["allow_review","allow_media","allow_backups"] {
        assert!(listing["data"]["grants"][0].get(flag).is_none());
    }
    assert!(!listing.to_string().contains(access));
    let revoked=h.post(&format!("/api/me/mcp-grants/{grant}/revoke"),json!({}),Some(&cookie)).await;
    assert_eq!(revoked.status(),200);
    assert_eq!(revoked.json::<Value>().await.unwrap(),json!({"data":{"account_id":identity["id"]}}));
    let listing:Value=h.get("/api/me/mcp-grants",Some(&cookie)).await.json().await.unwrap();
    assert_eq!(listing["data"]["grants"],json!([]));
    let refresh:BTreeMap<String,String>=[("grant_type","refresh_token".into()),("refresh_token",tokens["refresh_token"].as_str().unwrap().into()),("resource",format!("{ORIGIN}/mcp"))]
        .into_iter().map(|(k,v)|(k.into(),v)).collect();
    let response=c.post(format!("{}/oauth/token",h.base)).header("content-type","application/x-www-form-urlencoded").body(encoded(&refresh)).send().await.unwrap();
    assert_eq!(response.status(),400);
    assert_eq!(response.json::<Value>().await.unwrap(),json!({"error":"invalid_grant"}));
    h.stop().await;
}

#[tokio::test]
async fn approved_error_redirects_and_local_rejection_never_follow_request_urls() {
    let h=Harness::new().await;
    let c=local_client();
    let verifier=crypto::random_token().unwrap();
    let good=authorization(&verifier,true);
    for (field,value) in [("client_id","https://chatgpt.com.evil/oauth/client.json"),("redirect_uri","https://chatgpt.com/connector_platform_oauth_redirect/"),("redirect_uri","https://user@chatgpt.com/connector_platform_oauth_redirect"),("redirect_uri","https://chatgpt.com/connector_platform_oauth_redirect#x")] {
        let mut p=good.clone(); p.insert(field.into(),value.into());
        let r=c.get(format!("{}/oauth/authorize?{}",h.base,encoded(&p))).send().await.unwrap();
        assert_eq!(r.status(),400);
        assert!(r.headers().get("location").is_none());
        assert!(!r.text().await.unwrap().contains(value));
    }
    for (field,value,error) in [("code_challenge_method","plain","invalid_request"),("scope","collection:write","invalid_scope"),("resource","https://sync.example.test/mcp/","invalid_target"),("response_type","token","unsupported_response_type")] {
        let mut p=good.clone();p.insert(field.into(),value.into());
        let r=c.get(format!("{}/oauth/authorize?{}",h.base,encoded(&p))).send().await.unwrap();
        assert_eq!(r.status(),302);
        let url=url::Url::parse(r.headers()["location"].to_str().unwrap()).unwrap();
        let p:BTreeMap<_,_>=url.query_pairs().into_owned().collect();
        assert_eq!(p["error"],error);
        assert_eq!(p["iss"],ORIGIN);
    }
    let duplicate=c.get(format!("{}/oauth/authorize?{}&client_id={}",h.base,encoded(&good),CLIENT)).send().await.unwrap();
    assert_eq!(duplicate.status(),400);
    assert!(duplicate.headers().get("location").is_none());
    let malformed=c.get(format!("{}/oauth/authorize?{}&state=%zz",h.base,encoded(&good))).send().await.unwrap();
    assert_eq!(malformed.status(),400);
    let r=c.post(format!("{}/oauth/token",h.base)).header("content-type","application/x-www-form-urlencoded").body("grant_type=refresh_token&grant_type=authorization_code").send().await.unwrap();
    assert_eq!(r.status(),400);
    assert_eq!(r.json::<Value>().await.unwrap(),json!({"error":"invalid_request"}));
    let r=c.post(format!("{}/oauth/token",h.base)).header("origin","https://elsewhere.test").header("content-type","application/x-www-form-urlencoded").body("grant_type=refresh_token").send().await.unwrap();
    assert_eq!(r.status(),403);
    h.stop().await;
}

#[tokio::test]
async fn browser_origin_schema_and_cross_account_grant_ownership() {
    let h=Harness::new().await;
    let c=local_client();
    h.setup().await;
    let cookie=h.login("root.admin",PASSWORD).await;
    let member_identity=h.member(&cookie,"generated.member").await;
    let member=h.login("generated.member",PASSWORD).await;
    let verifier=crypto::random_token().unwrap();
    let handle=begin(&h,&c,&verifier).await;
    for path in ["/api/mcp/authorization/read","/api/mcp/authorization/decide"] {
        let response=c.post(format!("{}{path}",h.base)).header("cookie",&cookie).json(&json!({"request":handle,"decision":"read","permission_version":2})).send().await.unwrap();
        assert_eq!(response.status(),403);
    }
    let r=h.post("/api/mcp/authorization/read",json!({"request":handle}),Some(&cookie)).await;
    assert_eq!(r.status(),200);
    assert_eq!(h.post("/api/mcp/authorization/read",json!({"request":handle}),Some(&member)).await.status(),403);
    let r=h.post("/api/mcp/authorization/decide",json!({"request":handle,"decision":"read","permission_version":2}),Some(&cookie)).await;
    assert_eq!(r.status(),200);
    let body:Value=r.json().await.unwrap();
    let url=url::Url::parse(body["data"]["redirect_to"].as_str().unwrap()).unwrap();
    let p:BTreeMap<_,_>=url.query_pairs().into_owned().collect();
    assert_eq!(token(&h,&c,&p["code"],&verifier).await.status(),200);
    let grants:Value=h.get("/api/me/mcp-grants",Some(&cookie)).await.json().await.unwrap();
    let grant=grants["data"]["grants"][0]["id"].as_str().unwrap();
    let foreign=h.post(&format!("/api/me/mcp-grants/{grant}/revoke"),json!({}),Some(&member)).await;
    let absent=h.post("/api/me/mcp-grants/absent/revoke",json!({}),Some(&member)).await;
    assert_eq!(foreign.status(),absent.status());
    let expected=json!({"data":{"account_id":member_identity["id"]}});
    assert_eq!(foreign.json::<Value>().await.unwrap(),expected);
    assert_eq!(absent.json::<Value>().await.unwrap(),expected);
    let member_grants:Value=h.get("/api/me/mcp-grants",Some(&member)).await.json().await.unwrap();
    assert_eq!(member_grants,json!({"data":{"account_id":member_identity["id"],"grants":[]}}));
    let grants:Value=h.get("/api/me/mcp-grants",Some(&cookie)).await.json().await.unwrap();
    assert_eq!(grants["data"]["grants"].as_array().unwrap().len(),1);
    assert_eq!(h.get("/oauth/consent/",None).await.status(),404);
    assert_eq!(h.get("/api/mcp/authorization/read",Some(&cookie)).await.status(),404);
    h.stop().await;
}

#[tokio::test]
async fn consent_read_identifies_bound_account_and_session_switch_never_redirects() {
    let h=Harness::new().await;
    let c=local_client();
    h.setup().await;
    let admin=h.login("root.admin",PASSWORD).await;
    h.member(&admin,"generated.member").await;
    let member=h.login("generated.member",PASSWORD).await;
    let verifier=crypto::random_token().unwrap();
    // A screen may have looked up the old identity before the cookie changed.
    let old:Value=h.get("/api/me",Some(&admin)).await.json().await.unwrap();
    assert_eq!(old["data"]["username"],"root.admin");
    let handle=begin(&h,&c,&verifier).await;
    let read=h.post("/api/mcp/authorization/read",json!({"request":handle}),Some(&member)).await;
    assert_eq!(read.status(),200);
    assert_eq!(read.json::<Value>().await.unwrap()["data"]["username"],"generated.member");
    // Neither another account nor a new session for the same account owns the
    // pending request. Both Allow and Deny fail locally without any callback.
    let replacement=h.login("generated.member",PASSWORD).await;
    for cookie in [&admin,&replacement] {
        for decision in ["read","deny"] {
            let response=c.post(format!("{}/api/mcp/authorization/decide",h.base))
                .header("origin",ORIGIN).header("cookie",cookie)
                .json(&json!({"request":handle,"decision":decision,"permission_version":2})).send().await.unwrap();
            assert_eq!(response.status(),403);
            assert!(response.headers().get("location").is_none());
            assert_eq!(response.json::<Value>().await.unwrap(),json!({"error":{"code":"capability_invalid"}}));
        }
        let listing:Value=h.get("/api/me/mcp-grants",Some(cookie)).await.json().await.unwrap();
        assert_eq!(listing["data"]["grants"],json!([]));
    }
    h.stop().await;
}

/// A connection made like any current one: the consent page names version 2.
async fn connect(h: &Harness, c: &Client, cookie: &str, client: (&str,&str), write: bool) -> Value {
    let verifier=crypto::random_token().unwrap();
    let mut p=authorization(&verifier,true);
    p.insert("client_id".into(),client.0.into());
    p.insert("redirect_uri".into(),client.1.into());
    let r=c.get(format!("{}/oauth/authorize?{}",h.base,encoded(&p))).send().await.unwrap();
    assert_eq!(r.status(),302);
    let handle=r.headers()["location"].to_str().unwrap().split_once("#request=").unwrap().1.to_owned();
    assert_eq!(h.post("/api/mcp/authorization/read",json!({"request":handle}),Some(cookie)).await.status(),200);
    let r=h.post("/api/mcp/authorization/decide",json!({"request":handle,"decision":if write {"read_write"} else {"read"},"permission_version":2}),Some(cookie)).await;
    let redirect=r.json::<Value>().await.unwrap()["data"]["redirect_to"].as_str().unwrap().to_owned();
    assert!(redirect.starts_with(&format!("{}?",client.1)));
    let code=url::Url::parse(&redirect).unwrap().query_pairs().find(|(k,_)|k=="code").unwrap().1.into_owned();
    token_request(h,c,&[("grant_type","authorization_code"),("client_id",client.0),("code",&code),("code_verifier",&verifier)]).await.unwrap()
}
async fn token_request(h: &Harness, c: &Client, fields: &[(&str,&str)]) -> Option<Value> {
    let mut p:BTreeMap<String,String>=fields.iter().map(|(k,v)|(k.to_string(),v.to_string())).collect();
    p.insert("resource".into(),format!("{ORIGIN}/mcp"));
    let r=c.post(format!("{}/oauth/token",h.base)).header("content-type","application/x-www-form-urlencoded").body(encoded(&p)).send().await.unwrap();
    if r.status()!=200 {assert_eq!(r.json::<Value>().await.unwrap()["error"],"invalid_grant");return None;}
    Some(r.json().await.unwrap())
}
async fn api_status(h: &Harness, bearer: &str, tool: &str, body: Value) -> (u16,Value,Option<String>) {
    let r=h.client.post(format!("{}/api/v1/{tool}",h.base)).bearer_auth(bearer).json(&body).send().await.unwrap();
    let challenge=r.headers().get("www-authenticate").map(|v|v.to_str().unwrap().to_owned());
    (r.status().as_u16(),r.json().await.unwrap(),challenge)
}

/// meguri-sync-api P2 with an operator client, across restarts and removal.
#[tokio::test]
async fn another_application_uses_the_api_with_its_oauth_connection_until_it_ends() {
    const APP:(&str,&str)=("https://reader.example.test/client.json","https://reader.example.test/oauth/callback");
    let configured=|| Config::new(ORIGIN,"127.0.0.1:0".parse().unwrap()).unwrap()
        .with_operator_clients(&json!({"reviewed":true,"clients":[{"id":APP.0,"redirect":APP.1,"name":"Generated reader"}]}).to_string()).unwrap();
    let c=local_client();
    let h=Harness::new().await;h.setup().await;
    let cookie=h.login("root.admin",PASSWORD).await;
    // Not registered yet, and it serves no client ID document either (M19).
    let mut p=authorization(&crypto::random_token().unwrap(),true);
    p.insert("client_id".into(),APP.0.into());p.insert("redirect_uri".into(),APP.1.into());
    assert_eq!(c.get(format!("{}/oauth/authorize?{}",h.base,encoded(&p))).send().await.unwrap().status(),503);
    let h=Harness::reopen_with_config(h.stop().await,configured()).await;
    let (key,_)=crate::api_keys::create(&h,&cookie,"Beside OAuth","read_write").await;
    let read=connect(&h,&c,&cookie,APP,false).await;
    let write=connect(&h,&c,&cookie,APP,true).await;
    let (read,refresh)=(read["access_token"].as_str().unwrap().to_owned(),write["refresh_token"].as_str().unwrap().to_owned());
    let write=write["access_token"].as_str().unwrap().to_owned();
    let deck=json!({"name":"Made over OAuth"});
    let reviews=json!({"minutes_west":0,"reviews":[{"review_id":"generated","card_id":"1","rating":"good","answered_at_ms":1,"taken_ms":1}]});
    // Read means every read tool; Read + Write adds management, as for keys.
    assert_eq!(api_status(&h,&read,"get_deck_tree",json!({})).await.0,200);
    for (tool,body) in [("create_deck",deck.clone()),("submit_reviews",reviews.clone())] {
        let (status,value,challenge)=api_status(&h,&read,tool,body).await;
        assert_eq!((status,&value["error"]["code"]),(403,&json!("insufficient_scope")));
        let challenge=challenge.unwrap();
        assert!(challenge.contains("error=\"insufficient_scope\"") && challenge.contains("collection:write"),"{challenge}");
    }
    let (status,plan,_)=api_status(&h,&write,"create_deck",deck).await;
    assert_eq!((status,&plan["status"]),(200,&json!("preview")));
    assert_eq!(api_status(&h,&write,"apply_changes",json!({"plan_id":plan["plan_id"],"request_id":"oauth"})).await.1["status"],"committed");
    // This blank collection has no FSRS setting: the call was admitted.
    let (status,value,_)=api_status(&h,&write,"submit_reviews",reviews.clone()).await;
    assert_eq!((status,&value["error"]["code"]),(422,&json!("unsupported_collection")));
    // An older limited writer keeps its limits: reviews, but no management.
    let limited=grant(&h,&c,&cookie,true,true).await["access_token"].as_str().unwrap().to_owned();
    assert_eq!(api_status(&h,&limited,"submit_reviews",reviews).await.0,422);
    let (status,value,challenge)=api_status(&h,&limited,"create_deck",json!({"name":"Refused"})).await;
    assert_eq!((status,&value["error"]["code"]),(403,&json!("insufficient_scope")));
    assert!(challenge.unwrap().contains("Reconnect Meguri and choose Read + Write"));
    // The Origin rule and the key rules are the same as before.
    let web=h.client.post(format!("{}/api/v1/get_deck_tree",h.base)).bearer_auth(&write).header("origin","https://reader.example.test").send().await.unwrap();
    assert_eq!(web.status(),403);assert!(web.headers().get("access-control-allow-origin").is_none());
    let (status,value,challenge)=api_status(&h,"meguri_wrong","get_deck_tree",json!({})).await;
    assert_eq!((status,&value["error"]["code"],challenge.as_deref()),(401,&json!("invalid_key"),Some("Bearer")));
    let (status,value,challenge)=api_status(&h,&crypto::random_token().unwrap(),"get_deck_tree",json!({})).await;
    assert_eq!((status,&value["error"]["code"]),(401,&json!("invalid_token")));
    assert!(challenge.unwrap().contains("/.well-known/oauth-protected-resource/mcp"));
    // A restart with the same registration keeps the connection.
    let h=Harness::reopen_with_config(h.stop().await,configured()).await;
    assert_eq!(api_status(&h,&write,"get_deck_tree",json!({})).await.0,200);
    let next=token_request(&h,&c,&[("grant_type","refresh_token"),("refresh_token",&refresh)]).await.unwrap();
    let (write,refresh)=(next["access_token"].as_str().unwrap().to_owned(),next["refresh_token"].as_str().unwrap().to_owned());
    // Revoking one connection in the browser leaves the other and the key.
    let grants=h.get("/api/me/mcp-grants",Some(&cookie)).await.json::<Value>().await.unwrap()["data"]["grants"].as_array().unwrap().clone();
    assert_eq!(grants.iter().filter(|g|g["client_name"]=="Generated reader").count(),2);
    let id=grants.iter().find(|g|g["access"]=="read").unwrap()["id"].as_str().unwrap().to_owned();
    assert_eq!(h.post(&format!("/api/me/mcp-grants/{id}/revoke"),json!({}),Some(&cookie)).await.status(),200);
    assert_eq!(api_status(&h,&read,"get_deck_tree",json!({})).await.1["error"]["code"],"invalid_token");
    assert_eq!(api_status(&h,&write,"get_deck_tree",json!({})).await.0,200);
    // Removing the client ends the rest, also if it is registered again.
    let h=Harness::reopen(h.stop().await).await;
    assert_eq!(api_status(&h,&write,"get_deck_tree",json!({})).await.1["error"]["code"],"invalid_token");
    let h=Harness::reopen_with_config(h.stop().await,configured()).await;
    assert_eq!(api_status(&h,&write,"get_deck_tree",json!({})).await.0,401);
    assert!(token_request(&h,&c,&[("grant_type","refresh_token"),("refresh_token",&refresh)]).await.is_none());
    assert_eq!(api_status(&h,&key,"get_deck_tree",json!({})).await.0,200);
    h.stop().await;
}

pub(crate) async fn grant(h: &Harness, c: &Client, cookie: &str, write: bool, claude: bool) -> Value {
    // No permission_version: exercise retained historical text-only grants.
    let verifier=crypto::random_token().unwrap();
    let mut p=authorization(&verifier,true);
    let client=if claude {"https://claude.ai/oauth/mcp-oauth-client-metadata"} else {CLIENT};
    p.insert("client_id".into(),client.into());
    if claude {p.insert("redirect_uri".into(),"https://claude.ai/api/mcp/auth_callback".into());}
    // Unknown extensions, including repeated ones, do not change authority.
    let r=c.get(format!("{}/oauth/authorize?{}&extension=one&extension=two",h.base,encoded(&p))).send().await.unwrap();
    assert_eq!(r.status(),302);
    let handle=r.headers()["location"].to_str().unwrap().split_once("#request=").unwrap().1.to_owned();
    assert_eq!(h.post("/api/mcp/authorization/read",json!({"request":handle}),Some(cookie)).await.status(),200);
    let r=h.post("/api/mcp/authorization/decide",json!({"request":handle,"decision":if write {"read_write"} else {"read"}}),Some(cookie)).await;
    assert_eq!(r.status(),200);
    let decision:Value=r.json().await.unwrap();
    let redirect=url::Url::parse(decision["data"]["redirect_to"].as_str().unwrap()).unwrap();
    let p:BTreeMap<_,_>=redirect.query_pairs().into_owned().collect();
    let exchange:BTreeMap<String,String>=[("grant_type","authorization_code".into()),("client_id",client.into()),
        ("code",p["code"].clone()),("code_verifier",verifier),("resource",format!("{ORIGIN}/mcp")),("extension","ignored".into())]
        .into_iter().map(|(k,v)|(k.into(),v)).collect();
    let r=c.post(format!("{}/oauth/token",h.base)).header("content-type","application/x-www-form-urlencoded")
        .body(encoded(&exchange)).send().await.unwrap();
    assert_eq!(r.status(),200);
    r.json().await.unwrap()
}
pub(crate) fn mcp_request(h: &Harness, c: &Client, token: &str, method: &str, params: Value) -> reqwest::RequestBuilder {
    c.post(format!("{}/mcp",h.base)).bearer_auth(token).header("mcp-protocol-version","2025-11-25")
        .json(&json!({"jsonrpc":"2.0","id":"generated-request","method":method,"params":params}))
}
async fn native_exchange(h: &Harness, c: &Client, method: &str, key: &str, body: Value) -> Value {
    let r=c.post(format!("{}/sync/{method}",h.base)).header("content-type","application/octet-stream")
        .header("anki-sync",json!({"v":11,"k":key,"c":"synthetic","s":"mcpmount"}).to_string())
        .body(zstd::stream::encode_all(serde_json::to_vec(&body).unwrap().as_slice(),0).unwrap())
        .timeout(std::time::Duration::from_secs(15))
        .send().await.unwrap();
    assert_eq!(r.status(),200,"/sync/{method}");
    serde_json::from_slice(&zstd::stream::decode_all(r.bytes().await.unwrap().as_ref()).unwrap()).unwrap()
}

async fn note_write_tool(h: &Harness, c: &Client, access: &str, name: &str, arguments: Value) -> Value {
    let batch_count=arguments.get("count").and_then(Value::as_u64);
    let response=mcp_request(h,c,access,"tools/call",json!({"name":name,"arguments":arguments}))
        .timeout(std::time::Duration::from_secs(15)).send().await.unwrap();
    assert_eq!(response.status(),200);
    let body:Value=response.json().await.unwrap();
    assert_eq!(body["result"]["isError"],false,"{body}");
    let text=body["result"]["content"][0]["text"].as_str().unwrap();
    let output=body["result"]["structuredContent"].clone();
    if name == "prepare_media_upload" {
        assert_eq!(output["upload_url"],format!("{ORIGIN}/api/mcp/media-upload"));
        assert_eq!(output.as_object().unwrap().len(),3);
        if let Some(count)=batch_count {
            let ids=output["upload_ids"].as_array().unwrap();
            assert_eq!(ids.len(),count as usize);
            let mut unique=std::collections::BTreeSet::new();
            for id in ids {
                let id=id.as_str().unwrap();
                assert_eq!(id.len(),43); crypto::bearer(id).unwrap();
                assert!(unique.insert(id)); assert_eq!(text.matches(id).count(),1);
            }
        } else {
            let id=output["upload_id"].as_str().unwrap();
            assert_eq!(id.len(),43); crypto::bearer(id).unwrap();
            assert!(text.contains(&format!("Authorization: Bearer {id}")));
            assert_eq!(text.matches(id).count(),1);
        }
        assert!(text.contains("Content-Type: application/octet-stream"));
        assert!(text.contains(if batch_count.is_some() {"Do not repeat them in your reply or put them in a URL"}
            else {"Do not repeat it in your reply or put it in a URL"}));
    } else {
        assert_eq!(output,serde_json::from_str::<Value>(text).unwrap());
    }
    output
}

// Complete W6–W12 receiver round for the generated one-note fixture below.
// Return admission meta: a native client retains this USN for its next round.
async fn note_write_round(h: &Harness, c: &Client, key: &str, min_usn: &Value, cards: u32) -> (Value,Value,Value) {
    let meta=native_exchange(h,c,"meta",key,json!({"v":11,"cv":"synthetic"})).await;
    assert_eq!(native_exchange(h,c,"start",key,json!({"minUsn":min_usn,"lnewer":false,"graves":null})).await,
        json!({"cards":[],"decks":[],"notes":[]}));
    let changes=native_exchange(h,c,"applyChanges",key,json!({"changes":{"models":[],"decks":[[],[]],"tags":[]}})).await;
    // This fixture has at most three outgoing rows, so its first chunk ends the stream.
    let chunk=native_exchange(h,c,"chunk",key,json!({})).await;
    assert_eq!(chunk["done"],true);
    assert_eq!(chunk["revlog"],json!([]));
    assert_eq!(native_exchange(h,c,"applyChunk",key,json!({"chunk":{"done":true}})).await,Value::Null);
    let counts=json!([[0,0,0],cards,1,0,0,1,1,1]);
    let sanity=native_exchange(h,c,"sanityCheck2",key,json!({"client":counts})).await;
    assert_eq!(sanity,json!({"status":"ok","c":counts,"s":counts}));
    let finish=native_exchange(h,c,"finish",key,json!({})).await;
    assert!(finish.as_i64().unwrap()>=meta["mod"].as_i64().unwrap());
    let after=native_exchange(h,c,"meta",key,json!({"v":11,"cv":"synthetic"})).await;
    assert_eq!(after["mod"],finish);
    assert_eq!(after["usn"].as_i64().unwrap(),meta["usn"].as_i64().unwrap()+1);
    (meta,changes,chunk)
}

#[tokio::test]
async fn production_mcp_create_and_card_generating_edit_reach_native_incremental_sync() {
    use meguri_model::proto::{ProtoBlob, deck::{DeckCommon,DeckKind,DeckKindMessage,NormalDeck},
        deck_config::DeckConfigMessage, notetype::{FieldConfig,NotetypeConfig,TemplateConfig}};
    use meguri_sync_server::collection::schema;
    use rusqlite::{Connection,params,types::ValueRef};

    // Read committed rows independently. Only W9's derived-column placeholders
    // differ from storage; the cards are compared in full W8 column order.
    fn rows(db: &Connection, sql: &str) -> Vec<Value> {
        let mut q=db.prepare(sql).unwrap();
        let columns=q.column_count();
        q.query_map([],|r| {
            Ok(Value::Array((0..columns).map(|i|match r.get_ref(i).unwrap() {
                ValueRef::Integer(n)=>json!(n),
                ValueRef::Text(s)=>json!(std::str::from_utf8(s).unwrap()),
                other=>panic!("unexpected fixture column: {other:?}"),
            }).collect()))
        }).unwrap().map(|r|r.unwrap()).collect()
    }
    fn stamps(db: &Connection) -> (i64,i64,i64,i64,i64) {
        db.query_row("SELECT mod,usn,crt,scm,ls FROM col",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).unwrap()
    }
    const NOTES: &str="SELECT id,guid,mid,mod,usn,tags,flds,'','',0,'' FROM notes ORDER BY id";
    const CARDS: &str="SELECT * FROM cards ORDER BY ord";

    let h=Harness::new().await;
    let c=local_client();
    let identity=h.setup().await;
    let cookie=h.login("root.admin",PASSWORD).await;
    let tokens=grant(&h,&c,&cookie,true,false).await;
    let access=tokens["access_token"].as_str().unwrap();
    let account=h.path().join("state/accounts").join(identity["id"].as_str().unwrap());
    let pointer=std::fs::read_to_string(account.join("current-collection")).unwrap();
    let generation=pointer.lines().find_map(|line|line.strip_prefix("generation=")).unwrap();
    let path=account.join("generations").join(generation).join("collection.anki2");
    // First-party protobuf fixtures, as in collection/mcp/tests.rs. No backend
    // replacement, test runtime or alternate MCP mount enables these writes.
    {
        let mut db=schema::open(&path,true).unwrap();
        let tx=db.transaction().unwrap();
        let common=ProtoBlob::new(DeckCommon::default()).to_bytes().into_owned();
        let mut normal=NormalDeck::default();normal.config_id=1;
        let kind=ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned();
        tx.execute("INSERT INTO decks VALUES(1,'Generated deck',0,0,?1,?2)",params![common,kind]).unwrap();
        let mut preset=DeckConfigMessage::default();preset.new_card_insert_order=1;
        tx.execute("INSERT INTO deck_config VALUES(1,'Generated preset',0,0,?1)",[ProtoBlob::new(preset).to_bytes().into_owned()]).unwrap();
        tx.execute("INSERT INTO notetypes VALUES(10,'Generated type',0,0,?1)",[ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned()]).unwrap();
        for (ord,name) in [(0,"Front"),(1,"Back"),(2,"Reverse")] {
            tx.execute("INSERT INTO fields VALUES(10,?1,?2,?3)",params![ord,name,ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();
        }
        for (ord,front) in [(0,"{{Front}}"),(1,"{{#Reverse}}{{Back}}{{/Reverse}} ")] {
            let mut template=TemplateConfig::default();template.q_format=front.into();
            tx.execute("INSERT INTO templates VALUES(10,?1,?2,0,0,?3)",params![ord,format!("Generated {ord}"),ProtoBlob::new(template).to_bytes().into_owned()]).unwrap();
        }
        tx.execute("INSERT INTO config VALUES('nextPos',0,0,?1)",[b"1".as_slice()]).unwrap();
        tx.commit().unwrap();
    }
    let db=schema::open(&path,false).unwrap();
    let key=native_exchange(&h,&c,"hostKey","",json!({"u":"root.admin","p":PASSWORD})).await["key"].as_str().unwrap().to_owned();
    let baseline=native_exchange(&h,&c,"meta",&key,json!({"v":11,"cv":"synthetic"})).await;
    let before=stamps(&db);
    assert_eq!(baseline["usn"],before.1);
    assert_eq!(baseline["mod"],before.0);
    let created=note_write_tool(&h,&c,access,"create_note",json!({"deck_id":"1","note_type_id":"10",
        "fields":{"Front":"cafe\u{301}","Back":"generated answer"},"tags":["generated"]})).await;
    let note_id=created["note_id"].as_str().unwrap().parse::<i64>().unwrap();
    let first_notes=rows(&db,NOTES);
    let first_cards=rows(&db,CARDS);
    assert_eq!(first_notes.len(),1);
    assert_eq!(first_cards.len(),1);
    assert_eq!(first_notes[0][0],note_id);
    assert_eq!(first_notes[0][2],10);
    assert_eq!(first_notes[0][3],note_id/1000);
    assert_eq!(first_notes[0][4],baseline["usn"]);
    assert_eq!(first_notes[0][5]," generated ");
    assert_eq!(first_notes[0][6],"café\u{1f}generated answer\u{1f}");
    let card_id=first_cards[0][0].as_i64().unwrap();
    assert!(card_id>0);
    assert_eq!(first_cards[0],json!([card_id,note_id,1,0,first_notes[0][3],baseline["usn"],0,0,825,0,0,0,0,0,0,0,0,"{}"]));
    let created_stamps=stamps(&db);
    assert!(created_stamps.0>before.0);
    assert_eq!(created_stamps.1,before.1+1);
    assert_eq!((created_stamps.2,created_stamps.3,created_stamps.4),(before.2,before.3,before.4));

    // The write stamped rows with baseline U, not the now-incremented col.usn.
    // Start inclusively at U to prove the normal receiver actually gets them.
    let (first_meta,changes,chunk)=note_write_round(&h,&c,&key,&baseline["usn"],1).await;
    assert_eq!(chunk["notes"],json!(first_notes));
    assert_eq!(chunk["cards"],json!(first_cards));
    assert_eq!(changes["models"][0]["id"],10);
    assert_eq!(changes["models"].as_array().unwrap().len(),1);
    assert_eq!(changes["decks"][0].as_array().unwrap().len(),1);
    assert_eq!(changes["decks"][1].as_array().unwrap().len(),1);
    assert_eq!(changes["decks"][0][0]["id"],1);
    assert_eq!(changes["decks"][1][0]["id"],1);
    assert_eq!(changes["tags"],json!(["generated"]));
    assert_eq!(changes["conf"]["nextPos"],2);

    let before_edit=stamps(&db);
    let edited=note_write_tool(&h,&c,access,"edit_note",json!({"note_id":created["note_id"],"revision":created["revision"],
        "fields":{"Reverse":"yes"},"add_tags":["expanded"],"remove_tags":["generated"]})).await;
    assert_eq!(edited["note_id"],created["note_id"]);
    assert_ne!(edited["revision"],created["revision"]);
    let edited_notes=rows(&db,NOTES);
    let edited_cards=rows(&db,CARDS);
    assert_eq!(edited_notes.len(),1);
    assert_eq!(edited_notes[0][0],note_id);
    assert_eq!(edited_notes[0][1],first_notes[0][1]);
    assert_eq!(edited_notes[0][4],before_edit.1);
    assert_eq!(edited_notes[0][5]," expanded ");
    assert_eq!(edited_notes[0][6],"café\u{1f}generated answer\u{1f}yes");
    assert_eq!(edited_cards.len(),2);
    assert_eq!(edited_cards[0],first_cards[0]);
    let new_card_id=edited_cards[1][0].as_i64().unwrap();
    assert_ne!(new_card_id,card_id);
    assert_eq!(edited_cards[1],json!([new_card_id,note_id,1,1,edited_notes[0][3],before_edit.1,0,0,825,0,0,0,0,0,0,0,0,"{}"]));
    let edited_stamps=stamps(&db);
    assert!(edited_stamps.0>before_edit.0);
    assert_eq!(edited_stamps.1,before_edit.1+1);
    assert_eq!((edited_stamps.2,edited_stamps.3,edited_stamps.4),(before_edit.2,before_edit.3,before_edit.4));
    let (_,changes,chunk)=note_write_round(&h,&c,&key,&first_meta["usn"],2).await;
    assert_eq!(chunk["notes"],json!(edited_notes));
    assert_eq!(chunk["cards"],json!([edited_cards[1]]));
    assert_eq!(changes["models"],json!([]));
    assert_eq!(changes["decks"],json!([[],[]]));
    assert_eq!(changes["tags"],json!(["expanded"]));
    assert_eq!(changes["conf"]["nextPos"],2);
    assert_eq!(rows(&db,CARDS),edited_cards);
    assert_eq!(rows(&db,NOTES),edited_notes);
    let finished=stamps(&db);
    assert_eq!(finished.1,edited_stamps.1+1);
    assert!(finished.0>=edited_stamps.0);
    assert_eq!(finished.4,finished.0);
    drop(db);
    h.stop().await;
}

#[tokio::test]
async fn mounted_mcp_uses_real_oauth_collection_and_preserves_native_and_browser_routes() {
    let h=Harness::new().await;
    let c=local_client();
    let identity=h.setup().await;
    let cookie=h.login("root.admin",PASSWORD).await;
    let tokens=grant(&h,&c,&cookie,true,false).await;
    let access=tokens["access_token"].as_str().unwrap();
    let list=mcp_request(&h,&c,access,"tools/list",json!({})).send().await.unwrap();
    assert_eq!(list.status(),200);
    assert_eq!(list.headers()["x-frame-options"],"DENY");
    assert_eq!(list.headers()["x-content-type-options"],"nosniff");
    assert_eq!(list.headers()["cache-control"],"no-store");
    assert_eq!(list.json::<Value>().await.unwrap()["result"]["tools"].as_array().unwrap().len(),meguri_sync_server::mcp_transport::descriptors::descriptors().len());
    for (tool,args) in [("list_decks_and_note_types",json!({})),("search_notes",json!({"note_id":"1"}))] {
        let r=mcp_request(&h,&c,access,"tools/call",json!({"name":tool,"arguments":args})).send().await.unwrap();
        assert_eq!(r.status(),200);
        let result:Value=r.json().await.unwrap();
        assert_eq!(result["result"]["isError"],false);
        let text:Value=serde_json::from_str(result["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(result["result"]["structuredContent"],text);
        if tool=="search_notes" {assert_eq!(text["notes"],json!([]));}
        else {assert!(text["decks"].is_array());assert!(text["note_types"].is_array());}
    }
    let get=c.get(format!("{}/mcp",h.base)).send().await.unwrap();
    assert_eq!(get.status(),405);
    assert_eq!(get.headers()["allow"],"POST");
    assert_eq!(h.get("/api/me",Some(&cookie)).await.json::<Value>().await.unwrap()["data"]["id"],identity["id"]);
    for path in ["/", "/connection", "/oauth/consent"] {
        let r=c.get(format!("{}{path}",h.base)).send().await.unwrap();
        assert_eq!(r.status(),200,"SPA mount {path}");
        assert!(r.headers()["content-type"].to_str().unwrap().starts_with("text/html"));
    }
    let call=json!({"name":"edit_note","arguments":{"note_id":"1","revision":"generated","fields":{}}});
    for claude in [false,true] {
        let read=grant(&h,&c,&cookie,false,claude).await;
        let r=mcp_request(&h,&c,read["access_token"].as_str().unwrap(),"tools/call",call.clone()).send().await.unwrap();
        if claude {
            assert_eq!(r.status(),403);
            assert!(r.headers()["www-authenticate"].to_str().unwrap().contains("insufficient_scope"));
        } else {
            assert_eq!(r.status(),200);
            let result:Value=r.json().await.unwrap();
            assert_eq!(result["result"]["isError"],true);
            assert!(result["result"]["_meta"]["mcp/www_authenticate"][0].as_str().unwrap().contains("scope=\"collection:read collection:write\""));
        }
    }
    // A real retained native writer owns BEGIN IMMEDIATE between HTTP calls.
    // MCP must refuse before treating the missing note/revision or touching data.
    let key=native_exchange(&h,&c,"hostKey","",json!({"u":"root.admin","p":PASSWORD})).await["key"].as_str().unwrap().to_owned();
    let meta=native_exchange(&h,&c,"meta",&key,json!({"v":11,"cv":"synthetic"})).await;
    native_exchange(&h,&c,"start",&key,json!({"minUsn":meta["usn"],"lnewer":false,"graves":null})).await;
    let account=h.path().join("state/accounts").join(identity["id"].as_str().unwrap());
    let pointer=std::fs::read_to_string(account.join("current-collection")).unwrap();
    let generation=pointer.lines().find_map(|line|line.strip_prefix("generation=")).unwrap();
    let db=rusqlite::Connection::open_with_flags(account.join("generations").join(generation).join("collection.anki2"),rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let state=|| db.query_row("SELECT mod,usn,(SELECT count(*) FROM notes),(SELECT count(*) FROM cards) FROM col",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?))).unwrap();
    let before=state();
    let busy=mcp_request(&h,&c,access,"tools/call",call).send().await.unwrap();
    assert_eq!(busy.status(),200);
    let busy:Value=busy.json().await.unwrap();
    assert_eq!(busy["result"]["structuredContent"]["error"]["code"],"busy");
    assert_eq!(busy["result"]["structuredContent"]["error"]["write_committed"],false);
    assert_eq!(state(),before);
    assert_eq!(native_exchange(&h,&c,"abort",&key,json!({})).await,Value::Null);
    assert_eq!(state(),before);
    drop(db);
    let grants:Value=h.get("/api/me/mcp-grants",Some(&cookie)).await.json().await.unwrap();
    let grant=grants["data"]["grants"].as_array().unwrap().iter().find(|g|g["access"]=="read_write").unwrap()["id"].as_str().unwrap();
    assert_eq!(h.post(&format!("/api/me/mcp-grants/{grant}/revoke"),json!({}),Some(&cookie)).await.status(),200);
    let r=mcp_request(&h,&c,access,"tools/list",json!({})).send().await.unwrap();
    assert_eq!(r.status(),401);
    assert!(r.headers()["www-authenticate"].to_str().unwrap().contains("invalid_token"));
    assert!(!r.text().await.unwrap().contains(access));
    // Invalid and ambiguous credentials never trigger tool-level authorization.
    for authorization in ["Bearer invalid", "Basic invalid", "Bearer Bearer invalid"] {
        let r=c.post(format!("{}/mcp",h.base)).header("authorization",authorization)
            .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})).send().await.unwrap();
        assert_eq!(r.status(),401);
        assert_eq!(r.headers()["www-authenticate"],format!("Bearer resource_metadata=\"{ORIGIN}/.well-known/oauth-protected-resource/mcp\", scope=\"collection:read collection:write\", error=\"invalid_token\", error_description=\"Credential unavailable\""));
        assert!(!r.text().await.unwrap().contains("mcp/www_authenticate"));
    }
    // Browser cookie authority never substitutes for a bearer.
    let r=c.post(format!("{}/mcp",h.base)).header("cookie",&cookie)
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})).send().await.unwrap();
    assert_eq!(r.status(),401);
    assert_eq!(r.headers()["www-authenticate"],format!("Bearer resource_metadata=\"{ORIGIN}/.well-known/oauth-protected-resource/mcp\", scope=\"collection:read collection:write\""));
    h.stop().await;
}

fn attachment_collection(h: &Harness, id: &str) -> std::path::PathBuf {
    use meguri_model::proto::{ProtoBlob,deck::{DeckCommon,DeckKind,DeckKindMessage,NormalDeck},deck_config::DeckConfigMessage,
        notetype::{FieldConfig,NotetypeConfig,TemplateConfig}};
    let account=h.path().join("state/accounts").join(id);
    let pointer=std::fs::read_to_string(account.join("current-collection")).unwrap();
    let generation=pointer.lines().find_map(|line|line.strip_prefix("generation=")).unwrap();
    let path=account.join("generations").join(generation).join("collection.anki2");
    let mut db=meguri_sync_server::collection::schema::open(&path,true).unwrap();let tx=db.transaction().unwrap();
    let mut normal=NormalDeck::default();normal.config_id=1;
    tx.execute("INSERT INTO decks VALUES(1,'Generated deck',0,0,?1,?2)",rusqlite::params![ProtoBlob::new(DeckCommon::default()).to_bytes().into_owned(),ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned()]).unwrap();
    let mut preset=DeckConfigMessage::default();preset.new_card_insert_order=1;
    tx.execute("INSERT INTO deck_config VALUES(1,'Generated preset',0,0,?1)",[ProtoBlob::new(preset).to_bytes().into_owned()]).unwrap();
    tx.execute("INSERT INTO notetypes VALUES(10,'Generated type',0,0,?1)",[ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned()]).unwrap();
    for (ord,name) in [(0,"Front"),(1,"Back")] {tx.execute("INSERT INTO fields VALUES(10,?1,?2,?3)",rusqlite::params![ord,name,ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();}
    let mut template=TemplateConfig::default();template.q_format="{{Front}}".into();
    tx.execute("INSERT INTO templates VALUES(10,0,'Generated',0,0,?1)",[ProtoBlob::new(template).to_bytes().into_owned()]).unwrap();
    tx.execute("INSERT INTO config VALUES('nextPos',0,0,?1)",[b"1".as_slice()]).unwrap();tx.commit().unwrap();drop(db);path
}
fn attachment_post(h: &Harness, c: &Client) -> reqwest::RequestBuilder {
    c.post(format!("{}/api/mcp/media-upload",h.base))
        .header("content-type","application/octet-stream")
        .timeout(std::time::Duration::from_secs(15))
}
async fn stage_attachment(h: &Harness, id: &str, bytes: Vec<u8>) -> reqwest::Response {
    let c=local_client();
    let request=attachment_post(h,&c).bearer_auth(id).body(bytes).build().unwrap();
    assert!(!request.headers().contains_key("origin"));
    assert!(!request.headers().contains_key("cookie"));
    assert_eq!(request.url().path(),"/api/mcp/media-upload");
    assert!(request.url().query().is_none()); assert!(request.url().fragment().is_none());
    let response=c.execute(request).await.unwrap();
    assert_eq!(response.headers()["cache-control"],"no-store");
    assert_eq!(response.headers()["connection"],"close");
    response
}
async fn upload_unauthorized(response: reqwest::Response) {
    assert_eq!(response.status(),401);
    assert_eq!(response.headers()["www-authenticate"],"Bearer");
    assert_eq!(response.headers()["cache-control"],"no-store");
    assert_eq!(response.headers()["connection"],"close");
    assert_eq!(response.json::<Value>().await.unwrap(),json!({"error":{"code":"authentication_failed"}}));
}

#[tokio::test]
async fn mcp_machine_upload_requires_one_dedicated_bearer_and_exact_binary_route() {
    let h=Harness::new().await; let c=local_client(); let identity=h.setup().await;
    let cookie=h.login("root.admin",PASSWORD).await;
    attachment_collection(&h,identity["id"].as_str().unwrap());
    let tokens=grant(&h,&c,&cookie,true,false).await;
    let access=tokens["access_token"].as_str().unwrap();
    let prepared=note_write_tool(&h,&c,access,"prepare_media_upload",json!({})).await;
    let id=prepared["upload_id"].as_str().unwrap();
    assert_eq!(mcp_request(&h,&c,id,"tools/list",json!({})).send().await.unwrap().status(),401);
    upload_unauthorized(c.get(format!("{}/api/mcp/collection-download",h.base)).bearer_auth(id)
        .send().await.unwrap()).await;
    let now=time::OffsetDateTime::now_utc().unix_timestamp();
    let timestamp=|seconds|time::OffsetDateTime::from_unix_timestamp(seconds).unwrap()
        .format(&time::format_description::well_known::Rfc3339).unwrap();
    let expiry=prepared["expires_at"].as_str().unwrap();
    assert!(expiry > timestamp(now).as_str() && expiry <= timestamp(now+600).as_str());
    for request in [
        attachment_post(&h,&c),
        attachment_post(&h,&c).header("cookie",&cookie),
        attachment_post(&h,&c).header("cookie",&cookie).header("x-meguri-upload",id),
        attachment_post(&h,&c).bearer_auth(access),
        attachment_post(&h,&c).bearer_auth(tokens["refresh_token"].as_str().unwrap()),
        attachment_post(&h,&c).bearer_auth(crypto::random_token().unwrap()),
        attachment_post(&h,&c).bearer_auth(id).header("authorization",format!("Bearer {id}")),
    ] {
        upload_unauthorized(request.body(attachment_png()).send().await.unwrap()).await;
    }
    for value in ["Basic generated", "Bearer", "Bearer ", "Bearer  generated", "Bearer bad,other",
        "Bearer generated extra", "Bearer short", &format!("Bearer {}", "A".repeat(42)),
        &format!("Bearer {}=", "A".repeat(43)), &format!("Bearer {}B", "A".repeat(42))] {
        upload_unauthorized(attachment_post(&h,&c).header("authorization",value)
            .body(attachment_png()).send().await.unwrap()).await;
    }
    for media_type in ["image/png", "application/octet-stream; charset=utf-8", "Application/Octet-Stream"] {
        let response=c.post(format!("{}/api/mcp/media-upload",h.base)).bearer_auth(id)
            .header("content-type",media_type).body(attachment_png()).send().await.unwrap();
        assert_eq!(response.status(),415);
    }
    let response=attachment_post(&h,&c).bearer_auth(id).header("content-type","application/octet-stream")
        .body(attachment_png()).send().await.unwrap();
    assert_eq!(response.status(),415,"duplicate content types are refused");
    for origin in ["https://unsuitable.example.test", "null"] {
        assert_eq!(attachment_post(&h,&c).bearer_auth(id).header("origin",origin)
            .body(attachment_png()).send().await.unwrap().status(),403);
    }
    assert_eq!(attachment_post(&h,&c).bearer_auth(id).header("origin",ORIGIN).header("origin",ORIGIN)
        .body(attachment_png()).send().await.unwrap().status(),403);
    for method in [reqwest::Method::GET,reqwest::Method::HEAD,reqwest::Method::PUT,
        reqwest::Method::DELETE,reqwest::Method::OPTIONS] {
        assert_eq!(c.request(method,format!("{}/api/mcp/media-upload",h.base)).bearer_auth(id)
            .header("origin",ORIGIN).send().await.unwrap().status(),404);
    }
    assert_eq!(c.post(format!("{}/api/mcp/media-upload?unexpected=1",h.base)).bearer_auth(id)
        .header("origin",ORIGIN).send().await.unwrap().status(),400);
    assert_eq!(c.post(format!("{}/api/mcp/media-upload/",h.base)).bearer_auth(id)
        .header("origin",ORIGIN).send().await.unwrap().status(),404);
    assert_eq!(stage_attachment(&h,id,vec![0;8*1024*1024+1]).await.status(),413);
    assert_eq!(stage_attachment(&h,id,attachment_png()).await.status(),200);
    upload_unauthorized(stage_attachment(&h,id,attachment_mp3()).await).await;
    note_write_tool(&h,&c,access,"create_note",json!({"deck_id":"1","note_type_id":"10","fields":{},
        "uploads":[{"upload_id":id,"field":"Front"}]})).await;
    h.stop().await;
}
async fn attachment_media(h: &Harness, key: &str, method: &str, request: Value) -> Vec<u8> {
    let response=h.client.post(format!("{}/msync/{method}",h.base))
        .header("anki-sync",json!({"v":11,"k":key,"c":"synthetic-attachments","s":""}).to_string())
        .body(zstd::stream::encode_all(serde_json::to_vec(&request).unwrap().as_slice(),0).unwrap()).send().await.unwrap();
    assert_eq!(response.status(),200);
    zstd::stream::decode_all(response.bytes().await.unwrap().as_ref()).unwrap()
}
async fn attachment_media_json(h: &Harness, key: &str, method: &str, request: Value) -> Value {
    let result:Value=serde_json::from_slice(&attachment_media(h,key,method,request).await).unwrap();
    assert_eq!(result["err"],"");result["data"].clone()
}
async fn attachment_download(h: &Harness, key: &str, names: &[&str]) -> BTreeMap<String,Vec<u8>> {
    use std::io::Read;
    let bytes=attachment_media(h,key,"downloadFiles",json!({"files":names})).await;
    let mut archive=zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mapping:BTreeMap<String,String>={let file=archive.by_name("_meta").unwrap();serde_json::from_reader(file).unwrap()};
    let mut files=BTreeMap::new();
    for (member,name) in mapping {let mut bytes=Vec::new();archive.by_name(&member).unwrap().read_to_end(&mut bytes).unwrap();files.insert(name,bytes);}
    assert_eq!(files.len(),names.len());files
}
async fn attachment_failure(h: &Harness,c: &Client,access: &str,name: &str,args: Value,code: &str) {
    let response=mcp_request(h,c,access,"tools/call",json!({"name":name,"arguments":args})).send().await.unwrap();
    assert_eq!(response.status(),200);let body: Value=response.json().await.unwrap();
    assert_eq!(body["result"]["isError"],true);assert_eq!(body["result"]["structuredContent"]["error"]["code"],code);
}
#[tokio::test]
async fn native_store_media_requires_effective_management_on_both_revisions() {
    for revision in ["2026-07-28","2025-11-25"] {
        let h=Harness::new().await;let c=local_client();let identity=h.setup().await;
        let cookie=h.login("root.admin",PASSWORD).await;
        let path=attachment_collection(&h,identity["id"].as_str().unwrap());
        let reader=grant(&h,&c,&cookie,false,false).await;
        let legacy=grant(&h,&c,&cookie,true,false).await;
        let managed=preview_media::media_grant(&h,&c,&cookie,true).await;
        let request=|access:&str,name:&str,arguments:Value| {
            let mut params=json!({"name":name,"arguments":arguments});
            let mut request=c.post(format!("{}/mcp",h.base)).bearer_auth(access).header("mcp-protocol-version",revision);
            if revision=="2026-07-28" {
                params["_meta"]=json!({"io.modelcontextprotocol/protocolVersion":revision,
                    "io.modelcontextprotocol/clientInfo":{"name":"Generated media consent","version":"1"},
                    "io.modelcontextprotocol/clientCapabilities":{}});
                request=request.header("mcp-method","tools/call").header("mcp-name",name);
            }
            request.json(&json!({"jsonrpc":"2.0","id":"generated-media-consent","method":"tools/call","params":params}))
        };
        let legacy_access=legacy["access_token"].as_str().unwrap();
        let prepared=request(legacy_access,"prepare_media_upload",json!({"count":1})).send().await.unwrap();
        assert_eq!(prepared.status(),200);
        let prepared:Value=prepared.json().await.unwrap();
        assert_eq!(prepared["result"]["isError"],false);
        let id=prepared["result"]["structuredContent"]["upload_ids"][0].as_str().unwrap();
        assert_eq!(stage_attachment(&h,id,attachment_png()).await.status(),200);
        for (tokens,description) in [(&reader,"Additional collection permission required"),
            (&legacy,"Reconnect Meguri and choose Read + Write")] {
            let denied=request(tokens["access_token"].as_str().unwrap(),"store_media",json!({"upload_ids":[id]})).send().await.unwrap();
            assert_eq!(denied.status(),200);
            let denied:Value=denied.json().await.unwrap();
            let challenge=format!("Bearer resource_metadata=\"{ORIGIN}/.well-known/oauth-protected-resource/mcp\", scope=\"collection:read collection:write\", error=\"insufficient_scope\", error_description=\"{description}\"");
            assert_eq!(denied["result"]["isError"],true);
            assert_eq!(denied["result"]["content"],json!([{"type":"text","text":description}]));
            assert_eq!(denied["result"]["_meta"]["mcp/www_authenticate"],json!([challenge]));
            assert!(denied["result"].get("structuredContent").is_none());
            assert!(!denied.to_string().contains(id));
            if revision=="2026-07-28" {
                assert_eq!(denied["result"]["resultType"],"complete");
                assert_eq!(denied["result"]["_meta"]["io.modelcontextprotocol/protocolVersion"],revision);
            }
        }
        let attached=request(legacy_access,"create_note",json!({"deck_id":"1","note_type_id":"10","fields":{"Front":"generated"},
            "uploads":[{"upload_id":id,"field":"Front"}]})).send().await.unwrap();
        assert_eq!(attached.status(),200);
        assert_eq!(attached.json::<Value>().await.unwrap()["result"]["isError"],false);
        let managed_access=managed["access_token"].as_str().unwrap();
        let prepared=request(managed_access,"prepare_media_upload",json!({"count":1})).send().await.unwrap();
        assert_eq!(prepared.status(),200);
        let prepared:Value=prepared.json().await.unwrap();
        assert_eq!(prepared["result"]["isError"],false);
        let ids=&prepared["result"]["structuredContent"]["upload_ids"];
        assert_eq!(stage_attachment(&h,ids[0].as_str().unwrap(),attachment_mp3()).await.status(),200);
        let db=meguri_sync_server::collection::schema::open(&path,false).unwrap();
        let notes=||db.query_row("SELECT count(*) FROM notes",[],|r|r.get::<_,i64>(0)).unwrap();
        let before=notes();
        let stored=request(managed_access,"store_media",json!({"upload_ids":ids})).send().await.unwrap();
        assert_eq!(stored.status(),200);
        let stored:Value=stored.json().await.unwrap();
        assert_eq!(stored["result"]["isError"],false);
        assert_eq!(stored["result"]["structuredContent"]["filenames"].as_array().unwrap().len(),1);
        assert_eq!(notes(),before);
        drop(db);h.stop().await;
    }
}
#[tokio::test]
async fn mcp_machine_batch_uploads_store_in_order_and_reach_native_media_without_note_changes() {
    let h=Harness::new().await;let c=local_client();let identity=h.setup().await;
    let cookie=h.login("root.admin",PASSWORD).await;
    let path=attachment_collection(&h,identity["id"].as_str().unwrap());
    let tokens=preview_media::media_grant(&h,&c,&cookie,true).await;let access=tokens["access_token"].as_str().unwrap();
    let key=native_exchange(&h,&c,"hostKey","",json!({"u":"root.admin","p":PASSWORD})).await["key"].as_str().unwrap().to_owned();
    let db=meguri_sync_server::collection::schema::open(&path,false).unwrap();
    let collection=||db.query_row("SELECT (SELECT count(*) FROM notes),(SELECT count(*) FROM cards),mod,scm,usn FROM col",[],
        |r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?,r.get::<_,i64>(4)?))).unwrap();
    let before=collection();
    let metadata=rusqlite::Connection::open(h.database()).unwrap();
    let published=||metadata.query_row("SELECT media_usn,(SELECT count(*) FROM media_names) FROM accounts WHERE id=?1",
        [identity["id"].as_str().unwrap()],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).unwrap();
    let prepared=note_write_tool(&h,&c,access,"prepare_media_upload",json!({"count":24})).await;
    let ids=prepared["upload_ids"].as_array().unwrap();
    let expiry=prepared["expires_at"].as_str().unwrap();
    let now=time::OffsetDateTime::now_utc().unix_timestamp();
    let timestamp=|seconds|time::OffsetDateTime::from_unix_timestamp(seconds).unwrap()
        .format(&time::format_description::well_known::Rfc3339).unwrap();
    assert!(expiry>timestamp(now).as_str() && expiry<=timestamp(now+600).as_str());
    let mut originals=Vec::new();let mut names=Vec::new();let mut stems=Vec::new();
    for (n,id) in ids.iter().enumerate() {
        let (bytes,extension)=if n%2==0 {(attachment_png(),"png")} else {(attachment_mp3(),"mp3")};
        let stem=format!("generated-{n:02}");
        names.push(format!("meguri-{}-{stem}.{extension}",crypto::digest(&bytes).iter().map(|b|format!("{b:02x}")).collect::<String>()));
        stems.push(stem);
        // Leave the final ID pending to prove that a failed store publishes
        // nothing and leaves the already staged IDs available for a retry.
        if n+1<ids.len() { assert_eq!(stage_attachment(&h,id.as_str().unwrap(),bytes.clone()).await.status(),200); }
        originals.push(bytes);
    }
    assert_eq!(published(),(0,0));assert_eq!(collection(),before);
    let store=json!({"upload_ids":ids,"name_stems":stems});
    attachment_failure(&h,&c,access,"store_media",store.clone(),"attachment_unavailable").await;
    assert_eq!(published(),(0,0));assert_eq!(collection(),before);
    assert_eq!(attachment_media_json(&h,&key,"mediaChanges",json!({"lastUsn":0})).await,json!([]));
    assert_eq!(stage_attachment(&h,ids.last().unwrap().as_str().unwrap(),originals.last().unwrap().clone()).await.status(),200);
    let stored=note_write_tool(&h,&c,access,"store_media",store.clone()).await;
    assert_eq!(stored,json!({"filenames":names}));
    assert_eq!(published(),(24,24));assert_eq!(collection(),before);
    let listing=attachment_media_json(&h,&key,"mediaChanges",json!({"lastUsn":0})).await;
    let actual=listing.as_array().unwrap().iter().map(|row|row[0].as_str().unwrap().to_owned()).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(actual,names.iter().cloned().collect::<std::collections::BTreeSet<_>>());
    let delivered=attachment_download(&h,&key,&names.iter().map(String::as_str).collect::<Vec<_>>()).await;
    for (name,bytes) in names.iter().zip(&originals) { assert_eq!(&delivered[name],bytes); }
    assert_eq!(attachment_media_json(&h,&key,"mediaSanity",json!({"local":24})).await,"OK");
    // Successful publication consumes the batch IDs, without another media USN
    // or collection write on replay. Single-note reuse has its separate test.
    attachment_failure(&h,&c,access,"store_media",store,"attachment_unavailable").await;
    upload_unauthorized(stage_attachment(&h,ids[0].as_str().unwrap(),originals[0].clone()).await).await;
    assert_eq!(published(),(24,24));assert_eq!(collection(),before);
    assert_eq!(attachment_media_json(&h,&key,"mediaChanges",json!({"lastUsn":24})).await,json!([]));
    drop(metadata);drop(db);h.stop().await;
}
#[tokio::test]
async fn mcp_machine_attachments_reach_native_notes_and_media_and_reuse_after_refresh() {
    let h=Harness::new().await;let c=local_client();let identity=h.setup().await;let cookie=h.login("root.admin",PASSWORD).await;
    let path=attachment_collection(&h,identity["id"].as_str().unwrap());
    let tokens=grant(&h,&c,&cookie,true,false).await;let access=tokens["access_token"].as_str().unwrap();
    let key=native_exchange(&h,&c,"hostKey","",json!({"u":"root.admin","p":PASSWORD})).await["key"].as_str().unwrap().to_owned();
    let before=native_exchange(&h,&c,"meta",&key,json!({"v":11,"cv":"synthetic"})).await;
    let picture=note_write_tool(&h,&c,access,"prepare_media_upload",json!({})).await;
    let audio=note_write_tool(&h,&c,access,"prepare_media_upload",json!({})).await;
    assert_eq!(h.get("/mcp/upload",None).await.status(),404);
    let png=attachment_png();let mp3=attachment_mp3();
    assert_eq!(stage_attachment(&h,picture["upload_id"].as_str().unwrap(),png.clone()).await.status(),200);
    assert_eq!(stage_attachment(&h,audio["upload_id"].as_str().unwrap(),mp3.clone()).await.status(),200);
    let metadata=rusqlite::Connection::open(h.database()).unwrap();
    let counts=||metadata.query_row("SELECT media_usn,(SELECT count(*) FROM media_names),(SELECT count(*) FROM media_blobs) FROM accounts WHERE id=?1",[identity["id"].as_str().unwrap()],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?))).unwrap();
    assert_eq!(counts(),(0,0,0),"machine upload only stages bytes");
    let uploads=json!([{"upload_id":picture["upload_id"],"field":"Front"},{"upload_id":audio["upload_id"],"field":"Back"}]);
    let created=note_write_tool(&h,&c,access,"create_note",json!({"deck_id":"1","note_type_id":"10","fields":{"Front":"question","Back":"answer"},"uploads":uploads})).await;
    let read=note_write_tool(&h,&c,access,"search_notes",json!({"note_id":created["note_id"]})).await;
    let fields=&read["notes"][0]["fields"];
    let png_name=format!("meguri-{}.png",crypto::digest(&png).iter().map(|b|format!("{b:02x}")).collect::<String>());
    let mp3_name=format!("meguri-{}.mp3",crypto::digest(&mp3).iter().map(|b|format!("{b:02x}")).collect::<String>());
    assert_eq!(fields["Front"],format!("question<br><img src=\"{png_name}\">"));assert_eq!(fields["Back"],format!("answer<br>[sound:{mp3_name}]"));
    let (synced,_,chunk)=note_write_round(&h,&c,&key,&before["usn"],1).await;
    assert_eq!(chunk["notes"][0][6],format!("{}\u{1f}{}",fields["Front"].as_str().unwrap(),fields["Back"].as_str().unwrap()));
    assert_eq!(counts(),(2,2,2));
    let listing=attachment_media_json(&h,&key,"mediaChanges",json!({"lastUsn":0})).await;
    assert_eq!(listing.as_array().unwrap().len(),2);
    let delivered=attachment_download(&h,&key,&[&png_name,&mp3_name]).await;
    assert_eq!(delivered[&png_name],png);assert_eq!(delivered[&mp3_name],mp3);
    assert_eq!(attachment_media_json(&h,&key,"mediaSanity",json!({"local":2})).await,"OK");
    // No-op attachment-only patch preserves the revision and media USNs.
    let noop=note_write_tool(&h,&c,access,"edit_note",json!({"note_id":created["note_id"],"revision":created["revision"],"uploads":uploads})).await;
    assert_eq!(noop,created);assert_eq!(counts(),(2,2,2));
    let edited=note_write_tool(&h,&c,access,"edit_note",json!({"note_id":created["note_id"],"revision":created["revision"],"fields":{"Front":"replacement"},"uploads":uploads})).await;
    assert_ne!(edited["revision"],created["revision"]);
    attachment_failure(&h,&c,access,"edit_note",json!({"note_id":created["note_id"],"revision":created["revision"],"uploads":uploads}),"conflict").await;
    assert_eq!(counts(),(2,2,2));
    let (_,_,chunk)=note_write_round(&h,&c,&key,&synced["usn"],1).await;
    assert_eq!(chunk["notes"][0][6],format!("replacement<br><img src=\"{png_name}\">\u{1f}answer<br>[sound:{mp3_name}]"));
    let delivered=attachment_download(&h,&key,&[&png_name,&mp3_name]).await;
    assert_eq!(delivered[&png_name],png); assert_eq!(delivered[&mp3_name],mp3);
    let exchange:BTreeMap<String,String>=[("grant_type","refresh_token".into()),("client_id",CLIENT.into()),("refresh_token",tokens["refresh_token"].as_str().unwrap().into()),("resource",format!("{ORIGIN}/mcp"))].into_iter().map(|(k,v)|(k.into(),v)).collect();
    let rotated:Value=c.post(format!("{}/oauth/token",h.base)).header("content-type","application/x-www-form-urlencoded").body(encoded(&exchange)).send().await.unwrap().json().await.unwrap();
    note_write_tool(&h,&c,rotated["access_token"].as_str().unwrap(),"create_note",json!({"deck_id":"1","note_type_id":"10","fields":{"Front":"second"},"uploads":uploads})).await;
    assert_eq!(counts(),(2,2,2));
    upload_unauthorized(stage_attachment(&h,picture["upload_id"].as_str().unwrap(),attachment_png()).await).await;
    let db=meguri_sync_server::collection::schema::open(&path,false).unwrap();
    assert_eq!(db.query_row::<i64,_,_>("SELECT count(*) FROM notes",[],|r|r.get(0)).unwrap(),2);drop(db);drop(metadata);h.stop().await;
}
#[tokio::test]
async fn mcp_uploads_deny_other_accounts_and_grants_and_unsupported_files() {
    let h=Harness::new().await;let c=local_client();let identity=h.setup().await;let cookie=h.login("root.admin",PASSWORD).await;
    attachment_collection(&h,identity["id"].as_str().unwrap());
    h.member(&cookie,"generated.other").await;let other=h.login("generated.other",PASSWORD).await;
    let first=grant(&h,&c,&cookie,true,false).await;let access=first["access_token"].as_str().unwrap();
    let upload=note_write_tool(&h,&c,access,"prepare_media_upload",json!({})).await;let id=upload["upload_id"].as_str().unwrap();
    assert_eq!(stage_attachment(&h,id,b"unsupported synthetic svg".to_vec()).await.status(),400);
    // An unrelated browser cookie never selects the account for the dedicated bearer.
    assert_eq!(attachment_post(&h,&c).bearer_auth(id).header("cookie",&other)
        .body(attachment_png()).send().await.unwrap().status(),200);
    let args=json!({"deck_id":"1","note_type_id":"10","fields":{},"uploads":[{"upload_id":id,"field":"Front"}]});
    let second=grant(&h,&c,&cookie,true,false).await;
    let other_grant=grant(&h,&c,&other,true,false).await;
    for token in [second["access_token"].as_str().unwrap(),other_grant["access_token"].as_str().unwrap()] {
        attachment_failure(&h,&c,token,"create_note",args.clone(),"attachment_unavailable").await;
        attachment_failure(&h,&c,token,"edit_note",json!({"note_id":"1","revision":"generated",
            "uploads":[{"upload_id":id,"field":"Front"}]}),"attachment_unavailable").await;
    }
    let db=rusqlite::Connection::open(h.database()).unwrap();assert_eq!(db.query_row::<i64,_,_>("SELECT count(*) FROM media_names",[],|r|r.get(0)).unwrap(),0);drop(db);h.stop().await;
}

#[tokio::test]
async fn mcp_uploads_deny_unsupported_direct_clients() {
    let h=Harness::new().await;let c=local_client();let identity=h.setup().await;let cookie=h.login("root.admin",PASSWORD).await;
    attachment_collection(&h,identity["id"].as_str().unwrap());
    let claude=grant(&h,&c,&cookie,true,true).await;
    let capabilities=note_write_tool(&h,&c,claude["access_token"].as_str().unwrap(),"get_capabilities",json!({})).await;
    assert_eq!(capabilities["modes"]["direct_attachments"],false);
    attachment_failure(&h,&c,claude["access_token"].as_str().unwrap(),"create_note",json!({"deck_id":"1","note_type_id":"10","fields":{},"files":[{"download_url":"https://files.oaiusercontent.com/never-fetched","file_id":"fixture"}],"file_fields":["Front"]}),"attachment_unavailable").await;
    let db=rusqlite::Connection::open(h.database()).unwrap();assert_eq!(db.query_row::<i64,_,_>("SELECT count(*) FROM media_names",[],|r|r.get(0)).unwrap(),0);drop(db);h.stop().await;
}

#[tokio::test]
async fn mcp_uploads_are_fenced_by_grant_revocation_and_account_reset() {
    let h=Harness::new().await;let c=local_client();let identity=h.setup().await;let cookie=h.login("root.admin",PASSWORD).await;
    attachment_collection(&h,identity["id"].as_str().unwrap());
    let first=grant(&h,&c,&cookie,true,false).await;let access=first["access_token"].as_str().unwrap();
    let upload=note_write_tool(&h,&c,access,"prepare_media_upload",json!({})).await;let id=upload["upload_id"].as_str().unwrap();
    assert_eq!(stage_attachment(&h,id,attachment_png()).await.status(),200);
    let args=json!({"deck_id":"1","note_type_id":"10","fields":{},"uploads":[{"upload_id":id,"field":"Front"}]});
    let pending=note_write_tool(&h,&c,access,"prepare_media_upload",json!({})).await;
    let grants=h.get("/api/me/mcp-grants",Some(&cookie)).await.json::<Value>().await.unwrap();
    // Revoke all of this generated account's grants through the real browser route.
    for grant in grants["data"]["grants"].as_array().unwrap() {
        assert_eq!(h.post(&format!("/api/me/mcp-grants/{}/revoke",grant["id"].as_str().unwrap()),json!({}),Some(&cookie)).await.status(),200);
    }
    upload_unauthorized(stage_attachment(&h,pending["upload_id"].as_str().unwrap(),attachment_png()).await).await;
    let refused=mcp_request(&h,&c,access,"tools/call",json!({"name":"create_note","arguments":args})).send().await.unwrap();assert_eq!(refused.status(),401);
    let fresh=grant(&h,&c,&cookie,true,false).await;
    attachment_failure(&h,&c,fresh["access_token"].as_str().unwrap(),"create_note",json!({"deck_id":"1","note_type_id":"10",
        "fields":{},"uploads":[{"upload_id":id,"field":"Front"}]}),"attachment_unavailable").await;
    let pending=note_write_tool(&h,&c,fresh["access_token"].as_str().unwrap(),"prepare_media_upload",json!({})).await;
    let staged=note_write_tool(&h,&c,fresh["access_token"].as_str().unwrap(),"prepare_media_upload",json!({})).await;
    assert_eq!(stage_attachment(&h,staged["upload_id"].as_str().unwrap(),attachment_png()).await.status(),200);
    assert_eq!(h.post(&format!("/api/admin/accounts/{}/reset-data",identity["id"].as_str().unwrap()),json!({}),Some(&cookie)).await.status(),200);
    upload_unauthorized(stage_attachment(&h,pending["upload_id"].as_str().unwrap(),attachment_png()).await).await;
    let after_reset=grant(&h,&c,&cookie,true,false).await;
    attachment_failure(&h,&c,after_reset["access_token"].as_str().unwrap(),"create_note",json!({"deck_id":"1","note_type_id":"10",
        "fields":{},"uploads":[{"upload_id":staged["upload_id"],"field":"Front"}]}),"attachment_unavailable").await;
    let db=rusqlite::Connection::open(h.database()).unwrap();assert_eq!(db.query_row::<i64,_,_>("SELECT count(*) FROM media_names",[],|r|r.get(0)).unwrap(),0);drop(db);h.stop().await;
}

#[tokio::test]
async fn mcp_staged_uploads_are_discarded_on_server_restart() {
    let h=Harness::new().await;let c=local_client();let identity=h.setup().await;let cookie=h.login("root.admin",PASSWORD).await;
    attachment_collection(&h,identity["id"].as_str().unwrap());
    let tokens=grant(&h,&c,&cookie,true,false).await;let access=tokens["access_token"].as_str().unwrap();
    let pending=note_write_tool(&h,&c,access,"prepare_media_upload",json!({})).await;
    assert_eq!(stage_attachment(&h,pending["upload_id"].as_str().unwrap(),attachment_png()).await.status(),200);
    let temp=h.stop().await;let h=Harness::reopen(temp).await;
    upload_unauthorized(stage_attachment(&h,pending["upload_id"].as_str().unwrap(),attachment_png()).await).await;
    attachment_failure(&h,&c,access,"create_note",json!({"deck_id":"1","note_type_id":"10","fields":{},"uploads":[{"upload_id":pending["upload_id"],"field":"Front"}]}),"attachment_unavailable").await;
    let db=rusqlite::Connection::open(h.database()).unwrap();
    assert_eq!(db.query_row::<i64,_,_>("SELECT count(*) FROM media_blobs",[],|r|r.get(0)).unwrap(),0);drop(db);h.stop().await;
}

#[cfg(feature="test-hooks")]
#[tokio::test]
async fn mcp_machine_upload_expiry_fences_pending_and_staged_ids() {
    let h=Harness::new().await; let c=local_client(); let identity=h.setup().await;
    let cookie=h.login("root.admin",PASSWORD).await;
    let path=attachment_collection(&h,identity["id"].as_str().unwrap());
    let tokens=grant(&h,&c,&cookie,true,false).await; let access=tokens["access_token"].as_str().unwrap();
    let pending=note_write_tool(&h,&c,access,"prepare_media_upload",json!({})).await;
    let staged=note_write_tool(&h,&c,access,"prepare_media_upload",json!({})).await;
    assert_eq!(stage_attachment(&h,staged["upload_id"].as_str().unwrap(),attachment_png()).await.status(),200);
    for upload in [&pending,&staged] {
        meguri_sync_server::test_hooks::expire_media_upload(&h.service,upload["upload_id"].as_str().unwrap());
    }
    upload_unauthorized(stage_attachment(&h,pending["upload_id"].as_str().unwrap(),attachment_png()).await).await;
    attachment_failure(&h,&c,access,"create_note",json!({"deck_id":"1","note_type_id":"10","fields":{},
        "uploads":[{"upload_id":staged["upload_id"],"field":"Front"}]}),"attachment_unavailable").await;
    let db=meguri_sync_server::collection::schema::open(&path,false).unwrap();
    assert_eq!(db.query_row::<i64,_,_>("SELECT count(*) FROM notes",[],|r|r.get(0)).unwrap(),0);
    drop(db); h.stop().await;
}

#[tokio::test]
async fn mcp_machine_upload_refresh_replay_invalidates_pending_and_staged_ids() {
    let h=Harness::new().await; let c=local_client(); let identity=h.setup().await;
    let cookie=h.login("root.admin",PASSWORD).await;
    attachment_collection(&h,identity["id"].as_str().unwrap());
    let tokens=grant(&h,&c,&cookie,true,false).await; let access=tokens["access_token"].as_str().unwrap();
    let pending=note_write_tool(&h,&c,access,"prepare_media_upload",json!({})).await;
    let staged=note_write_tool(&h,&c,access,"prepare_media_upload",json!({})).await;
    assert_eq!(stage_attachment(&h,staged["upload_id"].as_str().unwrap(),attachment_png()).await.status(),200);
    let exchange:BTreeMap<String,String>=[("grant_type","refresh_token".into()),("client_id",CLIENT.into()),
        ("refresh_token",tokens["refresh_token"].as_str().unwrap().into()),("resource",format!("{ORIGIN}/mcp"))]
        .into_iter().map(|(k,v)|(k.into(),v)).collect();
    let rotated=c.post(format!("{}/oauth/token",h.base)).header("content-type","application/x-www-form-urlencoded")
        .body(encoded(&exchange)).send().await.unwrap();
    assert_eq!(rotated.status(),200);
    let replay=c.post(format!("{}/oauth/token",h.base)).header("content-type","application/x-www-form-urlencoded")
        .body(encoded(&exchange)).send().await.unwrap();
    assert_eq!(replay.status(),400);
    upload_unauthorized(stage_attachment(&h,pending["upload_id"].as_str().unwrap(),attachment_png()).await).await;
    let fresh=grant(&h,&c,&cookie,true,false).await;
    attachment_failure(&h,&c,fresh["access_token"].as_str().unwrap(),"create_note",json!({"deck_id":"1",
        "note_type_id":"10","fields":{},"uploads":[{"upload_id":staged["upload_id"],"field":"Front"}]}),"attachment_unavailable").await;
    h.stop().await;
}

#[cfg(feature="test-hooks")]
#[tokio::test]
async fn mcp_machine_upload_rechecks_lifecycle_and_publication_at_staging_commit() {
    for mutation in ["expiry","grant_expiry","revoke","password","reset","publication"] {
        let h=Harness::new().await; let c=local_client(); let identity=h.setup().await;
        let cookie=h.login("root.admin",PASSWORD).await;
        attachment_collection(&h,identity["id"].as_str().unwrap());
        let tokens=grant(&h,&c,&cookie,true,false).await; let access=tokens["access_token"].as_str().unwrap();
        let prepared=note_write_tool(&h,&c,access,"prepare_media_upload",json!({})).await;
        let staged=note_write_tool(&h,&c,access,"prepare_media_upload",json!({})).await;
        assert_eq!(stage_attachment(&h,staged["upload_id"].as_str().unwrap(),attachment_png()).await.status(),200);
        let id=prepared["upload_id"].as_str().unwrap();
        let pause=h.service.hooks.arm("mcp_upload_before_commit");
        let request=attachment_post(&h,&c).bearer_auth(id).body(attachment_png());
        let upload=tokio::spawn(async move {request.send().await.unwrap()});
        tokio::time::timeout(std::time::Duration::from_secs(10),pause.arrived()).await.unwrap();
        // Body acquisition owns bounded bytes, but no publication or metadata writer.
        match mutation {
            "expiry"=>{
                meguri_sync_server::test_hooks::expire_media_upload(&h.service,id);
                meguri_sync_server::test_hooks::expire_media_upload(&h.service,staged["upload_id"].as_str().unwrap());
            }
            "grant_expiry"=>{
                let db=rusqlite::Connection::open(h.database()).unwrap();
                db.execute("UPDATE oauth_grants SET created_at=1, expires_at=2",[]).unwrap();
            }
            "revoke"=>{
                let grants:Value=h.get("/api/me/mcp-grants",Some(&cookie)).await.json().await.unwrap();
                let grant=grants["data"]["grants"][0]["id"].as_str().unwrap();
                assert_eq!(h.post(&format!("/api/me/mcp-grants/{grant}/revoke"),json!({}),Some(&cookie)).await.status(),200);
            }
            "password"=>assert_eq!(h.post("/api/password",json!({"current_password":PASSWORD,
                "new_password":NEW_PASSWORD}),Some(&cookie)).await.status(),200),
            "reset"=>assert_eq!(h.post(&format!("/api/admin/accounts/{}/reset-data",identity["id"].as_str().unwrap()),
                json!({}),Some(&cookie)).await.status(),200),
            "publication"=>{
                use std::os::unix::fs::OpenOptionsExt;
                let replacement=h.temp.path().join("replacement.anki2");
                std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&replacement).unwrap();
                meguri_sync_server::collection::schema::create_blank(&replacement,123,456).unwrap();
                let key=native_exchange(&h,&c,"hostKey","",json!({"u":"root.admin","p":PASSWORD})).await["key"].as_str().unwrap().to_owned();
                let response=c.post(format!("{}/sync/upload",h.base))
                    .header("anki-sync",json!({"v":11,"k":key,"c":"synthetic-attachments","s":""}).to_string())
                    .body(zstd::stream::encode_all(std::fs::read(&replacement).unwrap().as_slice(),0).unwrap())
                    .send().await.unwrap();
                assert_eq!(response.status(),200);
                assert_eq!(zstd::stream::decode_all(response.bytes().await.unwrap().as_ref()).unwrap(),b"OK");
            }
            _=>unreachable!(),
        }
        pause.resume();
        upload_unauthorized(tokio::time::timeout(std::time::Duration::from_secs(15),upload).await.unwrap().unwrap()).await;
        // The same invalidation also fences admission before the next body read.
        upload_unauthorized(stage_attachment(&h,id,b"unsupported synthetic bytes".to_vec()).await).await;
        let args=json!({"deck_id":"1","note_type_id":"10","fields":{},
            "uploads":[{"upload_id":staged["upload_id"],"field":"Front"}]});
        if matches!(mutation,"expiry"|"reset"|"publication") {
            attachment_failure(&h,&c,access,"create_note",args,"attachment_unavailable").await;
        } else {
            assert_eq!(mcp_request(&h,&c,access,"tools/call",json!({"name":"create_note","arguments":args}))
                .send().await.unwrap().status(),401);
        }
        let db=rusqlite::Connection::open(h.database()).unwrap();
        assert_eq!(db.query_row::<i64,_,_>("SELECT count(*) FROM media_names",[],|r|r.get(0)).unwrap(),0);
        drop(db); h.stop().await;
    }
}

#[tokio::test]
async fn expanded_staged_types_preserve_exact_references_bytes_and_usns_through_sync() {
    let h=Harness::new().await; let c=local_client(); let identity=h.setup().await;
    let cookie=h.login("root.admin",PASSWORD).await;
    attachment_collection(&h,identity["id"].as_str().unwrap());
    let tokens=grant(&h,&c,&cookie,true,false).await; let access=tokens["access_token"].as_str().unwrap();
    let key=native_exchange(&h,&c,"hostKey","",json!({"u":"root.admin","p":PASSWORD})).await["key"].as_str().unwrap().to_owned();
    let before=native_exchange(&h,&c,"meta",&key,json!({"v":11,"cv":"synthetic"})).await;
    let mut uploads=Vec::new(); let mut names=Vec::new(); let mut originals=Vec::new(); let mut references=Vec::new();
    for (ext,bytes,template) in [
        ("gif",attachment_formats::gif(),"<img src=\"NAME\">"),
        ("wav",attachment_formats::wav(),"[sound:NAME]"),
        ("ogg",attachment_formats::ogg(true),"<audio controls src=\"NAME\"></audio>"),
        ("pdf",attachment_formats::pdf(),"<a href=\"NAME\">Open PDF</a><object data=\"NAME\" hidden></object>"),
    ] {
        let prepared=note_write_tool(&h,&c,access,"prepare_media_upload",json!({})).await;
        assert_eq!(stage_attachment(&h,prepared["upload_id"].as_str().unwrap(),bytes.clone()).await.status(),200);
        uploads.push(json!({"upload_id":prepared["upload_id"],"field":"Front"}));
        let name=format!("meguri-{}.{ext}",crypto::digest(&bytes).iter().map(|b|format!("{b:02x}")).collect::<String>());
        references.push(template.replace("NAME",&name)); names.push(name); originals.push(bytes);
    }
    let metadata=rusqlite::Connection::open(h.database()).unwrap();
    let usn=||metadata.query_row::<i64,_,_>("SELECT media_usn FROM accounts WHERE id=?1",[identity["id"].as_str().unwrap()],|r|r.get(0)).unwrap();
    assert_eq!(usn(),0,"staging is not publication");
    let created=note_write_tool(&h,&c,access,"create_note",json!({"deck_id":"1","note_type_id":"10","fields":{"Front":"question"},"uploads":uploads})).await;
    let expected=format!("question<br>{}",references.join("<br>"));
    let read=note_write_tool(&h,&c,access,"search_notes",json!({"note_id":created["note_id"]})).await;
    assert_eq!(read["notes"][0]["fields"]["Front"],expected);
    let (synced,_,chunk)=note_write_round(&h,&c,&key,&before["usn"],1).await;
    assert_eq!(chunk["notes"][0][6],format!("{expected}\u{1f}"));
    let changes=attachment_media_json(&h,&key,"mediaChanges",json!({"lastUsn":0})).await;
    assert_eq!(changes.as_array().unwrap().len(),4); assert_eq!(usn(),4);
    let delivered=attachment_download(&h,&key,&names.iter().map(String::as_str).collect::<Vec<_>>()).await;
    for (name,bytes) in names.iter().zip(&originals) { assert_eq!(&delivered[name],bytes); }
    let noop=note_write_tool(&h,&c,access,"edit_note",json!({"note_id":created["note_id"],"revision":created["revision"],"uploads":uploads})).await;
    assert_eq!(noop,created); assert_eq!(usn(),4);
    let back_uploads=uploads.iter().map(|upload|json!({"upload_id":upload["upload_id"],"field":"Back"})).collect::<Vec<_>>();
    note_write_tool(&h,&c,access,"edit_note",json!({"note_id":created["note_id"],"revision":created["revision"],
        "fields":{"Back":"answer"},"uploads":back_uploads})).await;
    let (_,_,chunk)=note_write_round(&h,&c,&key,&synced["usn"],1).await;
    assert_eq!(chunk["notes"][0][6],format!("{expected}\u{1f}answer<br>{}",references.join("<br>")));
    let delivered=attachment_download(&h,&key,&names.iter().map(String::as_str).collect::<Vec<_>>()).await;
    for (name,bytes) in names.iter().zip(&originals) { assert_eq!(&delivered[name],bytes); }
    assert_eq!(usn(),4);
    assert_eq!(attachment_media_json(&h,&key,"mediaChanges",json!({"lastUsn":4})).await,json!([]));
    assert_eq!(attachment_media_json(&h,&key,"mediaSanity",json!({"local":4})).await,"OK");
    drop(metadata); h.stop().await;
}

async fn collection_ticket(h: &Harness, c: &Client, access: &str) -> String {
    collection_ticket_revision(h,c,access,"2025-11-25").await
}
async fn collection_ticket_revision(h: &Harness, c: &Client, access: &str, revision: &str) -> String {
    let mut params=json!({"name":"download_collection","arguments":{}});
    let mut request=c.post(format!("{}/mcp",h.base)).bearer_auth(access).header("mcp-protocol-version",revision);
    if revision=="2026-07-28" {
        params["_meta"]=json!({"io.modelcontextprotocol/protocolVersion":revision,
            "io.modelcontextprotocol/clientInfo":{"name":"Generated download fixture","version":"1"},
            "io.modelcontextprotocol/clientCapabilities":{}});
        request=request.header("mcp-method","tools/call").header("mcp-name","download_collection");
    }
    let response=request.json(&json!({"jsonrpc":"2.0","id":"generated-download","method":"tools/call","params":params})).send().await.unwrap();
    assert_eq!(response.status(),200);
    let body:Value=response.json().await.unwrap();
    assert_eq!(body["result"]["isError"],false,"{body}");
    let output=&body["result"]["structuredContent"];
    assert_eq!(output.as_object().unwrap().len(),3);
    assert_eq!(output["download_url"],format!("{ORIGIN}/api/mcp/collection-download"));
    let token=output["download_token"].as_str().unwrap();
    assert!(crypto::bearer(token).is_ok());
    assert_ne!(token,access);
    let text=body["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains(output["download_url"].as_str().unwrap()));
    assert!(text.contains(&format!("Authorization: Bearer {token}")));
    assert!(text.contains("Do not repeat it in your reply or put it in a URL"));
    assert_eq!(text.matches(token).count(),1);
    let expiry=output["expires_at"].as_str().unwrap();
    assert!(expiry.ends_with('Z'));
    let now=time::OffsetDateTime::from_unix_timestamp(time::OffsetDateTime::now_utc().unix_timestamp()).unwrap();
    let format=&time::format_description::well_known::Rfc3339;
    let earliest=now.format(format).unwrap();
    let latest=(now+time::Duration::minutes(10)).format(format).unwrap();
    assert!(expiry>earliest.as_str() && expiry<=latest.as_str());
    token.into()
}
fn collection_get(h: &Harness, c: &Client) -> reqwest::RequestBuilder {
    // Map only the configured URL's fixed path to loopback; never contact ORIGIN.
    c.get(format!("{}/api/mcp/collection-download",h.base)).timeout(std::time::Duration::from_secs(15))
}
async fn redeem_collection(h: &Harness, c: &Client, ticket: &str) -> reqwest::Response {
    let request=collection_get(h,c).bearer_auth(ticket).build().unwrap();
    assert_eq!(request.url().as_str(),format!("{}/api/mcp/collection-download",h.base));
    assert!(request.url().query().is_none() && request.url().fragment().is_none());
    assert!(!request.url().as_str().contains(ticket));
    assert!(!request.headers().contains_key("cookie"));
    assert!(!request.headers().contains_key("origin"));
    assert_eq!(request.headers().get_all("authorization").iter().count(),1);
    c.execute(request).await.unwrap()
}
async fn download_unauthorized(response: reqwest::Response) {
    assert_eq!(response.status(),401);
    assert_eq!(response.headers()["www-authenticate"],"Bearer");
    assert_eq!(response.headers()["content-type"],"application/json");
    assert_eq!(response.headers()["cache-control"],"no-store");
    assert!(response.headers().get("content-disposition").is_none());
    assert_eq!(response.json::<Value>().await.unwrap(),json!({"error":{"code":"authentication_failed"}}));
}
#[tokio::test]
async fn mcp_collection_download_accepts_only_one_dedicated_bearer_and_cannot_prefetch() {
    let h=Harness::new().await;let c=local_client();h.setup().await;let cookie=h.login("root.admin",PASSWORD).await;
    let tokens=grant(&h,&c,&cookie,false,false).await;
    let access=tokens["access_token"].as_str().unwrap();
    let ticket=collection_ticket(&h,&c,access).await;
    download_unauthorized(collection_get(&h,&c).send().await.unwrap()).await;
    download_unauthorized(collection_get(&h,&c).header("cookie",&cookie).send().await.unwrap()).await;
    let session=cookie.split_once('=').unwrap().1;
    let unknown=crypto::random_token().unwrap();
    for credential in [access,session,"unknown",&unknown] {
        download_unauthorized(redeem_collection(&h,&c,credential).await).await;
    }
    for value in ["Basic generated".into(),"Bearer".into(),"Bearer ".into(),format!("Bearer  {ticket}"),
        format!("Bearer {ticket} extra"),format!("Bearer {ticket},other"),format!("Bearer {ticket}=")] {
        download_unauthorized(collection_get(&h,&c).header("authorization",value).send().await.unwrap()).await;
    }
    // Duplicate headers are rejected even if both hold the same valid ticket.
    download_unauthorized(collection_get(&h,&c).bearer_auth(&ticket)
        .header("authorization",format!("Bearer {ticket}")).send().await.unwrap()).await;
    assert_eq!(c.head(format!("{}/api/mcp/collection-download",h.base)).bearer_auth(&ticket).send().await.unwrap().status(),404);
    assert_eq!(c.post(format!("{}/api/mcp/collection-download",h.base)).header("origin",ORIGIN)
        .bearer_auth(&ticket).send().await.unwrap().status(),404);
    assert_eq!(c.get(format!("{}/api/mcp/collection-download?unexpected=1",h.base)).bearer_auth(&ticket).send().await.unwrap().status(),400);
    assert_eq!(c.get(format!("{}/api/mcp/collection-download/",h.base)).bearer_auth(&ticket).send().await.unwrap().status(),404);
    // The dedicated credential cannot authorize MCP, even with a browser cookie.
    assert_eq!(mcp_request(&h,&c,&ticket,"tools/list",json!({})).header("cookie",&cookie).send().await.unwrap().status(),401);
    let response=redeem_collection(&h,&c,&ticket).await;
    assert_eq!(response.status(),200);
    assert!(response.bytes().await.unwrap().starts_with(b"SQLite format 3\0"));
    download_unauthorized(redeem_collection(&h,&c,&ticket).await).await;
    h.stop().await;
}
#[tokio::test]
async fn mcp_collection_download_both_revisions_bind_each_ticket_to_its_original_account() {
    use std::os::unix::fs::PermissionsExt;
    let h=Harness::new().await;let c=local_client();let admin=h.setup().await;let cookie=h.login("root.admin",PASSWORD).await;
    let member=h.member(&cookie,"generated.other").await;let other=h.login("generated.other",PASSWORD).await;
    let admin_tokens=grant(&h,&c,&cookie,false,false).await;
    let member_tokens=grant(&h,&c,&other,false,false).await;
    for (identity,marker) in [(&admin,"generated-admin"),(&member,"generated-member")] {
        let path=attachment_collection(&h,identity["id"].as_str().unwrap());
        let db=meguri_sync_server::collection::schema::open(&path,true).unwrap();
        db.execute("INSERT INTO config VALUES('generated-account',0,0,?1)",[marker.as_bytes()]).unwrap();
    }
    for revision in ["2026-07-28","2025-11-25"] {
        let first=collection_ticket_revision(&h,&c,admin_tokens["access_token"].as_str().unwrap(),revision).await;
        let second=collection_ticket_revision(&h,&c,member_tokens["access_token"].as_str().unwrap(),revision).await;
        assert_ne!(first,second);
        for (ticket,marker) in [(&first,"generated-admin"),(&second,"generated-member")] {
            let response=redeem_collection(&h,&c,ticket).await;
            assert_eq!(response.status(),200);
            let bytes=response.bytes().await.unwrap();
            let path=h.temp.path().join(format!("{revision}-{marker}.anki2"));
            std::fs::write(&path,&bytes).unwrap();
            std::fs::set_permissions(&path,std::fs::Permissions::from_mode(0o600)).unwrap();
            let db=meguri_sync_server::collection::schema::open(&path,false).unwrap();
            assert_eq!(db.query_row::<Vec<u8>,_,_>("SELECT val FROM config WHERE key='generated-account'",[],|r|r.get(0)).unwrap(),marker.as_bytes());
            assert_eq!(db.query_row::<String,_,_>("PRAGMA integrity_check",[],|r|r.get(0)).unwrap(),"ok");
        }
    }
    // An unrelated ambient cookie cannot select or replace the ticket's account.
    let ticket=collection_ticket(&h,&c,admin_tokens["access_token"].as_str().unwrap()).await;
    let response=collection_get(&h,&c).bearer_auth(&ticket).header("cookie",&other).send().await.unwrap();
    assert_eq!(response.status(),200);
    let bytes=response.bytes().await.unwrap();
    assert!(bytes.windows(b"generated-admin".len()).any(|w|w==b"generated-admin"));
    assert!(!bytes.windows(b"generated-member".len()).any(|w|w==b"generated-member"));
    h.stop().await;
}
#[tokio::test]
async fn mcp_collection_download_is_a_committed_wal_snapshot_without_sync_stamp_changes() {
    use std::os::unix::fs::PermissionsExt;
    let h=Harness::new().await;let c=local_client();let identity=h.setup().await;let cookie=h.login("root.admin",PASSWORD).await;
    let path=attachment_collection(&h,identity["id"].as_str().unwrap());
    let temp=h.stop().await;
    // Change page size only on this generated, offline fixture in rollback mode.
    let db=meguri_sync_server::collection::schema::open(&path,true).unwrap();
    db.pragma_update(None,"journal_mode","DELETE").unwrap();
    db.pragma_update(None,"page_size",65536).unwrap();
    db.execute_batch("VACUUM").unwrap();
    assert_eq!(db.pragma_query_value(None,"page_size",|r|r.get::<_,i64>(0)).unwrap(),65536);
    drop(db);
    let h=Harness::reopen(temp).await;
    let tokens=grant(&h,&c,&cookie,false,false).await;
    let ticket=collection_ticket(&h,&c,tokens["access_token"].as_str().unwrap()).await;
    let db=meguri_sync_server::collection::schema::open(&path,true).unwrap();
    db.pragma_update(None,"journal_mode","WAL").unwrap();
    db.pragma_update(None,"wal_autocheckpoint",0).unwrap();
    db.execute("INSERT INTO config VALUES('generated-opaque',0,0,?1)",[b"\x00\xff\x80opaque\x00".as_slice()]).unwrap();
    let wal=std::path::PathBuf::from(format!("{}-wal",path.display()));
    assert!(std::fs::metadata(&wal).unwrap().len()>32,"committed change must actually be in WAL");
    let stamp=||db.query_row("SELECT mod,scm,usn,ls FROM col WHERE id=1",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?))).unwrap();
    let before=stamp();
    db.execute_batch("BEGIN IMMEDIATE; INSERT INTO config VALUES('generated-uncommitted',0,0,x'01')").unwrap();
    let main_before=std::fs::read(&path).unwrap();let wal_before=std::fs::read(&wal).unwrap();
    let response=redeem_collection(&h,&c,&ticket).await;
    assert_eq!(response.status(),200);
    assert_eq!(response.headers()["content-type"],"application/vnd.sqlite3");
    assert_eq!(response.headers()["content-disposition"],"attachment; filename=\"collection.anki2\"");
    assert_eq!(response.headers()["cache-control"],"no-store");
    let bytes=response.bytes().await.unwrap();assert!(bytes.starts_with(b"SQLite format 3\0"));
    let downloaded=h.path().parent().unwrap().join("generated-download.anki2");std::fs::write(&downloaded,&bytes).unwrap();
    std::fs::set_permissions(&downloaded,std::fs::Permissions::from_mode(0o600)).unwrap();
    let copy=meguri_sync_server::collection::schema::open(&downloaded,false).unwrap();
    assert_eq!(copy.pragma_query_value(None,"page_size",|r|r.get::<_,i64>(0)).unwrap(),65536);
    assert_eq!(copy.query_row::<String,_,_>("PRAGMA integrity_check",[],|r|r.get(0)).unwrap(),"ok");
    assert_eq!(copy.query_row::<Vec<u8>,_,_>("SELECT val FROM config WHERE key='generated-opaque'",[],|r|r.get(0)).unwrap(),b"\x00\xff\x80opaque\x00");
    assert_eq!(copy.query_row::<i64,_,_>("SELECT count(*) FROM config WHERE key='generated-uncommitted'",[],|r|r.get(0)).unwrap(),0);
    assert_eq!(copy.query_row::<i64,_,_>("SELECT count(*) FROM sqlite_schema WHERE name IN ('accounts','oauth_tokens','media_names')",[],|r|r.get(0)).unwrap(),0);
    assert_eq!(copy.query_row("SELECT mod,scm,usn,ls FROM col WHERE id=1",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?))).unwrap(),before);
    assert_eq!(stamp(),before);
    assert_eq!(std::fs::read(&path).unwrap(),main_before);assert_eq!(std::fs::read(&wal).unwrap(),wal_before);
    db.execute_batch("ROLLBACK").unwrap();
    download_unauthorized(redeem_collection(&h,&c,&ticket).await).await;
    drop(copy);drop(db);h.stop().await;
}
#[tokio::test]
async fn mcp_collection_download_survives_refresh_but_rejects_refresh_replay() {
    let h=Harness::new().await;let c=local_client();h.setup().await;let cookie=h.login("root.admin",PASSWORD).await;
    let tokens=grant(&h,&c,&cookie,false,false).await;
    let ticket=collection_ticket(&h,&c,tokens["access_token"].as_str().unwrap()).await;
    let exchange:BTreeMap<String,String>=[("grant_type","refresh_token".into()),("client_id",CLIENT.into()),("refresh_token",tokens["refresh_token"].as_str().unwrap().into()),("resource",format!("{ORIGIN}/mcp"))].into_iter().map(|(k,v)|(k.into(),v)).collect();
    let rotated:Value=c.post(format!("{}/oauth/token",h.base)).header("content-type","application/x-www-form-urlencoded").body(encoded(&exchange)).send().await.unwrap().json().await.unwrap();
    // Ordinary refresh does not consume an otherwise valid original access token.
    let response=redeem_collection(&h,&c,&ticket).await;
    assert_eq!(response.status(),200);assert!(response.bytes().await.unwrap().starts_with(b"SQLite format 3\0"));
    let original_ticket=collection_ticket(&h,&c,tokens["access_token"].as_str().unwrap()).await;
    assert_eq!(redeem_collection(&h,&c,&original_ticket).await.status(),200);
    let replay_ticket=collection_ticket(&h,&c,rotated["access_token"].as_str().unwrap()).await;
    let replay=c.post(format!("{}/oauth/token",h.base)).header("content-type","application/x-www-form-urlencoded").body(encoded(&exchange)).send().await.unwrap();
    assert_eq!(replay.status(),400);
    let refused=redeem_collection(&h,&c,&replay_ticket).await;
    download_unauthorized(refused).await;
    h.stop().await;
}
// Separate generated roots keep independent mutations within the IP capability budget.
#[tokio::test]
async fn mcp_collection_download_rejects_explicit_revoke() {
    let h=Harness::new().await;let c=local_client();h.setup().await;let cookie=h.login("root.admin",PASSWORD).await;
    let rotated=grant(&h,&c,&cookie,false,false).await;
    let ticket=collection_ticket(&h,&c,rotated["access_token"].as_str().unwrap()).await;
    let grants:Value=h.get("/api/me/mcp-grants",Some(&cookie)).await.json().await.unwrap();
    for grant in grants["data"]["grants"].as_array().unwrap() {
        assert_eq!(h.post(&format!("/api/me/mcp-grants/{}/revoke",grant["id"].as_str().unwrap()),json!({}),Some(&cookie)).await.status(),200);
    }
    download_unauthorized(redeem_collection(&h,&c,&ticket).await).await;
    h.stop().await;
}
#[tokio::test]
async fn mcp_collection_download_rejects_data_reset() {
    let h=Harness::new().await;let c=local_client();let identity=h.setup().await;let cookie=h.login("root.admin",PASSWORD).await;
    let fresh=grant(&h,&c,&cookie,false,false).await;
    let ticket=collection_ticket(&h,&c,fresh["access_token"].as_str().unwrap()).await;
    // Reset can reuse the initial publication path; the original epoch must fail.
    assert_eq!(h.post(&format!("/api/admin/accounts/{}/reset-data",identity["id"].as_str().unwrap()),json!({}),Some(&cookie)).await.status(),200);
    download_unauthorized(redeem_collection(&h,&c,&ticket).await).await;
    h.stop().await;
}
#[tokio::test]
async fn mcp_collection_download_advertises_remaining_access_lifetime_and_refuses_expiry() {
    let h=Harness::new().await;let c=local_client();h.setup().await;let cookie=h.login("root.admin",PASSWORD).await;
    let tokens=grant(&h,&c,&cookie,false,false).await;
    let access=tokens["access_token"].as_str().unwrap();
    let expiry=time::OffsetDateTime::now_utc().unix_timestamp()+120;
    let db=rusqlite::Connection::open(h.database()).unwrap();
    db.execute("UPDATE oauth_tokens SET expires_at=?1 WHERE kind='access'",[expiry]).unwrap();
    let response=mcp_request(&h,&c,access,"tools/call",json!({"name":"download_collection","arguments":{}})).send().await.unwrap();
    assert_eq!(response.status(),200);
    let body:Value=response.json().await.unwrap();
    let output=&body["result"]["structuredContent"];
    assert_eq!(output["expires_at"].as_str().unwrap(),time::OffsetDateTime::from_unix_timestamp(expiry).unwrap().format(&time::format_description::well_known::Rfc3339).unwrap());
    let ticket=output["download_token"].as_str().unwrap();
    assert_eq!(output["download_url"],format!("{ORIGIN}/api/mcp/collection-download"));
    db.execute("UPDATE oauth_tokens SET expires_at=0 WHERE kind='access'",[]).unwrap();
    let refused=redeem_collection(&h,&c,ticket).await;
    download_unauthorized(refused).await;
    drop(db);h.stop().await;
}

#[cfg(feature="test-hooks")]
#[tokio::test]
async fn mcp_collection_download_and_staged_upload_are_fenced_by_online_backup_restore() {
    let h=Harness::new().await;let c=local_client();let identity=h.setup().await;let cookie=h.login("root.admin",PASSWORD).await;
    attachment_collection(&h,identity["id"].as_str().unwrap());
    h.service.capture_backups_at(time::OffsetDateTime::now_utc().unix_timestamp()).await.unwrap();
    let points:Value=h.get("/api/me/backups",Some(&cookie)).await.json().await.unwrap();
    let backup=points["data"]["backups"][0]["id"].as_str().unwrap();
    let tokens=grant(&h,&c,&cookie,true,false).await;let access=tokens["access_token"].as_str().unwrap();
    let ticket=collection_ticket(&h,&c,access).await;
    let staged=note_write_tool(&h,&c,access,"prepare_media_upload",json!({})).await;
    assert_eq!(stage_attachment(&h,staged["upload_id"].as_str().unwrap(),attachment_png()).await.status(),200);
    assert_eq!(h.post(&format!("/api/me/backups/{backup}/restore"),json!({}),Some(&cookie)).await.status(),200);
    download_unauthorized(redeem_collection(&h,&c,&ticket).await).await;
    attachment_failure(&h,&c,access,"create_note",json!({"deck_id":"1","note_type_id":"10","fields":{},"uploads":[{"upload_id":staged["upload_id"],"field":"Front"}]}),"attachment_unavailable").await;
    // The original grant still authorizes fresh work in the new data epoch.
    let fresh=collection_ticket(&h,&c,access).await;
    assert_eq!(redeem_collection(&h,&c,&fresh).await.status(),200);
    h.stop().await;
}

#[tokio::test]
async fn mcp_search_dates_note_types_and_order_reach_real_collection_over_http() {
    let h=Harness::new().await;let c=local_client();let identity=h.setup().await;
    let path=attachment_collection(&h,identity["id"].as_str().unwrap());
    {
        let db=meguri_sync_server::collection::schema::open(&path,true).unwrap();
        for (id,modified) in [(1000,10),(1001,11),(1002,12)] {
            db.execute("INSERT INTO notes VALUES(?1,printf('generated-%d',?1),10,?2,0,' chosen ',?3,0,0,0,'')",
                rusqlite::params![id,modified,"generated\u{1f}answer"]).unwrap();
            db.execute("INSERT INTO cards VALUES(?1,?1,1,0,0,0,0,0,1,0,0,0,0,0,0,0,0,'{}')",[id]).unwrap();
        }
    }
    let cookie=h.login("root.admin",PASSWORD).await;let tokens=grant(&h,&c,&cookie,false,false).await;
    let access=tokens["access_token"].as_str().unwrap();
    // The helper compares structured and text results and goes through the
    // real mapping from transport input to service input.
    let all=note_write_tool(&h,&c,access,"search_notes",json!({})).await;
    assert_eq!(all["notes"].as_array().unwrap().len(),3);
    let exact=note_write_tool(&h,&c,access,"search_notes",json!({"note_id":"1000"})).await;
    for order in ["oldest_first","newest_first"] {
        let mut cursor=None;let mut seen=Vec::new();let mut exhausted=false;
        for _ in 0..4 {
            let mut args=json!({"query":"generated","deck_id":"1","tag":"CHOSEN","note_type_id":"10",
                "added_since":"1970-01-01T01:00:01.000999999+01:00","added_before":"1970-01-01T00:00:01.002Z",
                "edited_since":"1970-01-01T00:00:10.999999999Z","edited_before":"1970-01-01T00:00:12Z","order":order,"limit":1});
            if let Some(ref cursor)=cursor {args["cursor"]=json!(cursor);}
            let page=note_write_tool(&h,&c,access,"search_notes",args).await;
            for note in page["notes"].as_array().unwrap() {
                let id=note["note_id"].as_str().unwrap();
                assert_eq!(note["added_at"],if id=="1000" {"1970-01-01T00:00:01.000Z"} else {"1970-01-01T00:00:01.001Z"});
                assert_eq!(note["edited_at"],if id=="1000" {"1970-01-01T00:00:10Z"} else {"1970-01-01T00:00:11Z"});
                if id=="1000" {assert_eq!(note["revision"],exact["notes"][0]["revision"]);}
                seen.push(id.to_owned());
            }
            let next=page["next_cursor"].as_str().map(str::to_owned);
            if next.is_none() {exhausted=true;break;}
            assert_ne!(cursor,next);cursor=next;
        }
        assert!(exhausted);assert_eq!(seen,if order=="oldest_first" {vec!["1000","1001"]} else {vec!["1001","1000"]});
    }
    h.stop().await;
}

#[tokio::test]
async fn management_http_batch_create_and_delete_retry_reach_native_peer_with_exact_graves() {
    use meguri_model::proto::{ProtoBlob,notetype::TemplateConfig};
    use rusqlite::{Connection,types::ValueRef};

    // Independent persisted-row readback, including opaque bytes. Never use
    // the management executor or its image/receipt helpers to predict effects.
    fn rows(db:&Connection,sql:&str)->Vec<Value> {
        let mut query=db.prepare(sql).unwrap();
        let columns=query.column_count();
        query.query_map([],|row|Ok(Value::Array((0..columns).map(|i|match row.get_ref(i).unwrap() {
            ValueRef::Null=>Value::Null,
            ValueRef::Integer(n)=>json!(n),
            ValueRef::Real(n)=>json!(n),
            ValueRef::Text(s)=>json!(std::str::from_utf8(s).unwrap()),
            ValueRef::Blob(b)=>json!(b),
        }).collect()))).unwrap().map(Result::unwrap).collect()
    }
    fn snapshot(db:&Connection)->Value {
        let tables=["col","notes","cards","revlog","graves","config","tags",
            "decks","deck_config","notetypes","fields","templates"];
        Value::Object(tables.into_iter().map(|table|
            (table.into(),json!(rows(db,&format!("SELECT * FROM {table} ORDER BY 1,2"))))).collect())
    }
    async fn call(h:&Harness,c:&Client,access:&str,revision:&str,name:&str,args:Value)->Value {
        let mut params=json!({"name":name,"arguments":args});
        let mut request=c.post(format!("{}/mcp",h.base)).bearer_auth(access)
            .header("mcp-protocol-version",revision);
        if revision=="2026-07-28" {
            params["_meta"]=json!({"io.modelcontextprotocol/protocolVersion":revision,
                "io.modelcontextprotocol/clientInfo":{"name":"Generated management fixture","version":"1"},
                "io.modelcontextprotocol/clientCapabilities":{}});
            request=request.header("mcp-method","tools/call").header("mcp-name",name);
        }
        let response=request.json(&json!({"jsonrpc":"2.0","id":"generated-management","method":"tools/call","params":params}))
            .timeout(std::time::Duration::from_secs(15)).send().await.unwrap();
        assert_eq!(response.status(),200,"{name}");
        assert_eq!(response.headers()["cache-control"],"no-store");
        let bytes=response.bytes().await.unwrap();
        assert!(bytes.len()<=meguri_sync_server::mcp_transport::MAX_RESPONSE_BYTES);
        let body:Value=serde_json::from_slice(&bytes).unwrap();
        let result=&body["result"];
        assert_eq!(result["isError"],false,"{name}: {body}");
        assert!(result.get("ttlMs").is_none());assert!(result.get("cacheScope").is_none());
        let output=result["structuredContent"].clone();
        assert!(serde_json::to_vec(&output).unwrap().len()<=meguri_sync_server::mcp_transport::MAX_RESULT_BYTES);
        assert_eq!(output,serde_json::from_str::<Value>(result["content"][0]["text"].as_str().unwrap()).unwrap());
        output
    }
    async fn receive(h:&Harness,c:&Client,key:&str,peer_usn:i64,cards:u32,notes:u32,graves:&Value)->(i64,Value) {
        let admission=native_exchange(h,c,"meta",key,json!({"v":11,"cv":"synthetic"})).await;
        let outgoing=native_exchange(h,c,"start",key,json!({"minUsn":peer_usn,"lnewer":false,"graves":null})).await;
        assert_eq!(outgoing.as_object().unwrap().len(),3);
        for kind in ["cards","notes","decks"] {
            let mut ids=outgoing[kind].as_array().unwrap().iter().map(|v|v.as_i64().unwrap()).collect::<Vec<_>>();
            ids.sort_unstable();
            assert_eq!(json!(ids),graves[kind],"exact native {kind} graves");
        }
        native_exchange(h,c,"applyChanges",key,json!({"changes":{"models":[],"decks":[[],[]],"tags":[]}})).await;
        let chunk=native_exchange(h,c,"chunk",key,json!({})).await;
        assert_eq!(chunk["done"],true);
        assert_eq!(chunk["revlog"],json!([]));
        assert_eq!(native_exchange(h,c,"applyChunk",key,json!({"chunk":{"done":true}})).await,Value::Null);
        let counts=json!([[0,0,0],cards,notes,0,0,1,1,1]);
        assert_eq!(native_exchange(h,c,"sanityCheck2",key,json!({"client":counts})).await,
            json!({"status":"ok","c":counts,"s":counts}));
        let finish=native_exchange(h,c,"finish",key,json!({})).await;
        let after=native_exchange(h,c,"meta",key,json!({"v":11,"cv":"synthetic"})).await;
        assert_eq!(after["mod"],finish);
        let admitted_usn=admission["usn"].as_i64().unwrap();
        assert_eq!(after["usn"].as_i64().unwrap(),admitted_usn+1);
        // A peer retains the admission USN, not the server's post-finish USN.
        (admitted_usn,chunk)
    }

    const NOTES:&str="SELECT id,guid,mid,mod,usn,tags,flds,'','',0,'' FROM notes ORDER BY id";
    const CARDS:&str="SELECT * FROM cards ORDER BY id";
    for revision in ["2026-07-28","2025-11-25"] {
        let h=Harness::new().await;let c=local_client();let identity=h.setup().await;
        let path=attachment_collection(&h,identity["id"].as_str().unwrap());
        // The generated type has two independently required templates, so a
        // deletion must remove both siblings, while another pair survives.
        {
            let db=meguri_sync_server::collection::schema::open(&path,true).unwrap();
            let mut reverse=TemplateConfig::default();reverse.q_format="{{Back}}".into();
            db.execute("INSERT INTO templates VALUES(10,1,'Generated reverse',0,0,?1)",
                [ProtoBlob::new(reverse).to_bytes().into_owned()]).unwrap();
        }
        let cookie=h.login("root.admin",PASSWORD).await;
        let verifier=crypto::random_token().unwrap();
        let authorization=authorization(&verifier,true);
        let started=c.get(format!("{}/oauth/authorize?{}",h.base,encoded(&authorization))).send().await.unwrap();
        assert_eq!(started.status(),302);
        let handle=started.headers()["location"].to_str().unwrap().split_once("#request=").unwrap().1.to_owned();
        assert_eq!(h.post("/api/mcp/authorization/read",json!({"request":handle}),Some(&cookie)).await.status(),200);
        let approved=h.post("/api/mcp/authorization/decide",json!({"request":handle,"decision":"read_write","permission_version":2}),Some(&cookie)).await;
        assert_eq!(approved.status(),200);
        let approved:Value=approved.json().await.unwrap();
        let callback=url::Url::parse(approved["data"]["redirect_to"].as_str().unwrap()).unwrap();
        let code=callback.query_pairs().find(|(k,_)|k=="code").unwrap().1.into_owned();
        let exchanged=token(&h,&c,&code,&verifier).await;assert_eq!(exchanged.status(),200);
        let tokens:Value=exchanged.json().await.unwrap();
        assert_eq!(tokens["scope"],"collection:read collection:write");
        let access=tokens["access_token"].as_str().unwrap();
        let key=native_exchange(&h,&c,"hostKey","",json!({"u":"root.admin","p":PASSWORD})).await["key"].as_str().unwrap().to_owned();
        let baseline=native_exchange(&h,&c,"meta",&key,json!({"v":11,"cv":"synthetic"})).await;
        let db=meguri_sync_server::collection::schema::open(&path,false).unwrap();
        let before=snapshot(&db);
        let proposals=json!({"notes":[
            {"deck_id":"1","note_type_id":"10","fields":{"Front":"generated first","Back":"first answer"}},
            {"deck_id":"1","note_type_id":"10","fields":{"Front":"generated second","Back":"second answer"}},
            {"deck_id":"1","note_type_id":"10","fields":{"Front":"generated survivor","Back":"surviving answer"}}
        ]});
        let preview=call(&h,&c,access,revision,"preview_changes",json!({"action":"create_notes","arguments":proposals})).await;
        assert_eq!(preview["status"],"preview");assert_eq!(preview["apply_allowed"],true);
        assert_eq!(preview["backup_required"],false);assert_eq!(preview["full_sync_required"],false);
        assert_eq!(snapshot(&db),before,"creation preview leaves all collection rows untouched");
        let apply=json!({"plan_id":preview["plan_id"],"request_id":"generated-batch-create"});
        let created=call(&h,&c,access,revision,"apply_changes",apply.clone()).await;
        assert_eq!(created["status"],"committed");assert_eq!(created["committed"],true);
        assert_eq!(created["effects"],preview["effects"]);
        assert_eq!(created["effects"]["changed"],3);assert_eq!(created["effects"]["unchanged"],0);
        assert_eq!(created["effects"]["counts"]["notes_created"],3);
        assert_eq!(created["effects"]["counts"]["cards_generated"],6);
        let created_state=snapshot(&db);
        assert_eq!(created_state["col"][0][6].as_i64().unwrap(),baseline["usn"].as_i64().unwrap()+1);
        assert_eq!(call(&h,&c,access,revision,"apply_changes",apply).await,created);
        assert_eq!(snapshot(&db),created_state,"creation retry never allocates again or advances stamps");
        assert_eq!(call(&h,&c,access,revision,"get_operation",json!({"operation_id":created["operation_id"]})).await,created);

        let saved_notes=rows(&db,NOTES);let saved_cards=rows(&db,CARDS);
        assert_eq!(saved_notes.len(),3);assert_eq!(saved_cards.len(),6);
        let readback=created["effects"]["readback"].as_array().unwrap();assert_eq!(readback.len(),3);
        for (index,front) in ["generated first","generated second","generated survivor"].into_iter().enumerate() {
            let note=&readback[index]["note"];
            assert_eq!(note["fields"]["Front"],front);
            assert_eq!(note["note_id"],saved_notes[index][0].as_i64().unwrap().to_string());
            assert_eq!(saved_notes[index][4],baseline["usn"]);
            let siblings=saved_cards.iter().filter(|row|row[1]==saved_notes[index][0]).collect::<Vec<_>>();
            assert_eq!(siblings.len(),2);
            assert_eq!(siblings.iter().map(|row|row[3].as_i64().unwrap()).collect::<Vec<_>>(),vec![0,1]);
            assert_eq!(readback[index]["card_ids"],json!(siblings.iter().map(|row|row[0].as_i64().unwrap().to_string()).collect::<Vec<_>>()));
        }
        assert!(saved_cards.iter().all(|row|row[5]==baseline["usn"]));
        let empty_graves=json!({"cards":[],"notes":[],"decks":[]});
        let (peer_usn,chunk)=receive(&h,&c,&key,baseline["usn"].as_i64().unwrap(),6,3,&empty_graves).await;
        assert_eq!(chunk["notes"],json!(saved_notes));assert_eq!(chunk["cards"],json!(saved_cards));
        let mut peer_notes:BTreeMap<i64,Value>=chunk["notes"].as_array().unwrap().iter().map(|row|(row[0].as_i64().unwrap(),row.clone())).collect();
        let mut peer_cards:BTreeMap<i64,Value>=chunk["cards"].as_array().unwrap().iter().map(|row|(row[0].as_i64().unwrap(),row.clone())).collect();

        // Reverse input order to check ordered outcomes as well as exact sets.
        let mut targets=Vec::new();
        for index in [1,0] {
            let note=&readback[index]["note"];
            let live=call(&h,&c,access,revision,"search_notes",json!({"note_id":note["note_id"]})).await;
            assert_eq!(live["notes"][0]["revision"],note["revision"]);
            targets.push(json!({"note_id":note["note_id"],"revision":note["revision"],"card_ids":readback[index]["card_ids"]}));
        }
        let before_delete=snapshot(&db);
        let refresh:BTreeMap<String,String>=[("grant_type","refresh_token".into()),("refresh_token",tokens["refresh_token"].as_str().unwrap().into()),("resource",format!("{ORIGIN}/mcp"))]
            .into_iter().map(|(k,v)|(k.into(),v)).collect();
        let rotated=c.post(format!("{}/oauth/token",h.base)).header("content-type","application/x-www-form-urlencoded").body(encoded(&refresh)).send().await.unwrap();
        assert_eq!(rotated.status(),200);
        let rotated:Value=rotated.json().await.unwrap();
        assert_eq!(rotated["scope"],"collection:read collection:write");
        let access=rotated["access_token"].as_str().unwrap();
        let preview=call(&h,&c,access,revision,"preview_changes",json!({"action":"delete_notes","arguments":{"notes":targets}})).await;
        assert_eq!(preview["status"],"preview");assert_eq!(preview["apply_allowed"],true);
        assert_eq!(preview["backup_required"],true);assert_eq!(preview["backup_retained"],true);
        assert_eq!(preview["full_sync_required"],false);
        assert_eq!(preview["effects"]["counts"]["notes_deleted"],2);
        assert_eq!(preview["effects"]["counts"]["cards_deleted"],4);
        assert_eq!(snapshot(&db),before_delete,"destructive preview leaves all collection rows untouched");
        let apply=json!({"plan_id":preview["plan_id"],"request_id":"generated-batch-delete"});
        let deleted=call(&h,&c,access,revision,"apply_changes",apply.clone()).await;
        assert_eq!(deleted["status"],"committed");assert_eq!(deleted["committed"],true);
        assert_eq!(deleted["effects"],preview["effects"]);
        assert_eq!(deleted["effects"]["changed"],2);assert_eq!(deleted["effects"]["unchanged"],0);
        assert_eq!(deleted["effects"]["deleted_note_ids"],json!([targets[0]["note_id"],targets[1]["note_id"]]));
        let deleted_state=snapshot(&db);
        assert_eq!(deleted_state["col"][0][6].as_i64().unwrap(),before_delete["col"][0][6].as_i64().unwrap()+1);
        assert_eq!(call(&h,&c,access,revision,"apply_changes",apply).await,deleted);
        assert_eq!(snapshot(&db),deleted_state,"deletion retry never adds graves or advances stamps");
        assert_eq!(call(&h,&c,access,revision,"get_operation",json!({"operation_id":deleted["operation_id"]})).await,deleted);

        let survivor_id=saved_notes[2][0].as_i64().unwrap();
        let surviving_cards=saved_cards.iter().filter(|row|row[1]==survivor_id).cloned().collect::<Vec<_>>();
        assert_eq!(rows(&db,NOTES),vec![saved_notes[2].clone()]);
        assert_eq!(rows(&db,CARDS),surviving_cards,"both surviving siblings keep every stored scheduling column");
        let deleted_notes=saved_notes[..2].iter().map(|row|row[0].as_i64().unwrap()).collect::<Vec<_>>();
        let deleted_cards=saved_cards.iter().filter(|row|row[1]!=survivor_id).map(|row|row[0].as_i64().unwrap()).collect::<Vec<_>>();
        let deletion_usn=before_delete["col"][0][6].as_i64().unwrap();
        let expected_graves=deleted_cards.iter().map(|id|json!([id,0,deletion_usn]))
            .chain(deleted_notes.iter().map(|id|json!([id,1,deletion_usn]))).collect::<Vec<_>>();
        assert_eq!(rows(&db,"SELECT oid,type,usn FROM graves ORDER BY type,oid"),expected_graves);
        let graves=json!({"cards":deleted_cards,"notes":deleted_notes,"decks":[]});
        let (peer_usn,chunk)=receive(&h,&c,&key,peer_usn,2,1,&graves).await;
        assert_eq!(chunk["cards"],json!([]));assert_eq!(chunk["notes"],json!([]));
        for id in graves["cards"].as_array().unwrap() {assert!(peer_cards.remove(&id.as_i64().unwrap()).is_some());}
        for id in graves["notes"].as_array().unwrap() {assert!(peer_notes.remove(&id.as_i64().unwrap()).is_some());}
        assert_eq!(peer_notes.values().cloned().collect::<Vec<_>>(),rows(&db,NOTES));
        assert_eq!(peer_cards.values().cloned().collect::<Vec<_>>(),surviving_cards);
        assert_eq!(rows(&db,"SELECT oid,type,usn FROM graves ORDER BY type,oid"),expected_graves);

        // Editing through the real management path leaves the obsolete reverse
        // card in place (G7). Empty-card management alone may remove it (E1).
        let survivor=call(&h,&c,access,revision,"search_notes",json!({"note_id":survivor_id.to_string()})).await;
        let edit=call(&h,&c,access,revision,"edit_notes",json!({"notes":[{
            "note_id":survivor_id.to_string(),"revision":survivor["notes"][0]["revision"],"fields":{"Back":""}
        }]})).await;
        assert_eq!(edit["status"],"preview");assert_eq!(edit["apply_allowed"],true);
        let edited=call(&h,&c,access,revision,"apply_changes",json!({"plan_id":edit["plan_id"],"request_id":"generated-clear-back"})).await;
        assert_eq!(edited["status"],"committed");assert_eq!(edited["committed"],true);
        assert_eq!(edited["effects"],edit["effects"]);
        assert_eq!(edited["effects"]["readback"][0]["note"]["fields"]["Back"],"");
        assert_eq!(edited["effects"]["generated_card_ids"],json!([]));
        assert_eq!(rows(&db,CARDS),surviving_cards,"clearing Back keeps both stored siblings until maintenance");
        let edited_notes=rows(&db,NOTES);
        let forward=surviving_cards.iter().find(|row|row[3]==0).unwrap().clone();
        let reverse=surviving_cards.iter().find(|row|row[3]==1).unwrap().clone();
        let reverse_id=reverse[0].as_i64().unwrap();
        let before_empty=snapshot(&db);
        let preview=call(&h,&c,access,revision,"manage_empty_cards",json!({"note_ids":[survivor_id.to_string()],"keep_notes":true})).await;
        assert_eq!(preview["status"],"preview");assert_eq!(preview["apply_allowed"],true);
        assert_eq!(preview["backup_required"],true);assert_eq!(preview["backup_retained"],true);
        assert_eq!(preview["full_sync_required"],false);
        assert_eq!(preview["effects"]["deleted_card_ids"],json!([reverse_id.to_string()]));
        assert_eq!(preview["effects"]["deleted_note_ids"],json!([]));
        assert_eq!(preview["effects"]["losses"]["scheduling_card_ids"],json!([reverse_id.to_string()]));
        assert_eq!(preview["effects"]["losses"]["review_history_deleted"],0);
        assert_eq!(preview["effects"]["counts"]["cards_deleted"],1);
        assert_eq!(preview["effects"]["counts"]["notes_deleted"],0);
        assert_eq!(preview["effects"]["readback"][0]["card_ids"],json!([forward[0].as_i64().unwrap().to_string()]));
        assert_eq!(snapshot(&db),before_empty,"empty-card preview never edits the collection");
        let apply=json!({"plan_id":preview["plan_id"],"request_id":"generated-empty-card-delete"});
        let removed=call(&h,&c,access,revision,"apply_changes",apply.clone()).await;
        assert_eq!(removed["status"],"committed");assert_eq!(removed["committed"],true);
        assert_eq!(removed["effects"],preview["effects"]);
        assert_eq!(rows(&db,NOTES),edited_notes,"the note survives with the edited fields");
        assert_eq!(rows(&db,CARDS),vec![forward.clone()],"the required sibling retains every scheduling column");
        let after_empty=snapshot(&db);
        for table in ["notes","revlog","config","tags","decks","deck_config","notetypes","fields","templates"] {
            assert_eq!(after_empty[table],before_empty[table],"empty-card maintenance preserves {table}");
        }
        assert_eq!(after_empty["col"][0][3],before_empty["col"][0][3],"incremental maintenance leaves scm alone");
        assert_eq!(after_empty["col"][0][6].as_i64().unwrap(),before_empty["col"][0][6].as_i64().unwrap()+1);
        let empty_usn=before_empty["col"][0][6].as_i64().unwrap();
        let mut all_graves=expected_graves.clone();
        all_graves.push(json!([reverse_id,0,empty_usn]));
        all_graves.sort_by_key(|row|(row[1].as_i64().unwrap(),row[0].as_i64().unwrap()));
        assert_eq!(rows(&db,"SELECT oid,type,usn FROM graves ORDER BY type,oid"),all_graves);
        assert_eq!(call(&h,&c,access,revision,"apply_changes",apply).await,removed);
        assert_eq!(call(&h,&c,access,revision,"get_operation",json!({"operation_id":removed["operation_id"]})).await,removed);
        assert_eq!(snapshot(&db),after_empty,"empty-card replay adds no grave or collection stamp");

        let empty_grave=json!({"cards":[reverse_id],"notes":[],"decks":[]});
        let (_,chunk)=receive(&h,&c,&key,peer_usn,1,1,&empty_grave).await;
        assert_eq!(chunk["cards"],json!([]),"the required sibling was never rewritten");
        assert_eq!(chunk["notes"],json!(edited_notes));
        assert!(peer_cards.remove(&reverse_id).is_some());
        for row in chunk["notes"].as_array().unwrap() {peer_notes.insert(row[0].as_i64().unwrap(),row.clone());}
        assert_eq!(peer_notes.values().cloned().collect::<Vec<_>>(),rows(&db,NOTES));
        assert_eq!(peer_cards.values().cloned().collect::<Vec<_>>(),vec![forward]);
        assert_eq!(rows(&db,"SELECT oid,type,usn FROM graves ORDER BY type,oid"),all_graves);

        // Both explicit keep modes and the default preserve required cards.
        // Applying these empty plans records receipts without collection writes.
        for (index,args) in [json!({"note_ids":[survivor_id.to_string()]}),
            json!({"note_ids":[survivor_id.to_string()],"keep_notes":true}),
            json!({"note_ids":[survivor_id.to_string()],"keep_notes":false})].into_iter().enumerate() {
            let before_noop=snapshot(&db);
            let preview=call(&h,&c,access,revision,"manage_empty_cards",args).await;
            assert_eq!(preview["status"],"preview");assert_eq!(preview["apply_allowed"],true);
            assert_eq!(preview["effects"]["changed"],0);assert_eq!(preview["effects"]["unchanged"],1);
            assert_eq!(preview["effects"]["deleted_card_ids"],json!([]));
            assert_eq!(preview["effects"]["deleted_note_ids"],json!([]));
            assert_eq!(snapshot(&db),before_noop);
            let apply=json!({"plan_id":preview["plan_id"],"request_id":format!("generated-empty-noop-{index}")});
            let noop=call(&h,&c,access,revision,"apply_changes",apply.clone()).await;
            assert_eq!(noop["status"],"committed");assert_eq!(noop["committed"],true);
            assert_eq!(noop["effects"],preview["effects"]);
            assert_eq!(call(&h,&c,access,revision,"apply_changes",apply).await,noop);
            assert_eq!(snapshot(&db),before_noop,"empty-card no-op and replay preserve all stamps and rows");
        }
        drop(db);h.stop().await;
    }
}

#[tokio::test]
async fn versioned_consent_rejects_management_media_flags_and_invalid_versions_without_consuming_request() {
    let c=local_client();
    let mut invalid=vec![
        json!({"decision":"manage","permission_version":2}),
        json!({"decision":"manage"}),
        json!({"decision":"read","permission_version":2,"allow_media":true}),
        json!({"decision":"read_write","permission_version":2,"allow_media":true}),
        json!({"decision":"read","permission_version":2,"allow_media":false}),
        json!({"decision":"read_write","permission_version":2,"allow_media":false}),
        json!({"decision":"read","permission_version":2,"permissions_v2":true}),
        json!({"decision":"read","allow_media":true}),
        json!({"decision":"read_write","allow_media":true}),
    ];
    for version in [json!(null),json!(0),json!(1),json!(3),json!("2"),json!(true),json!(2.5)] {
        invalid.push(json!({"decision":"read_write","permission_version":version}));
    }
    for mut body in invalid {
        // Schema rejections must not share an authentication-attempt bucket.
        let h=Harness::new().await; h.setup().await;
        let cookie=h.login("root.admin",PASSWORD).await;
        let verifier=crypto::random_token().unwrap();
        let handle=begin(&h,&c,&verifier).await;
        assert_eq!(h.post("/api/mcp/authorization/read",json!({"request":handle}),Some(&cookie)).await.status(),200);
        body["request"]=json!(handle);
        let rejected=h.post("/api/mcp/authorization/decide",body.clone(),Some(&cookie)).await;
        assert_eq!(rejected.status(),400,"{body}");
        assert_eq!(rejected.json::<Value>().await.unwrap()["error"]["code"],"invalid_request");
        let db=rusqlite::Connection::open(h.database()).unwrap();
        for table in ["oauth_codes","oauth_grants","oauth_tokens","oauth_permissions_v2"] {
            assert_eq!(db.query_row::<i64,_,_>(&format!("SELECT count(*) FROM {table}"),[],|r|r.get(0)).unwrap(),0);
        }
        drop(db);
        let approved=h.post("/api/mcp/authorization/decide",json!({"request":handle,"decision":"read","permission_version":2}),Some(&cookie)).await;
        assert_eq!(approved.status(),200,"rejected input leaves pending consent usable");
        let approved:Value=approved.json().await.unwrap();
        let callback=url::Url::parse(approved["data"]["redirect_to"].as_str().unwrap()).unwrap();
        let code=callback.query_pairs().find(|(k,_)|k=="code").unwrap().1.into_owned();
        let exchanged=token(&h,&c,&code,&verifier).await;
        assert_eq!(exchanged.status(),200);
        assert_eq!(exchanged.json::<Value>().await.unwrap()["scope"],"collection:read");
        h.stop().await;
    }
}

#[tokio::test]
async fn management_http_consent_exchange_refresh_metadata_and_legacy_access_regression() {
    let c=local_client();
    let manage_scope="collection:read collection:write collection:manage";
    let h=Harness::new().await;
    h.setup().await;
    for path in ["/.well-known/oauth-protected-resource/mcp","/.well-known/oauth-authorization-server"] {
        let response=c.get(format!("{}{path}",h.base)).send().await.unwrap();
        assert_eq!(response.status(),200);
        assert_eq!(response.json::<Value>().await.unwrap()["scopes_supported"],json!(["collection:read","collection:write"]));
    }
    h.stop().await;
    for (requested,decision) in [("collection:read","read"),("collection:read collection:write","read_write"),
        ("collection:read collection:write","read"),(manage_scope,"read"),(manage_scope,"read_write")] {
        // Each consent case owns its attempt buckets and generated account.
        let h=Harness::new().await;
        h.setup().await;
        let cookie=h.login("root.admin",PASSWORD).await;
        let verifier=crypto::random_token().unwrap();
        let mut p=authorization(&verifier,true);
        p.insert("scope".into(),requested.into());
        let response=c.get(format!("{}/oauth/authorize?{}",h.base,encoded(&p))).send().await.unwrap();
        assert_eq!(response.status(),302);
        let handle=response.headers()["location"].to_str().unwrap().split_once("#request=").unwrap().1.to_owned();
        let view=h.post("/api/mcp/authorization/read",json!({"request":handle}),Some(&cookie)).await;
        assert_eq!(view.status(),200);
        let view:Value=view.json().await.unwrap();
        assert_eq!(view["data"]["permission_version"],2);
        assert_eq!(view["data"]["access_options"],if requested=="collection:read" {json!(["read"])} else {json!(["read","read_write"])});
        for flag in ["allow_review","allow_media","allow_backups"] { assert!(view["data"].get(flag).is_none()); }
        let forged=h.post("/api/mcp/authorization/decide",json!({"request":handle,"decision":"manage","permission_version":2}),Some(&cookie)).await;
        assert_eq!(forged.status(),400);
        assert_eq!(forged.json::<Value>().await.unwrap()["error"]["code"],"invalid_request");
        if requested=="collection:read" {
            let forged=h.post("/api/mcp/authorization/decide",json!({"request":handle,"decision":"read_write","permission_version":2}),Some(&cookie)).await;
            assert_eq!(forged.status(),400);
            assert_eq!(forged.json::<Value>().await.unwrap()["error"]["code"],"invalid_request");
        }
        let approved=h.post("/api/mcp/authorization/decide",json!({"request":handle,"decision":decision,"permission_version":2}),Some(&cookie)).await;
        assert_eq!(approved.status(),200);
        let approved:Value=approved.json().await.unwrap();
        let callback=url::Url::parse(approved["data"]["redirect_to"].as_str().unwrap()).unwrap();
        let code=callback.query_pairs().find(|(k,_)|k=="code").unwrap().1.into_owned();
        let response=token(&h,&c,&code,&verifier).await;
        assert_eq!(response.status(),200);
        let tokens:Value=response.json().await.unwrap();
        let expected=if decision=="read_write" {"collection:read collection:write"} else {"collection:read"};
        assert_eq!(tokens["scope"],expected);
        let capabilities=note_write_tool(&h,&c,tokens["access_token"].as_str().unwrap(),"get_capabilities",json!({})).await;
        assert_eq!(capabilities["granted_scopes"],json!(expected.split(' ').collect::<Vec<_>>()));
        assert_eq!(capabilities["modes"]["direct_attachments"],decision=="read_write");
        assert_eq!(capabilities["modes"]["management"],decision=="read_write");
        assert_eq!(capabilities["modes"]["preview_media"],true);
        assert!(capabilities["tools"].as_array().unwrap().iter().all(|t|t["input_schema"].is_object()));
        let mut refresh:BTreeMap<String,String>=[("grant_type","refresh_token".into()),("refresh_token",tokens["refresh_token"].as_str().unwrap().into()),("resource",format!("{ORIGIN}/mcp"))]
            .into_iter().map(|(k,v)|(k.into(),v)).collect();
        for escalation in if decision=="read" {vec!["collection:read collection:write","collection:read collection:admin"]}
            else {vec!["collection:read collection:admin"]} {
            refresh.insert("scope".into(),escalation.into());
            let refused=c.post(format!("{}/oauth/token",h.base)).header("content-type","application/x-www-form-urlencoded").body(encoded(&refresh)).send().await.unwrap();
            assert_eq!(refused.status(),400);
            assert_eq!(refused.json::<Value>().await.unwrap()["error"],"invalid_scope");
        }
        refresh.insert("scope".into(),expected.into());
        let rotated=c.post(format!("{}/oauth/token",h.base)).header("content-type","application/x-www-form-urlencoded").body(encoded(&refresh)).send().await.unwrap();
        assert_eq!(rotated.status(),200);
        let rotated:Value=rotated.json().await.unwrap();
        assert_eq!(rotated["scope"],expected);
        let list:Value=h.get("/api/me/mcp-grants",Some(&cookie)).await.json().await.unwrap();
        let grants=list["data"]["grants"].as_array().unwrap();
        assert_eq!(grants.len(),1);
        assert_eq!(grants[0]["access"],decision);
        assert_eq!(grants[0]["permission_version"],2);
        for flag in ["allow_review","allow_media","allow_backups"] {
            assert!(grants[0].get(flag).is_none());
        }
        let grant=grants[0]["id"].as_str().unwrap();
        assert_eq!(h.post(&format!("/api/me/mcp-grants/{grant}/revoke"),json!({}),Some(&cookie)).await.status(),200);
        for access in [tokens["access_token"].as_str().unwrap(),rotated["access_token"].as_str().unwrap()] {
            assert_eq!(mcp_request(&h,&c,access,"ping",json!({})).send().await.unwrap().status(),401);
        }
        refresh.insert("refresh_token".into(),rotated["refresh_token"].as_str().unwrap().into());
        let ended=c.post(format!("{}/oauth/token",h.base)).header("content-type","application/x-www-form-urlencoded").body(encoded(&refresh)).send().await.unwrap();
        assert_eq!(ended.status(),400);
        assert_eq!(ended.json::<Value>().await.unwrap()["error"],"invalid_grant");
        let list:Value=h.get("/api/me/mcp-grants",Some(&cookie)).await.json().await.unwrap();
        assert_eq!(list["data"]["grants"],json!([]));
        h.stop().await;
    }
}

#[tokio::test]
async fn native_management_denials_reconnect_only_legacy_writers() {
    let c=local_client();
    for write in [false,true] {
        let h=Harness::new().await;
        h.setup().await;
        let cookie=h.login("root.admin",PASSWORD).await;
        let tokens=grant(&h,&c,&cookie,write,true).await;
        let access=tokens["access_token"].as_str().unwrap();
        let capabilities=note_write_tool(&h,&c,access,"get_capabilities",json!({})).await;
        assert_eq!(capabilities["granted_scopes"],if write {json!(["collection:read","collection:write"])} else {json!(["collection:read"])});
        assert_eq!(capabilities["modes"]["management"],false);
        assert_eq!(capabilities["modes"]["preview_media"],false);
        let denied=mcp_request(&h,&c,access,"tools/call",json!({"name":"list_operations","arguments":{}})).send().await.unwrap();
        assert_eq!(denied.status(),403);
        let description=if write {"Reconnect Meguri and choose Read + Write"} else {"Additional collection permission required"};
        assert_eq!(denied.headers()["www-authenticate"],format!("Bearer resource_metadata=\"{ORIGIN}/.well-known/oauth-protected-resource/mcp\", scope=\"collection:read collection:write\", error=\"insufficient_scope\", error_description=\"{description}\""));
        h.stop().await;
    }
}

#[tokio::test]
async fn expired_bearers_get_resource_challenges_for_known_and_unknown_uris() {
    let h=Harness::new().await;let c=local_client();h.setup().await;
    let cookie=h.login("root.admin",PASSWORD).await;
    let tokens=grant(&h,&c,&cookie,false,false).await;
    let access=tokens["access_token"].as_str().unwrap();
    let db=rusqlite::Connection::open(h.database()).unwrap();
    db.execute("UPDATE oauth_tokens SET expires_at=0 WHERE kind='access'",[]).unwrap();
    for revision in ["2026-07-28","2025-11-25"] {
        for uri in ["ui://meguri/card-preview-v1.html","ui://meguri/unknown-private-resource"] {
            let mut params=json!({"uri":uri});
            let mut request=c.post(format!("{}/mcp",h.base)).bearer_auth(access)
                .header("mcp-protocol-version",revision);
            if revision=="2026-07-28" {
                params["_meta"]=json!({"io.modelcontextprotocol/protocolVersion":revision,
                    "io.modelcontextprotocol/clientInfo":{"name":"Generated fixture","version":"1"},
                    "io.modelcontextprotocol/clientCapabilities":{}});
                request=request.header("mcp-method","resources/read").header("mcp-name",uri);
            }
            let response=request.json(&json!({"jsonrpc":"2.0","id":1,"method":"resources/read","params":params}))
                .send().await.unwrap();
            assert_eq!(response.status(),401);
            assert!(response.headers()["www-authenticate"].to_str().unwrap().contains("invalid_token"));
            assert!(!response.text().await.unwrap().contains(uri));
        }
    }
    drop(db);h.stop().await;
}
