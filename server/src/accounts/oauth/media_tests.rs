// SPDX-License-Identifier: MIT
use super::*;

fn managed(verifier: &str) -> Authorization {
    let mut request = request(true,verifier);
    request.manage = true;
    request.media_offered = true;
    request
}
async fn begin(f: &Fixture, request: Authorization) -> String {
    f.s.oauth_begin(request).await.unwrap().split_once("#request=").unwrap().1.to_owned()
}
async fn approve(f: &Fixture, request: Authorization, verifier: &str, media: bool) -> Value {
    let handle = begin(f,request).await;
    let read = f.s.oauth_consent_read(f.a.clone(),&handle).await.unwrap();
    assert_eq!(read.permission_version,2);
    let redirect = f.s.oauth_consent_decide_media(f.a.clone(),&handle,"manage",media).await.unwrap();
    let code = url::Url::parse(&redirect).unwrap().query_pairs().find(|(k,_)|k == "code").unwrap().1.into_owned();
    serde_json::to_value(f.s.oauth_token(exchange(&code,verifier)).await.unwrap()).unwrap()
}

#[tokio::test]
async fn media_requires_an_offered_management_approval_and_never_expands_old_grants() {
    let f = Fixture::new().await;
    for (requested, decision, offered) in [(false,"manage",false),(true,"read",true),(true,"read_write",true),(true,"deny",true),(true,"manage",false)] {
        let verifier = crypto::random_token().unwrap();
        let mut req = if requested { managed(&verifier) } else { request(true,&verifier) };
        req.media_offered = offered;
        let handle = begin(&f,req).await;
        let read = f.s.oauth_consent_read(f.a.clone(),&handle).await.unwrap();
        assert_eq!(read.access_options,vec!["read","read_write"]);
        assert_eq!(f.s.oauth_consent_decide_media(f.a.clone(),&handle,decision,true).await.err().unwrap().code,"invalid_request");
        // A refused opt-in consumes nothing and does not approve any domain.
        f.s.oauth_consent_decide(f.a.clone(),&handle,"deny").await.unwrap();
    }
    for approved in [false,true] {
        let verifier = crypto::random_token().unwrap();
        let tokens = approve(&f,managed(&verifier),&verifier,approved).await;
        let a = f.s.mcp_authority(tokens["access_token"].as_str().unwrap(),Access::Manage).await.unwrap();
        assert_eq!(a.can_preview_media(),approved);
        let rotated = serde_json::to_value(f.s.oauth_token(refresh_request(tokens["refresh_token"].as_str().unwrap())).await.unwrap()).unwrap();
        assert_eq!(f.s.mcp_authority(rotated["access_token"].as_str().unwrap(),Access::Read).await.unwrap().can_preview_media(),approved);
        let grants = f.s.oauth_grants(f.a.clone()).await.unwrap();
        let grant = grants.grants.iter().find(|g|g.id == a.grant_id()).unwrap();
        assert_eq!(grant.allow_media,approved);
        assert_eq!(grant.access,"manage");
        assert_eq!(grant.permission_version,None);
        if approved {
            let grant = a.grant_id().to_owned();
            f.s.metadata.run(move |c| { c.execute("DELETE FROM oauth_preview_media WHERE grant_id=?1",[grant])?; Ok(()) }).await.unwrap();
            assert_eq!(f.s.mcp_recheck(a.clone(),false).await.err().unwrap().code,"invalid_token");
            assert!(!f.s.mcp_authority(rotated["access_token"].as_str().unwrap(),Access::Read).await.unwrap().can_preview_media());
        }
    }
}

#[tokio::test]
async fn malformed_legacy_management_without_write_never_enables_media() {
    let f = Fixture::new().await;
    let verifier = crypto::random_token().unwrap();
    let tokens = approve(&f,managed(&verifier),&verifier,true).await;
    let token = tokens["access_token"].as_str().unwrap();
    let original = f.s.mcp_authority(token,Access::Manage).await.unwrap();
    let id = original.grant_id().to_owned();
    f.s.metadata.run(move |c| {
        c.execute("UPDATE oauth_grants SET write_scope=0 WHERE id=?1",[id])?;
        assert_eq!(validate(c).err().unwrap().code,"storage_unavailable");
        Ok(())
    }).await.unwrap();
    assert!(f.s.mcp_recheck(original,false).await.is_err());
    let current = f.s.mcp_authority(token,Access::Read).await.unwrap();
    assert!(!current.can_manage());
    assert!(!current.can_preview_media());
}

#[tokio::test]
async fn upgrade_preserves_pending_requests_and_codes_without_offering_media() {
    let f = Fixture::new().await;
    let verifier = crypto::random_token().unwrap();
    let mut legacy = managed(&verifier);
    legacy.media_offered = false;
    let handle = begin(&f,legacy.clone()).await;
    let coded = begin(&f,legacy).await;
    assert_eq!(f.s.oauth_consent_read(f.a.clone(),&coded).await.unwrap().permission_version,2);
    let redirect = f.s.oauth_consent_decide(f.a.clone(),&coded,"manage").await.unwrap();
    let old_code = url::Url::parse(&redirect).unwrap().query_pairs().find(|(k,_)|k == "code").unwrap().1.into_owned();
    let root = f.s.metadata.owner();
    f.s.metadata.run(|c| { c.execute_batch("DROP TABLE oauth_preview_media")?; Ok(()) }).await.unwrap();
    root.upgrade_oauth().unwrap(); root.upgrade_oauth().unwrap();
    let old = serde_json::to_value(f.s.oauth_token(exchange(&old_code,&verifier)).await.unwrap()).unwrap();
    assert!(!f.s.mcp_authority(old["access_token"].as_str().unwrap(),Access::Manage).await.unwrap().can_preview_media());
    assert_eq!(f.s.oauth_consent_read(f.a.clone(),&handle).await.unwrap().permission_version,2);
    assert_eq!(f.s.oauth_consent_decide_media(f.a.clone(),&handle,"manage",true).await.err().unwrap().code,"invalid_request");
    let redirect = f.s.oauth_consent_decide(f.a.clone(),&handle,"manage").await.unwrap();
    let code = url::Url::parse(&redirect).unwrap().query_pairs().find(|(k,_)|k == "code").unwrap().1.into_owned();
    let tokens = serde_json::to_value(f.s.oauth_token(exchange(&code,&verifier)).await.unwrap()).unwrap();
    assert!(!f.s.mcp_authority(tokens["access_token"].as_str().unwrap(),Access::Manage).await.unwrap().can_preview_media());
    f.s.metadata.run(|c| validate(c)).await.unwrap();
}

#[tokio::test]
async fn media_storage_validation_rejects_unbound_approval_and_pending_approval_bits() {
    let f = Fixture::new().await;
    let verifier = crypto::random_token().unwrap();
    let handle = begin(&f,managed(&verifier)).await;
    let hash = crypto::bearer(&handle).unwrap();
    f.s.metadata.run(move |c| {
        validate(c)?;
        let json: String = c.query_row("SELECT request FROM oauth_pending WHERE hash=?1",[hash.as_slice()],|r|r.get(0))?;
        let mut forged: Value = serde_json::from_str(&json).unwrap();
        forged["allow_media"] = json!(true);
        c.execute("UPDATE oauth_pending SET request=?2 WHERE hash=?1",params![hash.as_slice(),forged.to_string()])?;
        assert_eq!(validate(c).err().unwrap().code,"storage_unavailable");
        c.execute("DELETE FROM oauth_pending WHERE hash=?1",[hash.as_slice()])?;
        c.pragma_update(None,"foreign_keys",false)?;
        c.execute("INSERT INTO oauth_preview_media VALUES('unbound')",[])?;
        c.pragma_update(None,"foreign_keys",true)?;
        assert_eq!(validate(c).err().unwrap().code,"storage_unavailable");
        c.execute("DELETE FROM oauth_preview_media WHERE grant_id='unbound'",[])?;
        validate(c)
    }).await.unwrap();
}
