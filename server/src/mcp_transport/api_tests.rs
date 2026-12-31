// SPDX-License-Identifier: MIT
//! The API envelope over the generated fixture (meguri-sync-api P2, P3).
use super::*;

impl Running {
    fn api(&self, tool: &str, key: &str) -> reqwest::RequestBuilder {
        reqwest::Client::builder().timeout(Duration::from_secs(5)).build().unwrap()
            .post(self.url.replace("/mcp", &format!("/api/v1/{tool}"))).bearer_auth(key)
    }
    fn called(&self) -> Vec<&'static str> { self.fixture.calls.lock().unwrap().iter().map(|call| call.1).collect() }
}
async fn refused(request: reqwest::RequestBuilder, status: u16, code: &str) -> reqwest::header::HeaderMap {
    let response = request.send().await.unwrap();
    assert_eq!(response.status(), status, "{code}");
    let headers = response.headers().clone();
    let value: Value = response.json().await.unwrap();
    assert_eq!(value["error"]["code"], code);
    assert!(!value["error"]["message"].as_str().unwrap().is_empty());
    headers
}

#[tokio::test]
async fn a_call_returns_the_same_structured_result_as_mcp_without_its_envelope() {
    let server = Running::start().await;
    let arguments = json!({"note_id":"9007199254740993","purpose":"Generated goal"});
    let api = server.api("search_notes", "generated-key-read").json(&arguments).send().await.unwrap();
    assert_eq!(api.status(), 200);
    assert_eq!(api.headers()["content-type"], "application/json");
    let mut api: Value = api.json().await.unwrap();
    let mcp: Value = server.message(SUPPORTED_REVISIONS[1], "generated-fixture-a", "tools/call",
        json!({"name":"search_notes","arguments":arguments})).send().await.unwrap().json().await.unwrap();
    api["notes"][0]["fields"]["Front"] = mcp["result"]["structuredContent"]["notes"][0]["fields"]["Front"].clone();
    assert_eq!(api, mcp["result"]["structuredContent"]);
    // Text written for a language model stays on /mcp.
    let page: Value = server.api("search_notes", "generated-key-read").json(&json!({"query":"generated sparse"})).send().await.unwrap().json().await.unwrap();
    assert_eq!(page["next_cursor"], "generated-next-cursor");
    assert!(page.get("bulk_guidance").is_none());
    // No body and no content type means no arguments.
    let decks = server.api("list_decks_and_note_types", "generated-key-read").send().await.unwrap();
    assert_eq!(decks.status(), 200);
    assert_eq!(server.called(), ["search_notes", "search_notes", "search_notes", "list_decks_and_note_types"]);
    server.stop().await;
}

#[tokio::test]
async fn refusals_have_one_shape_and_reach_no_tool() {
    let server = Running::start().await;
    let json = |tool, key| server.api(tool, key).json(&json!({}));
    for bearer in ["generated-unknown", "generated-fixture-a"] {
        assert_eq!(refused(json("get_capabilities", bearer), 401, "invalid_key").await["www-authenticate"], "Bearer");
    }
    refused(reqwest::Client::new().post(server.url.replace("/mcp", "/api/v1/get_capabilities")), 401, "invalid_key").await;
    // An OAuth access token is refused with the challenge its client needs.
    assert_eq!(refused(json("get_capabilities", "generated-fixture-ended"), 401, "invalid_token").await["www-authenticate"], "Bearer generated end");
    assert_eq!(refused(json("submit_reviews", "generated-fixture-read"), 403, "insufficient_scope").await["www-authenticate"], "Bearer generated scope");
    refused(json("get_capabilities", "generated-key-unavailable"), 503, "unavailable").await;
    for tool in ["create_note", "apply_changes", "store_media", "delete_notes"] { refused(json(tool, "generated-key-read"), 403, "read_only_key").await; }
    for tool in ["missing_tool", "tools", "search_notes%20"] { refused(json(tool, "generated-key-write"), 404, "unknown_tool").await; }
    refused(json("get_capabilities", "generated-key-read").header("origin", "https://other.example"), 403, "origin_rejected").await;
    refused(server.api("search_notes", "generated-key-read").body("{}"), 415, "unsupported_content_type").await;
    refused(server.api("search_notes?limit=1", "generated-key-read"), 400, "invalid_input").await;
    refused(server.api("search_notes", "generated-key-read").json(&json!({"query":"x".repeat(MAX_REQUEST_BYTES)})), 413, "request_too_large").await;
    for body in ["[]", "null", "{", r#"{"limit":1,"limit":2}"#, r#"{"unknown":1}"#, r#"{"limit":null}"#, r#"{"purpose":1}"#] {
        refused(server.api("search_notes", "generated-key-read").header("content-type", "application/json").body(body), 400, "invalid_input").await;
    }
    let get = reqwest::Client::new().get(server.url.replace("/mcp", "/api/v1/search_notes"));
    assert_eq!(refused(get, 405, "method_not_allowed").await["allow"], "POST");
    assert!(server.called().is_empty());
    // A tool's own failure keeps its error object.
    let edit = json!({"note_id":"1","revision":"generated","add_tags":["generated"]});
    refused(server.api("edit_note", "generated-key-write").json(&edit), 409, "conflict").await;
    server.stop().await;
}

#[tokio::test]
async fn the_api_shares_the_admission_slots_and_stops_with_the_server() {
    let server = Running::start().await;
    let held = server.control.0.slots.clone().acquire_many_owned(CAPACITY as u32).await.unwrap();
    assert_eq!(refused(server.api("get_capabilities", "generated-key-read"), 503, "busy").await["retry-after"], "1");
    drop(held);
    assert_eq!(server.api("get_capabilities", "generated-key-read").send().await.unwrap().status(), 200);
    server.control.close();
    refused(server.api("get_capabilities", "generated-key-read"), 503, "unavailable").await;
    server.stop().await;
}

#[tokio::test]
async fn the_description_lists_every_published_tool_with_its_schema_and_access() {
    let server = Running::start().await;
    let response = reqwest::get(server.url.replace("/mcp", "/api/v1/openapi.json")).await.unwrap();
    assert_eq!(response.status(), 200);
    let value: Value = response.json().await.unwrap();
    assert_eq!(value["openapi"], "3.1.0");
    let tools = descriptors::descriptors();
    assert_eq!(value["paths"].as_object().unwrap().len(), tools.len());
    for tool in tools {
        let name = tool["name"].as_str().unwrap();
        let post = &value["paths"][format!("/{name}")]["post"];
        assert_eq!(post["operationId"], name);
        assert_eq!(post["requestBody"]["content"]["application/json"]["schema"], tool["inputSchema"]);
        assert_eq!(post["x-meguri-access"], if tool["securitySchemes"][0]["scopes"].as_array().unwrap().len() == 1 { "read" } else { "read_write" });
    }
    server.stop().await;
}
