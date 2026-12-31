// SPDX-License-Identifier: MIT
use super::*;

fn decision(handle: &str, choice: &str, version: Option<u8>) -> DecisionRequest {
    let mut body = json!({"request":handle,"decision":choice});
    if let Some(version) = version { body["permission_version"] = json!(version); }
    serde_json::from_value(body).unwrap()
}
fn callback_code(redirect: &str) -> String {
    url::Url::parse(redirect).unwrap().query_pairs().find(|(k,_)| k == "code").unwrap().1.into_owned()
}
async fn approve(f: &Fixture, requested_write: bool, choice: &str, version: Option<u8>) -> (String,String,Value) {
    let verifier = crypto::random_token().unwrap();
    let handle = f.pending(requested_write,&verifier).await;
    f.s.oauth_consent_read(f.a.clone(),&handle).await.unwrap();
    let redirect = f.s.oauth_consent_decide_request(f.a.clone(),decision(&handle,choice,version)).await.unwrap();
    let code = callback_code(&redirect);
    let tokens = serde_json::to_value(f.s.oauth_token(exchange(&code,&verifier)).await.unwrap()).unwrap();
    (code,verifier,tokens)
}

#[test]
fn permission_version_requires_an_explicit_integer_two() {
    for version in [Value::Null,json!(false),json!(true),json!("2"),json!([]),json!({}),json!(0),json!(1),json!(3),json!(-1),json!(256),json!(2.0)] {
        assert!(serde_json::from_value::<DecisionRequest>(json!({"request":"generated","decision":"read","permission_version":version})).is_err());
    }
    assert_eq!(decision("generated","read",None).permission_version,None);
    assert_eq!(decision("generated","read",Some(2)).permission_version,Some(2));
    assert!(serde_json::from_str::<DecisionRequest>(r#"{"request":"generated","decision":"read","permission_version":2,"permission_version":2}"#).is_err());
}

#[tokio::test]
async fn native_consent_offers_only_versioned_read_and_write_and_rejects_legacy_approvals() {
    let f = Fixture::new().await;
    for scope in [READ,policy::BOTH,policy::MANAGE] {
        let verifier = crypto::random_token().unwrap();
        let mut req = request(scope != READ,&verifier);
        req.manage = scope == policy::MANAGE;
        req.media_offered = req.manage;
        let handle = f.s.oauth_begin(req).await.unwrap().split_once("#request=").unwrap().1.to_owned();
        let consent = serde_json::to_value(f.s.oauth_consent_read(f.a.clone(),&handle).await.unwrap()).unwrap();
        assert_eq!(consent["permission_version"],2);
        assert_eq!(consent["access_options"],if scope == READ {json!(["read"])} else {json!(["read","read_write"])});
        assert!(consent.get("allow_media").is_none());
        for version in [None,Some(2)] {
            for choice in ["manage","invalid"] {
                assert_eq!(f.s.oauth_consent_decide_request(f.a.clone(),decision(&handle,choice,version)).await.err().unwrap().code,"invalid_request");
            }
            if scope == READ {
                assert_eq!(f.s.oauth_consent_decide_request(f.a.clone(),decision(&handle,"read_write",version)).await.err().unwrap().code,"invalid_request");
            }
        }
        // Invalid choices leave the bound request available for explicit denial.
        let redirect = f.s.oauth_consent_decide_request(f.a.clone(),decision(&handle,"deny",Some(2))).await.unwrap();
        assert!(redirect.contains("error=access_denied"));
        assert!(f.s.oauth_consent_read(f.a.clone(),&handle).await.is_err());
    }
    assert!(f.s.oauth_grants(f.a.clone()).await.unwrap().grants.is_empty());
}

#[tokio::test]
async fn only_explicit_v2_consent_enables_preview_and_write_management_through_refresh() {
    let f = Fixture::new().await;
    for version in [None,Some(2)] {
        for (requested_write,choice) in [(false,"read"),(true,"read"),(true,"read_write")] {
            let (code,_,tokens) = approve(&f,requested_write,choice,version).await;
            let write = choice == "read_write";
            let v2 = version == Some(2);
            assert_eq!(tokens["scope"],scopes(write));
            let access = tokens["access_token"].as_str().unwrap();
            let a = f.s.mcp_authority(access,Access::Read).await.unwrap();
            assert_eq!(a.can_write(),write);
            assert_eq!(a.can_manage(),write && v2);
            assert_eq!(a.can_preview_media(),v2);
            assert_eq!(f.s.mcp_authority(access,Access::Manage).await.is_ok(),write && v2);
            assert_eq!(f.s.mcp_authority(access,Access::Write).await.is_ok(),write);
            let grants = serde_json::to_value(f.s.oauth_grants(f.a.clone()).await.unwrap()).unwrap();
            let grant = grants["grants"].as_array().unwrap().iter().find(|g| g["id"] == a.grant_id()).unwrap();
            assert_eq!(grant["access"],choice);
            assert_eq!(grant.get("permission_version").cloned(),if v2 {Some(json!(2))} else {None});
            assert!(grant.get("allow_media").is_none());
            let hash = crypto::bearer(&code).unwrap();
            let id = a.grant_id().to_owned();
            f.s.metadata.run(move |c| {
                let json: String = c.query_row("SELECT request FROM oauth_codes WHERE hash=?1",[hash.as_slice()],|r|r.get(0))?;
                let stored: Value = serde_json::from_str(&json).unwrap();
                assert_eq!(stored.get("permissions_v2").cloned(),if v2 {Some(json!(true))} else {None});
                for field in ["manage","media_offered","allow_media"] { assert!(stored.get(field).is_none()); }
                assert_eq!(c.query_row::<bool,_,_>("SELECT EXISTS(SELECT 1 FROM oauth_permissions_v2 WHERE grant_id=?1)",[&id],|r|r.get(0))?,v2);
                assert!(!c.query_row::<bool,_,_>("SELECT EXISTS(SELECT 1 FROM oauth_management WHERE grant_id=?1)",[&id],|r|r.get(0))?);
                validate(c)
            }).await.unwrap();
            let mut expansion = refresh_request(tokens["refresh_token"].as_str().unwrap());
            expansion.insert("scope".into(),policy::MANAGE.into());
            assert_eq!(f.s.oauth_token(expansion).await.err().unwrap().code,"invalid_scope");
            let mut refresh = refresh_request(tokens["refresh_token"].as_str().unwrap());
            refresh.insert("scope".into(),scopes(write).into());
            let rotated = serde_json::to_value(f.s.oauth_token(refresh).await.unwrap()).unwrap();
            assert_eq!(rotated["scope"],scopes(write));
            let current = f.s.mcp_authority(rotated["access_token"].as_str().unwrap(),Access::Read).await.unwrap();
            assert_eq!((current.can_write(),current.can_manage(),current.can_preview_media()),(write,write && v2,v2));
            f.s.mcp_recheck(a,false).await.unwrap();
        }
    }
}

#[tokio::test]
async fn v2_membership_is_rechecked_for_both_read_and_write() {
    let f = Fixture::new().await;
    for choice in ["read","read_write"] {
        let (_,_,tokens) = approve(&f,true,choice,Some(2)).await;
        let a = f.s.mcp_authority(tokens["access_token"].as_str().unwrap(),Access::Read).await.unwrap();
        let id = a.grant_id().to_owned();
        f.s.metadata.run(move |c| { c.execute("DELETE FROM oauth_permissions_v2 WHERE grant_id=?1",[id])?; Ok(()) }).await.unwrap();
        for write in [false,true] {
            assert_eq!(f.s.mcp_recheck(a.clone(),write).await.err().unwrap().code,"invalid_token");
        }
        let current = f.s.mcp_authority(tokens["access_token"].as_str().unwrap(),Access::Read).await.unwrap();
        assert!(!current.can_manage());
        assert!(!current.can_preview_media());
    }
}

#[tokio::test]
async fn pre_upgrade_codes_and_refresh_keep_legacy_rights_without_v2_proof() {
    let f = Fixture::new().await;
    let mut codes = Vec::new();
    for (write,manage) in [(false,false),(true,false),(true,true)] {
        let verifier = crypto::random_token().unwrap();
        let mut req = request(write,&verifier);
        req.manage = manage;
        req.media_offered = manage;
        let handle = f.s.oauth_begin(req).await.unwrap().split_once("#request=").unwrap().1.to_owned();
        f.s.oauth_consent_read(f.a.clone(),&handle).await.unwrap();
        let choice = if manage {"manage"} else if write {"read_write"} else {"read"};
        let redirect = f.s.oauth_consent_decide_media(f.a.clone(),&handle,choice,manage).await.unwrap();
        codes.push((callback_code(&redirect),verifier,write,manage));
    }
    f.s.metadata.run(|c| {
        c.execute_batch("DROP TABLE oauth_permissions_v2")?;
        validate(c)
    }).await.unwrap();
    let root = f.s.metadata.owner();
    root.upgrade_oauth().unwrap();
    root.upgrade_oauth().unwrap();
    for (code,verifier,write,manage) in codes {
        let tokens = serde_json::to_value(f.s.oauth_token(exchange(&code,&verifier)).await.unwrap()).unwrap();
        let rotated = serde_json::to_value(f.s.oauth_token(refresh_request(tokens["refresh_token"].as_str().unwrap())).await.unwrap()).unwrap();
        for tokens in [tokens,rotated] {
            assert_eq!(tokens["scope"],granted_scopes(write,manage));
            let a = f.s.mcp_authority(tokens["access_token"].as_str().unwrap(),Access::Read).await.unwrap();
            assert_eq!((a.can_write(),a.can_manage(),a.can_preview_media()),(write,manage,manage));
            assert!(!a.permissions_v2);
        }
    }
    f.s.metadata.run(|c| {
        assert_eq!(c.query_row::<i64,_,_>("SELECT count(*) FROM oauth_permissions_v2",[],|r|r.get(0))?,0);
        validate(c)
    }).await.unwrap();
}

#[tokio::test]
async fn legacy_requested_scope_does_not_infer_v2_from_write() {
    let f = Fixture::new().await;
    for version in [None,Some(2)] {
        let verifier = crypto::random_token().unwrap();
        let mut req = request(true,&verifier);
        req.manage = true;
        req.media_offered = true;
        let handle = f.s.oauth_begin(req).await.unwrap().split_once("#request=").unwrap().1.to_owned();
        f.s.oauth_consent_read(f.a.clone(),&handle).await.unwrap();
        let redirect = f.s.oauth_consent_decide_request(f.a.clone(),decision(&handle,"read_write",version)).await.unwrap();
        let tokens = serde_json::to_value(f.s.oauth_token(exchange(&callback_code(&redirect),&verifier)).await.unwrap()).unwrap();
        assert_eq!(tokens["scope"],policy::BOTH);
        let a = f.s.mcp_authority(tokens["access_token"].as_str().unwrap(),Access::Write).await.unwrap();
        assert_eq!(a.can_manage(),version == Some(2));
        assert_eq!(a.can_preview_media(),version == Some(2));
        f.s.metadata.run(|c| {
            assert_eq!(c.query_row::<i64,_,_>("SELECT count(*) FROM oauth_management",[],|r|r.get(0))?,0);
            assert_eq!(c.query_row::<i64,_,_>("SELECT count(*) FROM oauth_preview_media",[],|r|r.get(0))?,0);
            validate(c)
        }).await.unwrap();
    }
}

#[tokio::test]
async fn v2_refresh_moves_the_expiry_and_an_expired_grant_loses_its_proof() {
    let f = Fixture::new().await;
    let (_,_,tokens) = approve(&f,true,"read_write",Some(2)).await;
    let a = f.s.mcp_authority(tokens["access_token"].as_str().unwrap(),Access::Manage).await.unwrap();
    let id = a.grant_id().to_owned();
    f.s.metadata.run({ let id=id.clone(); move |c| {
        c.execute("UPDATE oauth_grants SET expires_at=?2+60 WHERE id=?1",params![id,now()])?;
        Ok(())
    }}).await.unwrap();
    let rotated = serde_json::to_value(f.s.oauth_token(refresh_request(tokens["refresh_token"].as_str().unwrap())).await.unwrap()).unwrap();
    f.s.metadata.run({ let id=id.clone(); move |c| {
        assert!(c.query_row::<i64,_,_>("SELECT expires_at FROM oauth_grants WHERE id=?1",[&id],|r|r.get(0))?>now()+FAMILY_SECONDS-60);
        c.execute("UPDATE oauth_grants SET created_at=?2-2592000,expires_at=?2 WHERE id=?1",params![id,now()])?;
        Ok(())
    }}).await.unwrap();
    assert!(f.s.mcp_recheck(a,false).await.is_err());
    assert!(f.s.oauth_token(refresh_request(rotated["refresh_token"].as_str().unwrap())).await.is_err());
    f.s.metadata.run(move |c| {
        let tx = c.transaction()?;
        prune(&tx)?;
        assert!(!tx.query_row::<bool,_,_>("SELECT EXISTS(SELECT 1 FROM oauth_permissions_v2 WHERE grant_id=?1)",[id],|r|r.get(0))?);
        tx.commit()?;
        Ok(())
    }).await.unwrap();
}

#[tokio::test]
async fn v2_proof_is_retired_by_replay_revocation_and_account_lifecycle() {
    let f = Fixture::new().await;
    for cause in ["code_replay","refresh_replay","revoke","account"] {
        let (code,verifier,tokens) = approve(&f,true,"read_write",Some(2)).await;
        let a = f.s.mcp_authority(tokens["access_token"].as_str().unwrap(),Access::Manage).await.unwrap();
        let refresh = tokens["refresh_token"].as_str().unwrap();
        match cause {
            "code_replay" => { assert_eq!(f.s.oauth_token(exchange(&code,&verifier)).await.err().unwrap().code,"invalid_grant"); }
            "refresh_replay" => {
                f.s.oauth_token(refresh_request(refresh)).await.unwrap();
                assert_eq!(f.s.oauth_token(refresh_request(refresh)).await.err().unwrap().code,"invalid_grant");
            }
            "revoke" => { f.s.oauth_revoke(f.a.clone(),a.grant_id().into()).await.unwrap(); }
            _ => {
                let id = a.account_id().to_owned();
                f.s.metadata.run(move |c| {
                    let tx = c.transaction()?;
                    revoke_account(&tx,&id)?;
                    tx.commit()?;
                    Ok(())
                }).await.unwrap();
            }
        }
        assert!(f.s.mcp_recheck(a.clone(),false).await.is_err());
        assert!(f.s.oauth_token(refresh_request(refresh)).await.is_err());
        let id = a.grant_id().to_owned();
        f.s.metadata.run(move |c| {
            assert!(!c.query_row::<bool,_,_>("SELECT EXISTS(SELECT 1 FROM oauth_permissions_v2 WHERE grant_id=?1)",[&id],|r|r.get(0))?);
            Ok(())
        }).await.unwrap();
    }
}

#[tokio::test]
async fn v2_validation_rejects_pending_proof_mixed_codes_and_unbound_or_mixed_grants() {
    let f = Fixture::new().await;
    let verifier = crypto::random_token().unwrap();
    let handle = f.pending(true,&verifier).await;
    let hash = crypto::bearer(&handle).unwrap();
    f.s.metadata.run(move |c| {
        let original: String = c.query_row("SELECT request FROM oauth_pending WHERE hash=?1",[hash.as_slice()],|r|r.get(0))?;
        let mut stored: Value = serde_json::from_str(&original).unwrap();
        stored["permissions_v2"] = json!(true);
        c.execute("UPDATE oauth_pending SET request=?2 WHERE hash=?1",params![hash.as_slice(),stored.to_string()])?;
        assert_eq!(validate(c).err().unwrap().code,"storage_unavailable");
        c.execute("UPDATE oauth_pending SET request=?2 WHERE hash=?1",params![hash.as_slice(),original])?;
        validate(c)
    }).await.unwrap();
    let (code,_,tokens) = approve(&f,true,"read_write",Some(2)).await;
    let a = f.s.mcp_authority(tokens["access_token"].as_str().unwrap(),Access::Manage).await.unwrap();
    let id = a.grant_id().to_owned();
    let hash = crypto::bearer(&code).unwrap();
    f.s.metadata.run(move |c| {
        let original: String = c.query_row("SELECT request FROM oauth_codes WHERE hash=?1",[hash.as_slice()],|r|r.get(0))?;
        for field in ["manage","media_offered","allow_media"] {
            let mut stored: Value = serde_json::from_str(&original).unwrap();
            stored[field] = json!(true);
            c.execute("UPDATE oauth_codes SET request=?2 WHERE hash=?1",params![hash.as_slice(),stored.to_string()])?;
            assert_eq!(validate(c).err().unwrap().code,"storage_unavailable");
        }
        c.execute("UPDATE oauth_codes SET request=?2 WHERE hash=?1",params![hash.as_slice(),original])?;
        c.execute("INSERT INTO oauth_management VALUES(?1)",[&id])?;
        assert_eq!(validate(c).err().unwrap().code,"storage_unavailable");
        c.execute("DELETE FROM oauth_management WHERE grant_id=?1",[&id])?;
        c.pragma_update(None,"foreign_keys",false)?;
        c.execute("INSERT INTO oauth_permissions_v2 VALUES('unbound')",[])?;
        c.pragma_update(None,"foreign_keys",true)?;
        assert_eq!(validate(c).err().unwrap().code,"storage_unavailable");
        c.execute("DELETE FROM oauth_permissions_v2 WHERE grant_id='unbound'",[])?;
        validate(c)
    }).await.unwrap();
}
