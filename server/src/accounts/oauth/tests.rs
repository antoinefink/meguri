// SPDX-License-Identifier: MIT
use super::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;
mod operator_clients;
#[path = "media_tests.rs"]
mod media_tests;
#[path = "permissions_v2_tests.rs"]
mod permissions_v2_tests;

const ORIGIN: &str = "https://oauth.example.test";
const CLIENT: &str = "https://chatgpt.com/oauth/client.json";
const REDIRECT: &str = "https://chatgpt.com/connector_platform_oauth_redirect";
fn params(items: &[(&str,&str)]) -> BTreeMap<String,String> {
    items.iter().map(|(k,v)| (k.to_string(),v.to_string())).collect()
}
fn request(write: bool, verifier: &str) -> Authorization {
    Authorization::parse(ORIGIN,&params(&[
        ("response_type","code"),("client_id",CLIENT),("redirect_uri",REDIRECT),
        ("resource",&format!("{ORIGIN}/mcp")),("scope",scopes(write)),
        ("code_challenge_method","S256"),("code_challenge",&policy::verifier(verifier).unwrap()),
        ("state","opaque + & = / ? # % 🦀"),
    ])).unwrap()
}
fn exchange(code: &str, verifier: &str) -> BTreeMap<String,String> {
    params(&[("grant_type","authorization_code"),("code",code),("client_id",CLIENT),
        ("resource",&format!("{ORIGIN}/mcp")),("code_verifier",verifier)])
}
fn refresh_request(token: &str) -> BTreeMap<String,String> {
    params(&[("grant_type","refresh_token"),("refresh_token",token),("resource",&format!("{ORIGIN}/mcp"))])
}
struct Fixture { _temp: tempfile::TempDir, s: Arc<Service>, a: BrowserAuthority, session: String }
impl Fixture {
    async fn new() -> Self {
        Self::configured(Config::new(ORIGIN,"127.0.0.1:0".parse().unwrap()).unwrap()).await
    }
    async fn configured(config: Config) -> Self {
        let temp=tempfile::tempdir().unwrap();
        let mut root=DataRoot::acquire(&temp.path().join("owner"),true).unwrap();
        root.init().unwrap();
        let setup=std::fs::read_to_string(root.setup_file()).unwrap().trim().to_owned();
        let s=Service::open(root,config).await.unwrap();
        let ip="127.0.0.1".parse().unwrap();
        s.claim(ip,"setup",setup,"generated.admin","generated password for oauth".into()).await.unwrap();
        let (_,session)=s.browser_login(ip,"generated.admin","generated password for oauth".into()).await.unwrap();
        let a=s.browser_authority(&session).await.unwrap();
        Self {_temp:temp,s,a,session}
    }
    async fn pending(&self, write: bool, verifier: &str) -> String {
        let url=self.s.oauth_begin(request(write,verifier)).await.unwrap();
        url.split_once("#request=").unwrap().1.to_owned()
    }
    async fn code(&self, write: bool, verifier: &str) -> String {
        let handle=self.pending(write,verifier).await;
        let read=self.s.oauth_consent_read(self.a.clone(),&handle).await.unwrap();
        assert_eq!(read.username,self.a.identity().username);
        assert_eq!(read.access_options,if write {vec!["read","read_write"]} else {vec!["read"]});
        let redirect=self.s.oauth_consent_decide(self.a.clone(),&handle,if write {"read_write"} else {"read"}).await.unwrap();
        let url=url::Url::parse(&redirect).unwrap();
        let p:BTreeMap<_,_>=url.query_pairs().into_owned().collect();
        assert_eq!(p["iss"],ORIGIN);
        assert_eq!(p["state"],"opaque + & = / ? # % 🦀");
        p["code"].clone()
    }
    async fn tokens(&self, write: bool) -> (String,Value) {
        let verifier=crypto::random_token().unwrap();
        let code=self.code(write,&verifier).await;
        let result=self.s.oauth_token(exchange(&code,&verifier)).await.unwrap();
        (verifier,serde_json::to_value(result).unwrap())
    }
}

#[test]
fn strict_policy_and_no_url_aliases_or_duplicate_parameters() {
    let verifier=crypto::random_token().unwrap();
    let r=request(true,&verifier);
    assert_eq!(policy::verifier(&verifier).unwrap(),r.challenge);
    for value in ["https://OAUTH.EXAMPLE.TEST/mcp","HTTPS://oauth.example.test/mcp"] {
        assert_eq!(resource(ORIGIN,value).unwrap(),format!("{ORIGIN}/mcp"));
    }
    for value in ["https://oauth.example.test:443/mcp","https://oauth.example.test/a/../mcp","https://oauth.example.test/%6dcp","https://oauth.example.test/mcp/","https://oauth.example.test/mcp?x","https://oauth.example.test/mcp#x","https://@oauth.example.test/mcp","https://oauth.example.test.evil/mcp","http://oauth.example.test/mcp"] {
        assert!(resource(ORIGIN,value).is_err(),"{value}");
    }
    assert!(resource("null","https://oauth.example.test/mcp").is_err());
    for value in ["collection:write","collection:read collection:read","collection:read  collection:write","openid",""] {
        assert!(policy::scope(value).is_err());
    }
    assert!(policy::scope("collection:write collection:read").unwrap());
    for bytes in [b"client_id=1&client_id=2".as_slice(),b"a=%",b"a=%zz",b"a=%ff",b"a=%00",b"state=1&%73tate=2",b"a=1&&b=2"] {
        assert!(form(bytes).is_err());
    }
    assert_eq!(form(b"state=a%2Bb+c%26d").unwrap()["state"],"a+b c&d");
    assert!(form(b"extension=one&extension=two").unwrap().is_empty());
    let mut extended = params(&[("response_type","code"),("client_id",CLIENT),("redirect_uri",REDIRECT),
        ("resource",&format!("{ORIGIN}/mcp")),("code_challenge_method","S256"),("code_challenge",&r.challenge)]);
    extended.insert("extension".into(),"ignored".into());
    assert!(Authorization::parse(ORIGIN,&extended).is_ok());
    for id in ["https://chatgpt.com.evil/oauth/client.json","https://chatgpt.com/oauth/client.json#x","https://user@chatgpt.com/oauth/client.json"] {
        assert!(client(id).is_err());
    }
    assert!(policy::verifier("short").is_err());
    assert!(policy::challenge("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=").is_err());
}

#[tokio::test]
async fn consent_binds_exact_session_and_consumes_once_including_denial_and_expiry() {
    let f=Fixture::new().await;
    let verifier=crypto::random_token().unwrap();
    let h=f.pending(true,&verifier).await;
    assert_eq!(f.s.oauth_consent_decide(f.a.clone(),&h,"read").await.err().unwrap().code,"capability_invalid");
    let consent=f.s.oauth_consent_read(f.a.clone(),&h).await.unwrap();
    assert_eq!(consent.username,"generated.admin");
    let (_,other)=f.s.browser_login("127.0.0.1".parse().unwrap(),"generated.admin","generated password for oauth".into()).await.unwrap();
    let other=f.s.browser_authority(&other).await.unwrap();
    assert_eq!(f.s.oauth_consent_read(other.clone(),&h).await.err().unwrap().code,"capability_invalid");
    assert_eq!(f.s.oauth_consent_decide(other,&h,"read").await.err().unwrap().code,"capability_invalid");
    f.s.metadata.run(|c| {
        assert_eq!(c.query_row("SELECT count(*) FROM oauth_codes",[],|r|r.get::<_,i64>(0))?,0);
        assert_eq!(c.query_row("SELECT count(*) FROM oauth_grants",[],|r|r.get::<_,i64>(0))?,0);
        Ok(())
    }).await.unwrap();
    let (one,two)=tokio::join!(f.s.oauth_consent_decide(f.a.clone(),&h,"deny"),f.s.oauth_consent_decide(f.a.clone(),&h,"read"));
    assert_eq!(usize::from(one.is_ok())+usize::from(two.is_ok()),1);
    assert!(f.s.oauth_consent_read(f.a.clone(),&h).await.is_err());
    // Explicit deny has no code/grant; no GET or read approves anything.
    let deny=f.pending(false,&verifier).await;
    f.s.oauth_consent_read(f.a.clone(),&deny).await.unwrap();
    let url=f.s.oauth_consent_decide(f.a.clone(),&deny,"deny").await.unwrap();
    let query:BTreeMap<_,_>=url::Url::parse(&url).unwrap().query_pairs().into_owned().collect();
    assert_eq!(query["error"],"access_denied");
    assert!(!query.contains_key("code"));
    assert!(f.s.oauth_grants(f.a.clone()).await.unwrap().grants.is_empty());
    let expired=f.pending(false,&verifier).await;
    let hash=crypto::bearer(&expired).unwrap();
    f.s.metadata.run(move |c| {c.execute("UPDATE oauth_pending SET expires_at=?2 WHERE hash=?1",params![hash.as_slice(),now()])?;Ok(())}).await.unwrap();
    assert!(f.s.oauth_consent_read(f.a.clone(),&expired).await.is_err());
    let stale=f.pending(false,&verifier).await;
    f.s.oauth_consent_read(f.a.clone(),&stale).await.unwrap();
    f.s.logout(&f.session).await.unwrap();
    assert_eq!(f.s.oauth_consent_decide(f.a.clone(),&stale,"read").await.err().unwrap().code,"authentication_failed");
}

#[tokio::test]
async fn pkce_code_replays_are_bound_and_revoke_only_the_issued_grant() {
    let f=Fixture::new().await;
    let verifier=crypto::random_token().unwrap();
    let code=f.code(true,&verifier).await;
    let mut wrong=exchange(&code,&crypto::random_token().unwrap());
    assert_eq!(f.s.oauth_token(wrong.clone()).await.err().unwrap().code,"invalid_grant");
    let tokens=serde_json::to_value(f.s.oauth_token(exchange(&code,&verifier)).await.unwrap()).unwrap();
    let access=tokens["access_token"].as_str().unwrap();
    let a=f.s.mcp_authority(access,true).await.unwrap();
    assert!(a.can_write());
    assert_eq!(a.client_id(),CLIENT);
    // A different redirect and verifier cannot use replay as a revocation oracle.
    wrong=exchange(&code,&verifier);
    wrong.insert("redirect_uri".into(),format!("{REDIRECT}/"));
    assert_eq!(f.s.oauth_token(wrong).await.err().unwrap().code,"invalid_grant");
    f.s.mcp_recheck(a.clone(),true).await.unwrap();
    assert!(f.s.oauth_token(exchange(&code,&verifier)).await.is_err());
    assert_eq!(f.s.mcp_recheck(a,true).await.err().unwrap().code,"invalid_token");
    assert!(f.s.oauth_token(refresh_request(tokens["refresh_token"].as_str().unwrap())).await.is_err());
    // Omitted redirect is valid, supplied exact redirect is valid too.
    let next=f.code(false,&verifier).await;
    let mut p=exchange(&next,&verifier); p.insert("redirect_uri".into(),REDIRECT.into());
    let next=serde_json::to_value(f.s.oauth_token(p).await.unwrap()).unwrap();
    assert_eq!(next["scope"],READ);
    assert_eq!(f.s.mcp_authority(next["access_token"].as_str().unwrap(),true).await.err().unwrap().code,"insufficient_scope");
    assert!(f.s.mcp_authority(next["access_token"].as_str().unwrap(),false).await.is_ok());
    // OAuth credentials are rejected by both preexisting credential validators.
    assert!(f.s.browser_authority(access).await.is_err());
    assert!(f.s.validate_hostkey(access).await.is_err());
    assert!(f.s.mcp_authority(&f.session,false).await.is_err());
}

#[tokio::test]
async fn concurrent_code_and_refresh_use_is_transactional_and_refresh_replay_is_bound() {
    let f=Fixture::new().await;
    let verifier=crypto::random_token().unwrap();
    let code=f.code(true,&verifier).await;
    let (one,two)=tokio::join!(f.s.oauth_token(exchange(&code,&verifier)),f.s.oauth_token(exchange(&code,&verifier)));
    assert_eq!(usize::from(one.is_ok())+usize::from(two.is_ok()),1);
    let winner=serde_json::to_value(one.or(two).unwrap()).unwrap();
    // The second valid code use revokes the winning grant before responding.
    assert!(f.s.mcp_authority(winner["access_token"].as_str().unwrap(),false).await.is_err());
    let (_,tokens)=f.tokens(true).await;
    let refresh=tokens["refresh_token"].as_str().unwrap();
    let rotated=serde_json::to_value(f.s.oauth_token(refresh_request(refresh)).await.unwrap()).unwrap();
    assert_ne!(tokens["refresh_token"],rotated["refresh_token"]);
    let mut wrong=refresh_request(refresh);
    wrong.insert("client_id".into(),"https://claude.ai/oauth/mcp-oauth-client-metadata".into());
    assert!(f.s.oauth_token(wrong).await.is_err());
    f.s.mcp_authority(rotated["access_token"].as_str().unwrap(),true).await.unwrap();
    let mut wrong=refresh_request(refresh);
    wrong.insert("resource".into(),"https://other.example.test/mcp".into());
    assert!(f.s.oauth_token(wrong).await.is_err());
    f.s.mcp_authority(rotated["access_token"].as_str().unwrap(),true).await.unwrap();
    assert!(f.s.oauth_token(refresh_request(refresh)).await.is_err());
    assert!(f.s.mcp_authority(rotated["access_token"].as_str().unwrap(),false).await.is_err());
    assert!(f.s.oauth_token(refresh_request(rotated["refresh_token"].as_str().unwrap())).await.is_err());
    let (_,tokens)=f.tokens(false).await;
    let refresh=tokens["refresh_token"].as_str().unwrap();
    let (one,two)=tokio::join!(f.s.oauth_token(refresh_request(refresh)),f.s.oauth_token(refresh_request(refresh)));
    assert_eq!(usize::from(one.is_ok())+usize::from(two.is_ok()),1);
    let winner=serde_json::to_value(one.or(two).unwrap()).unwrap();
    assert!(f.s.mcp_authority(winner["access_token"].as_str().unwrap(),false).await.is_err());
}

#[tokio::test]
async fn expiration_generation_and_account_scoped_revocation() {
    let f=Fixture::new().await;
    let (_,one)=f.tokens(false).await;
    let (_,two)=f.tokens(true).await;
    let first=f.s.mcp_authority(one["access_token"].as_str().unwrap(),false).await.unwrap();
    let second=f.s.mcp_authority(two["access_token"].as_str().unwrap(),true).await.unwrap();
    let revoked=f.s.oauth_revoke(f.a.clone(),first.grant_id().into()).await.unwrap();
    assert_eq!(revoked.account_id,f.a.identity().id);
    assert!(f.s.mcp_recheck(first,false).await.is_err());
    f.s.mcp_recheck(second.clone(),true).await.unwrap();
    let listing=f.s.oauth_grants(f.a.clone()).await.unwrap();
    assert_eq!(listing.account_id,f.a.identity().id);
    assert_eq!(listing.grants.len(),1);
    let absent=f.s.oauth_revoke(f.a.clone(),crypto::random_token().unwrap()).await.unwrap();
    assert_eq!(absent.account_id,f.a.identity().id);
    let hash=crypto::bearer(two["access_token"].as_str().unwrap()).unwrap();
    f.s.metadata.run(move |c| {c.execute("UPDATE oauth_tokens SET expires_at=?2 WHERE hash=?1",params![hash.as_slice(),now()])?;Ok(())}).await.unwrap();
    assert!(f.s.mcp_recheck(second,true).await.is_err());
    // Access expiry leaves an unexpired refresh usable.
    let rotated=serde_json::to_value(f.s.oauth_token(refresh_request(two["refresh_token"].as_str().unwrap())).await.unwrap()).unwrap();
    let verifier=crypto::random_token().unwrap();
    let outstanding=f.code(false,&verifier).await;
    let id=f.a.identity().id.clone();
    f.s.metadata.run(move |c| {
        let tx=c.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("UPDATE accounts SET generation=generation+1 WHERE id=?1",[&id])?;
        revoke(&tx,&id)?;
        tx.commit()?;Ok(())
    }).await.unwrap();
    assert!(f.s.mcp_authority(rotated["access_token"].as_str().unwrap(),false).await.is_err());
    assert!(f.s.oauth_token(refresh_request(rotated["refresh_token"].as_str().unwrap())).await.is_err());
    assert!(f.s.oauth_token(exchange(&outstanding,&verifier)).await.is_err());
}

#[cfg(feature="test-hooks")]
#[tokio::test]
async fn absent_grant_revoke_revalidates_original_session_after_barrier_admission() {
    let f=Fixture::new().await;
    let pause=f.s.hooks.arm("oauth_revoke_with_barrier");
    let s=f.s.clone();let a=f.a.clone();
    let revoke=tokio::spawn(async move {s.oauth_revoke(a,"absent".into()).await});
    tokio::time::timeout(std::time::Duration::from_secs(5),pause.arrived()).await.unwrap();
    // Browser logout needs no collection barrier. The committing recheck must
    // reject it even though the grant lookup could never change a row.
    f.s.logout(&f.session).await.unwrap();
    pause.resume();
    let result=tokio::time::timeout(std::time::Duration::from_secs(5),revoke).await.unwrap().unwrap();
    assert_eq!(result.err().unwrap().code,"authentication_failed");
}

#[tokio::test]
async fn expiry_is_exclusive_and_a_grant_ends_thirty_days_after_its_last_refresh() {
    let f=Fixture::new().await;
    let verifier=crypto::random_token().unwrap();
    let code=f.code(false,&verifier).await;
    let hash=crypto::bearer(&code).unwrap();
    f.s.metadata.run(move |c| {c.execute("UPDATE oauth_codes SET expires_at=?2 WHERE hash=?1",params![hash.as_slice(),now()])?;Ok(())}).await.unwrap();
    assert!(f.s.oauth_token(exchange(&code,&verifier)).await.is_err());
    let (_,tokens)=f.tokens(true).await;
    let authority=f.s.mcp_authority(tokens["access_token"].as_str().unwrap(),false).await.unwrap();
    let grant=authority.grant_id().to_owned();
    let first=tokens["refresh_token"].as_str().unwrap();
    // Approved 90 days ago and last refreshed 29 days ago: still in use.
    f.s.metadata.run({let grant=grant.clone();move |c| {
        c.execute("UPDATE oauth_grants SET created_at=?2-90*86400,expires_at=?2+86400 WHERE id=?1",params![grant,now()])?;
        c.execute("UPDATE oauth_tokens SET expires_at=?2+86400 WHERE grant_id=?1 AND kind='refresh'",params![grant,now()])?;
        // A refresh token consumed long ago is no longer kept for its replay.
        c.execute("INSERT INTO oauth_tokens VALUES(zeroblob(32),?1,'refresh',?2,1)",params![grant,now()])?;
        Ok(())
    }}).await.unwrap();
    let rotated=serde_json::to_value(f.s.oauth_token(refresh_request(first)).await.unwrap()).unwrap();
    assert!(rotated["expires_in"].as_i64().unwrap()<=ACCESS_SECONDS);
    let next=rotated["refresh_token"].as_str().unwrap();
    f.s.metadata.run({let (grant,used,next)=(grant.clone(),crypto::bearer(first).unwrap(),crypto::bearer(next).unwrap());move |c| {
        let slack=|at:i64| (now()+FAMILY_SECONDS-at).abs()<=60;
        assert!(slack(c.query_row("SELECT expires_at FROM oauth_grants WHERE id=?1",[&grant],|r|r.get(0))?));
        assert!(slack(c.query_row("SELECT expires_at FROM oauth_tokens WHERE hash=?1",[next.as_slice()],|r|r.get(0))?));
        let mut held=c.prepare("SELECT hash FROM oauth_tokens WHERE grant_id=?1 AND consumed=1")?;
        assert_eq!(held.query_map([&grant],|r|r.get::<_,Vec<u8>>(0))?.collect::<rusqlite::Result<Vec<_>>>()?,[used.to_vec()]);
        c.execute("UPDATE oauth_grants SET expires_at=?2 WHERE id=?1",params![grant,now()])?;
        Ok(())
    }}).await.unwrap();
    // Thirty days without a refresh end everything, exactly on the second.
    assert!(f.s.mcp_recheck(authority,false).await.is_err());
    assert!(f.s.oauth_token(refresh_request(next)).await.is_err());
}

#[cfg(feature="test-hooks")]
#[tokio::test]
async fn replay_and_revoke_serialize_with_final_authority_check_and_durable_work() {
    let f=Fixture::new().await;
    // Model the future adapter's final-check/commit scope with a durable marker
    // in generated metadata, never claim collection-operation race coverage.
    f.s.metadata.run(|c| {c.execute("CREATE TABLE oauth_test_commits(id TEXT)",[])?;Ok(())}).await.unwrap();
    for replay in [false,true] {
        let (_,tokens)=f.tokens(true).await;
        let a=f.s.mcp_authority(tokens["access_token"].as_str().unwrap(),true).await.unwrap();
        let refresh=tokens["refresh_token"].as_str().unwrap().to_owned();
        if replay {f.s.oauth_token(refresh_request(&refresh)).await.unwrap();}
        let gate=f.s.mcp_publication_barrier(&a).await.unwrap();
        let held=gate.enter().await;
        let s=f.s.clone(); let browser=f.a.clone(); let grant=a.grant_id().to_owned();
        // Start invalidation while final write authority owns the barrier.
        let invalidation=tokio::spawn(async move {
            if replay { assert!(s.oauth_token(refresh_request(&refresh)).await.is_err()); }
            else {s.oauth_revoke(browser,grant).await.unwrap();}
        });
        gate.waiter_pending().await;
        assert!(!invalidation.is_finished());
        let checked=a.clone();
        f.s.metadata.run(move |c| {
            check_authority(c,&checked,true)?;
            c.execute("INSERT INTO oauth_test_commits VALUES(?1)",[checked.grant_id()])?;
            Ok(())
        }).await.unwrap();
        drop(held);
        invalidation.await.unwrap();
        assert!(f.s.mcp_recheck(a.clone(),true).await.is_err());
        f.s.metadata.run(move |c| {
            assert_eq!(c.query_row("SELECT count(*) FROM oauth_test_commits WHERE id=?1",[a.grant_id()],|r|r.get::<_,i64>(0))?,1);
            Ok(())
        }).await.unwrap();
    }
    // Reverse order: invalidation completes while work waits for its barrier;
    // the next final check fails and no marker is written.
    let (_,tokens)=f.tokens(true).await;
    let a=f.s.mcp_authority(tokens["access_token"].as_str().unwrap(),true).await.unwrap();
    let gate=f.s.mcp_publication_barrier(&a).await.unwrap();
    f.s.oauth_revoke(f.a.clone(),a.grant_id().into()).await.unwrap();
    let held=gate.enter().await;
    let checked=a.clone();
    assert!(f.s.metadata.run(move |c| {
        check_authority(c,&checked,true)?;
        c.execute("INSERT INTO oauth_test_commits VALUES(?1)",[checked.grant_id()])?;Ok(())
    }).await.is_err());
    drop(held);
}

#[tokio::test]
async fn credentials_and_replay_survive_restart_without_plaintext_storage() {
    let f=Fixture::new().await;
    let verifier=crypto::random_token().unwrap();
    let code=f.code(true,&verifier).await;
    let tokens=serde_json::to_value(f.s.oauth_token(exchange(&code,&verifier)).await.unwrap()).unwrap();
    let access=tokens["access_token"].as_str().unwrap().to_owned();
    let refresh=tokens["refresh_token"].as_str().unwrap().to_owned();
    let code_hash=crypto::bearer(&code).unwrap();
    let access_hash=crypto::bearer(&access).unwrap();
    let refresh_hash=crypto::bearer(&refresh).unwrap();
    f.s.metadata.run(move |c| {
        let stored:Vec<u8>=c.query_row("SELECT hash FROM oauth_codes WHERE hash=?1",[code_hash.as_slice()],|r|r.get(0))?;
        assert_eq!(stored,code_hash);
        for hash in [access_hash,refresh_hash] {
            let stored:Vec<u8>=c.query_row("SELECT hash FROM oauth_tokens WHERE hash=?1",[hash.as_slice()],|r|r.get(0))?;
            assert_eq!(stored,hash);
        }
        Ok(())
    }).await.unwrap();
    f.s.logout(&f.session).await.unwrap();
    f.s.mcp_authority(&access,true).await.unwrap();
    let Fixture {_temp,s,a,session:_}=f;
    drop(a); drop(s);
    let root=DataRoot::acquire(&_temp.path().join("owner"),false).unwrap();
    let s=Service::open(root,Config::new(ORIGIN,"127.0.0.1:0".parse().unwrap()).unwrap()).await.unwrap();
    s.mcp_authority(&access,true).await.unwrap();
    assert!(s.oauth_token(exchange(&code,&verifier)).await.is_err());
    assert!(s.mcp_authority(&access,false).await.is_err());
    assert!(s.oauth_token(refresh_request(&refresh)).await.is_err());
}

#[tokio::test]
async fn password_replacement_invalidates_pending_codes_and_existing_grants() {
    let f=Fixture::new().await;
    let verifier=crypto::random_token().unwrap();
    let code=f.code(false,&verifier).await;
    let handle=f.pending(true,&verifier).await;
    f.s.oauth_consent_read(f.a.clone(),&handle).await.unwrap();
    let (_,tokens)=f.tokens(true).await;
    f.s.change_password("127.0.0.1".parse().unwrap(),f.a.clone(),"generated password for oauth".into(),"generated replacement password".into()).await.unwrap();
    assert!(f.s.oauth_consent_decide(f.a.clone(),&handle,"read").await.is_err());
    assert!(f.s.oauth_token(exchange(&code,&verifier)).await.is_err());
    assert!(f.s.mcp_authority(tokens["access_token"].as_str().unwrap(),false).await.is_err());
    assert!(f.s.oauth_token(refresh_request(tokens["refresh_token"].as_str().unwrap())).await.is_err());
    let (_,session)=f.s.browser_login("127.0.0.1".parse().unwrap(),"generated.admin","generated replacement password".into()).await.unwrap();
    let a=f.s.browser_authority(&session).await.unwrap();
    assert!(f.s.oauth_grants(a).await.unwrap().grants.is_empty());
    f.s.metadata.files(|r| r.check_initialized()).await.unwrap();
}

#[tokio::test]
async fn bounded_pending_state_prunes_expiry_and_refuses_live_overflow() {
    let f=Fixture::new().await;
    let verifier=crypto::random_token().unwrap();
    let json=serde_json::to_string(&request(false,&verifier)).unwrap();
    let digests:Vec<_>=(0..RECORD_LIMIT).map(|n| crypto::digest(&n.to_le_bytes())).collect();
    f.s.metadata.run(move |c| {
        let tx=c.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut q=tx.prepare("INSERT INTO oauth_pending(hash,request,expires_at) VALUES(?1,?2,?3)")?;
            for hash in digests {
                q.execute(params![hash.as_slice(),json,now()+600])?;
            }
        }
        tx.commit()?;Ok(())
    }).await.unwrap();
    assert_eq!(f.s.oauth_begin(request(false,&verifier)).await.err().unwrap().code,"rate_limited");
    f.s.metadata.run(|c| {c.execute("UPDATE oauth_pending SET expires_at=?1",[now()])?;Ok(())}).await.unwrap();
    f.s.oauth_begin(request(false,&verifier)).await.unwrap();
    f.s.metadata.run(|c| {
        assert_eq!(c.query_row("SELECT count(*) FROM oauth_pending",[],|r|r.get::<_,i64>(0))?,1);
        Ok(())
    }).await.unwrap();
    let missing=f.s.mcp_challenge(BearerFailure::Missing,false);
    assert_eq!(missing.status,axum::http::StatusCode::UNAUTHORIZED);
    assert_eq!(missing.value,format!("Bearer resource_metadata=\"{ORIGIN}/.well-known/oauth-protected-resource/mcp\", scope=\"{}\"",policy::BOTH));
    let invalid=f.s.mcp_challenge(BearerFailure::Invalid,false);
    assert_eq!(invalid.status,axum::http::StatusCode::UNAUTHORIZED);
    assert_eq!(invalid.value,format!("{}, error=\"invalid_token\", error_description=\"Credential unavailable\"",missing.value));
    let denied=f.s.mcp_challenge(BearerFailure::InsufficientScope,true);
    assert_eq!(denied.status,axum::http::StatusCode::FORBIDDEN);
    assert!(denied.value.contains("error=\"insufficient_scope\""));
    assert!(denied.value.contains("scope=\"collection:read collection:write\""));
}

#[cfg(feature="test-hooks")]
#[test]
fn oauth_migration_is_atomic_and_reentrant() {
    let temp=tempfile::tempdir().unwrap();
    let mut root=DataRoot::acquire(&temp.path().join("owner"),true).unwrap();
    root.init().unwrap();root.upgrade_media().unwrap();root.upgrade_deletions().unwrap();
    assert!(crate::test_hooks::storage_failure("oauth_migration_before_commit",||root.upgrade_oauth()).is_err());
    let c=crate::storage::open(root.database(),false).unwrap();
    assert_eq!(c.pragma_query_value::<i64,_>(None,"user_version",|r|r.get(0)).unwrap(),3);
    assert!(!c.prepare("SELECT 1 FROM sqlite_schema WHERE name LIKE 'oauth_%'").unwrap().exists([]).unwrap());
    drop(c);
    root.check_initialized().unwrap();
    root.upgrade_oauth().unwrap();root.upgrade_oauth().unwrap();root.check_initialized().unwrap();
}

#[tokio::test]
async fn reset_data_preserves_oauth_grants_and_tokens_but_fences_captured_authority() {
    let f=Fixture::new().await;
    let (_,tokens)=f.tokens(true).await;
    let token=tokens["access_token"].as_str().unwrap();
    let original=f.s.mcp_authority(token,true).await.unwrap();
    let grants=serde_json::to_value(f.s.oauth_grants(f.a.clone()).await.unwrap()).unwrap();
    let reset=f.s.reset_data(f.a.clone(),f.a.identity().id.clone()).await.unwrap();
    assert_eq!(reset.storage.unwrap().media_bytes,0);
    assert_eq!(f.s.mcp_recheck(original,true).await.unwrap_err().code,"invalid_token");
    let current=f.s.mcp_authority(token,true).await.unwrap();
    f.s.mcp_recheck(current,true).await.unwrap();
    assert_eq!(serde_json::to_value(f.s.oauth_grants(f.a.clone()).await.unwrap()).unwrap(),grants);
    f.s.oauth_token(refresh_request(tokens["refresh_token"].as_str().unwrap())).await.unwrap();
    assert_eq!(f.s.me(f.a.clone()).await.unwrap().id,f.a.identity().id);
}

#[test]
fn management_scopes_require_complete_unique_sets_and_old_requests_default_to_no_management() {
    for value in ["collection:manage", "collection:read collection:manage",
        "collection:write collection:manage", "collection:read collection:write collection:manage collection:manage",
        "collection:read collection:write  collection:manage", "collection:read collection:write COLLECTION:MANAGE"] {
        assert_eq!(policy::permissions(value).err().unwrap().code,"invalid_scope","{value}");
    }
    assert_eq!(policy::permissions("collection:manage collection:write collection:read").unwrap(),(true,true));
    let verifier=crypto::random_token().unwrap();
    let old=serde_json::to_value(request(true,&verifier)).unwrap();
    assert!(old.get("manage").is_none());
    let decoded: Authorization=serde_json::from_value(old.clone()).unwrap();
    // Match the exact pre-management pending/code shape, including its strict
    // unknown-field policy. New legacy approvals must remain readable there.
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct LegacyAuthorization {
        client: String, redirect: String, resource: String, write: bool,
        challenge: String, state: Option<String>,
    }
    let legacy:LegacyAuthorization=serde_json::from_value(old).unwrap();
    assert_eq!((legacy.client,legacy.redirect,legacy.resource,legacy.write,legacy.challenge,legacy.state),
        (decoded.client.clone(),decoded.redirect.clone(),decoded.resource.clone(),decoded.write,decoded.challenge.clone(),decoded.state.clone()));
    let mut management=decoded.clone(); management.manage=true;
    let stored=serde_json::to_value(management).unwrap();
    assert_eq!(stored["manage"],true);
    assert!(serde_json::from_value::<LegacyAuthorization>(stored).is_err());
    assert!(decoded.write);
    assert!(!decoded.manage);
    assert_eq!(Access::Manage.scopes(),&["collection:read","collection:write"]);
    assert!(!Access::Manage.permits(true,false));
    assert!(!Access::Manage.permits(false,true));
    assert!(Access::Manage.permits(true,true));
}

#[tokio::test]
async fn management_requires_fresh_consent_survives_rotation_and_rechecks_exact_approval() {
    let f=Fixture::new().await;
    for write in [false,true] {
        let (_,old)=f.tokens(write).await;
        let access=old["access_token"].as_str().unwrap();
        assert_eq!(f.s.mcp_authority(access,Access::Manage).await.err().unwrap().code,"insufficient_scope");
        let mut refresh=refresh_request(old["refresh_token"].as_str().unwrap());
        refresh.insert("scope".into(),policy::MANAGE.into());
        assert_eq!(f.s.oauth_token(refresh).await.err().unwrap().code,"invalid_scope");
        // Failed scope expansion leaves the original refresh usable and unchanged.
        let rotated=serde_json::to_value(f.s.oauth_token(refresh_request(old["refresh_token"].as_str().unwrap())).await.unwrap()).unwrap();
        assert_eq!(rotated["scope"],scopes(write));
        assert_eq!(f.s.mcp_authority(rotated["access_token"].as_str().unwrap(),Access::Manage).await.err().unwrap().code,"insufficient_scope");
        let verifier=crypto::random_token().unwrap();
        let pending=f.pending(write,&verifier).await;
        f.s.oauth_consent_read(f.a.clone(),&pending).await.unwrap();
        assert_eq!(f.s.oauth_consent_decide(f.a.clone(),&pending,"manage").await.err().unwrap().code,"invalid_request");
        // A forged decision consumes nothing: a permitted decision still works.
        f.s.oauth_consent_decide(f.a.clone(),&pending,"read").await.unwrap();
    }
    for decision in ["read","read_write","manage"] {
        let verifier=crypto::random_token().unwrap();
        let mut req=request(true,&verifier);
        req.manage=true;
        let pending=f.s.oauth_begin(req).await.unwrap();
        let handle=pending.split_once("#request=").unwrap().1;
        let consent=f.s.oauth_consent_read(f.a.clone(),handle).await.unwrap();
        assert_eq!(consent.access_options,vec!["read","read_write"]);
        let redirect=f.s.oauth_consent_decide(f.a.clone(),handle,decision).await.unwrap();
        assert!(f.s.oauth_consent_decide(f.a.clone(),handle,"manage").await.is_err());
        let callback=url::Url::parse(&redirect).unwrap();
        let code=callback.query_pairs().find(|(k,_)|k=="code").unwrap().1.into_owned();
        let tokens=serde_json::to_value(f.s.oauth_token(exchange(&code,&verifier)).await.unwrap()).unwrap();
        assert_eq!(tokens["scope"],granted_scopes(decision!="read",decision=="manage"));
        let a=f.s.mcp_authority(tokens["access_token"].as_str().unwrap(),false).await.unwrap();
        let listing=f.s.oauth_grants(f.a.clone()).await.unwrap();
        assert_eq!(listing.grants.iter().find(|g|g.id==a.grant_id()).unwrap().access,decision);
        if decision!="manage" { assert!(!a.can_manage()); continue; }
        let a=a.require(Access::Manage).unwrap();
        f.s.mcp_recheck(a.clone(),true).await.unwrap();
        let mut refresh=refresh_request(tokens["refresh_token"].as_str().unwrap());
        refresh.insert("scope".into(),policy::MANAGE.into());
        let rotated=serde_json::to_value(f.s.oauth_token(refresh).await.unwrap()).unwrap();
        assert_eq!(rotated["scope"],policy::MANAGE);
        f.s.mcp_authority(rotated["access_token"].as_str().unwrap(),Access::Manage).await.unwrap();
        // A changed scope record must invalidate the captured authority at both
        // read release and write commit rechecks, even if the bearer is live.
        let grant=a.grant_id().to_owned();
        f.s.metadata.run(move |c| { c.execute("DELETE FROM oauth_management WHERE grant_id=?1",[grant])?; Ok(()) }).await.unwrap();
        for write in [false,true] {
            assert_eq!(f.s.mcp_recheck(a.clone(),write).await.err().unwrap().code,"invalid_token");
        }
        assert_eq!(f.s.mcp_authority(rotated["access_token"].as_str().unwrap(),Access::Manage).await.err().unwrap().code,"insufficient_scope");
    }
}

#[tokio::test]
async fn management_authorizer_uses_complete_transport_and_hosted_scope_challenges() {
    use crate::mcp_transport::{Authorizer,AuthorizationRequest};
    let f=Fixture::new().await;
    let (_,tokens)=f.tokens(true).await;
    let bridge=crate::mcp_service::McpService::new(f.s.clone());
    let mut headers=axum::http::HeaderMap::new();
    headers.insert("authorization",format!("Bearer {}",tokens["access_token"].as_str().unwrap()).parse().unwrap());
    // Exercise the authorization seam without registering an unavailable tool.
    let denied=bridge.authorize(AuthorizationRequest {headers:&headers,required:Access::Manage,rpc_id:None,tool_name:None}).await.err().unwrap();
    assert_eq!(denied.status(),403);
    let challenge=denied.headers()["www-authenticate"].to_str().unwrap();
    assert!(challenge.contains(&format!("scope=\"{}\"",policy::BOTH)));
    assert!(challenge.contains("insufficient_scope"));
    assert!(challenge.contains("error_description=\"Reconnect Meguri and choose Read + Write\""));
    let id=serde_json::json!(17);
    let denied=bridge.authorize(AuthorizationRequest {headers:&headers,required:Access::Manage,rpc_id:Some(&id),tool_name:Some("generated_management_requirement")}).await.err().unwrap();
    assert_eq!(denied.status(),200);
    let body=axum::body::to_bytes(denied.into_body(),4096).await.unwrap();
    let value:Value=serde_json::from_slice(&body).unwrap();
    assert_eq!(value["result"]["isError"],true);
    assert!(value["result"]["_meta"]["mcp/www_authenticate"][0].as_str().unwrap().contains(&format!("scope=\"{}\"",policy::BOTH)));
    assert!(value["result"]["_meta"]["mcp/www_authenticate"][0].as_str().unwrap().contains("error_description=\"Reconnect Meguri and choose Read + Write\""));
    assert_eq!(value["result"]["content"][0]["text"],"Reconnect Meguri and choose Read + Write");
}

/// The path of every existing volume: a real store with the old constraint.
#[cfg(feature="test-hooks")]
#[tokio::test]
async fn an_existing_store_loses_the_grant_limit_atomically_and_keeps_its_connections() {
    let f=Fixture::new().await;
    let (_,tokens)=f.tokens(true).await;
    let read=|c: &Connection| -> Result<String> { Ok(c.query_row("SELECT (SELECT group_concat(id||created_at||expires_at||revoked) FROM oauth_grants)||(SELECT count(*) FROM oauth_tokens)||(SELECT count(*) FROM oauth_codes)||(SELECT count(*) FROM oauth_management)",[],|r|r.get(0))?) };
    let limited=|c: &Connection| -> Result<bool> { Ok(c.query_row("SELECT instr(sql,'created_at+2592000')>0 FROM sqlite_schema WHERE name='oauth_grants'",[],|r|r.get(0))?) };
    let before=f.s.metadata.run(move |c| {
        c.pragma_update(None,"foreign_keys",false)?;
        c.execute_batch("PRAGMA writable_schema=ON;
            UPDATE sqlite_schema SET sql=replace(sql,'CHECK(expires_at>created_at)','CHECK(expires_at>created_at AND expires_at<=created_at+2592000)') WHERE name='oauth_grants';
            PRAGMA writable_schema=RESET;")?;
        c.pragma_update(None,"foreign_keys",true)?;
        assert!(limited(c)?);
        read(c)
    }).await.unwrap();
    let root=f.s.metadata.owner();
    assert!(crate::test_hooks::storage_failure("oauth_grant_limit_before_commit",||root.upgrade_oauth()).is_err());
    let c=crate::storage::open(root.database(),false).unwrap();
    assert!(limited(&c).unwrap());assert_eq!(read(&c).unwrap(),before);
    root.upgrade_oauth().unwrap();
    assert!(!limited(&c).unwrap());assert_eq!(read(&c).unwrap(),before);
    drop(c);root.check_initialized().unwrap();
    // The old connection goes on and can now be extended past its first month.
    assert!(f.s.mcp_authority(tokens["access_token"].as_str().unwrap(),true).await.is_ok());
    f.s.metadata.run(|c| {c.execute("UPDATE oauth_grants SET created_at=created_at-29*86400,expires_at=expires_at-29*86400",[])?;Ok(())}).await.unwrap();
    assert!(f.s.oauth_token(refresh_request(tokens["refresh_token"].as_str().unwrap())).await.is_ok());
}

#[tokio::test]
async fn management_upgrade_keeps_legacy_grant_rows_and_pre_management_pending_requests() {
    let f=Fixture::new().await;
    let (_,tokens)=f.tokens(true).await;
    let verifier=crypto::random_token().unwrap();
    let pending=f.pending(true,&verifier).await;
    let hash=crypto::bearer(&pending).unwrap();
    let before=f.s.metadata.run(move |c| {
        c.execute_batch("DROP TABLE oauth_preview_media; DROP TABLE oauth_management; DROP TABLE oauth_permissions_v2")?;
        let serialized:String=c.query_row("SELECT request FROM oauth_pending WHERE hash=?1",[hash.as_slice()],|r|r.get(0))?;
        let mut old:Value=serde_json::from_str(&serialized).unwrap();
        old.as_object_mut().unwrap().remove("manage");
        c.execute("UPDATE oauth_pending SET request=?2 WHERE hash=?1",params![hash.as_slice(),old.to_string()])?;
        let row:(String,String,i64,i64,i64)=c.query_row("SELECT id,client,write_scope,created_at,expires_at FROM oauth_grants",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
        Ok(row)
    }).await.unwrap();
    let root=f.s.metadata.owner();
    root.upgrade_oauth().unwrap(); root.upgrade_oauth().unwrap();
    let after=f.s.metadata.run(|c| {
        assert_eq!(c.query_row::<i64,_,_>("SELECT count(*) FROM oauth_management",[],|r|r.get(0))?,0);
        assert_eq!(c.query_row::<i64,_,_>("SELECT count(*) FROM oauth_permissions_v2",[],|r|r.get(0))?,0);
        let row:(String,String,i64,i64,i64)=c.query_row("SELECT id,client,write_scope,created_at,expires_at FROM oauth_grants",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
        Ok(row)
    }).await.unwrap();
    assert_eq!(before,after);
    let consent=f.s.oauth_consent_read(f.a.clone(),&pending).await.unwrap();
    assert_eq!(consent.access_options,vec!["read","read_write"]);
    assert_eq!(f.s.oauth_consent_decide(f.a.clone(),&pending,"manage").await.err().unwrap().code,"invalid_request");
    assert!(f.s.mcp_authority(tokens["access_token"].as_str().unwrap(),Access::Write).await.is_ok());
    assert_eq!(f.s.mcp_authority(tokens["access_token"].as_str().unwrap(),Access::Manage).await.err().unwrap().code,"insufficient_scope");
}

#[test]
fn consent_rejects_unavailable_domains_and_strictly_validates_approval_fields() {
    for flag in ["allow_review","allow_media","allow_backups"] {
        for value in [json!(true),json!("true"),Value::Null,json!(1)] {
            let mut input=json!({"request":"generated","decision":"manage"});
            input[flag]=value.clone();
            assert!(serde_json::from_value::<DecisionRequest>(input).is_err());
        }
        let mut input=json!({"request":"generated","decision":"read"});
        input[flag]=json!(false);
        assert!(serde_json::from_value::<DecisionRequest>(input).is_ok());
    }
    for input in [r#"{"request":"generated","decision":"read","decision":"manage"}"#,
        r#"{"request":"generated","request":"other","decision":"read"}"#,
        r#"{"request":"generated","decision":true}"#,
        r#"{"request":"generated","decision":"read","allow_review":false,"allow_review":false}"#] {
        assert!(serde_json::from_str::<DecisionRequest>(input).is_err());
    }
}
