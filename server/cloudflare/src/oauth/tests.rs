// SPDX-License-Identifier: MIT
//! Pure metadata tests. The integrator runs these through MG; no host entropy,
//! clocks, network, filesystem or Wasm I/O is needed by these denial/replay paths.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
pub(super) const ORIGIN: &str = "https://worker.test";
pub(super) fn setup() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch("CREATE TABLE installation(id INTEGER PRIMARY KEY,closed INTEGER); INSERT INTO installation VALUES(1,0);
        CREATE TABLE buckets(name TEXT PRIMARY KEY,window INTEGER,count INTEGER);
        CREATE TABLE accounts(id TEXT PRIMARY KEY,generation INTEGER,epoch INTEGER,current TEXT,revision INTEGER,enabled INTEGER,username TEXT);
        INSERT INTO accounts VALUES('owner',1,1,'collection-generated',0,1,'fixture');").unwrap();
    c.execute_batch(include_str!("schema.sql")).unwrap();
    c.execute(
        "INSERT INTO cf_oauth_config VALUES(1,1,?1)",
        [[7u8; 32].as_slice()],
    )
    .unwrap();
    c
}
pub(super) fn secret(n: u8) -> String {
    URL_SAFE_NO_PAD.encode([n; 32])
}
pub(super) fn grant(c: &Connection, write: bool) {
    c.execute(
        "INSERT INTO cf_oauth_grants VALUES('grant','owner',1,1,?1,?2,?3,1,10000000,0)",
        params![
            "https://chatgpt.com/oauth/client.json",
            format!("{ORIGIN}/mcp"),
            write
        ],
    )
    .unwrap();
}
fn request() -> Authorization {
    Authorization {
        client: "https://chatgpt.com/oauth/client.json".into(),
        redirect: "https://chatgpt.com/connector_platform_oauth_redirect".into(),
        resource: format!("{ORIGIN}/mcp"),
        write: true,
        manage: false,
        challenge: policy::verifier(&secret(2)).unwrap(),
        state: Some("opaque+&=".into()),
    }
}
fn code_form() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("grant_type".into(), "authorization_code".into()),
        ("code".into(), secret(1)),
        ("client_id".into(), request().client),
        ("code_verifier".into(), secret(2)),
        ("resource".into(), format!("{ORIGIN}/mcp")),
    ])
}
#[test]
fn exact_policy_reuses_native_resource_scopes_and_duplicate_rejection() {
    assert!(resource(ORIGIN, "HTTPS://WORKER.TEST/mcp").is_ok());
    for value in [
        "https://worker.test:443/mcp",
        "https://worker.test/mcp?",
        "https://worker.test/a/../mcp",
        "https://worker.test/%6dcp",
    ] {
        assert!(resource(ORIGIN, value).is_err());
    }
    assert!(policy::scope("collection:write").is_err());
    assert!(form(b"resource=a&resource=b").is_err());
    assert!(form(b"state=%FF").is_err());
    let location = request().callback(ORIGIN, "code", "generated");
    let callback = url::Url::parse(&location).unwrap();
    let p: BTreeMap<_, _> = callback.query_pairs().into_owned().collect();
    assert_eq!(p.get("state").unwrap(), "opaque+&=");
    assert_eq!(p.get("iss").unwrap(), ORIGIN);
}
#[test]
fn valid_code_replay_commits_revocation_but_mismatched_replay_does_not() {
    let c = setup();
    grant(&c, true);
    c.execute(
        "INSERT INTO cf_oauth_codes VALUES(?1,'owner',1,1,?2,60000,'grant')",
        params![
            hash(&secret(1), "invalid_grant").unwrap(),
            serde_json::to_string(&request()).unwrap()
        ],
    )
    .unwrap();
    let mut wrong = code_form();
    wrong.insert("code_verifier".into(), secret(3));
    assert_eq!(
        tokens::exchange(&c, ORIGIN, wrong, 1000)
            .err()
            .unwrap()
            .code,
        "invalid_grant"
    );
    assert!(
        !c.query_row("SELECT revoked FROM cf_oauth_grants", [], |r| r
            .get::<_, bool>(0))
            .unwrap()
    );
    c.execute_batch("BEGIN").unwrap();
    let r = tokens::exchange(&c, ORIGIN, code_form(), 1000).unwrap();
    assert_eq!(r.status, 400);
    assert_eq!(
        serde_json::from_slice::<Value>(&r.body).unwrap()["error"],
        "invalid_grant"
    );
    c.execute_batch("COMMIT").unwrap();
    assert!(
        c.query_row("SELECT revoked FROM cf_oauth_grants", [], |r| r
            .get::<_, bool>(0))
            .unwrap()
    );
}
#[test]
fn refresh_replay_checks_client_and_resource_before_invalidating_family() {
    let c = setup();
    grant(&c, true);
    let token = secret(4);
    c.execute(
        "INSERT INTO cf_oauth_tokens VALUES(?1,'grant','refresh',1000000,1)",
        [hash(&token, "invalid_grant").unwrap()],
    )
    .unwrap();
    let mut p = BTreeMap::from([
        ("grant_type".into(), "refresh_token".into()),
        ("refresh_token".into(), token),
        ("resource".into(), format!("{ORIGIN}/mcp")),
        (
            "client_id".into(),
            "https://claude.ai/oauth/mcp-oauth-client-metadata".into(),
        ),
    ]);
    assert!(tokens::exchange(&c, ORIGIN, p.clone(), 1000).is_err());
    assert!(
        !c.query_row("SELECT revoked FROM cf_oauth_grants", [], |r| r
            .get::<_, bool>(0))
            .unwrap()
    );
    p.remove("client_id");
    assert_eq!(tokens::exchange(&c, ORIGIN, p, 1000).unwrap().status, 400);
    assert!(
        c.query_row("SELECT revoked FROM cf_oauth_grants", [], |r| r
            .get::<_, bool>(0))
            .unwrap()
    );
}
#[test]
fn access_rechecks_generation_epoch_revision_publication_and_revocation() {
    let c = setup();
    grant(&c, true);
    let token = secret(5);
    let digest = hash(&token, "invalid_token").unwrap();
    c.execute(
        "INSERT INTO cf_oauth_tokens VALUES(?1,'grant','access',1000000,0)",
        [&digest],
    )
    .unwrap();
    let a = resolve(&c, &digest, ORIGIN, 1000).unwrap();
    assert!(recheck(&c, &a, 1000, true).is_ok());
    c.execute("UPDATE accounts SET revision=1", []).unwrap();
    assert_eq!(recheck(&c, &a, 1000, true).err().unwrap().code, "conflict");
    c.execute(
        "UPDATE accounts SET revision=0,current='collection-other'",
        [],
    )
    .unwrap();
    assert_eq!(recheck(&c, &a, 1000, false).err().unwrap().code, "conflict");
    c.execute(
        "UPDATE accounts SET current='collection-generated',epoch=2",
        [],
    )
    .unwrap();
    assert_eq!(recheck(&c, &a, 1000, true).err().unwrap().code, "conflict");
    assert_eq!(resolve(&c, &digest, ORIGIN, 1000).unwrap().account.epoch, 2);
    c.execute("UPDATE accounts SET epoch=1,generation=2", [])
        .unwrap();
    assert!(resolve(&c, &digest, ORIGIN, 1000).is_err());
    c.execute("UPDATE accounts SET generation=1", []).unwrap();
    c.execute("UPDATE cf_oauth_grants SET revoked=1", [])
        .unwrap();
    assert!(resolve(&c, &digest, ORIGIN, 1000).is_err());
}
#[test]
fn pending_requires_same_live_session_and_decision_cannot_bind_it() {
    let c = setup();
    let a = current(&c, "owner", 1, 1).unwrap();
    let handle = secret(6);
    let digest = hash(&handle, "capability_invalid").unwrap();
    c.execute(
        "INSERT INTO cf_oauth_pending(hash,request,expires) VALUES(?1,?2,60000)",
        params![digest, serde_json::to_string(&request()).unwrap()],
    )
    .unwrap();
    let cookie = format!("__Host-meguri-session={}", secret(7));
    let other_cookie = format!("__Host-meguri-session={}", secret(8));
    track_session(&c, &a, &format!("__cf_bm=first; {cookie}"), 60000, 1000).unwrap();
    let mut req = web::Request {
        method: "POST".into(),
        path: "/api/mcp/authorization/decide".into(),
        query: String::new(),
        origin: ORIGIN.into(),
        headers: BTreeMap::from([
            ("origin".into(), ORIGIN.into()),
            ("content-type".into(), "application/json".into()),
            ("cookie".into(), format!("{cookie}; __cf_bm=second")),
        ]),
    };
    let decision = serde_json::to_vec(&json!({"request":handle,"decision":"deny"})).unwrap();
    assert_eq!(
        super::handle(&c, &req, &decision, Some(&a), 1000, "")
            .err()
            .unwrap()
            .code,
        "capability_invalid"
    );
    req.path = "/api/mcp/authorization/read".into();
    let read = serde_json::to_vec(&json!({"request":handle})).unwrap();
    assert_eq!(
        super::handle(&c, &req, &read, Some(&a), 1000, "")
            .unwrap()
            .status,
        200
    );
    track_session(&c, &a, &other_cookie, 60000, 1000).unwrap();
    req.path = "/api/mcp/authorization/decide".into();
    req.headers.insert("cookie".into(), other_cookie);
    assert_eq!(
        super::handle(&c, &req, &decision, Some(&a), 1000, "")
            .err()
            .unwrap()
            .code,
        "capability_invalid"
    );
    forget_session(&c, &format!("__cf_bm=third; {cookie}; auxiliary=rotated")).unwrap();
    assert_eq!(
        c.query_row("SELECT count(*) FROM cf_oauth_pending", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    req.path = "/api/mcp/authorization/preview".into();
    assert_eq!(
        super::handle(&c, &req, &read, None, 1000, "")
            .err()
            .unwrap()
            .code,
        "capability_invalid"
    );
}
#[test]
fn optional_service_is_private_and_disabling_never_resurrects_grants() {
    let c = setup();
    grant(&c, true);
    set_enabled(&c, false).unwrap();
    let req = web::Request {
        method: "GET".into(),
        path: "/.well-known/oauth-authorization-server".into(),
        query: String::new(),
        origin: ORIGIN.into(),
        headers: BTreeMap::new(),
    };
    assert_eq!(
        super::handle(&c, &req, &[], None, 1000, "").unwrap().status,
        404
    );
    set_enabled(&c, true).unwrap();
    assert!(
        c.query_row("SELECT revoked FROM cf_oauth_grants", [], |r| r
            .get::<_, bool>(0))
            .unwrap()
    );
}
#[test]
fn pkce_requires_s256_and_rejects_bad_verifiers_before_consuming_code() {
    // RFC 7636's public S256 test vector, independent of our token encoding.
    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    assert_eq!(
        policy::verifier(verifier).unwrap(),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
    let c = setup();
    c.execute(
        "INSERT INTO cf_oauth_codes VALUES(?1,'owner',1,1,?2,60000,NULL)",
        params![
            hash(&secret(1), "invalid_grant").unwrap(),
            serde_json::to_string(&request()).unwrap()
        ],
    )
    .unwrap();
    for value in [
        "short".to_owned(),
        "a".repeat(129),
        format!("{}!", "a".repeat(42)),
        secret(3),
    ] {
        let mut p = code_form();
        p.insert("code_verifier".into(), value);
        assert_eq!(
            tokens::exchange(&c, ORIGIN, p, 1000).err().unwrap().code,
            "invalid_grant"
        );
        assert!(
            c.query_row("SELECT grant_id IS NULL FROM cf_oauth_codes", [], |r| r
                .get::<_, bool>(0))
                .unwrap()
        );
    }
    let mut p = BTreeMap::from([
        ("response_type".into(), "code".into()),
        ("client_id".into(), request().client),
        ("redirect_uri".into(), request().redirect),
        ("resource".into(), request().resource),
        ("code_challenge_method".into(), "S256".into()),
        ("code_challenge".into(), request().challenge),
    ]);
    assert!(Authorization::parse(ORIGIN, &p).is_ok());
    p.insert("code_challenge_method".into(), "plain".into());
    assert!(Authorization::parse(ORIGIN, &p).is_err());
    p.insert("code_challenge_method".into(), "S256".into());
    p.insert("code_challenge".into(), "not-a-digest".into());
    assert!(Authorization::parse(ORIGIN, &p).is_err());
}
#[test]
fn session_binding_survives_auxiliary_cookie_rotation_and_rejects_duplicates() {
    let c = setup();
    let a = current(&c, "owner", 1, 1).unwrap();
    let cookie = format!("__Host-meguri-session={}", secret(9));
    let handle = secret(10);
    c.execute(
        "INSERT INTO cf_oauth_pending(hash,request,expires) VALUES(?1,?2,60000)",
        params![
            hash(&handle, "capability_invalid").unwrap(),
            serde_json::to_string(&request()).unwrap()
        ],
    )
    .unwrap();
    track_session(&c, &a, &format!("__cf_bm=one; {cookie}"), 60000, 1000).unwrap();
    let mut req = web::Request {
        method: "POST".into(),
        path: "/api/mcp/authorization/read".into(),
        query: String::new(),
        origin: ORIGIN.into(),
        headers: BTreeMap::from([
            ("origin".into(), ORIGIN.into()),
            ("content-type".into(), "application/json".into()),
            ("cookie".into(), format!("{cookie}; __cf_bm=two")),
        ]),
    };
    let body = serde_json::to_vec(&json!({"request":handle})).unwrap();
    assert_eq!(
        super::handle(&c, &req, &body, Some(&a), 1000, "")
            .unwrap()
            .status,
        200
    );
    let duplicate = format!("{cookie}; {cookie}");
    assert_eq!(
        track_session(&c, &a, &duplicate, 60000, 1000)
            .err()
            .unwrap()
            .code,
        "authentication_failed"
    );
    assert_eq!(
        forget_session(&c, &duplicate).err().unwrap().code,
        "authentication_failed"
    );
    req.headers.insert("cookie".into(), duplicate);
    assert_eq!(
        super::handle(&c, &req, &body, Some(&a), 1000, "")
            .err()
            .unwrap()
            .code,
        "authentication_failed"
    );
    track_session(
        &c,
        &a,
        &format!("other=changed; {cookie}; __cf_bm=three"),
        60000,
        1000,
    )
    .unwrap();
    assert_eq!(
        c.query_row("SELECT count(*) FROM cf_oauth_sessions", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    // Decision admission retires expired credentials before code quota checks.
    c.execute(
        "INSERT INTO cf_oauth_codes VALUES(?1,'owner',1,1,?2,1000,NULL)",
        params![
            hash(&secret(13), "invalid_grant").unwrap(),
            serde_json::to_string(&request()).unwrap()
        ],
    )
    .unwrap();
    req.path = "/api/mcp/authorization/decide".into();
    req.headers
        .insert("cookie".into(), format!("__cf_bm=four; {cookie}"));
    let decision = serde_json::to_vec(&json!({"request":handle,"decision":"deny"})).unwrap();
    assert_eq!(
        super::handle(&c, &req, &decision, Some(&a), 1000, "")
            .unwrap()
            .status,
        200
    );
    assert_eq!(
        c.query_row("SELECT count(*) FROM cf_oauth_codes", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    forget_session(&c, &format!("{cookie}; __cf_bm=five")).unwrap();
    assert_eq!(
        c.query_row("SELECT count(*) FROM cf_oauth_sessions", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}
#[test]
fn unauthenticated_protocol_errors_challenge_and_read_grants_allow_scope_step_up() {
    let c = setup();
    grant(&c, false);
    let stage = format!("stage-{}", secret(14));
    c.execute_batch("CREATE TABLE stages(id TEXT PRIMARY KEY,account TEXT,generation INTEGER,epoch INTEGER,expires INTEGER NOT NULL,route TEXT NOT NULL) WITHOUT ROWID;").unwrap();
    c.execute(
        "INSERT INTO stages(id,account,generation,epoch,expires,route) VALUES(?1,'owner',1,1,60000,'/mcp')",
        [&stage],
    )
    .unwrap();
    let access = secret(11);
    c.execute(
        "INSERT INTO cf_oauth_tokens VALUES(?1,'grant','access',1000000,0)",
        [hash(&access, "invalid_token").unwrap()],
    )
    .unwrap();
    let mut req = web::Request {
        method: "POST".into(),
        path: "/mcp".into(),
        query: String::new(),
        origin: ORIGIN.into(),
        headers: BTreeMap::from([("content-type".into(), "application/json".into())]),
    };
    for body in [
        b"{".as_slice(),
        br#"{"jsonrpc":"2.0","id":1,"method":"unknown"}"#,
        br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
    ] {
        let r = super::handle(&c, &req, body, None, 1000, "").unwrap();
        assert_eq!(r.status, 401);
        assert_eq!(
            r.headers["www-authenticate"],
            format!(
                "Bearer resource_metadata=\"{ORIGIN}/.well-known/oauth-protected-resource/mcp\", scope=\"collection:read collection:write\""
            )
        );
        req.headers
            .insert("authorization".into(), format!("Bearer {}", secret(12)));
        let r = super::handle(&c, &req, body, None, 1000, "").unwrap();
        assert_eq!(r.status, 401);
        assert_eq!(
            r.headers["www-authenticate"],
            format!(
                "Bearer resource_metadata=\"{ORIGIN}/.well-known/oauth-protected-resource/mcp\", scope=\"collection:read collection:write\", error=\"invalid_token\", error_description=\"Credential unavailable\""
            )
        );
        req.headers.remove("authorization");
    }
    let body=br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"prepare_media_upload","arguments":{}}}"#;
    assert!(mutation_target(&c, &req, body, 1000).unwrap().is_none());
    req.headers
        .insert("authorization".into(), format!("Bearer {access}"));
    assert!(mutation_target(&c, &req, body, 1000).unwrap().is_none());
    let r = super::handle(&c, &req, body, None, 1000, &stage).unwrap();
    assert_eq!(r.status, 200);
    assert!(
        String::from_utf8(r.body)
            .unwrap()
            .contains("insufficient_scope")
    );
    c.execute(
        "UPDATE cf_oauth_grants SET client='https://claude.ai/oauth/mcp-oauth-client-metadata'",
        [],
    )
    .unwrap();
    assert!(mutation_target(&c, &req, body, 1000).unwrap().is_none());
    let r = super::handle(&c, &req, body, None, 1000, &stage).unwrap();
    assert_eq!(r.status, 403);
    assert!(r.headers["www-authenticate"].contains("insufficient_scope"));
}

#[test]
fn management_migration_preserves_old_grants_and_refresh_cannot_expand_them() {
    let c = setup();
    grant(&c, true);
    // Model an existing installation with only the original write flag.
    c.execute_batch("DROP TABLE cf_oauth_management").unwrap();
    upgrade_management(&c).unwrap();
    upgrade_management(&c).unwrap();
    assert_eq!(
        c.query_row::<i64, _, _>("SELECT count(*) FROM cf_oauth_management", [], |r| r.get(0))
            .unwrap(),
        0
    );
    let access = hash(&secret(21), "invalid_token").unwrap();
    c.execute(
        "INSERT INTO cf_oauth_tokens VALUES(?1,'grant','access',1000000,0)",
        [&access],
    )
    .unwrap();
    let a = resolve(&c, &access, ORIGIN, 1000).unwrap();
    assert!(a.write);
    assert!(!a.manage);
    assert_eq!(
        recheck(&c, &a, 1000, transport::descriptors::Access::Manage)
            .err()
            .unwrap()
            .code,
        "insufficient_scope"
    );
    let refresh = secret(22);
    c.execute(
        "INSERT INTO cf_oauth_tokens VALUES(?1,'grant','refresh',1000000,0)",
        [hash(&refresh, "invalid_grant").unwrap()],
    )
    .unwrap();
    let parameters = BTreeMap::from([
        ("grant_type".into(), "refresh_token".into()),
        ("refresh_token".into(), refresh),
        ("resource".into(), format!("{ORIGIN}/mcp")),
        ("scope".into(), policy::MANAGE.into()),
    ]);
    assert_eq!(
        tokens::exchange(&c, ORIGIN, parameters, 1000)
            .err()
            .unwrap()
            .code,
        "invalid_scope"
    );
    assert_eq!(
        c.query_row::<i64, _, _>(
            "SELECT count(*) FROM cf_oauth_tokens WHERE consumed<>0",
            [],
            |r| r.get(0)
        )
        .unwrap(),
        0
    );
    assert!(recheck(&c, &a, 1000, true).is_ok());
}

#[test]
fn malformed_management_approval_without_write_cannot_authorize_management() {
    let c = setup();
    grant(&c, false);
    c.execute("INSERT INTO cf_oauth_management VALUES('grant')", [])
        .unwrap();
    let digest = hash(&secret(29), "invalid_token").unwrap();
    c.execute(
        "INSERT INTO cf_oauth_tokens VALUES(?1,'grant','access',1000000,0)",
        [&digest],
    )
    .unwrap();
    let a = resolve(&c, &digest, ORIGIN, 1000).unwrap();
    assert!(recheck(&c, &a, 1000, transport::descriptors::Access::Read).is_ok());
    for access in [
        transport::descriptors::Access::Write,
        transport::descriptors::Access::Manage,
    ] {
        assert_eq!(
            recheck(&c, &a, 1000, access).err().unwrap().code,
            "insufficient_scope"
        );
    }
}

#[test]
fn management_authority_rechecks_scope_record_publication_and_revocation() {
    let c = setup();
    grant(&c, true);
    c.execute("INSERT INTO cf_oauth_management VALUES('grant')", [])
        .unwrap();
    let digest = hash(&secret(23), "invalid_token").unwrap();
    c.execute(
        "INSERT INTO cf_oauth_tokens VALUES(?1,'grant','access',1000000,0)",
        [&digest],
    )
    .unwrap();
    let a = resolve(&c, &digest, ORIGIN, 1000).unwrap();
    let manage = transport::descriptors::Access::Manage;
    assert!(recheck(&c, &a, 1000, manage).is_ok());
    c.execute("UPDATE accounts SET revision=1", []).unwrap();
    assert_eq!(
        recheck(&c, &a, 1000, manage).err().unwrap().code,
        "conflict"
    );
    c.execute("UPDATE accounts SET revision=0", []).unwrap();
    c.execute("DELETE FROM cf_oauth_management", []).unwrap();
    assert_eq!(
        recheck(&c, &a, 1000, manage).err().unwrap().code,
        "invalid_token"
    );
    c.execute("INSERT INTO cf_oauth_management VALUES('grant')", [])
        .unwrap();
    revoke_grant(&c, "grant", "owner").unwrap();
    assert_eq!(
        recheck(&c, &a, 1000, manage).err().unwrap().code,
        "invalid_token"
    );
}

#[test]
fn unavailable_management_cannot_be_approved_from_an_existing_pending_request() {
    let c = setup();
    let a = current(&c, "owner", 1, 1).unwrap();
    let mut management = request();
    management.manage = true;
    let serialized = serde_json::to_string(&management).unwrap();
    assert!(
        serde_json::from_str::<Authorization>(&serialized)
            .unwrap()
            .manage
    );
    let handle = secret(25);
    c.execute(
        "INSERT INTO cf_oauth_pending(hash,request,expires) VALUES(?1,?2,60000)",
        params![hash(&handle, "capability_invalid").unwrap(), serialized],
    )
    .unwrap();
    let cookie = format!("__Host-meguri-session={}", secret(26));
    track_session(&c, &a, &cookie, 60000, 1000).unwrap();
    let mut req = web::Request {
        method: "POST".into(),
        path: "/api/mcp/authorization/read".into(),
        query: String::new(),
        origin: ORIGIN.into(),
        headers: BTreeMap::from([
            ("origin".into(), ORIGIN.into()),
            ("content-type".into(), "application/json".into()),
            ("cookie".into(), cookie),
        ]),
    };
    let response = super::handle(
        &c,
        &req,
        &serde_json::to_vec(&json!({"request":handle})).unwrap(),
        Some(&a),
        1000,
        "",
    )
    .unwrap();
    let view: Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!(
        view["data"]["access_options"],
        json!(["read", "read_write"])
    );
    for flag in ["allow_review", "allow_media", "allow_backups"] {
        assert!(view["data"].get(flag).is_none());
    }
    req.path = "/api/mcp/authorization/decide".into();
    let body = serde_json::to_vec(&json!({"request":handle,"decision":"manage"})).unwrap();
    assert_eq!(
        super::handle(&c, &req, &body, Some(&a), 1000, "")
            .err()
            .unwrap()
            .code,
        "invalid_request"
    );
    assert_eq!(
        c.query_row::<i64, _, _>("SELECT count(*) FROM cf_oauth_pending", [], |r| r.get(0))
            .unwrap(),
        1
    );
    for table in [
        "cf_oauth_codes",
        "cf_oauth_grants",
        "cf_oauth_tokens",
        "cf_oauth_management",
    ] {
        assert_eq!(
            c.query_row::<i64, _, _>(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .unwrap(),
            0
        );
    }
    let body = serde_json::to_vec(&json!({"request":handle,"decision":"deny"})).unwrap();
    assert_eq!(
        super::handle(&c, &req, &body, Some(&a), 1000, "")
            .unwrap()
            .status,
        200
    );
}

#[test]
fn management_code_replay_revokes_the_existing_approved_grant() {
    let c = setup();
    grant(&c, true);
    c.execute("INSERT INTO cf_oauth_management VALUES('grant')", [])
        .unwrap();
    let mut management = request();
    management.manage = true;
    c.execute(
        "INSERT INTO cf_oauth_codes VALUES(?1,'owner',1,1,?2,60000,'grant')",
        params![
            hash(&secret(1), "invalid_grant").unwrap(),
            serde_json::to_string(&management).unwrap()
        ],
    )
    .unwrap();
    let digest = hash(&secret(27), "invalid_token").unwrap();
    c.execute(
        "INSERT INTO cf_oauth_tokens VALUES(?1,'grant','access',1000000,0)",
        [&digest],
    )
    .unwrap();
    let original = resolve(&c, &digest, ORIGIN, 1000).unwrap();
    assert!(original.manage);
    let response = tokens::exchange(&c, ORIGIN, code_form(), 1000).unwrap();
    assert_eq!(response.status, 400);
    assert_eq!(
        serde_json::from_slice::<Value>(&response.body).unwrap()["error"],
        "invalid_grant"
    );
    assert_eq!(
        recheck(&c, &original, 1000, transport::descriptors::Access::Manage)
            .err()
            .unwrap()
            .code,
        "invalid_token"
    );
}

#[test]
fn account_erasure_removes_management_approvals_before_their_grants() {
    let c = setup();
    grant(&c, true);
    c.execute("INSERT INTO cf_oauth_management VALUES('grant')", [])
        .unwrap();
    c.execute("INSERT INTO cf_oauth_grants SELECT 'other-grant','other',generation,epoch,client,resource,write_scope,created,expires,revoked FROM cf_oauth_grants WHERE id='grant'",[]).unwrap();
    c.execute("INSERT INTO cf_oauth_management VALUES('other-grant')", [])
        .unwrap();
    c.execute(
        "INSERT INTO cf_oauth_tokens VALUES(?1,'grant','refresh',1000000,0)",
        [hash(&secret(28), "invalid_grant").unwrap()],
    )
    .unwrap();
    c.execute_batch(
        "CREATE TRIGGER require_management_cleanup BEFORE DELETE ON cf_oauth_grants
        WHEN EXISTS(SELECT 1 FROM cf_oauth_management WHERE grant_id=OLD.id)
        BEGIN SELECT RAISE(ABORT,'approval must be removed first'); END;",
    )
    .unwrap();
    erase_account(&c, "owner").unwrap();
    erase_account(&c, "owner").unwrap();
    assert_eq!(c.query_row::<i64,_,_>("SELECT count(*) FROM cf_oauth_management m LEFT JOIN cf_oauth_grants g ON m.grant_id=g.id WHERE g.id IS NULL",[],|r|r.get(0)).unwrap(),0);
    assert_eq!(
        c.query_row::<String, _, _>("SELECT grant_id FROM cf_oauth_management", [], |r| r.get(0))
            .unwrap(),
        "other-grant"
    );
    assert_eq!(
        c.query_row::<i64, _, _>("SELECT count(*) FROM cf_oauth_tokens", [], |r| r.get(0))
            .unwrap(),
        0
    );
}

#[test]
fn legacy_pending_and_code_encoding_omits_management() {
    let encoded = serde_json::to_value(request()).unwrap();
    assert!(encoded.get("manage").is_none());
    let decoded: Authorization = serde_json::from_value(encoded).unwrap();
    assert!(decoded.write);
    assert!(!decoded.manage);
    let mut manage = decoded;
    manage.manage = true;
    assert_eq!(serde_json::to_value(manage).unwrap()["manage"], true);
}

#[test]
fn token_admission_is_per_client_and_failed_attempts_do_not_refund_the_budget() {
    let c = setup();
    let mut req = web::Request::new(
        "POST".into(),
        "/oauth/token".into(),
        String::new(),
        ORIGIN.into(),
        BTreeMap::from([("meguri-client".into(), "192.0.2.1".into())]),
    );
    for _ in 0..120 {
        assert!(super::admission(&c, &req, 1000).unwrap().is_none());
        // Bad form/exchange work happens after admission. Its own savepoint
        // cannot roll back the committed accounting that precedes it.
        c.execute_batch(
            "SAVEPOINT rejected_exchange; ROLLBACK TO rejected_exchange; RELEASE rejected_exchange",
        )
        .unwrap();
    }
    let refused = super::admission(&c, &req, 1000).unwrap().unwrap();
    assert_eq!(refused.status, 429);
    assert_eq!(refused.headers["retry-after"], "60");
    req.headers
        .insert("meguri-client".into(), "192.0.2.2".into());
    assert!(super::admission(&c, &req, 1000).unwrap().is_none());
    assert_eq!(
        c.query_row(
            "SELECT count FROM buckets WHERE name='cf-oauth-token:installation'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        121
    );
    req.path = "/oauth/authorize".into();
    req.method = "GET".into();
    for _ in 0..60 {
        assert!(super::admission(&c, &req, 1000).unwrap().is_none());
    }
    assert!(super::admission(&c, &req, 1000).unwrap().is_some());
    req.headers
        .insert("meguri-client".into(), "192.0.2.3".into());
    assert!(super::admission(&c, &req, 1000).unwrap().is_none());
}
