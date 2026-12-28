// SPDX-License-Identifier: MIT
//! Every way in (meguri-sync-web W13), through real HTTP and a software
//! authenticator that signs what a browser would.
mod support;
use aws_lc_rs::{digest, rand::SystemRandom, signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair}};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use support::*;

const NONE: Option<&str> = None;
fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}
fn sha256(bytes: &[u8]) -> Vec<u8> {
    digest::digest(&digest::SHA256, bytes).as_ref().to_vec()
}
/// One synced passkey, as an authenticator holds it.
struct Key {
    pair: EcdsaKeyPair,
    id: [u8; 32],
}
impl Key {
    fn new() -> Self {
        let mut id = [0; 32];
        aws_lc_rs::rand::fill(&mut id).unwrap();
        Self { pair: EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap(), id }
    }
    fn client(kind: &str, options: &Value) -> Vec<u8> {
        assert_eq!(options["rp_id"], "sync.example.test");
        json!({"type":kind,"challenge":options["challenge"],"origin":ORIGIN,"crossOrigin":false}).to_string().into_bytes()
    }
    fn head(flags: u8) -> Vec<u8> {
        [&sha256(b"sync.example.test")[..], &[flags, 0, 0, 0, 0]].concat()
    }
    fn create(&self, options: &Value) -> Value {
        let point = self.pair.public_key().as_ref();
        let data = [&Self::head(0x5d)[..], &[0; 16], &[0, 32], &self.id,
            &[0xa5, 1, 2, 3, 0x26, 0x20, 1, 0x21, 0x58, 0x20], &point[1..33], &[0x22, 0x58, 0x20], &point[33..]].concat();
        json!({"name":"Test key","client_data":b64(&Self::client("webauthn.create", options)),
            "authenticator_data":b64(&data),"transports":["internal","hybrid"]})
    }
    /// A claim's registration also names the account its options promised.
    fn claim(&self, options: &Value) -> Value {
        let mut registration = self.create(options);
        registration["account_id"] = options["user_id"].clone();
        registration
    }
    fn get(&self, options: &Value, account: &str) -> Value {
        let (client, data) = (Self::client("webauthn.get", options), Self::head(0x1d));
        let signature = self.pair.sign(&SystemRandom::new(), &[&data[..], &sha256(&client)].concat()).unwrap();
        json!({"id":b64(&self.id),"client_data":b64(&client),"authenticator_data":b64(&data),
            "signature":b64(signature.as_ref()),"user_handle":account})
    }
}
async fn ok(h: &Harness, path: &str, body: Value, cookie: Option<&str>) -> Value {
    let r = h.post(path, body, cookie).await;
    let status = r.status();
    let body = r.json::<Value>().await.unwrap();
    assert!(status.is_success(), "{path}: {status} {body}");
    body["data"].clone()
}
async fn refused(h: &Harness, path: &str, body: Value, cookie: Option<&str>, status: u16, code: &str) {
    error(h.post(path, body, cookie).await, status, code).await;
}
async fn security(h: &Harness, cookie: &str) -> Value {
    let r = h.get("/api/me/security", Some(cookie)).await;
    assert_eq!(r.status(), 200);
    r.json::<Value>().await.unwrap()["data"].clone()
}
/// Creates the first administrator with nothing but a passkey.
async fn setup(h: &Harness, key: &Key) -> String {
    let options = ok(h, "/api/passkeys/claim/options", json!({"kind":"setup","token":h.setup_token,"username":" Root.Admin "}), NONE).await;
    assert_eq!(options["username"], "root.admin");
    assert_eq!(options["exclude"], json!([]));
    let made = ok(h, "/api/setup", json!({"token":h.setup_token,"username":" Root.Admin ","passkey":key.claim(&options)}), NONE).await;
    assert_eq!(made["id"], options["user_id"]);
    assert_eq!(made["role"], "admin");
    made["id"].as_str().unwrap().into()
}
async fn login(h: &Harness, key: &Key, account: &str) -> String {
    let options = ok(h, "/api/passkeys/login/options", json!({}), NONE).await;
    let r = h.post("/api/passkeys/login", key.get(&options, account), NONE).await;
    assert_eq!(r.status(), 200);
    r.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap().into()
}
async fn add(h: &Harness, key: &Key, cookie: &str) -> String {
    let options = ok(h, "/api/me/passkeys/options", json!({}), Some(cookie)).await;
    ok(h, "/api/me/passkeys", key.create(&options), Some(cookie)).await["id"].as_str().unwrap().into()
}
/// Forgets that this browser proved a sign-in method recently.
fn age(h: &Harness) {
    let db = rusqlite::Connection::open(h.database()).unwrap();
    db.execute("UPDATE session_proofs SET verified_at=verified_at-601", []).unwrap();
}
fn rows(h: &Harness, sql: &str) -> i64 {
    rusqlite::Connection::open(h.database()).unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
}
async fn native(h: &Harness, name: &str, secret: &str) -> Result<String, &'static str> {
    h.service.native_login(IP, name, secret.into()).await.map(|v| v.1).map_err(|e| e.code)
}

#[tokio::test]
async fn an_account_can_live_on_a_passkey_alone() {
    let h = Harness::new().await;
    let status = h.get("/api/status", NONE).await.json::<Value>().await.unwrap();
    assert_eq!(status["data"], json!({"setup_required":true,"passkeys":true,"api_keys":true}));
    let key = Key::new();
    let id = setup(&h, &key).await;
    let cookie = login(&h, &key, &id).await;
    let state = security(&h, &cookie).await;
    assert_eq!(state["account_id"], id.as_str());
    assert_eq!(state["password"], false);
    assert_eq!(state["passkeys"].as_array().unwrap().len(), 1);
    assert_eq!(state["passkeys"][0]["name"], "Test key");
    assert_eq!(state["passkeys"][0]["synced"], true);
    assert!(state["passkeys"][0]["last_used_at"].is_string());
    assert!(state["verified_until"].is_string());
    // No password works, and the only passkey stays.
    refused(&h, "/api/login", json!({"username":"root.admin","password":PASSWORD}), NONE, 401, "authentication_failed").await;
    refused(&h, "/api/password", json!({"current_password":PASSWORD,"new_password":NEW_PASSWORD}), Some(&cookie), 401, "authentication_failed").await;
    let passkey = state["passkeys"][0]["id"].as_str().unwrap();
    refused(&h, &format!("/api/me/passkeys/{passkey}/remove"), json!({}), Some(&cookie), 409, "last_sign_in_method").await;
    refused(&h, "/api/me/password/remove", json!({}), Some(&cookie), 409, "last_sign_in_method").await;
    // The account survives a restart, which ends open ceremonies.
    let options = ok(&h, "/api/passkeys/login/options", json!({}), NONE).await;
    let h = Harness::reopen(h.stop().await).await;
    refused(&h, "/api/passkeys/login", key.get(&options, &id), NONE, 401, "authentication_failed").await;
    login(&h, &key, &id).await;
    // Setting a password keeps the passkey, this browser and its peers.
    ok(&h, "/api/me/password/set", json!({"new_password":PASSWORD}), Some(&cookie)).await;
    refused(&h, "/api/me/password/set", json!({"new_password":PASSWORD}), Some(&cookie), 409, "password_exists").await;
    assert_eq!(security(&h, &cookie).await["password"], true);
    h.login("root.admin", PASSWORD).await;
    login(&h, &key, &id).await;
    h.stop().await;
}

#[tokio::test]
async fn a_password_account_adds_renames_uses_and_removes_passkeys() {
    let h = Harness::new().await;
    let id = h.setup().await["id"].as_str().unwrap().to_owned();
    let cookie = h.login("root.admin", PASSWORD).await;
    let (first, second) = (Key::new(), Key::new());
    let passkey = add(&h, &first, &cookie).await;
    let options = ok(&h, "/api/me/passkeys/options", json!({}), Some(&cookie)).await;
    assert_eq!(options["exclude"], json!([{"id":b64(&first.id),"transports":["hybrid","internal"]}]));
    refused(&h, "/api/me/passkeys", first.create(&options), Some(&cookie), 409, "passkey_exists").await;
    // A refused registration does not spend its challenge; an accepted one does.
    let registration = second.create(&options);
    let other = ok(&h, "/api/me/passkeys", registration, Some(&cookie)).await["id"].as_str().unwrap().to_owned();
    refused(&h, "/api/me/passkeys", Key::new().create(&options), Some(&cookie), 422, "passkey_invalid").await;
    let renamed = ok(&h, &format!("/api/me/passkeys/{other}/rename"), json!({"name":" Büro "}), Some(&cookie)).await;
    assert_eq!(renamed["name"], "Büro");
    refused(&h, &format!("/api/me/passkeys/{other}/rename"), json!({"name":" "}), Some(&cookie), 422, "validation_failed").await;
    refused(&h, "/api/me/passkeys/absent/rename", json!({"name":"x"}), Some(&cookie), 404, "route_not_found").await;
    refused(&h, "/api/me/passkeys/absent/remove", json!({}), Some(&cookie), 404, "route_not_found").await;
    // Removing a passkey signs out the browsers it signed in, and no others.
    let by_first = login(&h, &first, &id).await;
    let by_second = login(&h, &second, &id).await;
    ok(&h, "/api/me/app-code", json!({}), Some(&by_first)).await;
    ok(&h, &format!("/api/me/passkeys/{passkey}/remove"), json!({}), Some(&cookie)).await;
    assert_eq!(rows(&h, "SELECT count(*) FROM app_codes"), 0);
    error(h.get("/api/me", Some(&by_first)).await, 401, "authentication_failed").await;
    assert_eq!(h.get("/api/me", Some(&by_second)).await.status(), 200);
    assert_eq!(h.get("/api/me", Some(&cookie)).await.status(), 200);
    let options = ok(&h, "/api/passkeys/login/options", json!({}), NONE).await;
    refused(&h, "/api/passkeys/login", first.get(&options, &id), NONE, 401, "authentication_failed").await;
    // A session stays tied to the passkey that signed it in, however it verified since.
    let again = login(&h, &second, &id).await;
    ok(&h, "/api/me/verify", json!({"password":PASSWORD}), Some(&again)).await;
    // The browser signed in by the passkey it removes stays.
    ok(&h, &format!("/api/me/passkeys/{other}/remove"), json!({}), Some(&by_second)).await;
    assert_eq!(security(&h, &by_second).await["passkeys"], json!([]));
    error(h.get("/api/me", Some(&again)).await, 401, "authentication_failed").await;
    h.stop().await;
}

#[tokio::test]
async fn signing_out_everywhere_keeps_only_the_sign_in_methods() {
    let h = Harness::new().await;
    let key = Key::new();
    let id = setup(&h, &key).await;
    let (cookie, peer) = (login(&h, &key, &id).await, login(&h, &key, &id).await);
    let code = ok(&h, "/api/me/app-code", json!({}), Some(&cookie)).await["code"].as_str().unwrap().to_owned();
    let host_key = native(&h, "root.admin", &code).await.unwrap();
    let grant = "INSERT INTO oauth_grants(id,account_id,generation,client,resource,write_scope,created_at,expires_at) SELECT 'grant',id,generation,'client','resource',1,1,2 FROM accounts";
    rusqlite::Connection::open(h.database()).unwrap().execute(grant, []).unwrap();
    let code = ok(&h, "/api/me/app-code", json!({}), Some(&cookie)).await["code"].as_str().unwrap().to_owned();
    age(&h);
    refused(&h, "/api/me/sign-out-everywhere", json!({}), Some(&cookie), 403, "verification_required").await;
    let options = ok(&h, "/api/me/verify/passkey/options", json!({}), Some(&cookie)).await;
    ok(&h, "/api/me/verify/passkey", key.get(&options, &id), Some(&cookie)).await;
    let r = h.post("/api/me/sign-out-everywhere", json!({}), Some(&cookie)).await;
    assert_eq!(r.status(), 200);
    assert!(r.headers()["set-cookie"].to_str().unwrap().contains("Max-Age=0"));
    for ended in [&cookie, &peer] {
        error(h.get("/api/me", Some(ended)).await, 401, "authentication_failed").await;
    }
    assert!(h.service.validate_hostkey(&host_key).await.is_err());
    assert_eq!(rows(&h, "SELECT count(*) FROM oauth_grants WHERE revoked=0"), 0);
    assert_eq!(native(&h, "root.admin", &code).await, Err("authentication_failed"));
    login(&h, &key, &id).await;
    h.stop().await;
}

#[tokio::test]
async fn passkeys_of_a_former_host_name_are_no_way_in() {
    let h = Harness::new().await;
    h.setup().await;
    let cookie = h.login("root.admin", PASSWORD).await;
    let old = add(&h, &Key::new(), &cookie).await;
    let db = rusqlite::Connection::open(h.database()).unwrap();
    db.execute("UPDATE passkeys SET rp_id='former.example.test'", []).unwrap();
    refused(&h, "/api/me/password/remove", json!({}), Some(&cookie), 409, "last_sign_in_method").await;
    let new = add(&h, &Key::new(), &cookie).await;
    let state = h.get("/api/me/security", Some(&cookie)).await.json::<Value>().await.unwrap()["data"].clone();
    assert_eq!((&state["passkeys"][0]["usable"], &state["passkeys"][1]["usable"]), (&json!(false), &json!(true)));
    db.execute("INSERT INTO passwordless SELECT id FROM accounts", []).unwrap();
    refused(&h, &format!("/api/me/passkeys/{new}/remove"), json!({}), Some(&cookie), 409, "last_sign_in_method").await;
    ok(&h, &format!("/api/me/passkeys/{old}/remove"), json!({}), Some(&cookie)).await;
    h.stop().await;
}

#[tokio::test]
async fn one_member_cannot_exhaust_the_record_of_used_challenges() {
    let h = Harness::new().await;
    let id = h.setup().await["id"].as_str().unwrap().to_owned();
    let cookie = h.login("root.admin", PASSWORD).await;
    let kept = Key::new();
    add(&h, &kept, &cookie).await;
    let key = Key::new();
    for _ in 0..49 {
        let added = add(&h, &key, &cookie).await;
        ok(&h, &format!("/api/me/passkeys/{added}/remove"), json!({}), Some(&cookie)).await;
    }
    let options = ok(&h, "/api/me/passkeys/options", json!({}), Some(&cookie)).await;
    refused(&h, "/api/me/passkeys", key.create(&options), Some(&cookie), 429, "rate_limited").await;
    login(&h, &kept, &id).await;
    h.stop().await;
}

#[tokio::test]
async fn sign_in_assertions_are_single_use_and_belong_to_their_account() {
    let h = Harness::new().await;
    let key = Key::new();
    let id = setup(&h, &key).await;
    let options = ok(&h, "/api/passkeys/login/options", json!({}), NONE).await;
    assert_eq!(options.as_object().unwrap().len(), 2);
    let assertion = key.get(&options, &id);
    let mut foreign = assertion.clone();
    foreign["user_handle"] = json!(b64(&[1; 32]));
    refused(&h, "/api/passkeys/login", foreign, NONE, 401, "authentication_failed").await;
    refused(&h, "/api/passkeys/login", Key::new().get(&options, &id), NONE, 401, "authentication_failed").await;
    ok(&h, "/api/passkeys/login", assertion.clone(), NONE).await;
    refused(&h, "/api/passkeys/login", assertion, NONE, 401, "authentication_failed").await;
    // A step-up challenge is not a sign-in challenge.
    let cookie = login(&h, &key, &id).await;
    let options = ok(&h, "/api/me/verify/passkey/options", json!({}), Some(&cookie)).await;
    refused(&h, "/api/passkeys/login", key.get(&options, &id), NONE, 401, "authentication_failed").await;
    h.stop().await;
}

#[tokio::test]
async fn changing_methods_needs_a_recent_proof_from_this_session() {
    let h = Harness::new().await;
    let id = h.setup().await["id"].as_str().unwrap().to_owned();
    let cookie = h.login("root.admin", PASSWORD).await;
    let key = Key::new();
    let options = ok(&h, "/api/me/passkeys/options", json!({}), Some(&cookie)).await;
    age(&h);
    assert_eq!(security(&h, &cookie).await["verified_until"], Value::Null);
    refused(&h, "/api/me/passkeys", key.create(&options), Some(&cookie), 403, "verification_required").await;
    for path in ["/api/me/passkeys/options", "/api/me/password/remove", "/api/me/app-code", "/api/me/passkeys/absent/remove"] {
        refused(&h, path, json!({}), Some(&cookie), 403, "verification_required").await;
    }
    refused(&h, "/api/me/password/set", json!({"new_password":NEW_PASSWORD}), Some(&cookie), 403, "verification_required").await;
    refused(&h, "/api/me/verify", json!({"password":NEW_PASSWORD}), Some(&cookie), 403, "proof_rejected").await;
    ok(&h, "/api/me/verify", json!({"password":PASSWORD}), Some(&cookie)).await;
    let passkey = add(&h, &key, &cookie).await;
    age(&h);
    let options = ok(&h, "/api/me/verify/passkey/options", json!({}), Some(&cookie)).await;
    assert_eq!(options["allow"][0]["id"], b64(&key.id));
    // Another browser of the same account cannot use this challenge.
    let peer = h.login("root.admin", PASSWORD).await;
    refused(&h, "/api/me/verify/passkey", key.get(&options, &id), Some(&peer), 403, "proof_rejected").await;
    let assertion = key.get(&options, &id);
    ok(&h, "/api/me/verify/passkey", assertion.clone(), Some(&cookie)).await;
    refused(&h, "/api/me/verify/passkey", assertion, Some(&cookie), 403, "proof_rejected").await;
    ok(&h, &format!("/api/me/passkeys/{passkey}/remove"), json!({}), Some(&cookie)).await;
    // Another member's passkey proves nothing here.
    let member = h.member(&cookie, "member").await["id"].as_str().unwrap().to_owned();
    let theirs = h.login("member", PASSWORD).await;
    let foreign = Key::new();
    let foreign_id = add(&h, &foreign, &theirs).await;
    let options = ok(&h, "/api/me/verify/passkey/options", json!({}), Some(&cookie)).await;
    refused(&h, "/api/me/verify/passkey", foreign.get(&options, &member), Some(&cookie), 403, "proof_rejected").await;
    for action in ["rename", "remove"] {
        let body = if action == "rename" { json!({"name":"x"}) } else { json!({}) };
        refused(&h, &format!("/api/me/passkeys/{foreign_id}/{action}"), body, Some(&cookie), 404, "route_not_found").await;
    }
    h.stop().await;
}

#[tokio::test]
async fn removing_the_password_signs_everything_out() {
    let h = Harness::new().await;
    let id = h.setup().await["id"].as_str().unwrap().to_owned();
    let cookie = h.login("root.admin", PASSWORD).await;
    refused(&h, "/api/me/password/remove", json!({}), Some(&cookie), 409, "last_sign_in_method").await;
    let key = Key::new();
    add(&h, &key, &cookie).await;
    let host_key = native(&h, "root.admin", PASSWORD).await.unwrap();
    let r = h.post("/api/me/password/remove", json!({}), Some(&cookie)).await;
    assert_eq!(r.status(), 200);
    assert!(r.headers()["set-cookie"].to_str().unwrap().contains("Max-Age=0"));
    error(h.get("/api/me", Some(&cookie)).await, 401, "authentication_failed").await;
    assert!(h.service.validate_hostkey(&host_key).await.is_err());
    assert_eq!(native(&h, "root.admin", PASSWORD).await, Err("authentication_failed"));
    refused(&h, "/api/login", json!({"username":"root.admin","password":PASSWORD}), NONE, 401, "authentication_failed").await;
    let cookie = login(&h, &key, &id).await;
    age(&h);
    refused(&h, "/api/me/verify", json!({"password":PASSWORD}), Some(&cookie), 403, "proof_rejected").await;
    h.stop().await;
}

#[tokio::test]
async fn app_codes_sign_in_one_app_once() {
    let h = Harness::new().await;
    let key = Key::new();
    let id = setup(&h, &key).await;
    let cookie = login(&h, &key, &id).await;
    let replaced = ok(&h, "/api/me/app-code", json!({}), Some(&cookie)).await["code"].as_str().unwrap().to_owned();
    let made = ok(&h, "/api/me/app-code", json!({}), Some(&cookie)).await;
    assert!(made["expires_at"].is_string());
    let code = made["code"].as_str().unwrap();
    assert_eq!(native(&h, "root.admin", &replaced).await, Err("authentication_failed"));
    refused(&h, "/api/login", json!({"username":"root.admin","password":code}), NONE, 401, "authentication_failed").await;
    let host_key = native(&h, "root.admin", &code.to_lowercase().replace('-', " ")).await.unwrap();
    h.service.validate_hostkey(&host_key).await.unwrap();
    assert_eq!(native(&h, "root.admin", code).await, Err("authentication_failed"));
    // Expiry, and any revocation, ends a code.
    let code = ok(&h, "/api/me/app-code", json!({}), Some(&cookie)).await["code"].as_str().unwrap().to_owned();
    rusqlite::Connection::open(h.database()).unwrap().execute("UPDATE app_codes SET expires_at=expires_at-600", []).unwrap();
    assert_eq!(native(&h, "root.admin", &code).await, Err("authentication_failed"));
    ok(&h, "/api/me/password/set", json!({"new_password":PASSWORD}), Some(&cookie)).await;
    let code = ok(&h, "/api/me/app-code", json!({}), Some(&cookie)).await["code"].as_str().unwrap().to_owned();
    // The password signs in without spending the code.
    native(&h, "root.admin", PASSWORD).await.unwrap();
    assert_eq!(rows(&h, "SELECT count(*) FROM app_codes"), 1);
    ok(&h, "/api/password", json!({"current_password":PASSWORD,"new_password":NEW_PASSWORD}), Some(&cookie)).await;
    assert_eq!(rows(&h, "SELECT count(*) FROM app_codes"), 0);
    assert_eq!(native(&h, "root.admin", &code).await, Err("authentication_failed"));
    login(&h, &key, &id).await;
    h.stop().await;
}

#[tokio::test]
async fn invitations_and_resets_accept_exactly_one_method() {
    let h = Harness::new().await;
    h.setup().await;
    let admin = h.login("root.admin", PASSWORD).await;
    let token = h.invite(&admin).await;
    let options_for = |token: &str, name: &str| json!({"kind":"invite","token":token,"username":name});
    let options = ok(&h, "/api/passkeys/claim/options", options_for(&token, "member"), NONE).await;
    let key = Key::new();
    let passkey = key.claim(&options);
    refused(&h, "/api/passkeys/claim/options", options_for(&token, "root.admin"), NONE, 409, "username_unavailable").await;
    refused(&h, "/api/passkeys/claim/options", json!({"kind":"reset","token":token}), NONE, 403, "capability_invalid").await;
    refused(&h, "/api/passkeys/claim/options", json!({"kind":"reset","token":token,"username":"member"}), NONE, 400, "invalid_request").await;
    refused(&h, "/api/passkeys/claim/options", json!({"kind":"invite","token":token}), NONE, 400, "invalid_request").await;
    let claim = |body: Value| { let mut body = body; body["token"] = json!(token); body };
    refused(&h, "/api/invitations/claim", claim(json!({"username":"member"})), NONE, 400, "invalid_request").await;
    refused(&h, "/api/invitations/claim", claim(json!({"username":"member","password":PASSWORD,"passkey":passkey})), NONE, 400, "invalid_request").await;
    // The passkey names one username and account; neither can be swapped.
    refused(&h, "/api/invitations/claim", claim(json!({"username":"other","passkey":passkey})), NONE, 422, "passkey_invalid").await;
    let mut moved = passkey.clone();
    moved["account_id"] = json!(b64(&[1; 32]));
    refused(&h, "/api/invitations/claim", claim(json!({"username":"member","passkey":moved})), NONE, 422, "passkey_invalid").await;
    let member = ok(&h, "/api/invitations/claim", claim(json!({"username":"member","passkey":passkey})), NONE).await;
    let id = member["id"].as_str().unwrap().to_owned();
    assert_eq!(member["role"], "member");
    let cookie = login(&h, &key, &id).await;
    let code = ok(&h, "/api/me/app-code", json!({}), Some(&cookie)).await["code"].as_str().unwrap().to_owned();

    // A reset replaces every method and ends everything.
    let reset = h.reset_link(&admin, &id).await;
    let options = ok(&h, "/api/passkeys/claim/options", json!({"kind":"reset","token":reset}), NONE).await;
    assert_eq!((&options["user_id"], &options["username"]), (&json!(id), &json!("member")));
    let next = Key::new();
    refused(&h, "/api/resets/claim", json!({"token":reset,"passkey":next.claim(&options)}), NONE, 400, "invalid_request").await;
    ok(&h, "/api/resets/claim", json!({"token":reset,"passkey":next.create(&options)}), NONE).await;
    error(h.get("/api/me", Some(&cookie)).await, 401, "authentication_failed").await;
    assert_eq!(native(&h, "member", &code).await, Err("authentication_failed"));
    let options = ok(&h, "/api/passkeys/login/options", json!({}), NONE).await;
    refused(&h, "/api/passkeys/login", key.get(&options, &id), NONE, 401, "authentication_failed").await;
    login(&h, &next, &id).await;
    let reset = h.reset_link(&admin, &id).await;
    ok(&h, "/api/resets/claim", json!({"token":reset,"new_password":NEW_PASSWORD}), NONE).await;
    let cookie = h.login("member", NEW_PASSWORD).await;
    assert_eq!(security(&h, &cookie).await["passkeys"], json!([]));
    add(&h, &next, &cookie).await;
    ok(&h, "/api/me/app-code", json!({}), Some(&cookie)).await;
    ok(&h, &format!("/api/admin/accounts/{id}/disable"), json!({}), Some(&admin)).await;
    let options = ok(&h, "/api/passkeys/login/options", json!({}), NONE).await;
    refused(&h, "/api/passkeys/login", next.get(&options, &id), NONE, 401, "authentication_failed").await;
    assert_eq!(rows(&h, "SELECT count(*) FROM app_codes"), 0);
    h.stop().await;
}

#[tokio::test]
async fn an_account_keeps_at_most_twenty_passkeys() {
    let h = Harness::new().await;
    h.setup().await;
    let cookie = h.login("root.admin", PASSWORD).await;
    let mut options = Value::Null;
    for _ in 0..20 {
        options = ok(&h, "/api/me/passkeys/options", json!({}), Some(&cookie)).await;
        ok(&h, "/api/me/passkeys", Key::new().create(&options), Some(&cookie)).await;
    }
    assert_eq!(options["exclude"].as_array().unwrap().len(), 19);
    refused(&h, "/api/me/passkeys/options", json!({}), Some(&cookie), 409, "passkey_limit").await;
    h.stop().await;
}

#[tokio::test]
async fn a_server_at_an_address_offers_no_passkeys() {
    let h = Harness::new().await;
    let h = Harness::reopen_with_config(h.stop().await,
        meguri_sync_server::Config::new("https://192.0.2.4", "127.0.0.1:0".parse().unwrap()).unwrap()).await;
    let status = h.get("/api/status", NONE).await.json::<Value>().await.unwrap();
    assert_eq!(status["data"]["passkeys"], false);
    let post = |path: &str, body: Value| h.client.post(format!("{}{path}", h.base)).header("origin", "https://192.0.2.4").json(&body).send();
    error(post("/api/passkeys/login/options", json!({})).await.unwrap(), 404, "route_not_found").await;
    let claim = json!({"kind":"setup","token":h.setup_token,"username":"root"});
    error(post("/api/passkeys/claim/options", claim).await.unwrap(), 404, "route_not_found").await;
    h.stop().await;
}

#[tokio::test]
async fn a_page_that_shows_another_account_cannot_act() {
    let h = Harness::new().await;
    let id = h.setup().await["id"].as_str().unwrap().to_owned();
    let cookie = h.login("root.admin", PASSWORD).await;
    let shown = |request: reqwest::RequestBuilder, id: &str| request.header("origin", ORIGIN)
        .header("cookie", &cookie).header("x-meguri-expected-account", id).send();
    let other = b64(&[7; 32]);
    for path in ["verify/passkey/options", "passkeys/options", "password/remove", "app-code", "sign-out-everywhere", "passkeys/unknown/remove"] {
        let post = h.client.post(format!("{}/api/me/{path}", h.base)).json(&json!({}));
        error(shown(post, &other).await.unwrap(), 409, "stale_authority").await;
    }
    // These read their body first, so it has to be well formed.
    let key = Key::new();
    let options = json!({"rp_id":"sync.example.test","challenge":b64(&[7; 64])});
    for (path, body) in [
        ("verify", json!({"password":PASSWORD})),
        ("verify/passkey", key.get(&options, &id)),
        ("passkeys", key.create(&options)),
        ("password/set", json!({"new_password":NEW_PASSWORD})),
        ("passkeys/unknown/rename", json!({"name":"Name"})),
    ] {
        let post = h.client.post(format!("{}/api/me/{path}", h.base)).json(&body);
        error(shown(post, &other).await.unwrap(), 409, "stale_authority").await;
    }
    let replace = h.client.post(format!("{}/api/password", h.base)).json(&json!({"current_password":PASSWORD,"new_password":NEW_PASSWORD}));
    error(shown(replace, &other).await.unwrap(), 409, "stale_authority").await;
    let get = || h.client.get(format!("{}/api/me/security", h.base));
    error(shown(get(), &other).await.unwrap(), 409, "stale_authority").await;
    error(shown(get(), "short").await.unwrap(), 400, "invalid_request").await;
    assert_eq!(shown(get(), &id).await.unwrap().status(), 200);
    h.stop().await;
}

#[tokio::test]
async fn operator_recovery_and_deletion_leave_no_passkey_behind() {
    let h = Harness::new().await;
    let (key, member) = (Key::new(), Key::new());
    let id = setup(&h, &key).await;
    let cookie = login(&h, &key, &id).await;
    let token = h.invite(&cookie).await;
    let options = ok(&h, "/api/passkeys/claim/options", json!({"kind":"invite","token":token,"username":"member"}), NONE).await;
    ok(&h, "/api/invitations/claim", json!({"token":token,"username":"member","passkey":member.claim(&options)}), NONE).await;
    let member_id = options["user_id"].as_str().unwrap().to_owned();
    let session = login(&h, &member, &member_id).await;
    ok(&h, "/api/me/app-code", json!({}), Some(&session)).await;
    ok(&h, &format!("/api/admin/accounts/{member_id}/disable"), json!({}), Some(&cookie)).await;
    ok(&h, &format!("/api/admin/accounts/{member_id}/delete"), json!({}), Some(&cookie)).await;
    for table in ["passkeys", "passwordless", "app_codes"] {
        assert_eq!(rows(&h, &format!("SELECT count(*) FROM {table} WHERE account_id='{member_id}'")), 0, "{table}");
    }
    let temp = h.stop().await;
    let root = meguri_sync_server::DataRoot::acquire(&temp.path().join("owner"), false).unwrap();
    meguri_sync_server::Service::recover_admin(root, id.clone(), NEW_PASSWORD.into(), false).await.unwrap();
    let h = Harness::reopen(temp).await;
    let options = ok(&h, "/api/passkeys/login/options", json!({}), NONE).await;
    refused(&h, "/api/passkeys/login", key.get(&options, &id), NONE, 401, "authentication_failed").await;
    let cookie = h.login("root.admin", NEW_PASSWORD).await;
    let state = security(&h, &cookie).await;
    assert_eq!((&state["password"], &state["passkeys"]), (&json!(true), &json!([])));
    h.stop().await;
}

/// Runs `first` up to `at`, then `second` to its end, then lets `first` finish.
#[cfg(feature = "test-hooks")]
async fn overtaken(h: &Harness, at: &'static str, first: (&str, Value, Option<&str>), second: (&str, Value, &str)) -> reqwest::Response {
    let pause = h.service.hooks.arm(at);
    let mut request = h.client.post(format!("{}{}", h.base, first.0)).header("origin", ORIGIN).json(&first.1);
    if let Some(cookie) = first.2 {
        request = request.header("cookie", cookie);
    }
    let running = tokio::spawn(request.send());
    within(pause.arrived()).await;
    let r = within(h.post(second.0, second.1, Some(second.2))).await;
    pause.resume();
    assert_eq!(r.status(), 200, "{at}");
    within(running).await.unwrap().unwrap()
}

#[cfg(feature = "test-hooks")]
#[tokio::test]
async fn work_in_flight_ends_with_the_passkey_or_session_that_started_it() {
    let h = Harness::new().await;
    let id = h.setup().await["id"].as_str().unwrap().to_owned();
    let actor = h.login("root.admin", PASSWORD).await;
    let out = || ("/api/me/sign-out-everywhere", json!({}));
    // The passkey goes while it signs in.
    let key = Key::new();
    let passkey = add(&h, &key, &actor).await;
    let options = ok(&h, "/api/passkeys/login/options", json!({}), NONE).await;
    let remove = format!("/api/me/passkeys/{passkey}/remove");
    let r = overtaken(&h, "passkey_login_after_proof", ("/api/passkeys/login", key.get(&options, &id), None), (&remove, json!({}), &actor)).await;
    error(r, 401, "authentication_failed").await;
    // Everything else ends with its session.
    let kept = Key::new();
    let kept_id = add(&h, &kept, &actor).await;
    for (at, path) in [
        ("verify_after_proof", "/api/me/verify".to_owned()),
        ("passkey_add_before_commit", "/api/me/passkeys".into()),
        ("passkey_remove_before_commit", format!("/api/me/passkeys/{kept_id}/remove")),
    ] {
        let (first, second) = (login(&h, &kept, &id).await, login(&h, &kept, &id).await);
        let body = match at {
            "verify_after_proof" => json!({"password":PASSWORD}),
            "passkey_add_before_commit" => Key::new().create(&ok(&h, "/api/me/passkeys/options", json!({}), Some(&first)).await),
            _ => json!({}),
        };
        let r = overtaken(&h, at, (&path, body, Some(&first)), (out().0, out().1, &second)).await;
        error(r, 401, "authentication_failed").await;
        assert_eq!(rows(&h, "SELECT count(*) FROM passkeys"), 1, "{at}");
    }
    // Removing the password holds the barrier that signing out everywhere waits for.
    let first = login(&h, &kept, &id).await;
    let r = overtaken(&h, "password_remove_with_barrier", ("/api/me/password/remove", json!({}), Some(&first)), ("/api/logout", json!({}), &first)).await;
    error(r, 401, "authentication_failed").await;
    assert_eq!(rows(&h, "SELECT count(*) FROM passwordless"), 0);
    let first = login(&h, &kept, &id).await;
    ok(&h, "/api/me/password/remove", json!({}), Some(&first)).await;
    let (first, second) = (login(&h, &kept, &id).await, login(&h, &kept, &id).await);
    let r = overtaken(&h, "password_set_before_commit", ("/api/me/password/set", json!({"new_password":NEW_PASSWORD}), Some(&first)), (out().0, out().1, &second)).await;
    error(r, 401, "authentication_failed").await;
    assert_eq!(rows(&h, "SELECT count(*) FROM passwordless"), 1);
    h.stop().await;
}

#[cfg(feature = "test-hooks")]
#[tokio::test]
async fn an_interrupted_claim_resumes_only_with_the_same_passkey() {
    let h = Harness::new().await;
    let (key, other) = (Key::new(), Key::new());
    let ask = json!({"kind":"setup","token":h.setup_token,"username":"admin"});
    let options = ok(&h, "/api/passkeys/claim/options", ask, NONE).await;
    let claim = |passkey: Value| json!({"token":h.setup_token,"username":"admin","passkey":passkey});
    let (body, another) = (claim(key.claim(&options)), claim(other.claim(&options)));
    let by_password = json!({"token":h.setup_token,"username":"admin","password":PASSWORD});
    let pause = h.service.hooks.arm("claim_after_reserve");
    let first = tokio::spawn(h.client.post(format!("{}/api/setup", h.base)).header("origin", ORIGIN).json(&body).send());
    within(pause.arrived()).await;
    let account = h.path().join("state/accounts").join(options["user_id"].as_str().unwrap());
    let blocker = account.join("media");
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir(&account).unwrap();
    std::fs::set_permissions(&account, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(&blocker, b"not a directory").unwrap();
    pause.resume();
    error(within(first).await.unwrap().unwrap(), 503, "provision_unavailable").await;
    std::fs::remove_file(blocker).unwrap();
    for refused_body in [another, by_password] {
        refused(&h, "/api/setup", refused_body, NONE, 409, "claim_in_progress").await;
    }
    // Its challenge is already used; only the reservation counts now.
    let made = ok(&h, "/api/setup", body, NONE).await;
    assert_eq!(made["id"], options["user_id"]);
    login(&h, &key, made["id"].as_str().unwrap()).await;
    h.stop().await;
}

#[tokio::test]
async fn attempts_spend_the_client_and_account_budgets() {
    let h = Harness::new().await;
    let key = Key::new();
    let nobody = b64(&[7; 32]);
    let options = ok(&h, "/api/passkeys/login/options", json!({}), NONE).await;
    for _ in 0..20 {
        refused(&h, "/api/passkeys/login", key.get(&options, &nobody), NONE, 401, "authentication_failed").await;
    }
    refused(&h, "/api/passkeys/login", key.get(&options, &nobody), NONE, 429, "rate_limited").await;
    h.stop().await;
    let h = Harness::new().await;
    h.setup().await;
    let cookie = h.login("root.admin", PASSWORD).await;
    for n in 0..10 {
        let (path, body) = if n % 2 == 0 { ("verify", json!({"password":NEW_PASSWORD})) } else { ("verify/passkey", key.get(&options, &nobody)) };
        refused(&h, &format!("/api/me/{path}"), body, Some(&cookie), 403, "proof_rejected").await;
    }
    for (path, body) in [("verify", json!({"password":PASSWORD})), ("password/set", json!({"new_password":NEW_PASSWORD})), ("password/remove", json!({}))] {
        refused(&h, &format!("/api/me/{path}"), body, Some(&cookie), 429, "rate_limited").await;
    }
    h.stop().await;
}

#[tokio::test]
async fn startup_refuses_accounts_without_a_way_in_and_impossible_codes() {
    for damage in [
        "INSERT INTO passwordless SELECT id FROM accounts",
        "INSERT INTO app_codes(account_id,hash,generation,expires_at) SELECT id,zeroblob(32),generation+1,9 FROM accounts",
    ] {
        let h = Harness::new().await;
        h.setup().await;
        let database = h.database();
        let temp = h.stop().await;
        let root = meguri_sync_server::DataRoot::acquire(&temp.path().join("owner"), false).unwrap();
        root.check_initialized().unwrap();
        rusqlite::Connection::open(database).unwrap().execute(damage, []).unwrap();
        assert!(root.check_initialized().is_err(), "{damage}");
    }
}

#[cfg(feature = "test-hooks")]
#[tokio::test]
async fn an_upgrade_killed_before_its_commit_starts_over() {
    use std::process::{Command, Stdio};
    let h = Harness::new().await;
    h.setup().await;
    let database = h.database();
    let temp = h.stop().await;
    let (path, signal) = (temp.path().join("owner"), temp.path().join("signal"));
    let db = rusqlite::Connection::open(&database).unwrap();
    db.execute_batch("DROP TABLE session_proofs; DROP TABLE app_codes; DROP TABLE passwordless; DROP TABLE passkeys; PRAGMA user_version=8;").unwrap();
    drop(db);
    let mut child = Child(Command::new(binary()).args(["serve", path.to_str().unwrap(), ORIGIN, "127.0.0.1:0"])
        .env("MEGURI_TEST_KILL_PHASE", "passkey_migration_before_commit").env("MEGURI_TEST_SIGNAL_FILE", &signal)
        .stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    wait_file(&signal, &mut child).await;
    child.0.kill().unwrap();
    child.0.wait().unwrap();
    let state = || rusqlite::Connection::open(&database).unwrap()
        .query_row("SELECT (SELECT user_version FROM pragma_user_version),count(*) FROM sqlite_schema WHERE name IN ('passkeys','passwordless','session_proofs','app_codes')", [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).unwrap();
    assert_eq!(state(), (8, 0));
    let h = Harness::reopen(temp).await;
    assert_eq!(state(), (9, 4));
    let cookie = h.login("root.admin", PASSWORD).await;
    add(&h, &Key::new(), &cookie).await;
    h.stop().await;
}
