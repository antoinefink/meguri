// SPDX-License-Identifier: MIT
//! Generated .test identities only. No metadata, callback or file URL is fetched.
use super::*;

const ID: &str = "https://generated-client.example.test/client.json";
const CALLBACK: &str = "https://generated-client.example.test/callback";
const NAME: &str = "Generated operator client";
fn config_json(id: &str, redirect: &str, name: &str) -> String {
    json!({"reviewed":true,"clients":[{"id":id,"redirect":redirect,"name":name}]}).to_string()
}
fn config() -> Config {
    Config::new(ORIGIN,"127.0.0.1:0".parse().unwrap()).unwrap()
        .with_operator_clients(&config_json(ID,CALLBACK,NAME)).unwrap()
}
fn authorization(s: &Service, verifier: &str) -> Authorization {
    let mut p = params(&[("response_type","code"),("client_id",ID),("redirect_uri",CALLBACK),
        ("resource",&format!("{ORIGIN}/mcp")),("scope",policy::MANAGE),
        ("code_challenge_method","S256"),("code_challenge",&policy::verifier(verifier).unwrap())]);
    p.insert("state".into(),"opaque generated state".into());
    s.oauth_authorization(&p).unwrap()
}
async fn pending(f: &Fixture, verifier: &str) -> String {
    f.s.oauth_begin(authorization(&f.s,verifier)).await.unwrap()
        .split_once("#request=").unwrap().1.to_owned()
}
async fn code(f: &Fixture, verifier: &str) -> String {
    let h = pending(f,verifier).await;
    let preview = f.s.oauth_consent_preview(&h).await.unwrap();
    assert_eq!(preview.client_name,NAME);
    let consent = f.s.oauth_consent_read(f.a.clone(),&h).await.unwrap();
    assert_eq!(consent.client_name,NAME);
    assert_eq!(consent.redirect_host,"generated-client.example.test");
    let redirect = f.s.oauth_consent_decide(f.a.clone(),&h,"manage").await.unwrap();
    let parsed = url::Url::parse(&redirect).unwrap();
    assert!(redirect.starts_with(&format!("{CALLBACK}?")));
    let q: BTreeMap<_,_> = parsed.query_pairs().into_owned().collect();
    assert_eq!(q["state"],"opaque generated state");
    assert_eq!(q["iss"],ORIGIN);
    q["code"].clone()
}
fn operator_exchange(code: &str, verifier: &str) -> BTreeMap<String,String> {
    let mut p = exchange(code,verifier);
    p.insert("client_id".into(),ID.into());
    p
}
async fn tokens(f: &Fixture, verifier: &str) -> Value {
    let code = code(f,verifier).await;
    serde_json::to_value(f.s.oauth_token(operator_exchange(&code,verifier)).await.unwrap()).unwrap()
}
async fn restart(f: Fixture, config: Config) -> Result<Fixture> {
    let Fixture { _temp, s, a, session } = f;
    drop(s);
    let root = DataRoot::acquire(&_temp.path().join("owner"),false)?;
    let s = Service::open(root,config).await?;
    Ok(Fixture { _temp,s,a,session })
}

#[test]
fn operator_configuration_is_strict_bounded_and_cannot_shadow_builtins() {
    let base = || Config::new(ORIGIN,"127.0.0.1:0".parse().unwrap()).unwrap();
    assert!(base().operator_clients().is_empty());
    let valid = config_json(ID,CALLBACK,NAME);
    assert!(base().with_operator_clients(&valid).is_ok());
    let malformed = ["", "null", "[]", "{}", r#"{"reviewed":true,"clients":[],"reviewed":true}"#,
        r#"{"reviewed":1,"clients":[]}"#, r#"{"reviewed":"true","clients":[]}"#];
    for input in malformed {
        let e = base().with_operator_clients(input).err().unwrap();
        assert_eq!(e,Error::field("mcp_clients"));
    }
    for bad in ["http://generated.example.test/callback", "https://generated.example.test/callback*",
        "https://user@generated.example.test/callback", "https://@generated.example.test/callback",
        "https://generated.example.test/callback#fragment", "https://generated.example.test/callback?query=1",
        "https://generated.example.test:443/callback", "https://GENERATED.example.test/callback",
        "https://generated.example.test/x/../callback", "https://generated.example.test/%63allback",
        "https://127.0.0.1/callback", "https://generated.example.test./callback", "file:///generated",
        "https://chatgpt.com/another-callback", "https://claude.ai/another-callback"] {
        for input in [config_json(ID,bad,NAME),config_json(bad,CALLBACK,NAME)] {
            assert_eq!(base().with_operator_clients(&input).err().unwrap(),Error::field("mcp_clients"));
        }
    }
    for name in ["", " ChatGPT", "ChatGPT", "claude", "Generated\nclient", "<script>"] {
        assert!(base().with_operator_clients(&config_json(ID,CALLBACK,name)).is_err());
    }
    let original: Value = serde_json::from_str(&valid).unwrap();
    for (field,value) in [("reviewed",json!(false)),("clients",json!([])),("extra",json!(true))] {
        let mut v = original.clone(); v[field] = value;
        assert!(base().with_operator_clients(&v.to_string()).is_err());
    }
    for (field,value) in [("direct_files",json!(true)),("name",json!(false)),("redirect",json!([CALLBACK]))] {
        let mut v = original.clone(); v["clients"][0][field] = value;
        assert!(base().with_operator_clients(&v.to_string()).is_err());
    }
    let duplicate = valid.replace(&format!("\"id\":\"{ID}\""),&format!("\"id\":\"{ID}\",\"id\":\"{ID}\""));
    assert!(base().with_operator_clients(&duplicate).is_err());
    for field in ["id","redirect","name"] {
        let mut second = json!({"id":"https://second.example.test/id","redirect":"https://second.example.test/callback","name":"Second generated client"});
        second[field] = original["clients"][0][field].clone();
        let mut v = original.clone(); v["clients"].as_array_mut().unwrap().push(second);
        assert!(base().with_operator_clients(&v.to_string()).is_err());
    }
    let mut cross = original.clone();
    cross["clients"].as_array_mut().unwrap().push(json!({"id":CALLBACK,"redirect":"https://second.example.test/callback","name":"Second generated client"}));
    assert!(base().with_operator_clients(&cross.to_string()).is_err());
    let too_many = json!({"reviewed":true,"clients":(0..9).map(|i|json!({"id":format!("https://client{i}.example.test/id"),"redirect":format!("https://client{i}.example.test/callback"),"name":format!("Client {i}")})).collect::<Vec<_>>()});
    assert!(base().with_operator_clients(&too_many.to_string()).is_err());
    assert!(base().with_operator_clients(&" ".repeat(40*1024+1)).is_err());
}

#[tokio::test]
async fn operator_client_binds_code_refresh_scope_list_revoke_and_no_direct_files() {
    let f = Fixture::configured(config()).await;
    let verifier = crypto::random_token().unwrap();
    let c = code(&f,&verifier).await;
    let mut wrong = operator_exchange(&c,&verifier);
    wrong.insert("client_id".into(),CLIENT.into());
    assert_eq!(f.s.oauth_token(wrong).await.err().unwrap().code,"invalid_grant");
    let mut wrong = operator_exchange(&c,&verifier);
    wrong.insert("redirect_uri".into(),format!("{CALLBACK}/"));
    assert_eq!(f.s.oauth_token(wrong).await.err().unwrap().code,"invalid_grant");
    let t = serde_json::to_value(f.s.oauth_token(operator_exchange(&c,&verifier)).await.unwrap()).unwrap();
    assert_eq!(t["scope"],policy::MANAGE);
    let authority = f.s.mcp_authority(t["access_token"].as_str().unwrap(),Access::Manage).await.unwrap();
    assert!(!direct_file_client(&authority));
    let mut wrong = refresh_request(t["refresh_token"].as_str().unwrap());
    wrong.insert("client_id".into(),CLIENT.into());
    assert_eq!(f.s.oauth_token(wrong).await.err().unwrap().code,"invalid_grant");
    let mut refresh = refresh_request(t["refresh_token"].as_str().unwrap());
    refresh.insert("client_id".into(),ID.into());
    let rotated = serde_json::to_value(f.s.oauth_token(refresh).await.unwrap()).unwrap();
    assert_eq!(rotated["scope"],policy::MANAGE);
    let list = f.s.oauth_grants(f.a.clone()).await.unwrap();
    assert_eq!(list.grants.len(),1);
    assert_eq!(list.grants[0].client_name,NAME);
    f.s.oauth_revoke(f.a.clone(),list.grants[0].id.clone()).await.unwrap();
    assert!(f.s.oauth_grants(f.a.clone()).await.unwrap().grants.is_empty());
    assert!(f.s.mcp_recheck(authority.clone(),true).await.is_err());
    f.s.metadata.run(move |c| {
        assert_eq!(check_upload_binding(c,&authority).err().unwrap().code,"capability_invalid");
        Ok(())
    }).await.unwrap();
    assert!(f.s.oauth_token(refresh_request(rotated["refresh_token"].as_str().unwrap())).await.is_err());
}

#[tokio::test]
async fn operator_requests_require_exact_live_allowlist_and_bindings() {
    let f = Fixture::configured(config()).await;
    let verifier = crypto::random_token().unwrap();
    for (field,bad) in [("client_id","https://generated-client.example.test/client.json/"),
        ("client_id","https://generated-client.example.test.evil/client.json"),
        ("redirect_uri","https://generated-client.example.test/callback/"),
        ("redirect_uri","https://generated-client.example.test/callback#fragment"),
        ("redirect_uri","https://user@generated-client.example.test/callback"),
        ("resource","https://other.example.test/mcp"),
        ("scope","collection:manage"), ("code_challenge_method","plain")] {
        let good = authorization(&f.s,&verifier);
        let mut p = params(&[("response_type","code"),("client_id",ID),("redirect_uri",CALLBACK),
            ("resource",&good.resource),("scope",policy::MANAGE),("code_challenge_method","S256"),("code_challenge",&good.challenge)]);
        p.insert(field.into(),bad.into());
        assert!(f.s.oauth_authorization(&p).is_err());
    }
    let disabled = Fixture::new().await;
    assert!(disabled.s.oauth_client(ID).is_err());
    let forged = authorization(&f.s,&verifier);
    assert_eq!(disabled.s.oauth_begin(forged).await.err().unwrap().code,"invalid_client");
    // Both built-ins keep their original binding and capabilities.
    assert!(client(CLIENT).unwrap().direct_files);
    let claude = client("https://claude.ai/oauth/mcp-oauth-client-metadata").unwrap();
    assert_eq!(claude.redirect,"https://claude.ai/api/mcp/auth_callback");
    assert!(!claude.direct_files);
}

#[tokio::test]
async fn operator_restart_keeps_an_unchanged_client_and_removal_ends_it_for_good() {
    let mut f = Fixture::configured(config()).await;
    let verifier = crypto::random_token().unwrap();
    let (_, builtin) = f.tokens(true).await;
    let t = tokens(&f,&verifier).await;
    let access = t["access_token"].as_str().unwrap();
    let before = f.s.mcp_authority(access,true).await.unwrap();
    let unused_code = code(&f,&verifier).await;
    let waiting = pending(&f,&verifier).await;
    // The same registration beside a new client: everything goes on.
    let second = Config::new(ORIGIN,"127.0.0.1:0".parse().unwrap()).unwrap().with_operator_clients(&json!({"reviewed":true,"clients":[
        {"id":"https://second.example.test/id","redirect":"https://second.example.test/callback","name":"Second generated client"},
        {"id":ID,"redirect":CALLBACK,"name":NAME}]}).to_string()).unwrap();
    f = restart(f,second).await.unwrap();
    f.s.mcp_recheck(before.clone(),true).await.unwrap();
    assert!(f.s.mcp_authority(access,Access::Manage).await.is_ok());
    assert_eq!(f.s.oauth_consent_preview(&waiting).await.unwrap().client_name,NAME);
    assert!(f.s.oauth_token(operator_exchange(&unused_code,&verifier)).await.is_ok());
    let refreshed = serde_json::to_value(f.s.oauth_token(refresh_request(t["refresh_token"].as_str().unwrap())).await.unwrap()).unwrap();
    let (access,refresh) = (refreshed["access_token"].as_str().unwrap(),refreshed["refresh_token"].as_str().unwrap());
    let unused_code = code(&f,&verifier).await;
    // Removal ends grants, codes, pending requests and derived handles.
    f = restart(f,Config::new(ORIGIN,"127.0.0.1:0".parse().unwrap()).unwrap()).await.unwrap();
    assert!(f.s.oauth_client(ID).is_err());
    assert!(f.s.oauth_consent_preview(&waiting).await.is_err());
    assert!(f.s.oauth_consent_read(f.a.clone(),&waiting).await.is_err());
    assert!(f.s.mcp_authority(access,false).await.is_err());
    assert!(f.s.api_authority(access,Access::Read).await.is_err());
    assert!(f.s.mcp_recheck(before.clone(),true).await.is_err());
    f.s.metadata.run(move |c| { assert!(check_upload_binding(c,&before).is_err()); Ok(()) }).await.unwrap();
    assert!(f.s.mcp_authority(builtin["access_token"].as_str().unwrap(),true).await.is_ok());
    assert!(f.s.oauth_grants(f.a.clone()).await.unwrap().grants.iter().all(|g|g.client_name!=NAME));
    // Registering the exact identity again allows fresh consent only.
    f = restart(f,config()).await.unwrap();
    assert!(f.s.mcp_authority(access,false).await.is_err());
    assert!(f.s.oauth_token(refresh_request(refresh)).await.is_err());
    assert!(f.s.oauth_token(operator_exchange(&unused_code,&verifier)).await.is_err());
    let fresh = tokens(&f,&verifier).await;
    let access = fresh["access_token"].as_str().unwrap();
    assert!(f.s.mcp_authority(access,Access::Manage).await.is_ok());
    let list = f.s.oauth_grants(f.a.clone()).await.unwrap();
    assert_eq!(list.grants.iter().filter(|g|g.client_name==NAME).count(),1);
    // A revoked connection stays revoked across a restart, too.
    let id = list.grants.iter().find(|g|g.client_name==NAME).unwrap().id.clone();
    f.s.oauth_revoke(f.a.clone(),id).await.unwrap();
    f = restart(f,config()).await.unwrap();
    assert!(f.s.mcp_authority(access,false).await.is_err());
    assert!(f.s.oauth_token(refresh_request(fresh["refresh_token"].as_str().unwrap())).await.is_err());
    f.s.metadata.run(|c| {
        assert_eq!(c.query_row::<i64,_,_>("SELECT count(*) FROM oauth_operator_clients",[],|r|r.get(0))?,2);
        validate(c)
    }).await.unwrap();
}

#[tokio::test]
async fn operator_identity_changes_fail_closed_and_fresh_id_is_required_for_rotation() {
    for (redirect,name) in [("https://generated-client.example.test/new-callback",NAME),(CALLBACK,"Changed generated name")] {
        let f = Fixture::configured(config()).await;
        let changed = Config::new(ORIGIN,"127.0.0.1:0".parse().unwrap()).unwrap()
            .with_operator_clients(&config_json(ID,redirect,name)).unwrap();
        assert_eq!(restart(f,changed).await.err().unwrap(),Error::field("mcp_clients"));
    }
    let f = Fixture::configured(config()).await;
    let verifier = crypto::random_token().unwrap();
    let old = tokens(&f,&verifier).await;
    let next_id = "https://generated-client.example.test/v2-client.json";
    let next_redirect = "https://generated-client.example.test/v2-callback";
    let rotated = Config::new(ORIGIN,"127.0.0.1:0".parse().unwrap()).unwrap()
        .with_operator_clients(&config_json(next_id,next_redirect,NAME)).unwrap();
    let f = restart(f,rotated).await.unwrap();
    assert!(f.s.oauth_client(ID).is_err());
    assert_eq!(f.s.oauth_client(next_id).unwrap().redirect,next_redirect);
    assert!(f.s.mcp_authority(old["access_token"].as_str().unwrap(),false).await.is_err());
    assert!(f.s.oauth_token(refresh_request(old["refresh_token"].as_str().unwrap())).await.is_err());
    assert!(f.s.oauth_grants(f.a.clone()).await.unwrap().grants.is_empty());
}

#[tokio::test]
async fn operator_history_is_bounded_and_invalid_restored_bindings_fail_closed() {
    let f = Fixture::configured(config()).await;
    f.s.metadata.run(|c| {
        c.execute("UPDATE oauth_operator_clients SET redirect=?1 WHERE id=?2",
            params!["https://user@generated-client.example.test/callback",ID])?;
        assert_eq!(validate(c).err().unwrap().code,"storage_unavailable");
        Ok(())
    }).await.unwrap();
    assert_eq!(restart(f,config()).await.err().unwrap().code,"storage_unavailable");
    let f = Fixture::configured(config()).await;
    f.s.metadata.run(|c| {
        for i in 1..crate::config::operator_clients::MAX_HISTORY {
            c.execute("INSERT INTO oauth_operator_clients(id,redirect,name) VALUES(?1,?2,?3)",
                params![format!("https://history{i}.example.test/id"),format!("https://history{i}.example.test/callback"),format!("History {i}")])?;
        }
        validate(c)
    }).await.unwrap();
    let fresh = Config::new(ORIGIN,"127.0.0.1:0".parse().unwrap()).unwrap()
        .with_operator_clients(&config_json("https://fresh.example.test/id","https://fresh.example.test/callback","Fresh generated client")).unwrap();
    assert!(restart(f,fresh).await.is_err());
}
