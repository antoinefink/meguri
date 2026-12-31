// SPDX-License-Identifier: MIT
//! API keys over real HTTP, metadata and collections (meguri-sync-api).
use crate::support;
use serde_json::{Value, json};
use support::*;

const KEYS: &str = "/api/me/api-keys";

async fn data(response: reqwest::Response, status: u16) -> Value {
    assert_eq!(response.status(), status);
    response.json::<Value>().await.unwrap()["data"].clone()
}
/// The key itself and its ID.
pub(crate) async fn create(h: &Harness, cookie: &str, name: &str, access: &str) -> (String, String) {
    let made = data(h.post(KEYS, json!({"name":name,"access":access}), Some(cookie)).await, 201).await;
    assert_eq!(made["details"]["name"], name);
    assert_eq!(made["details"]["access"], access);
    (made["key"].as_str().unwrap().into(), made["details"]["id"].as_str().unwrap().into())
}
async fn list(h: &Harness, cookie: &str) -> Vec<Value> {
    data(h.get(KEYS, Some(cookie)).await, 200).await["keys"].as_array().unwrap().clone()
}
/// As another application calls it: no cookie and no Origin.
pub(crate) async fn call(h: &Harness, key: &str, tool: &str, arguments: Value) -> (u16, Value) {
    let response = h.client.post(format!("{}/api/v1/{tool}", h.base)).bearer_auth(key).json(&arguments).send().await.unwrap();
    (response.status().as_u16(), response.json().await.unwrap())
}
pub(crate) async fn ok(h: &Harness, key: &str, tool: &str, arguments: Value) -> Value {
    let (status, value) = call(h, key, tool, arguments).await;
    assert_eq!(status, 200, "{tool}: {value}");
    value
}
pub(crate) async fn fails(h: &Harness, key: &str, tool: &str, arguments: Value, status: u16, code: &str) {
    let (got, value) = call(h, key, tool, arguments).await;
    assert_eq!((got, value["error"]["code"].as_str().unwrap()), (status, code), "{tool}: {value}");
}
async fn create_deck(h: &Harness, key: &str, name: &str) {
    let plan = ok(h, key, "create_deck", json!({"name":name})).await;
    assert_eq!(plan["status"], "preview");
    let done = ok(h, key, "apply_changes", json!({"plan_id":plan["plan_id"],"request_id":name.replace(' ', "-")})).await;
    assert_eq!(done["status"], "committed");
}
async fn has_deck(h: &Harness, key: &str, name: &str) -> bool {
    ok(h, key, "list_decks_and_note_types", json!({"kind":"deck"})).await["decks"].as_array().unwrap().iter().any(|deck| deck["name"] == name)
}
fn execute(h: &Harness, sql: &str) { rusqlite::Connection::open(h.database()).unwrap().execute(sql, []).unwrap(); }

#[tokio::test]
async fn a_key_reads_or_writes_the_collection_of_its_own_account_only() {
    let h = Harness::new().await;
    h.setup().await;
    let admin = h.login("root.admin", PASSWORD).await;
    h.member(&admin, "member.one").await;
    let member = h.login("member.one", PASSWORD).await;
    let (write, write_id) = create(&h, &admin, "Sync script", "read_write").await;
    let (read, _) = create(&h, &admin, "Dashboard", "read").await;
    let (other, _) = create(&h, &member, "Dashboard", "read_write").await;
    for key in [&write, &read, &other] { assert!(key.strip_prefix("meguri_").is_some_and(|rest| rest.len() == 43)); }
    create_deck(&h, &write, "Generated API deck").await;
    assert!(has_deck(&h, &read, "Generated API deck").await);
    assert!(!has_deck(&h, &other, "Generated API deck").await);
    fails(&h, &read, "create_deck", json!({"name":"Refused"}), 403, "read_only_key").await;
    let capabilities = ok(&h, &write, "get_capabilities", json!({})).await;
    assert_eq!((&capabilities["modes"]["management"], &capabilities["modes"]["preview_media"]), (&json!(true), &json!(true)));
    let response = h.client.post(format!("{}/api/v1/get_deck_tree", h.base)).bearer_auth(&read).send().await.unwrap();
    assert_eq!((response.status().as_u16(), &response.headers()["cache-control"]), (200, &"no-store".parse().unwrap()));
    assert!(response.headers().get("access-control-allow-origin").is_none());
    // The temporary credential of a download works beside the key.
    let ticket = ok(&h, &read, "download_collection", json!({})).await;
    let file = h.client.get(format!("{}/api/mcp/collection-download", h.base)).bearer_auth(ticket["download_token"].as_str().unwrap()).send().await.unwrap();
    assert_eq!(file.status(), 200);
    assert!(file.bytes().await.unwrap().starts_with(b"SQLite format 3\0"));
    assert_eq!(ok(&h, &write, "prepare_media_upload", json!({})).await["upload_id"].as_str().unwrap().len(), 43);
    // The same key is a bearer of /mcp, and of nothing else.
    let mcp = |key: &str| h.client.post(format!("{}/mcp", h.base)).bearer_auth(key).header("mcp-protocol-version", "2025-11-25")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"get_deck_tree","arguments":{}}})).send();
    assert_eq!(mcp(&read).await.unwrap().json::<Value>().await.unwrap()["result"]["isError"], false);
    assert_eq!(mcp("meguri_short").await.unwrap().status(), 401);
    assert_eq!(h.client.get(format!("{}{KEYS}", h.base)).bearer_auth(&write).send().await.unwrap().status(), 401);
    // The list says when a key was used and never holds a key; only digests are stored.
    let keys = list(&h, &admin).await;
    assert_eq!(keys.iter().map(|key| key["name"].as_str().unwrap()).collect::<Vec<_>>(), ["Sync script", "Dashboard"]);
    assert!(keys.iter().all(|key| key["last_used_at"].is_string()));
    assert!(!json!(keys).to_string().contains("meguri_"));
    for suffix in ["", "-wal"] {
        let bytes = std::fs::read(h.database().with_file_name(format!("accounts.sqlite{suffix}"))).unwrap_or_default();
        for key in [&write, &read] { assert!(!bytes.windows(43).any(|part| part == &key.as_bytes()[7..])); }
    }
    // Another account's revocation changes nothing and says nothing.
    data(h.post(&format!("{KEYS}/{write_id}/revoke"), json!({}), Some(&member)).await, 200).await;
    assert!(has_deck(&h, &write, "Generated API deck").await);
    data(h.post(&format!("{KEYS}/{write_id}/revoke"), json!({}), Some(&admin)).await, 200).await;
    fails(&h, &write, "get_capabilities", json!({}), 401, "invalid_key").await;
    assert!(has_deck(&h, &read, "Generated API deck").await);
    assert_eq!(list(&h, &admin).await.len(), 1);
    h.stop().await;
}

#[tokio::test]
async fn a_key_outlives_password_changes_sign_outs_restarts_and_data_resets() {
    let h = Harness::new().await;
    h.setup().await;
    let cookie = h.login("root.admin", PASSWORD).await;
    let (key, id) = create(&h, &cookie, "Long lived", "read_write").await;
    let plan = ok(&h, &key, "create_deck", json!({"name":"Started before"})).await;
    data(h.post("/api/password", json!({"current_password":PASSWORD,"new_password":NEW_PASSWORD}), Some(&cookie)).await, 200).await;
    // The key goes on; work it began under the old credentials does not.
    let (status, stale) = call(&h, &key, "apply_changes", json!({"plan_id":plan["plan_id"],"request_id":"stale"})).await;
    assert_ne!(status, 200, "{stale}");
    assert_ne!(status, 401, "{stale}");
    assert!(!has_deck(&h, &key, "Started before").await);
    create_deck(&h, &key, "After password").await;
    let cookie = h.login("root.admin", NEW_PASSWORD).await;
    data(h.post("/api/me/sign-out-everywhere", json!({}), Some(&cookie)).await, 200).await;
    assert_eq!(h.get("/api/me", Some(&cookie)).await.status(), 401);
    create_deck(&h, &key, "After sign out").await;
    let h = Harness::reopen(h.stop().await).await;
    create_deck(&h, &key, "After restart").await;
    let cookie = h.login("root.admin", NEW_PASSWORD).await;
    let keys = data(h.get(KEYS, Some(&cookie)).await, 200).await;
    assert_eq!(keys["keys"][0]["id"], id.as_str());
    // A reset empties the collection; the key then acts on the new one.
    let account = keys["account_id"].as_str().unwrap();
    data(h.post(&format!("/api/admin/accounts/{account}/reset-data"), json!({}), Some(&cookie)).await, 200).await;
    assert!(!has_deck(&h, &key, "After restart").await);
    create_deck(&h, &key, "After reset").await;
    h.stop().await;
}

#[tokio::test]
async fn disabling_or_deleting_an_account_ends_its_keys() {
    let h = Harness::new().await;
    h.setup().await;
    let admin = h.login("root.admin", PASSWORD).await;
    let (kept, _) = create(&h, &admin, "Kept", "read").await;
    for (name, action) in [("member.one", "disable"), ("member.two", "delete")] {
        let id = h.member(&admin, name).await["id"].as_str().unwrap().to_owned();
        let (key, _) = create(&h, &h.login(name, PASSWORD).await, "Ended", "read").await;
        ok(&h, &key, "get_capabilities", json!({})).await;
        data(h.post(&format!("/api/admin/accounts/{id}/{action}"), json!({}), Some(&admin)).await, 200).await;
        fails(&h, &key, "get_capabilities", json!({}), 401, "invalid_key").await;
        // Operator recovery that enables the account again does not bring the key back.
        execute(&h, "UPDATE accounts SET enabled=1");
        fails(&h, &key, "get_capabilities", json!({}), 401, "invalid_key").await;
    }
    ok(&h, &kept, "get_capabilities", json!({})).await;
    h.stop().await;
}

#[tokio::test]
async fn creating_a_key_needs_recent_proof_a_valid_request_and_room() {
    let h = Harness::new().await;
    h.setup().await;
    let cookie = h.login("root.admin", PASSWORD).await;
    let request = |name: &str| json!({"name":name,"access":"read"});
    error(h.post(KEYS, request("No session"), None).await, 401, "authentication_failed").await;
    execute(&h, "UPDATE session_proofs SET verified_at=verified_at-601");
    error(h.post(KEYS, request("Old proof"), Some(&cookie)).await, 403, "verification_required").await;
    data(h.post("/api/me/verify", json!({"password":PASSWORD}), Some(&cookie)).await, 200).await;
    for name in ["", "  ", "a\nb", &"n".repeat(65)] { error(h.post(KEYS, request(name), Some(&cookie)).await, 422, "validation_failed").await; }
    for body in [json!({"name":"No access"}), json!({"name":"Odd","access":"manage"}), json!({"name":"Extra","access":"read","scope":"all"})] {
        error(h.post(KEYS, body, Some(&cookie)).await, 400, "invalid_request").await;
    }
    for index in 0..20 { create(&h, &cookie, &format!("Key {index}"), "read").await; }
    error(h.post(KEYS, request("One too many"), Some(&cookie)).await, 409, "api_key_limit").await;
    let keys = list(&h, &cookie).await;
    assert_eq!((keys.len(), &keys[0]["last_used_at"]), (20, &Value::Null));
    h.stop().await;
}
