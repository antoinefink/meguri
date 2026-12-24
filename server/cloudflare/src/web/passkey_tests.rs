// SPDX-License-Identifier: MIT
//! W13 flows through the real prepare/finish pair, with a software
//! authenticator. Claims that create an account need real host files: their
//! success is covered by the workerd suite.
use super::tests::{CAP, MEMBER, NOW, OWNER, SESSION, SITE, cap, db, error, req};
use super::*;
use crate::{login, passkey, signature};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use std::sync::OnceLock;

const PASSWORD: &str = "correct synthetic password";
const MEMBER_SESSION: &str = "BAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQ";
const MINUTE: i64 = 60_000;

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}
type Sign = Box<dyn Fn(&[u8]) -> Vec<u8>>;
struct Authenticator {
    credential: [u8; 32],
    point: [u8; 65],
    sign: Sign,
}
impl Authenticator {
    fn new() -> Self {
        let (point, sign) = signature::test_key();
        Self {
            credential: files::random(),
            point,
            sign: Box::new(sign),
        }
    }
    fn client(kind: &str, options: &Value) -> Vec<u8> {
        json!({"type":kind,"challenge":options["challenge"],"origin":SITE,"crossOrigin":false})
            .to_string()
            .into_bytes()
    }
    fn data(options: &Value, flags: u8, counter: u32) -> Vec<u8> {
        let rp = options["rp_id"].as_str().unwrap();
        [
            &credential::digest(rp.as_bytes())[..],
            &[flags],
            &counter.to_be_bytes(),
        ]
        .concat()
    }
    fn create(&self, options: &Value, name: &str) -> Value {
        let data = [
            &Self::data(options, 0x5d, 0)[..],
            &[0; 16],
            &[0, 32],
            &self.credential,
            &[0xa5, 1, 2, 3, 0x26, 0x20, 1, 0x21, 0x58, 0x20],
            &self.point[1..33],
            &[0x22, 0x58, 0x20],
            &self.point[33..],
        ]
        .concat();
        json!({"name":name,"client_data":b64(&Self::client("webauthn.create", options)),
            "authenticator_data":b64(&data),"transports":["internal","hybrid"]})
    }
    fn get(&self, options: &Value, account: &str, counter: u32) -> Value {
        let client = Self::client("webauthn.get", options);
        let data = Self::data(options, 0x1d, counter);
        let signature = (self.sign)(&[&data[..], &credential::digest(&client)].concat());
        json!({"id":b64(&self.credential),"client_data":b64(&client),
            "authenticator_data":b64(&data),"signature":b64(&signature),"user_handle":account})
    }
}

fn phc() -> &'static str {
    static PHC: OnceLock<String> = OnceLock::new();
    PHC.get_or_init(|| credential::hash_with_salt(PASSWORD, &[7; 16]).unwrap())
}
/// Both accounts with a real password and one old, unproved session each.
fn accounts_db() -> Connection {
    let db = db();
    db.execute("UPDATE accounts SET password=?1", [phc()])
        .unwrap();
    db.execute(
        "INSERT INTO web_sessions VALUES(?1,?2,1,?3,?4,0)",
        params![
            credential::bearer(MEMBER_SESSION).unwrap().as_slice(),
            MEMBER,
            NOW + YEAR,
            NOW
        ],
    )
    .unwrap();
    db
}
fn request(path: &str, session: &str) -> Request {
    let mut r = req(
        if path == "/api/me/security" {
            "GET"
        } else {
            "POST"
        },
        path,
    );
    r.headers
        .insert("cookie".into(), format!("{COOKIE}={session}"));
    r
}
fn begin(db: &Connection, session: &str, path: &str, body: &Value, now: i64) -> Result<Step> {
    let body = if path == "/api/me/security" {
        String::new()
    } else {
        body.to_string()
    };
    prepare(db, &request(path, session), body.as_bytes(), CAP, now)
}
fn proof(step: Result<Step>) -> Proof {
    match step.unwrap() {
        Step::Pending(proof) => proof,
        Step::Done(r) => panic!("done: {}", String::from_utf8_lossy(&r.body)),
    }
}
fn call(
    db: &Connection,
    session: &str,
    path: &str,
    body: &Value,
    now: i64,
) -> Result<(Response, Value)> {
    let response = match begin(db, session, path, body, now)? {
        Step::Done(r) => r,
        Step::Pending(proof) => finish(db, proof, now)?,
    };
    let value: Value = serde_json::from_slice(&response.body).unwrap();
    Ok((response, value["data"].clone()))
}
fn ok(db: &Connection, session: &str, path: &str, body: &Value, now: i64) -> Value {
    call(db, session, path, body, now).unwrap().1
}
fn verify(db: &Connection, session: &str, now: i64) {
    ok(
        db,
        session,
        "/api/me/verify",
        &json!({"password":PASSWORD}),
        now,
    );
}
fn add_passkey(db: &Connection, session: &str, name: &str, now: i64) -> (Authenticator, String) {
    let key = Authenticator::new();
    let options = ok(db, session, "/api/me/passkeys/options", &json!({}), now);
    let (response, added) = call(
        db,
        session,
        "/api/me/passkeys",
        &key.create(&options, name),
        now,
    )
    .unwrap();
    assert_eq!(response.status, 201);
    (key, added["id"].as_str().unwrap().into())
}
fn login_options(db: &Connection, now: i64) -> Value {
    ok(db, "", "/api/passkeys/login/options", &json!({}), now)
}
fn sign_in(db: &Connection, key: &Authenticator, account: &str, now: i64) -> Result<String> {
    let assertion = key.get(&login_options(db, now), account, 0);
    let (response, identity) = call(db, "", "/api/passkeys/login", &assertion, now)?;
    assert_eq!(identity["id"], account);
    let cookie = response.headers["set-cookie"].split(';').next().unwrap();
    Ok(cookie.split_once('=').unwrap().1.to_owned())
}
fn number(db: &Connection, sql: &str) -> i64 {
    db.query_row(sql, [], |r| r.get(0)).unwrap()
}
fn host_key(db: &Connection, username: &str, password: &str, now: i64) -> Result<Vec<u8>> {
    let proof = host_key_proof(db, username, password, now)?;
    authority::complete(db, proof, now)
}
fn host_key_proof(
    db: &Connection,
    username: &str,
    password: &str,
    now: i64,
) -> Result<authority::Proof> {
    let login: login::Login = serde_json::from_value(json!({"u":username,"p":password})).unwrap();
    authority::prepare_login(db, login, now)
}
/// The owner's only method becomes the returned passkey; every session ends.
fn make_passwordless(db: &Connection, now: i64) -> (Authenticator, String) {
    verify(db, SESSION, now);
    let (key, _) = add_passkey(db, SESSION, "Only", now);
    ok(db, SESSION, "/api/me/password/remove", &json!({}), now);
    let session = sign_in(db, &key, OWNER, now).unwrap();
    (key, session)
}

#[test]
fn a_verified_session_manages_passkeys_that_then_sign_in() {
    let db = accounts_db();
    let security = ok(&db, SESSION, "/api/me/security", &json!({}), NOW);
    assert_eq!(
        security,
        json!({"account_id":OWNER,"password":true,"passkeys":[],"verified_until":null})
    );
    for (path, body) in [
        ("/api/me/passkeys/options", json!({})),
        ("/api/me/password/remove", json!({})),
        ("/api/me/app-code", json!({})),
        ("/api/me/sign-out-everywhere", json!({})),
        (
            "/api/me/password/set",
            json!({"new_password":"another synthetic password"}),
        ),
    ] {
        error(
            call(&db, SESSION, path, &body, NOW),
            "verification_required",
        );
        error(call(&db, CAP, path, &body, NOW), "authentication_failed");
    }
    let wrong = json!({"password":"wrong synthetic password"});
    error(
        call(&db, SESSION, "/api/me/verify", &wrong, NOW),
        "proof_rejected",
    );
    error(
        call(&db, CAP, "/api/me/verify", &wrong, NOW),
        "authentication_failed",
    );
    let right = json!({"password":PASSWORD});
    let until = ok(&db, SESSION, "/api/me/verify", &right, NOW);
    assert_eq!(
        until["verified_until"],
        crate::timestamp(NOW + 10 * MINUTE).unwrap()
    );
    let (laptop, id) = add_passkey(&db, SESSION, "  Laptop ", NOW);
    let options = ok(&db, SESSION, "/api/me/passkeys/options", &json!({}), NOW);
    assert_eq!(
        options["exclude"],
        json!([{"id":b64(&laptop.credential),"transports":["hybrid","internal"]}])
    );
    assert_eq!(
        (&options["user_id"], &options["username"], &options["rp_id"]),
        (&json!(OWNER), &json!("owner"), &json!("worker.test"))
    );
    error(
        call(
            &db,
            SESSION,
            "/api/me/passkeys",
            &laptop.create(&options, "Again"),
            NOW,
        ),
        "passkey_exists",
    );
    let rename = format!("/api/me/passkeys/{id}/rename");
    let renamed = ok(&db, SESSION, &rename, &json!({"name":"Work"}), NOW);
    assert_eq!(renamed["name"], "Work");
    let bad = call(&db, SESSION, &rename, &json!({"name":" "}), NOW)
        .err()
        .unwrap();
    assert_eq!((bad.code, bad.field), ("validation_failed", Some("name")));
    let body: Value = serde_json::from_slice(&Response::error(bad).body).unwrap();
    assert_eq!(body["error"]["field"], "name");

    let later = NOW + 5_000;
    let session = sign_in(&db, &laptop, OWNER, later).unwrap();
    let security = ok(&db, &session, "/api/me/security", &json!({}), later);
    assert_eq!(
        security["passkeys"],
        json!([{"id":id,"name":"Work","created_at":crate::timestamp(NOW).unwrap(),
            "last_used_at":crate::timestamp(later).unwrap(),"synced":true,"usable":true}])
    );
    // Signing in is a verification; reading and renewing never extend it.
    let until = crate::timestamp(later + 10 * MINUTE).unwrap();
    assert_eq!(security["verified_until"], until);
    let mut me = request("/api/me", &session);
    me.method = "GET".into();
    for now in [later + MINUTE, later + 9 * MINUTE] {
        prepare(&db, &me, b"", "", now).unwrap();
        let security = ok(&db, &session, "/api/me/security", &json!({}), now);
        assert_eq!(security["verified_until"], until);
    }
    let end = later + 10 * MINUTE;
    let security = ok(&db, &session, "/api/me/security", &json!({}), end);
    assert_eq!(security["verified_until"], Value::Null);
    error(
        call(&db, &session, "/api/me/app-code", &json!({}), end),
        "verification_required",
    );
}

#[test]
fn passkey_limit_and_account_member_are_enforced() {
    let db = accounts_db();
    verify(&db, SESSION, NOW);
    let options = ok(&db, SESSION, "/api/me/passkeys/options", &json!({}), NOW);
    let mut claim = Authenticator::new().create(&options, "Key");
    claim["account_id"] = json!(OWNER);
    error(
        call(&db, SESSION, "/api/me/passkeys", &claim, NOW),
        "invalid_request",
    );
    for n in 0..19 {
        db.execute(
            "INSERT INTO web_passkeys VALUES(?1,?2,'other.example',?3,x'',0,0,'','Key',?4,NULL)",
            params![format!("id-{n}"), OWNER, [n as u8; 16].as_slice(), NOW],
        )
        .unwrap();
    }
    add_passkey(&db, SESSION, "Twentieth", NOW);
    error(
        call(&db, SESSION, "/api/me/passkeys/options", &json!({}), NOW),
        "passkey_limit",
    );
    let refused = Authenticator::new().create(&options, "Key");
    error(
        call(&db, SESSION, "/api/me/passkeys", &refused, NOW),
        "passkey_limit",
    );
    // A refusal spends no challenge and stores nothing.
    assert_eq!(number(&db, "SELECT count(*) FROM web_used_challenges"), 1);
    assert_eq!(number(&db, "SELECT count(*) FROM web_passkeys"), 20);
}

#[test]
fn every_refused_sign_in_looks_the_same_and_ceremonies_work_once() {
    let db = accounts_db();
    verify(&db, SESSION, NOW);
    let (key, _) = add_passkey(&db, SESSION, "Key", NOW);
    let options = login_options(&db, NOW);
    let assertion = key.get(&options, OWNER, 3);
    let login = |assertion: &Value, now| call(&db, "", "/api/passkeys/login", assertion, now);
    error(
        login(&Authenticator::new().get(&options, OWNER, 1), NOW),
        "authentication_failed",
    );
    error(
        login(&key.get(&options, MEMBER, 1), NOW),
        "authentication_failed",
    );
    let mut forged = assertion.clone();
    forged["signature"] = json!(b64(&(key.sign)(b"something else")));
    error(login(&forged, NOW), "authentication_failed");
    error(
        login(&assertion, NOW + 10 * MINUTE),
        "authentication_failed",
    );
    // The expired attempt moved the durable clock.
    let now = NOW + 10 * MINUTE;
    let options = login_options(&db, now);
    db.execute("UPDATE accounts SET enabled=0 WHERE id=?1", [OWNER])
        .unwrap();
    error(
        login(&key.get(&options, OWNER, 3), now),
        "authentication_failed",
    );
    db.execute("UPDATE accounts SET enabled=1 WHERE id=?1", [OWNER])
        .unwrap();
    // None of the refusals spent the challenge.
    login(&key.get(&options, OWNER, 3), now).unwrap();
    error(
        login(&key.get(&options, OWNER, 4), now),
        "authentication_failed",
    );
    for counter in [0, 3] {
        let options = login_options(&db, now);
        error(
            login(&key.get(&options, OWNER, counter), now),
            "authentication_failed",
        );
    }
    // A registration ceremony never signs in, and is itself single use.
    verify(&db, SESSION, now);
    let options = ok(&db, SESSION, "/api/me/passkeys/options", &json!({}), now);
    error(
        login(&key.get(&options, OWNER, 9), now),
        "authentication_failed",
    );
    let add = |key: &Authenticator| {
        let body = key.create(&options, "Key");
        call(&db, SESSION, "/api/me/passkeys", &body, now)
    };
    add(&Authenticator::new()).unwrap();
    error(add(&Authenticator::new()), "passkey_invalid");
}

#[test]
fn used_challenges_are_pruned_and_bounded() {
    let db = accounts_db();
    verify(&db, SESSION, NOW);
    let (key, _) = add_passkey(&db, SESSION, "Key", NOW);
    db.execute(
        "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<9999)
         INSERT INTO web_used_challenges SELECT CAST(i AS BLOB),?1,NULL FROM n",
        [NOW + 1000],
    )
    .unwrap();
    error(sign_in(&db, &key, OWNER, NOW), "rate_limited");
    sign_in(&db, &key, OWNER, NOW + 1000).unwrap();
    assert_eq!(number(&db, "SELECT count(*) FROM web_used_challenges"), 2);
}

#[test]
fn verification_by_passkey_is_bound_to_the_account_and_session() {
    let db = accounts_db();
    verify(&db, SESSION, NOW);
    verify(&db, MEMBER_SESSION, NOW);
    let (owner, _) = add_passkey(&db, SESSION, "Owner", NOW);
    let (member, _) = add_passkey(&db, MEMBER_SESSION, "Member", NOW);
    let now = NOW + 11 * MINUTE;
    let options = |session| {
        ok(
            &db,
            session,
            "/api/me/verify/passkey/options",
            &json!({}),
            now,
        )
    };
    let check =
        |session, assertion: &Value| call(&db, session, "/api/me/verify/passkey", assertion, now);
    let own = options(SESSION);
    assert_eq!(own["allow"].as_array().unwrap().len(), 1);
    error(
        check(SESSION, &member.get(&own, MEMBER, 0)),
        "proof_rejected",
    );
    error(
        check(SESSION, &member.get(&own, OWNER, 0)),
        "proof_rejected",
    );
    let other = options(MEMBER_SESSION);
    error(
        check(SESSION, &owner.get(&other, OWNER, 0)),
        "proof_rejected",
    );
    let login = login_options(&db, now);
    error(
        check(SESSION, &owner.get(&login, OWNER, 0)),
        "proof_rejected",
    );
    // A verification cannot be turned into a new session either.
    error(
        call(
            &db,
            "",
            "/api/passkeys/login",
            &owner.get(&own, OWNER, 0),
            now,
        ),
        "authentication_failed",
    );
    error(
        call(&db, SESSION, "/api/me/app-code", &json!({}), now),
        "verification_required",
    );
    let good = owner.get(&own, OWNER, 0);
    let (_, value) = check(SESSION, &good).unwrap();
    assert_eq!(
        value["verified_until"],
        crate::timestamp(now + 10 * MINUTE).unwrap()
    );
    error(check(SESSION, &good), "proof_rejected");
    error(check(CAP, &good), "authentication_failed");
    ok(&db, SESSION, "/api/me/app-code", &json!({}), now);
}

#[test]
fn foreign_and_unknown_passkeys_are_the_same() {
    let db = accounts_db();
    verify(&db, SESSION, NOW);
    verify(&db, MEMBER_SESSION, NOW);
    let (_, id) = add_passkey(&db, SESSION, "Owner", NOW);
    for id in [id.as_str(), CAP] {
        for (action, body) in [("rename", json!({"name":"Mine"})), ("remove", json!({}))] {
            let path = format!("/api/me/passkeys/{id}/{action}");
            error(
                call(&db, MEMBER_SESSION, &path, &body, NOW),
                "route_not_found",
            );
        }
    }
    for path in [
        "/api/me/passkeys//remove".to_owned(),
        format!("/api/me/passkeys/{id}"),
        format!("/api/me/passkeys/{id}/delete"),
        format!("/api/me/passkeys/{id}/remove/"),
    ] {
        error(
            call(&db, SESSION, &path, &json!({}), NOW),
            "route_not_found",
        );
    }
    assert_eq!(
        number(&db, "SELECT count(*) FROM web_passkeys WHERE name='Owner'"),
        1
    );
}

#[test]
fn removing_a_passkey_ends_the_sessions_it_proved_but_not_the_asker() {
    let db = accounts_db();
    verify(&db, SESSION, NOW);
    let (first, id) = add_passkey(&db, SESSION, "First", NOW);
    let (second, _) = add_passkey(&db, SESSION, "Second", NOW);
    let asker = sign_in(&db, &first, OWNER, NOW).unwrap();
    let by_first = sign_in(&db, &first, OWNER, NOW).unwrap();
    let by_second = sign_in(&db, &second, OWNER, NOW).unwrap();
    // Verifying with another passkey since does not untie it from the first.
    let reproved = sign_in(&db, &first, OWNER, NOW).unwrap();
    let options = ok(
        &db,
        &reproved,
        "/api/me/verify/passkey/options",
        &json!({}),
        NOW,
    );
    ok(
        &db,
        &reproved,
        "/api/me/verify/passkey",
        &second.get(&options, OWNER, 0),
        NOW,
    );
    db.execute(
        "INSERT INTO hostkeys VALUES(x'01',?1,1,?2)",
        params![OWNER, i64::MAX],
    )
    .unwrap();
    db.execute(
        "INSERT INTO cf_oauth_grants VALUES('grant',?1,1,1,'client','resource',1,0,?2,0)",
        params![OWNER, NOW + YEAR],
    )
    .unwrap();
    for (hash, account) in [(1, OWNER), (2, MEMBER)] {
        db.execute(
            "INSERT INTO cf_oauth_sessions VALUES(?1,?2,1,1,?3)",
            params![[hash as u8].as_slice(), account, NOW + YEAR],
        )
        .unwrap();
    }
    let path = format!("/api/me/passkeys/{id}/remove");
    ok(&db, &by_first, "/api/me/app-code", &json!({}), NOW);
    assert_eq!(ok(&db, &asker, &path, &json!({}), NOW), Value::Null);
    assert_eq!(number(&db, "SELECT count(*) FROM web_app_codes"), 0);
    for (session, live) in [
        (SESSION, true),
        (&asker, true),
        (&by_first, false),
        (&by_second, true),
        (&reproved, false),
    ] {
        let result = authenticate(&db, &request("/api/me/verify", session), NOW);
        assert_eq!(result.is_ok(), live);
    }
    assert_eq!(number(&db, "SELECT count(*) FROM hostkeys"), 1);
    assert_eq!(
        number(&db, "SELECT count(*) FROM cf_oauth_grants WHERE revoked=0"),
        1
    );
    let mirrors: String = db
        .query_row(
            "SELECT group_concat(account) FROM cf_oauth_sessions",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(mirrors, MEMBER);
    error(sign_in(&db, &first, OWNER, NOW), "authentication_failed");
}

#[test]
fn a_password_can_be_removed_and_set_again() {
    let db = accounts_db();
    verify(&db, SESSION, NOW);
    let remove = |session| call(&db, session, "/api/me/password/remove", &json!({}), NOW);
    error(remove(SESSION), "last_sign_in_method");
    let set = json!({"new_password":"another synthetic password"});
    error(
        call(&db, SESSION, "/api/me/password/set", &set, NOW),
        "password_exists",
    );
    let (key, id) = add_passkey(&db, SESSION, "Key", NOW);
    db.execute(
        "INSERT INTO hostkeys VALUES(x'01',?1,1,?2)",
        params![OWNER, i64::MAX],
    )
    .unwrap();
    let (response, value) = remove(SESSION).unwrap();
    assert_eq!(value, Value::Null);
    assert!(response.headers["set-cookie"].ends_with("Max-Age=0"));
    assert_eq!(number(&db, "SELECT count(*) FROM hostkeys"), 0);
    error(
        call(&db, SESSION, "/api/me/security", &json!({}), NOW),
        "authentication_failed",
    );

    let session = sign_in(&db, &key, OWNER, NOW).unwrap();
    let security = ok(&db, &session, "/api/me/security", &json!({}), NOW);
    assert_eq!(security["password"], false);
    // Even the right secret for the stored hash is refused by every check.
    db.execute("UPDATE accounts SET password=?1", [phc()])
        .unwrap();
    let login = json!({"username":"owner","password":PASSWORD});
    error(
        call(&db, "", "/api/login", &login, NOW),
        "authentication_failed",
    );
    let change = json!({"current_password":PASSWORD,"new_password":"another synthetic password"});
    error(
        call(&db, &session, "/api/password", &change, NOW),
        "authentication_failed",
    );
    let right = json!({"password":PASSWORD});
    error(
        call(&db, &session, "/api/me/verify", &right, NOW),
        "proof_rejected",
    );
    error(
        host_key(&db, "owner", PASSWORD, NOW),
        "authentication_failed",
    );
    error(remove(&session), "last_sign_in_method");
    let only = format!("/api/me/passkeys/{id}/remove");
    error(
        call(&db, &session, &only, &json!({}), NOW),
        "last_sign_in_method",
    );

    let short = call(
        &db,
        &session,
        "/api/me/password/set",
        &json!({"new_password":"short"}),
        NOW,
    );
    assert_eq!(short.err().unwrap().field, Some("new_password"));
    ok(&db, &session, "/api/me/password/set", &set, NOW);
    // Setting revokes nothing.
    let security = ok(&db, &session, "/api/me/security", &json!({}), NOW);
    assert_eq!(security["password"], true);
    host_key(&db, "owner", "another synthetic password", NOW).unwrap();
    ok(&db, &session, &only, &json!({}), NOW);
}

#[test]
fn work_prepared_before_a_credential_change_never_commits() {
    let passwordless = |db: &Connection| {
        db.execute("INSERT INTO web_passwordless VALUES(?1)", [OWNER])
            .unwrap();
    };
    let ended = "UPDATE web_sessions SET revoked=1";
    let changed = "UPDATE accounts SET generation=generation+1";
    let unproved = "DELETE FROM web_session_proofs";
    let no_passkey = "DELETE FROM web_passkeys";
    let marked = "INSERT INTO web_passwordless SELECT id FROM accounts WHERE administrator=1";
    let unmarked = "DELETE FROM web_passwordless";
    let new_hash = "UPDATE accounts SET password='changed-phc'";
    let verify = ("/api/me/verify", json!({"password":PASSWORD}));
    let set = (
        "/api/me/password/set",
        json!({"new_password":"another synthetic password"}),
    );
    let remove = ("/api/me/password/remove", json!({}));
    for (marker, (path, body), sql, code) in [
        (false, &verify, ended, "authentication_failed"),
        (false, &verify, changed, "authentication_failed"),
        (false, &verify, new_hash, "proof_rejected"),
        (false, &verify, marked, "proof_rejected"),
        (true, &set, ended, "authentication_failed"),
        (true, &set, changed, "authentication_failed"),
        (true, &set, unproved, "verification_required"),
        (true, &set, unmarked, "password_exists"),
        (false, &remove, ended, "authentication_failed"),
        (false, &remove, changed, "authentication_failed"),
        (false, &remove, unproved, "verification_required"),
        (false, &remove, no_passkey, "last_sign_in_method"),
        (false, &remove, marked, "last_sign_in_method"),
    ] {
        let db = accounts_db();
        self::verify(&db, SESSION, NOW);
        add_passkey(&db, SESSION, "Key", NOW);
        if marker {
            passwordless(&db);
        }
        let work = proof(begin(&db, SESSION, path, body, NOW));
        db.execute_batch(sql).unwrap();
        let state = "SELECT group_concat(password||generation) FROM accounts";
        let read = || -> String { db.query_row(state, [], |r| r.get(0)).unwrap() };
        let before = read();
        error(finish(&db, work, NOW + 1), code);
        assert_eq!(read(), before, "{path} after {sql}");
    }
    // Recency can also run out while the hash is computed.
    let db = accounts_db();
    self::verify(&db, SESSION, NOW);
    add_passkey(&db, SESSION, "Key", NOW);
    let late = NOW + 10 * MINUTE;
    let work = proof(begin(&db, SESSION, remove.0, &remove.1, late - 1));
    error(finish(&db, work, late), "verification_required");
    // A password sign-in or change loses to a removal in between.
    for (path, body, code) in [
        (
            "/api/login",
            json!({"username":"owner","password":PASSWORD}),
            "authentication_failed",
        ),
        (
            "/api/password",
            json!({"current_password":PASSWORD,"new_password":"another synthetic password"}),
            "stale_authority",
        ),
    ] {
        let db = accounts_db();
        let work = proof(begin(&db, SESSION, path, &body, NOW));
        passwordless(&db);
        error(finish(&db, work, NOW + 1), code);
    }
}

#[test]
fn an_app_code_connects_one_client_once() {
    let db = accounts_db();
    let (_, session) = make_passwordless(&db, NOW);
    let new_code = |now| {
        let (response, value) = call(&db, &session, "/api/me/app-code", &json!({}), now).unwrap();
        assert_eq!(response.status, 201);
        assert_eq!(
            value["expires_at"],
            crate::timestamp(now + 10 * MINUTE).unwrap()
        );
        value["code"].as_str().unwrap().to_owned()
    };
    let first = new_code(NOW);
    let second = new_code(NOW);
    error(host_key(&db, "owner", &first, NOW), "authentication_failed");
    error(
        host_key(&db, "member", &second, NOW),
        "authentication_failed",
    );
    error(
        host_key(&db, "nobody", &second, NOW),
        "authentication_failed",
    );
    // A code never signs in a browser.
    let login = json!({"username":"owner","password":second});
    error(
        call(&db, "", "/api/login", &login, NOW),
        "authentication_failed",
    );
    let typed = second.to_lowercase().replace('-', " ");
    // Two clients can prove the same code; only one consumes it.
    let racing = host_key_proof(&db, "owner", &typed, NOW).unwrap();
    let key = host_key(&db, "owner", &typed, NOW).unwrap();
    let key: Value = serde_json::from_slice(&key).unwrap();
    let native = authority::authenticate(&db, key["key"].as_str().unwrap(), NOW).unwrap();
    assert_eq!(native.id, OWNER);
    error(
        authority::complete(&db, racing, NOW),
        "authentication_failed",
    );
    error(
        host_key(&db, "owner", &second, NOW),
        "authentication_failed",
    );
    assert_eq!(number(&db, "SELECT count(*) FROM hostkeys"), 1);

    let code = new_code(NOW);
    let slow = host_key_proof(&db, "owner", &code, NOW + 10 * MINUTE - 1).unwrap();
    error(
        authority::complete(&db, slow, NOW + 10 * MINUTE),
        "authentication_failed",
    );
    error(
        host_key(&db, "owner", &code, NOW + 10 * MINUTE),
        "authentication_failed",
    );
}

#[test]
fn a_password_sign_in_keeps_the_code_and_credential_changes_end_it() {
    let db = accounts_db();
    let codes = || number(&db, "SELECT count(*) FROM web_app_codes");
    verify(&db, SESSION, NOW);
    verify(&db, MEMBER_SESSION, NOW);
    ok(&db, SESSION, "/api/me/app-code", &json!({}), NOW);
    host_key(&db, "owner", PASSWORD, NOW).unwrap();
    assert_eq!(codes(), 1);
    ok(&db, MEMBER_SESSION, "/api/me/app-code", &json!({}), NOW);
    let disable = format!("/api/admin/accounts/{MEMBER}/disable");
    ok(&db, SESSION, &disable, &json!({}), NOW);
    assert_eq!(codes(), 1);
    add_passkey(&db, SESSION, "Kept", NOW);
    let change = json!({"current_password":PASSWORD,"new_password":"another synthetic password"});
    ok(&db, SESSION, "/api/password", &change, NOW);
    assert_eq!(codes(), 0);
    assert_eq!(number(&db, "SELECT count(*) FROM web_passkeys"), 1);
}

#[test]
fn a_reset_link_replaces_every_method_with_the_new_one() {
    for with_passkey in [true, false] {
        let db = accounts_db();
        verify(&db, MEMBER_SESSION, NOW);
        let (old, _) = add_passkey(&db, MEMBER_SESSION, "Old", NOW);
        ok(&db, MEMBER_SESSION, "/api/me/app-code", &json!({}), NOW);
        if !with_passkey {
            // From passwordless back to a password.
            db.execute("INSERT INTO web_passwordless VALUES(?1)", [MEMBER])
                .unwrap();
        }
        cap(&db, "reset", Some(MEMBER), NOW + YEAR);
        let ask = json!({"kind":"reset","token":CAP});
        let options = ok(&db, "", "/api/passkeys/claim/options", &ask, NOW);
        assert_eq!(options["user_id"], MEMBER);
        assert_eq!(options["username"], "member");
        assert_eq!(options["exclude"], json!([]));
        let new = Authenticator::new();
        let registration = new.create(&options, "New");
        let claim = |body: Value| call(&db, "", "/api/resets/claim", &body, NOW);
        error(claim(json!({"token":CAP})), "invalid_request");
        error(
            claim(json!({"token":CAP,"new_password":PASSWORD,"passkey":registration})),
            "invalid_request",
        );
        let mut named = registration.clone();
        named["account_id"] = json!(MEMBER);
        error(
            claim(json!({"token":CAP,"passkey":named})),
            "invalid_request",
        );
        let login = Authenticator::new().create(&login_options(&db, NOW), "New");
        error(
            claim(json!({"token":CAP,"passkey":login})),
            "passkey_invalid",
        );
        let body = if with_passkey {
            json!({"token":CAP,"passkey":registration})
        } else {
            json!({"token":CAP,"new_password":"another synthetic password"})
        };
        claim(body.clone()).unwrap();
        error(claim(body), "capability_invalid");
        assert_eq!(number(&db, "SELECT count(*) FROM web_app_codes"), 0);
        error(sign_in(&db, &old, MEMBER, NOW), "authentication_failed");
        let password = json!({"username":"member","password":"another synthetic password"});
        let by_password = call(&db, "", "/api/login", &password, NOW);
        if with_passkey {
            error(by_password, "authentication_failed");
            sign_in(&db, &new, MEMBER, NOW).unwrap();
        } else {
            by_password.unwrap();
            assert_eq!(number(&db, "SELECT count(*) FROM web_passkeys"), 0);
        }
    }
}

#[test]
fn a_claimed_passkey_is_checked_again_when_it_commits() {
    for (sql, code) in [
        (
            "UPDATE web_capabilities SET state='revoked'",
            "capability_invalid",
        ),
        (
            "INSERT INTO web_passkeys SELECT 'other','other','other.example',credential,x'',0,0,'','',0,NULL FROM taken",
            "passkey_exists",
        ),
        (
            "INSERT INTO web_used_challenges SELECT nonce,9999999999999,NULL FROM taken",
            "passkey_invalid",
        ),
    ] {
        let db = accounts_db();
        cap(&db, "reset", Some(MEMBER), NOW + YEAR);
        let ask = json!({"kind":"reset","token":CAP});
        let options = ok(&db, "", "/api/passkeys/claim/options", &ask, NOW);
        let key = Authenticator::new();
        let challenge = URL_SAFE_NO_PAD
            .decode(options["challenge"].as_str().unwrap())
            .unwrap();
        db.execute_batch("CREATE TEMP TABLE taken(credential BLOB,nonce BLOB)")
            .unwrap();
        db.execute(
            "INSERT INTO taken VALUES(?1,?2)",
            params![key.credential.as_slice(), &challenge[..16]],
        )
        .unwrap();
        let body = json!({"token":CAP,"passkey":key.create(&options, "New")});
        let work = proof(begin(&db, "", "/api/resets/claim", &body, NOW));
        db.execute_batch(sql).unwrap();
        error(finish(&db, work, NOW + 1), code);
        assert_eq!(
            number(&db, "SELECT count(*) FROM accounts WHERE generation=1"),
            2
        );
        assert_eq!(number(&db, "SELECT count(*) FROM web_passwordless"), 0);
    }
}

#[test]
fn new_accounts_bind_the_passkey_to_the_link_name_and_id() {
    for kind in ["invite", "setup"] {
        let db = accounts_db();
        let path = if kind == "setup" {
            db.execute("UPDATE installation SET claimed=0", []).unwrap();
            "/api/setup"
        } else {
            cap(&db, "invite", None, NOW + YEAR);
            "/api/invitations/claim"
        };
        let options = |body: Value| call(&db, "", "/api/passkeys/claim/options", &body, NOW);
        for (body, code) in [
            (json!({"kind":kind,"token":CAP}), "invalid_request"),
            (
                json!({"kind":"reset","token":CAP,"username":"new"}),
                "invalid_request",
            ),
            (
                json!({"kind":"other","token":CAP,"username":"new"}),
                "invalid_request",
            ),
            (json!({"kind":"reset","token":CAP}), "capability_invalid"),
            (
                json!({"kind":kind,"token":SESSION,"username":"new"}),
                "capability_invalid",
            ),
            (
                json!({"kind":kind,"token":CAP,"username":"Member"}),
                "username_unavailable",
            ),
            (
                json!({"kind":kind,"token":CAP,"username":"!"}),
                "validation_failed",
            ),
        ] {
            error(options(body), code);
        }
        db.execute("DELETE FROM web_attempts", []).unwrap();
        let (_, options) = options(json!({"kind":kind,"token":CAP,"username":" NEW "})).unwrap();
        assert_eq!(options["username"], "new");
        let id = options["user_id"].as_str().unwrap();
        credential::bearer(id).unwrap();
        let mut registration = Authenticator::new().create(&options, "First");
        let claim = |registration: &Value, username: &str, now: i64| {
            let body = json!({"token":CAP,"username":username,"passkey":registration});
            begin(&db, "", path, &body, now)
        };
        error(claim(&registration, "new", NOW), "invalid_request");
        registration["account_id"] = json!(OWNER);
        error(claim(&registration, "new", NOW), "passkey_invalid");
        registration["account_id"] = json!(id);
        error(claim(&registration, "other", NOW), "passkey_invalid");
        let work = proof(claim(&registration, "new", NOW));
        // Without host files the new collection cannot be published, and
        // nothing of the claim may remain.
        error(finish(&db, work, NOW + 1), "storage_unavailable");
        assert_eq!(number(&db, "SELECT count(*) FROM accounts"), 2);
        assert_eq!(number(&db, "SELECT count(*) FROM web_passkeys"), 0);
        proof(claim(&registration, "new", NOW + 1));
    }
}

#[test]
fn signing_out_everywhere_keeps_only_the_sign_in_methods() {
    let db = accounts_db();
    let (key, session) = make_passwordless(&db, NOW);
    ok(&db, &session, "/api/me/app-code", &json!({}), NOW);
    db.execute(
        "INSERT INTO hostkeys VALUES(x'01',?1,1,?2)",
        params![OWNER, i64::MAX],
    )
    .unwrap();
    ok(
        &db,
        &session,
        "/api/me/sign-out-everywhere",
        &json!({}),
        NOW,
    );
    error(
        call(&db, &session, "/api/me/security", &json!({}), NOW),
        "authentication_failed",
    );
    assert_eq!(number(&db, "SELECT count(*) FROM web_app_codes"), 0);
    assert_eq!(
        number(&db, "SELECT count(*) FROM cf_oauth_grants WHERE revoked=0"),
        0
    );
    let live = format!(
        "SELECT count(*) FROM hostkeys h JOIN accounts a ON a.id=h.account WHERE a.id='{OWNER}' AND h.generation=a.generation"
    );
    assert_eq!(number(&db, &live), 0);
    sign_in(&db, &key, OWNER, NOW).unwrap();
}

#[test]
fn a_page_that_shows_another_account_cannot_act() {
    let db = accounts_db();
    verify(&db, SESSION, NOW);
    for (path, body) in [
        ("/api/me/security", ""),
        ("/api/me/passkeys/options", "{}"),
        ("/api/me/password/remove", "{}"),
        ("/api/me/app-code", "{}"),
        ("/api/me/sign-out-everywhere", "{}"),
        (
            "/api/password",
            r#"{"current_password":"any","new_password":"Synthetic replacement 2026"}"#,
        ),
    ] {
        let mut request = request(path, SESSION);
        let name = "x-meguri-expected-account";
        request.headers.insert(name.into(), MEMBER.into());
        let result = prepare(&db, &request, body.as_bytes(), CAP, NOW).map(|_| ());
        assert_eq!(result.unwrap_err().code, "stale_authority", "{path}");
    }
    let mut request = request("/api/me/security", SESSION);
    let name = "x-meguri-expected-account";
    request.headers.insert(name.into(), OWNER.into());
    prepare(&db, &request, b"", CAP, NOW).unwrap();
}

#[test]
fn passkeys_of_a_former_host_name_are_no_way_in() {
    let db = accounts_db();
    verify(&db, SESSION, NOW);
    let (_, old) = add_passkey(&db, SESSION, "Old", NOW);
    db.execute("UPDATE web_passkeys SET rp_id='former.example'", [])
        .unwrap();
    let remove = |path: &str| call(&db, SESSION, path, &json!({}), NOW);
    error(remove("/api/me/password/remove"), "last_sign_in_method");
    let (_, new) = add_passkey(&db, SESSION, "New", NOW);
    db.execute("INSERT INTO web_passwordless VALUES(?1)", [OWNER])
        .unwrap();
    let security = ok(&db, SESSION, "/api/me/security", &json!({}), NOW);
    let usable = |at: usize| security["passkeys"][at]["usable"].clone();
    assert_eq!((usable(0), usable(1)), (json!(false), json!(true)));
    error(
        remove(&format!("/api/me/passkeys/{new}/remove")),
        "last_sign_in_method",
    );
    remove(&format!("/api/me/passkeys/{old}/remove")).unwrap();
}

#[test]
fn one_member_cannot_exhaust_the_record_of_used_challenges() {
    let db = accounts_db();
    verify(&db, SESSION, NOW);
    for _ in 0..50 {
        let (_, id) = add_passkey(&db, SESSION, "Key", NOW);
        let path = format!("/api/me/passkeys/{id}/remove");
        ok(&db, SESSION, &path, &json!({}), NOW);
    }
    let options = ok(&db, SESSION, "/api/me/passkeys/options", &json!({}), NOW);
    let another = Authenticator::new().create(&options, "Key");
    error(
        call(&db, SESSION, "/api/me/passkeys", &another, NOW),
        "rate_limited",
    );
    verify(&db, MEMBER_SESSION, NOW);
    add_passkey(&db, MEMBER_SESSION, "Key", NOW);
}

#[test]
fn recovery_leaves_only_the_new_password() {
    let db = accounts_db();
    let (key, session) = make_passwordless(&db, NOW);
    ok(&db, &session, "/api/me/app-code", &json!({}), NOW);
    let next = "another synthetic password";
    let work = prepare_recovery(&db, OWNER, next, false, NOW).unwrap();
    finish(&db, work, NOW + 1).unwrap();
    assert_eq!(number(&db, "SELECT count(*) FROM web_passkeys"), 0);
    assert_eq!(number(&db, "SELECT count(*) FROM web_app_codes"), 0);
    error(sign_in(&db, &key, OWNER, NOW + 1), "authentication_failed");
    let login = json!({"username":"owner","password":next});
    ok(&db, "", "/api/login", &login, NOW + 1);
}

#[test]
fn deleting_an_account_leaves_none_of_its_rows() {
    let db = accounts_db();
    verify(&db, SESSION, NOW);
    verify(&db, MEMBER_SESSION, NOW);
    add_passkey(&db, SESSION, "Kept", NOW);
    add_passkey(&db, MEMBER_SESSION, "Gone", NOW);
    for session in [SESSION, MEMBER_SESSION] {
        ok(&db, session, "/api/me/app-code", &json!({}), NOW);
    }
    db.execute(
        "INSERT INTO web_passwordless SELECT id FROM accounts WHERE id=?1",
        [MEMBER],
    )
    .unwrap();
    let path = format!("/api/admin/accounts/{MEMBER}/delete");
    ok(&db, SESSION, &path, &json!({}), NOW);
    for (table, rows) in [
        ("web_passkeys", 1),
        ("web_app_codes", 1),
        ("web_session_proofs", 1),
        ("web_passwordless", 0),
    ] {
        let sql = format!("SELECT count(*) FROM {table}");
        assert_eq!(number(&db, &sql), rows, "{table}");
    }
}

#[test]
fn attempts_spend_the_right_budgets() {
    let db = accounts_db();
    let buckets = |pool: &str| {
        db.query_row(
            "SELECT count(*) FROM web_attempts WHERE bucket GLOB ?1",
            [format!("{pool}*")],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
    };
    for _ in 0..30 {
        login_options(&db, NOW);
    }
    assert_eq!(buckets(""), 0);
    let nobody =
        json!({"id":"","client_data":"","authenticator_data":"","signature":"","user_handle":""});
    for _ in 0..20 {
        error(
            call(&db, "", "/api/passkeys/login", &nobody, NOW),
            "authentication_failed",
        );
    }
    error(
        call(&db, "", "/api/passkeys/login", &nobody, NOW),
        "rate_limited",
    );
    assert_eq!((buckets("client:"), buckets("installation")), (20, 20));
    // Verification is independent of the exhausted client.
    let wrong = json!({"password":"wrong synthetic password"});
    for n in 0..10 {
        let (path, body) = if n % 2 == 0 {
            ("/api/me/verify", &wrong)
        } else {
            ("/api/me/verify/passkey", &nobody)
        };
        error(call(&db, SESSION, path, body, NOW), "proof_rejected");
    }
    for path in [
        "/api/me/verify",
        "/api/me/verify/passkey",
        "/api/password",
        "/api/me/password/set",
        "/api/me/password/remove",
    ] {
        error(call(&db, SESSION, path, &json!({}), NOW), "rate_limited");
    }
    assert_eq!((buckets("account:"), buckets("client:")), (10, 20));
    verify(&db, MEMBER_SESSION, NOW);
    let now = NOW + 5 * MINUTE;
    let ask = json!({"kind":"reset","token":CAP});
    for _ in 0..10 {
        error(
            call(&db, "", "/api/passkeys/claim/options", &ask, now),
            "capability_invalid",
        );
    }
    let claim = json!({"token":CAP,"new_password":PASSWORD});
    error(
        call(&db, "", "/api/resets/claim", &claim, now),
        "rate_limited",
    );
    assert_eq!((buckets("cap:"), buckets("client:")), (10, 10));
}

#[test]
fn an_address_offers_no_passkeys_but_keeps_the_other_methods() {
    let db = accounts_db();
    let site = "https://192.0.2.4:8443";
    db.execute("UPDATE web_installation SET origin=?1", [site])
        .unwrap();
    let send = |method: &str, path: &str, body: &str| {
        let mut r = request(path, SESSION);
        r.method = method.into();
        r.origin = site.into();
        r.headers.insert("origin".into(), site.into());
        match prepare(&db, &r, body.as_bytes(), "", NOW)? {
            Step::Done(r) => Ok(r),
            Step::Pending(proof) => finish(&db, proof, NOW),
        }
    };
    let status: Value =
        serde_json::from_slice(&send("GET", "/api/status", "").unwrap().body).unwrap();
    assert_eq!(
        status["data"],
        json!({"setup_required":false,"deployment":"cloudflare","passkeys":false})
    );
    let assertion =
        r#"{"id":"","client_data":"","authenticator_data":"","signature":"","user_handle":""}"#;
    let registration = r#"{"name":"","client_data":"","authenticator_data":"","transports":[]}"#;
    for (path, body) in [
        (
            "/api/passkeys/claim/options",
            r#"{"kind":"reset","token":""}"#,
        ),
        ("/api/passkeys/login/options", "{}"),
        ("/api/passkeys/login", assertion),
        ("/api/me/verify/passkey/options", "{}"),
        ("/api/me/verify/passkey", assertion),
        ("/api/me/passkeys/options", "{}"),
        ("/api/me/passkeys", registration),
        ("/api/me/passkeys/id/rename", r#"{"name":""}"#),
        ("/api/me/passkeys/id/remove", "{}"),
    ] {
        error(send("POST", path, body), "route_not_found");
    }
    assert_eq!(number(&db, "SELECT count(*) FROM web_attempts"), 0);
    send("GET", "/api/me/security", "").unwrap();
    let password = json!({"password":PASSWORD}).to_string();
    send("POST", "/api/me/verify", &password).unwrap();
    send("POST", "/api/me/app-code", "{}").unwrap();
    error(
        send("POST", "/api/me/password/remove", "{}"),
        "last_sign_in_method",
    );
}

fn schema(db: &Connection) -> Vec<(String, Option<String>)> {
    let mut q = db
        .prepare("SELECT name,sql FROM sqlite_schema ORDER BY name")
        .unwrap();
    q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}
#[test]
fn versions_two_and_three_upgrade_to_the_fresh_schema_and_keep_their_data() {
    let fresh = db();
    assert_eq!(
        fresh
            .pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        authority::VERSION
    );
    for version in [2, 3] {
        let old = accounts_db();
        old.execute_batch(
            "DROP TABLE web_passkeys; DROP TABLE web_passwordless; DROP TABLE web_session_proofs;
             DROP TABLE web_app_codes; DROP TABLE web_challenge_key; DROP TABLE web_used_challenges",
        )
        .unwrap();
        if version == 2 {
            old.execute_batch("DROP TABLE cf_oauth_management").unwrap();
        }
        old.pragma_update(None, "user_version", version).unwrap();
        authority::upgrade(&old, version).unwrap();
        assert_eq!(schema(&old), schema(&fresh));
        assert_eq!(
            old.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
                .unwrap(),
            authority::VERSION
        );
        assert_eq!(
            number(&old, "SELECT length(key) FROM web_challenge_key"),
            32
        );
        // The old session still works, but counts as not recently verified.
        let security = ok(&old, SESSION, "/api/me/security", &json!({}), NOW);
        assert_eq!(security["password"], true);
        assert_eq!(security["verified_until"], Value::Null);
        verify(&old, SESSION, NOW);
        let (key, _) = add_passkey(&old, SESSION, "Key", NOW);
        sign_in(&old, &key, OWNER, NOW).unwrap();
        // An installation is upgraded once: a repeat fails instead of merging.
        assert!(authority::upgrade(&old, 3).is_err());
    }
    let keys: Vec<Vec<u8>> = [db(), db()]
        .iter()
        .map(|db| {
            db.query_row("SELECT key FROM web_challenge_key", [], |r| r.get(0))
                .unwrap()
        })
        .collect();
    assert_ne!(keys[0], keys[1]);
}

#[test]
fn passkey_errors_have_their_browser_statuses() {
    for (code, status) in [
        ("verification_required", 403),
        ("proof_rejected", 403),
        ("passkey_invalid", 422),
        ("passkey_exists", 409),
        ("passkey_limit", 409),
        ("last_sign_in_method", 409),
        ("password_exists", 409),
    ] {
        assert_eq!(Response::error(Error::new(code)).status, status);
    }
    assert_eq!(passkey::MAX_PASSKEYS, 20);
}
