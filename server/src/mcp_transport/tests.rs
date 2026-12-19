// SPDX-License-Identifier: MIT
//! Disposable loopback protocol fixtures only; no accounts, credentials or data
//! from a real installation. These do not establish hosted-client compatibility.
use super::*;
use super::result::tool_result;
#[path = "mcp_read_fixture.rs"]
mod generated_reads;
use std::{collections::BTreeMap, sync::Mutex};

#[derive(Clone, Debug, PartialEq, Eq)]
struct FixtureAuthority(&'static str);
struct Fixture {
    calls: Mutex<Vec<(&'static str, &'static str)>>,
}
impl Authorizer<FixtureAuthority> for Fixture {
    fn authorize<'a>(&'a self, request: AuthorizationRequest<'a>)
        -> BoxFuture<'a, Result<FixtureAuthority, Response>> {
        Box::pin(async move {
            let (account, write) = match request.headers.get("authorization").and_then(|h| h.to_str().ok()) {
                Some("Bearer generated-fixture-a") => ("a", true),
                Some("Bearer generated-fixture-b") => ("b", true),
                Some("Bearer generated-fixture-read") => ("a", false),
                _ => return Err(StatusCode::UNAUTHORIZED.into_response()),
            };
            if !request.required.permits(write,false) {
                let mut response = StatusCode::FORBIDDEN.into_response();
                response.headers_mut().insert("www-authenticate",
                    "Bearer error=\"insufficient_scope\", scope=\"collection:read collection:write\"".parse().unwrap());
                return Err(response);
            }
            Ok(FixtureAuthority(account))
        })
    }
}
impl Backend<FixtureAuthority> for Fixture {
    fn dispatch(&self, authority: FixtureAuthority, call: ToolCall)
        -> BoxFuture<'_, Result<ToolOutput, DispatchFailure>> {
        Box::pin(async move {
            let (name, result) = match call {
                #[cfg(meguri_native_server)]
                ToolCall::Management {..} => return Err(ToolFailure::InvalidInput.into()),
                ToolCall::Read {name,arguments} => {
                    let fixed=crate::collection::mcp::Backend::read_descriptors().into_iter()
                        .find(|(n,_,_)|*n==name).unwrap().0;
                    (fixed,generated_read(authority.0,&name,arguments))
                },
                ToolCall::SearchNotes(input) => {
                    if input.query.as_deref()==Some("generated sparse") {
                        ("search_notes", Ok(ToolOutput::Notes { notes:vec![],
                            next_cursor:Some("generated-next-cursor".into()), scan_incomplete:true }))
                    } else {
                        assert_eq!(input.note_id.as_deref(), Some("9007199254740993"));
                        ("search_notes", Ok(ToolOutput::Notes {
                            notes:vec![Note {
                                added_at:None, edited_at:None,
                                note_id:"9007199254740993".into(), note_type_id:"1".into(),
                                fields:BTreeMap::from([("Front".into(), format!("generated {} <b>data</b>", authority.0))]),
                                tags:vec!["generated".into()], revision:"generated-revision".into(),
                            }], next_cursor:None, scan_incomplete:false,
                        }))
                    }
                }
                ToolCall::ListDecksAndNoteTypes(_) => ("list_decks_and_note_types", Ok(ToolOutput::Catalog {
                    decks:vec![Deck { deck_id:"1".into(), name:"Generated deck".into(), filtered:false }],
                    note_types:vec![NoteType { note_type_id:"1".into(), name:"Generated type".into(),
                        field_names:vec!["Front".into(), "Back".into()] }], next_cursor:None,
                })),
                ToolCall::CreateNote(_) => ("create_note", Ok(ToolOutput::Changed {
                    note_id:"9007199254740994".into(), revision:"generated-created".into(),
                })),
                ToolCall::EditNote(_) => ("edit_note", Err(ToolFailure::Conflict.into())),
                ToolCall::DownloadCollection => ("download_collection", Ok(ToolOutput::Download {
                    download_url:"https://generated.example.test/api/mcp/collection-download".into(), download_token:"A".repeat(43), expires_at:"2026-11-23T14:00:00Z".into(),
                })),
                ToolCall::PrepareMediaUpload => ("prepare_media_upload", Ok(ToolOutput::Upload {
                    upload_id:"A".repeat(43),upload_url:"https://generated.example.test/api/mcp/media-upload".into(),expires_at:"2026-11-22T14:00:00Z".into(),
                })),
            };
            self.calls.lock().unwrap().push((authority.0, name));
            result
        })
    }
}
struct Running {
    url: String,
    fixture: Arc<Fixture>,
    control: Control,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<()>,
}
impl Running {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let config = crate::Config::new("https://mcp-fixture.invalid", address).unwrap();
        let fixture = Arc::new(Fixture { calls:Mutex::new(Vec::new()) });
        let (router, control) = router(&config, fixture.clone(), fixture.clone());
        let (shutdown, stopped) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            axum::serve(listener, router).with_graceful_shutdown(async { let _ = stopped.await; }).await.unwrap();
        });
        Self { url:format!("http://{address}/mcp"), fixture, control, shutdown:Some(shutdown), task }
    }
    fn request(&self, revision: &str, bearer: &str) -> reqwest::RequestBuilder {
        reqwest::Client::builder().timeout(Duration::from_secs(5)).build().unwrap()
            .post(&self.url).header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", revision).bearer_auth(bearer)
    }
    fn message(&self, revision: &str, bearer: &str, method: &str, mut params: Value)
        -> reqwest::RequestBuilder {
        let mut request = self.request(revision, bearer);
        if revision == SUPPORTED_REVISIONS[0] {
            params["_meta"] = modern_meta();
            request = request.header("Mcp-Method", method);
            if method == "tools/call" {
                request = request.header("Mcp-Name", params["name"].as_str().unwrap());
            } else if method == "resources/read" {
                request = request.header("Mcp-Name", params["uri"].as_str().unwrap_or(apps::RESOURCE_URI));
            }
        }
        request.json(&body(method, params))
    }
    async fn stop(mut self) {
        self.control.close();
        self.shutdown.take().unwrap().send(()).unwrap();
        self.task.await.unwrap();
        self.control.idle().await;
    }
}
fn modern_meta() -> Value {
    json!({(wire::VERSION):SUPPORTED_REVISIONS[0],
        (wire::CLIENT_INFO):{"name":"Generated fixture", "version":"1"},
        (wire::CLIENT_CAPABILITIES):{}})
}
#[tokio::test]
async fn attachment_wire_shapes_reject_missing_null_and_duplicate_members_before_dispatch() {
    let valid_file = json!({"download_url":"https://files.oaiusercontent.com/generated","file_id":"generated"});
    for (name,arguments) in [
        ("create_note",json!({"deck_id":"1","note_type_id":"1","fields":{},"files":[valid_file.clone()],"file_fields":["Front"]})),
        ("edit_note",json!({"note_id":"1","revision":"generated","files":[valid_file.clone()],"file_fields":["Front"]})),
        ("prepare_media_upload",json!({})),
    ] {
        let value = body("tools/call",json!({"name":name,"arguments":arguments}));
        let bytes = serde_json::to_vec(&value).unwrap();
        assert!(wire::validate(&axum::http::HeaderMap::new(),value,&bytes).is_ok());
    }
    for arguments in [
        json!({"note_id":"1","revision":"generated","files":[{"download_url":"x"}],"file_fields":["Front"]}),
        json!({"note_id":"1","revision":"generated","files":[{"download_url":"x","file_id":"f","file_name":null}],"file_fields":["Front"]}),
        json!({"note_id":"1","revision":"generated","uploads":null}),
    ] {
        let value = body("tools/call",json!({"name":"edit_note","arguments":arguments}));
        let bytes = serde_json::to_vec(&value).unwrap();
        let response = wire::validate(&axum::http::HeaderMap::new(),value,&bytes).err().unwrap();
        assert_eq!(response.extensions().get::<Diagnostic>().unwrap().outcome,
            Outcome::InvalidParameters(ValidationError::Arguments));
    }
    let duplicate = br#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"edit_note","arguments":{"note_id":"1","revision":"generated","uploads":[{"upload_id":"u","field":"Front","field":"Back"}]}}}"#;
    assert!(super::json::parse(duplicate).is_err());
    // URL size remains a wire error, before authority or acquisition diagnostics.
    for url in [String::new(),"x".repeat(4097)] {
        for (name,mut args) in [
            ("create_note",json!({"deck_id":"1","note_type_id":"1","fields":{}})),
            ("edit_note",json!({"note_id":"1","revision":"generated"})),
        ] {
            args["files"]=json!([{"download_url":url,"file_id":"f"}]);
            args["file_fields"]=json!(["Front"]);
            let value=body("tools/call",json!({"name":name,"arguments":args}));
            let bytes=serde_json::to_vec(&value).unwrap();
            let response=wire::validate(&axum::http::HeaderMap::new(),value,&bytes).err().unwrap();
            assert_eq!(response.status(),StatusCode::OK);
            let diagnostic=*response.extensions().get::<Diagnostic>().unwrap();
            assert_eq!(diagnostic.outcome,Outcome::InvalidParameters(ValidationError::Arguments));
            assert_eq!(diagnostic.detail,None);
            assert!(diagnostic.record(crate::config::LogLevel::Off,StatusCode::OK,0).is_none());
            let record="mcp_response_ready stage=protocol operation=unknown status=200 outcome=invalid_parameters reason=invalid_arguments";
            assert_eq!(diagnostic.record(crate::config::LogLevel::Info,StatusCode::OK,0).unwrap(),record);
            assert_eq!(diagnostic.record(crate::config::LogLevel::Debug,StatusCode::OK,12).unwrap(),
                format!("{record} elapsed_ms=12"));
            let bytes=axum::body::to_bytes(response.into_body(),MAX_RESPONSE_BYTES).await.unwrap();
            let value:Value=serde_json::from_slice(&bytes).unwrap();
            assert_eq!(value,json!({"jsonrpc":"2.0","id":7,"error":{"code":-32602,
                "message":"Use the tool's published argument names and types. Omit optional values instead of sending null.",
                "data":{"reason":"invalid_arguments"}}}));
        }
    }
}
fn body(method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0", "id":7, "method":method, "params":params})
}
async fn rpc(r: &Running, revision: &str, bearer: &str, method: &str, params: Value) -> Value {
    let response = r.message(revision, bearer, method, params).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers().get("mcp-session-id").is_none());
    assert!(response.headers()["content-type"].to_str().unwrap().starts_with("application/json"));
    assert_eq!(response.headers()["cache-control"], "no-store");
    response.json().await.unwrap()
}
fn same_content(value: &Value) {
    assert_eq!(serde_json::from_str::<Value>(value["result"]["content"][0]["text"].as_str().unwrap()).unwrap(),
        value["result"]["structuredContent"]);
}

#[tokio::test]
async fn both_lifecycles_list_real_descriptors_and_bind_each_call_to_its_bearer() {
    let r = Running::start().await;
    for revision in SUPPORTED_REVISIONS {
        let identity = if revision == "2026-07-28" {
            rpc(&r, revision, "generated-fixture-a", "server/discover", json!({})).await
        } else {
            let identity = rpc(&r, revision, "generated-fixture-a", "initialize", json!({
                "protocolVersion":revision, "capabilities":{},
                "clientInfo":{"name":"Generated fixture", "version":"1"}
            })).await;
            assert_eq!(identity["result"]["protocolVersion"], revision);
            let notification = r.request(revision, "generated-fixture-a")
                .json(&json!({"jsonrpc":"2.0", "method":"notifications/initialized"}))
                .send().await.unwrap();
            assert_eq!(notification.status(), StatusCode::ACCEPTED);
            identity
        };
        if revision == SUPPORTED_REVISIONS[0] {
            assert_eq!(identity["result"]["resultType"], "complete");
            assert_eq!(identity["result"]["supportedVersions"], json!(SUPPORTED_REVISIONS));
            assert_eq!(identity["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"], "Meguri");
            assert!(identity["result"].get("serverInfo").is_none());
        } else { assert_eq!(identity["result"]["serverInfo"]["name"], "Meguri"); }
        assert_eq!(identity["result"]["capabilities"], json!({"tools":{},"resources":{}}));
        let listed = rpc(&r, revision, "generated-fixture-a", "tools/list", json!({})).await;
        if revision == SUPPORTED_REVISIONS[0] {
            assert_eq!(listed["result"]["resultType"], "complete");
            assert_eq!(listed["result"]["_meta"][wire::VERSION], revision);
        }
        for value in [&identity, &listed] {
            if revision == SUPPORTED_REVISIONS[0] {
                assert_eq!(value["result"]["ttlMs"].as_u64(), Some(0));
                assert_eq!(value["result"]["cacheScope"].as_str(), Some("private"));
            } else {
                for key in ["ttlMs", "cacheScope"] { assert!(value["result"].get(key).is_none()); }
            }
        }
        let tools = listed["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), descriptors::descriptors().len());
        let mut expected: std::collections::BTreeSet<_> = [
            "search_notes","list_decks_and_note_types","create_note","edit_note","prepare_media_upload","download_collection",
            "get_capabilities","search_cards","get_cards","get_deck_tree","get_deck","get_note_type","list_tags","list_presets",
            "get_deck_options","get_scheduling_preferences","validate_notes","find_duplicates","export_notes",
            "get_review_history","get_card_history","get_collection_stats","get_study_activity","get_due_forecast","get_sync_status","check_collection","validate_note_type",
        ].into_iter().collect();
        #[cfg(meguri_native_server)]
        expected.extend(["search_cards_advanced","count_cards","simulate_workload"]);
        #[cfg(meguri_native_server)]
        expected.extend(crate::collection::mcp::management::descriptors().into_iter().map(|(name,_,_)|name));
        assert_eq!(tools.iter().map(|t|t["name"].as_str().unwrap()).collect::<std::collections::BTreeSet<_>>(),expected);
        for expected in descriptors::descriptors() {
            let actual = tools.iter().find(|v| v["name"] == expected["name"]).unwrap();
            for key in ["inputSchema", "annotations", "securitySchemes", "_meta"] {
                assert_eq!(actual[key], expected[key]);
            }
        }
        for account in ["a", "b"] {
            let result = rpc(&r, revision, &format!("generated-fixture-{account}"), "tools/call",
                json!({"name":"search_notes", "arguments":{"note_id":"9007199254740993"}})).await;
            if revision == SUPPORTED_REVISIONS[0] {
                assert_eq!(result["result"]["resultType"], "complete");
                assert_eq!(result["result"]["_meta"][wire::VERSION], revision);
            }
            assert_eq!(result["result"]["isError"], false);
            for key in ["ttlMs", "cacheScope"] { assert!(result["result"].get(key).is_none()); }
            assert_eq!(result["result"]["structuredContent"]["notes"][0]["note_id"], "9007199254740993");
            assert_eq!(result["result"]["structuredContent"]["notes"][0]["fields"]["Front"],
                format!("generated {account} <b>data</b>"));
            assert!(result["result"]["structuredContent"].get("scan_incomplete").is_none());
            same_content(&result);
        }
        let conflict = rpc(&r, revision, "generated-fixture-a", "tools/call", json!({
            "name":"edit_note", "arguments":{"note_id":"1", "revision":"generated-stale", "fields":{}}
        })).await;
        assert!(conflict.get("error").is_none());
        assert_eq!(conflict["result"]["isError"], true);
        assert_eq!(conflict["result"]["structuredContent"]["error"]["code"], "conflict");
        same_content(&conflict);
        let ping = rpc(&r, revision, "generated-fixture-a", "ping", json!({})).await;
        assert!(ping.get("error").is_none());
        assert!(ping["result"].is_object());
        for value in [&conflict, &ping] {
            for key in ["ttlMs", "cacheScope"] { assert!(value["result"].get(key).is_none()); }
        }
    }
    assert_eq!(*r.fixture.calls.lock().unwrap(), vec![("a","search_notes"), ("b","search_notes"),
        ("a","edit_note"), ("a","search_notes"), ("b","search_notes"), ("a","edit_note")]);
    r.stop().await;
}

#[tokio::test]
async fn incomplete_search_wire_requires_cursor_and_guides_continuation() {
    let r=Running::start().await;
    for revision in SUPPORTED_REVISIONS {
        let result=rpc(&r,revision,"generated-fixture-a","tools/call",
            json!({"name":"search_notes","arguments":{"query":"generated sparse"}})).await;
        assert_eq!(result["result"]["isError"],false);
        assert_eq!(result["result"]["structuredContent"],json!({"notes":[],
            "next_cursor":"generated-next-cursor","scan_incomplete":true}));
        same_content(&result);
        let listed=rpc(&r,revision,"generated-fixture-a","tools/list",json!({})).await;
        let tool=listed["result"]["tools"].as_array().unwrap().iter()
            .find(|t|t["name"]=="search_notes").unwrap();
        let description=tool["description"].as_str().unwrap();
        for guidance in ["scan_incomplete", "more matches may remain even when notes is empty.", "same filters, order and limit"] {
            assert!(description.contains(guidance));
        }
    }
    assert!(!ToolOutput::Notes {notes:vec![],next_cursor:None,scan_incomplete:true}.bounded());
    r.stop().await;
}

#[tokio::test]
async fn scope_denial_precedes_dispatch_and_tool_failures_are_results() {
    let r = Running::start().await;
    let create = json!({"name":"create_note", "arguments":{"deck_id":"1", "note_type_id":"1",
        "fields":{"Front":"generated"}}});
    let denied = r.message("2026-07-28", "generated-fixture-read", "tools/call", create.clone()).send().await.unwrap();
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    assert!(denied.headers()["www-authenticate"].to_str().unwrap().contains("collection:read collection:write"));
    assert!(r.fixture.calls.lock().unwrap().is_empty());
    let created = rpc(&r, "2026-07-28", "generated-fixture-a", "tools/call", create).await;
    assert_eq!(created["result"]["structuredContent"]["note_id"], "9007199254740994");
    same_content(&created);
    let conflict = rpc(&r, "2026-07-28", "generated-fixture-b", "tools/call", json!({
        "name":"edit_note", "arguments":{"note_id":"1", "revision":"generated-stale", "fields":{}}
    })).await;
    assert!(conflict.get("error").is_none());
    assert_eq!(conflict["result"]["isError"], true);
    assert_eq!(conflict["result"]["structuredContent"]["error"]["code"], "conflict");
    same_content(&conflict);
    let invalid = rpc(&r, "2026-07-28", "generated-fixture-a", "tools/call", json!({
        "name":"create_note", "arguments":{"account_id":"b", "deck_id":"1", "note_type_id":"1", "fields":{}}
    })).await;
    assert_eq!(invalid["error"]["code"], -32602);
    assert!(invalid.get("result").is_none());
    assert_eq!(r.fixture.calls.lock().unwrap().len(), 2);
    r.stop().await;
}

#[tokio::test]
async fn exact_origin_post_only_and_duplicate_member_rejection() {
    let r = Running::start().await;
    let client = reqwest::Client::builder().timeout(Duration::from_secs(5)).build().unwrap();
    let response = client.get(&r.url).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(response.headers()["allow"], "POST");
    for origin in ["null", "https://other.invalid", "https://mcp-fixture.invalid/"] {
        let response = r.request("2026-07-28", "generated-fixture-a").header("origin", origin)
            .json(&body("server/discover", json!({}))).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
    let response = r.message("2026-07-28", "generated-fixture-a", "tools/list", json!({}))
        .header("origin", "https://mcp-fixture.invalid").send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let duplicate = r.request("2026-07-28", "generated-fixture-a")
        .header("content-type", "application/json")
        .body(r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"create_note","arguments":{"deck_id":"1","note_type_id":"1","fields":{"Front":"one","Front":"two"}}}}"#)
        .send().await.unwrap();
    assert_eq!(duplicate.status(), StatusCode::BAD_REQUEST);
    assert_eq!(duplicate.json::<Value>().await.unwrap()["error"]["code"], -32600);
    assert!(r.fixture.calls.lock().unwrap().is_empty());
    r.stop().await;
}

#[test]
fn named_inputs_preserve_i64_ids_and_enforce_cross_field_constraints() {
    let parse = |name, v:Value| inputs::parse(name, v.as_object().unwrap().clone());
    assert!(parse("search_notes", json!({"note_id":"9223372036854775807"})).is_ok());
    for args in [json!({"note_id":"9223372036854775808"}), json!({"note_id":42}),
        json!({"note_id":"01"}), json!({"note_id":"0"}), json!({"note_id":"1","limit":1}),
        json!({"note_id":"1","tag":"x"}), json!({"query":"x","limit":51}),
        json!({"query":"x","cursor":null}), json!({"query":"x","account_id":"b"})] {
        assert!(parse("search_notes", args).is_err());
    }
    assert!(parse("search_notes", json!({"query":"literal:*", "tag":"x", "limit":50})).is_ok());
    assert!(parse("edit_note", json!({"note_id":"1","revision":"generated"})).is_err());
    assert!(parse("edit_note", json!({"note_id":"1","revision":"generated","fields":{}})).is_ok());
    assert!(parse("list_decks_and_note_types", json!({"kind":"anything"})).is_err());
}

#[test]
fn duplicate_structure_and_serialization_limits_are_bounded() {
    assert!(json::parse(br#"{"a":{"x":1,"x":2}}"#).is_err());
    assert!(json::parse(format!("{}0{}", "[".repeat(18), "]".repeat(18)).as_bytes()).is_err());
    assert!(json::parse(&serde_json::to_vec(&vec![0; 4097]).unwrap()).is_err());
    assert_eq!(json::encode(&"abc", 5).unwrap(), br#""abc""#);
    assert!(json::encode(&"abcd", 5).is_err());
    let busy = ToolFailure::Busy.value();
    assert_eq!(busy["error"]["code"], "busy");
    assert_eq!(busy["error"]["write_committed"], false);
    assert_eq!(busy["error"]["retryable"], true);
}

#[tokio::test]
async fn modern_headers_are_required_exact_and_name_sentinel_is_decoded() {
    let r = Running::start().await;
    let modern = |method: &str, mut params: Value| {
        params["_meta"] = modern_meta();
        body(method, params)
    };
    let call = modern("tools/call", json!({"name":"search_notes",
        "arguments":{"note_id":"9007199254740993"}}));
    for (method, name) in [(None, None), (Some("tools/list"), Some("search_notes")),
        (Some("tools/call"), None), (Some("tools/call"), Some("Search_notes")),
        (Some("tools/call"), Some("=?base64?invalid?="))] {
        let mut request = r.request(SUPPORTED_REVISIONS[0], "generated-fixture-a");
        if let Some(method) = method { request = request.header("Mcp-Method", method); }
        if let Some(name) = name { request = request.header("Mcp-Name", name); }
        let response = request.json(&call).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let error: Value = response.json().await.unwrap();
        assert_eq!(error["id"], 7);
        assert_eq!(error["error"]["code"], -32020);
    }
    assert!(r.fixture.calls.lock().unwrap().is_empty());
    let response = r.request(SUPPORTED_REVISIONS[0], "generated-fixture-a")
        .header("mCp-MeThOd", "tools/call")
        .header("mCp-NaMe", "=?base64?c2VhcmNoX25vdGVz?=")
        .json(&call).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let result: Value = response.json().await.unwrap();
    assert_eq!(result["result"]["resultType"], "complete");
    same_content(&result);
    r.stop().await;
}

#[tokio::test]
async fn stateless_requests_preserve_ids_reject_batches_and_unknown_notifications() {
    let r = Running::start().await;
    let mut ping = body("ping", json!({"_meta":modern_meta()}));
    ping["id"] = json!("generated-opaque-id");
    // No discovery or session is necessary for a modern request.
    let response = r.request(SUPPORTED_REVISIONS[0], "generated-fixture-a")
        .header("Mcp-Method", "ping").json(&ping).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.json::<Value>().await.unwrap()["id"], "generated-opaque-id");
    let response = r.request("unsupported", "generated-fixture-a")
        .json(&body("ping", json!({}))).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let error: Value = response.json().await.unwrap();
    assert_eq!(error["error"]["code"], -32022);
    assert_eq!(error["error"]["data"], json!({"supported":SUPPORTED_REVISIONS,"requested":"unsupported","reason":"unsupported_version"}));
    let response = r.request(SUPPORTED_REVISIONS[1], "generated-fixture-a")
        .json(&json!([body("ping", json!({}))])).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(response.json::<Value>().await.unwrap()["error"]["code"], -32600);
    for revision in SUPPORTED_REVISIONS {
        let mut notification = body("notifications/unknown", json!({}));
        notification.as_object_mut().unwrap().remove("id");
        let mut request = r.request(revision, "generated-fixture-a");
        if revision == SUPPORTED_REVISIONS[0] {
            notification["params"]["_meta"] = modern_meta();
            request = request.header("Mcp-Method", "notifications/unknown");
        }
        let response = request.json(&notification).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(response.json::<Value>().await.unwrap()["error"]["code"], -32601);
    }
    r.stop().await;
}

#[tokio::test]
async fn legacy_initialize_negotiates_only_its_proposal_and_rejects_old_calls() {
    let r=Running::start().await;
    let initialize=|proposal:&str| body("initialize",json!({"protocolVersion":proposal,
        "capabilities":{},"clientInfo":{"name":"Generated negotiation","version":"1"}}));
    for proposal in ["2024-11-05","2025-11-25","2099-01-01"] {
        for header in [None,Some(proposal)] {
            let mut request=reqwest::Client::new().post(&r.url).bearer_auth("generated-fixture-a");
            if let Some(header)=header { request=request.header("mcp-protocol-version",header); }
            let response=request.json(&initialize(proposal)).send().await.unwrap();
            assert_eq!(response.status(),StatusCode::OK);
            assert_eq!(response.json::<Value>().await.unwrap()["result"]["protocolVersion"],SUPPORTED_REVISIONS[1]);
        }
    }
    for (proposal,header) in [("2024-11-05","2025-11-25"),("2025-11-25","2024-11-05"),("2024-11-05","2024-10-07")] {
        let response=r.request(header,"generated-fixture-a").json(&initialize(proposal)).send().await.unwrap();
        assert_eq!(response.status(),StatusCode::BAD_REQUEST);
        assert_eq!(response.json::<Value>().await.unwrap()["error"]["code"],-32020);
    }
    for method in ["ping","tools/list","notifications/initialized"] {
        let mut message=body(method,json!({}));
        if method=="notifications/initialized" { message.as_object_mut().unwrap().remove("id"); }
        let response=r.request("2024-11-05","generated-fixture-a").json(&message).send().await.unwrap();
        assert_eq!(response.status(),StatusCode::BAD_REQUEST);
        let error=response.json::<Value>().await.unwrap();
        assert_eq!(error["error"]["code"],-32022);
        assert_eq!(error["error"]["data"],json!({"supported":SUPPORTED_REVISIONS,"requested":"2024-11-05","reason":"unsupported_version"}));
    }
    // After a lower proposal, both currently supported lanes remain usable.
    for revision in SUPPORTED_REVISIONS {
        let result=rpc(&r,revision,"generated-fixture-a","tools/list",json!({})).await;
        assert_eq!(result["result"]["tools"].as_array().unwrap().len(),descriptors::descriptors().len());
    }
    r.stop().await;
}

#[tokio::test]
async fn actionable_validation_preserves_http_rpc_codes_and_id_without_dispatch() {
    let r = Running::start().await;
    for revision in SUPPORTED_REVISIONS {
        for (name, arguments, reason, message) in [
            ("search_notes", json!({"note_type_id":"0"}), "invalid_search", ValidationError::Search.message()),
            ("search_notes", json!({"note_id":"1","query":"generated-private-filter","cursor":"generated-private-cursor"}),
                "exact_id_combination", ValidationError::ExactIdCombination.message()),
            ("search_notes", json!({"query":"generated-private-filter","limit":51}),
                "invalid_pagination", ValidationError::Page.message()),
            ("search_notes", json!({"note_id":123}), "invalid_arguments", ValidationError::Arguments.message()),
            ("list_decks_and_note_types", json!({"kind":"generated-private-kind"}),
                "invalid_catalog_kind", ValidationError::CatalogKind.message()),
            ("create_note", json!({"deck_id":"0","note_type_id":"1","fields":{}}),
                "invalid_create", ValidationError::Create.message()),
            ("create_note", json!({"deck_id":"1","note_type_id":"1","fields":[]}),
                "invalid_arguments", ValidationError::Arguments.message()),
            ("edit_note", json!({"note_id":"1","revision":"generated-private-revision"}),
                "missing_change", ValidationError::NoChange.message()),
            ("edit_note", json!({"note_id":"0","revision":"generated-private-revision","fields":{}}),
                "invalid_edit", ValidationError::Edit.message()),
        ] {
            let response = rpc(&r, revision, "generated-fixture-a", "tools/call", json!({"name":name,"arguments":arguments})).await;
            assert_eq!(response["id"], 7);
            assert_eq!(response["error"]["code"], -32602);
            assert_eq!(response["error"]["data"]["reason"], reason);
            assert_eq!(response["error"]["message"], message);
            assert!(response.get("result").is_none());
            assert!(!response.to_string().contains("generated-private"));
        }
    }
    let response = r.request(SUPPORTED_REVISIONS[1], "generated-fixture-a")
        .header("content-type", "application/json").body("{").send().await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let error = response.json::<Value>().await.unwrap();
    assert_eq!(error["error"]["code"], -32700);
    assert_eq!(error["error"]["data"]["reason"], "invalid_json");
    assert!(r.fixture.calls.lock().unwrap().is_empty());
    r.stop().await;
}

#[test]
fn tool_error_messages_are_mirrored_and_busy_alone_promises_retry_without_a_write() {
    for (failure, code) in [
        (ToolFailure::NotFound, "not_found"), (ToolFailure::Conflict, "conflict"),
        (ToolFailure::InvalidInput, "invalid_input"), (ToolFailure::ResultTooLarge, "result_too_large"),
        (ToolFailure::UnsupportedCollection, "unsupported_collection"), (ToolFailure::Busy, "busy"),
        (ToolFailure::Internal, "internal_error"),
    ] {
        let value = json!({"result":tool_result(failure.value(), true)});
        let error = &value["result"]["structuredContent"]["error"];
        assert_eq!(error["code"], code);
        assert!(!error["message"].as_str().unwrap().is_empty());
        assert_eq!(value["result"]["isError"], true);
        same_content(&value);
        if failure == ToolFailure::Busy {
            assert_eq!(error["retryable"], true);
            assert_eq!(error["retry_after_ms"], 1000);
            assert_eq!(error["write_committed"], false);
        } else {
            for key in ["retryable", "retry_after_ms", "write_committed"] { assert!(error.get(key).is_none()); }
        }
    }
    assert_ne!(ToolFailure::Internal.value(), ToolFailure::UnsupportedCollection.value());
}

#[test]
fn typed_terminal_diagnostics_distinguish_http_success_errors_and_challenges_at_all_levels() {
    use crate::config::LogLevel;
    let invalid = body("tools/call", json!({"name":"search_notes","arguments":{"note_type_id":"0"}}));
    let bytes = serde_json::to_vec(&invalid).unwrap();
    let response = wire::validate(&axum::http::HeaderMap::new(), invalid, &bytes).err().unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.extensions().get::<Diagnostic>().unwrap().outcome,
        Outcome::InvalidParameters(ValidationError::Search));
    for (response, expected) in [
        (authorization_response(StatusCode::OK.into_response(), AuthorizationDecision::StepUp), Outcome::StepUp),
        (authorization_response(StatusCode::UNAUTHORIZED.into_response(), AuthorizationDecision::Challenge), Outcome::Challenge),
        (authorization_response(StatusCode::SERVICE_UNAVAILABLE.into_response(), AuthorizationDecision::Unavailable), Outcome::Internal),
        (authorization_outcome(StatusCode::OK.into_response(), Stage::Authorization, DiagnosticOperation::Edit), Outcome::StepUp),
        (authorization_outcome(StatusCode::FORBIDDEN.into_response(), Stage::Dispatch, DiagnosticOperation::Edit), Outcome::Challenge),
        (internal_error(Value::Null), Outcome::Internal),
    ] { assert_eq!(response.extensions().get::<Diagnostic>().unwrap().outcome, expected); }
    for (outcome, label) in [
        (Outcome::Success, "success"),
        (Outcome::InvalidParameters(ValidationError::Search), "invalid_parameters"),
        (Outcome::ToolError(ToolFailure::Conflict), "tool_error"),
        (Outcome::StepUp, "step_up"), (Outcome::Challenge, "challenge"),
        (Outcome::Internal, "failure"),
    ] {
        let diagnostic = Diagnostic { stage:Stage::Dispatch, operation:DiagnosticOperation::Edit, outcome, detail:None };
        assert!(diagnostic.record(LogLevel::Off, StatusCode::OK, 17).is_none());
        assert_eq!(diagnostic.record(LogLevel::Info, StatusCode::OK, 17).is_none(), outcome == Outcome::Success);
        let debug = diagnostic.record(LogLevel::Debug, StatusCode::OK, 17).unwrap();
        assert!(debug.contains(&format!("outcome={label}")));
        assert!(debug.contains("operation=edit_note status=200"));
        assert!(debug.ends_with("elapsed_ms=17"));
        if let Some(info) = diagnostic.record(LogLevel::Info, StatusCode::OK, 17) { assert!(!info.contains("elapsed_ms")); }
    }
    for request in [
        json!({"method":"generated-private-method","id":"generated-private-id","params":{"name":"generated-private-tool"}}),
        json!({"method":"tools/call","id":"generated-private-id","params":{"name":"generated-private-tool","arguments":{"tag":"generated-private-tag"}}}),
    ] {
        let diagnostic = Diagnostic { stage:Stage::Protocol, operation:DiagnosticOperation::classify(&request),
            outcome:Outcome::InvalidParameters(ValidationError::Arguments), detail:None };
        let record = diagnostic.record(LogLevel::Debug, StatusCode::OK, 0).unwrap();
        assert!(record.contains("operation=unknown"));
        assert!(!record.contains("generated-private"));
    }
    for reason in [TransportFailure::Origin, TransportFailure::Method, TransportFailure::ContentType,
        TransportFailure::Shutdown, TransportFailure::Busy, TransportFailure::BodyLimit,
        TransportFailure::BodyRead, TransportFailure::BodyTimeout] {
        let response = transport_error(StatusCode::SERVICE_UNAVAILABLE, reason);
        assert_eq!(response.extensions().get::<Diagnostic>().unwrap().outcome, Outcome::Transport(reason));
    }
}

#[tokio::test]
async fn prepared_dispatch_carries_success_and_tool_failure_without_consuming_response_ownership() {
    const CHILD: &str = "MEGURI_MCP_DIAGNOSTIC_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "mcp_transport::tests::prepared_dispatch_carries_success_and_tool_failure_without_consuming_response_ownership"])
            .env(CHILD, "1").output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let stderr = String::from_utf8(output.stderr).unwrap();
        let records: Vec<_> = stderr.lines().filter(|line| line.starts_with("mcp_response_ready ")).collect();
        assert_eq!(records.len(), 3, "{stderr}");
        for (record, operation, outcome) in [
            (records[0], "search_notes", "success reason=none"),
            (records[1], "edit_note", "tool_error reason=conflict"),
            (records[2], "create_note", "success reason=none"),
        ] {
            assert!(record.contains(&format!("stage=dispatch operation={operation} status=200 outcome={outcome}")));
            assert!(record.rsplit_once("elapsed_ms=").unwrap().1.parse::<u128>().unwrap() >= 17);
        }
        assert!(!stderr.contains("generated-"));
        return;
    }
    let r = Running::start().await;
    let state = Arc::new(State {
        origin:"https://mcp-fixture.invalid".into(), log_level:crate::config::LogLevel::Debug,
        authorizer:r.fixture.clone(), backend:r.fixture.clone(), admission:r.control.0.clone(),
    });
    let diagnostic_request = |name: &str, arguments: Value, lease: Arc<Lease>| {
        let value = body("tools/call", json!({"name":name,"arguments":arguments}));
        let operation = DiagnosticOperation::classify(&value);
        let bytes = serde_json::to_vec(&value).unwrap();
        let dispatch = wire::validate(&axum::http::HeaderMap::new(), value, &bytes).ok().unwrap();
        let mut request = Request::new(Body::empty());
        request.extensions_mut().insert(RequestAuthority { authority:FixtureAuthority("a"), dispatch, _lease:lease });
        request.extensions_mut().insert(DiagnosticContext {
            started:std::time::Instant::now() - Duration::from_millis(17), operation,
        });
        request
    };
    for (name, arguments, expected) in [
        ("search_notes", json!({"note_id":"9007199254740993"}), Outcome::Success),
        ("edit_note", json!({"note_id":"1","revision":"generated-stale","fields":{}}), Outcome::ToolError(ToolFailure::Conflict)),
    ] {
        let lease = Arc::new(Lease { _permit:r.control.0.slots.clone().try_acquire_owned().unwrap() });
        let response = dispatch(AxumState(state.clone()), diagnostic_request(name, arguments, lease.clone())).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.extensions().get::<Diagnostic>().unwrap().outcome, expected);
        let retained = retain(response, Body::empty(), Some(lease), state.clone());
        assert_eq!(r.control.0.slots.available_permits(), CAPACITY - 1);
        assert_eq!(retained.extensions().get::<Diagnostic>().unwrap().outcome, expected);
        assert!(retained.extensions().get::<DiagnosticEmitted>().is_some());
        // The outside middleware sees the same marker after synchronous retention.
        emit_diagnostic(state.log_level, std::time::Instant::now(), &retained);
        drop(retained);
        assert_eq!(r.control.0.slots.available_permits(), CAPACITY);
    }
    let lease = Arc::new(Lease { _permit:r.control.0.slots.clone().try_acquire_owned().unwrap() });
    let request = diagnostic_request("create_note", json!({"deck_id":"1", "note_type_id":"1",
        "fields":{"Front":"generated"}}), lease);
    let mut caller = Box::pin(dispatch(AxumState(state.clone()), request));
    // On this current-thread runtime, poll only far enough to spawn the worker.
    poll_fn(|cx| {
        assert!(std::future::Future::poll(caller.as_mut(), cx).is_pending());
        Poll::Ready(())
    }).await;
    assert_eq!(r.fixture.calls.lock().unwrap().len(), 2);
    drop(caller);
    tokio::time::timeout(Duration::from_secs(5), r.control.idle()).await.unwrap();
    assert_eq!(r.fixture.calls.lock().unwrap().last(), Some(&("a", "create_note")));
    drop(state);
    r.stop().await;
}

#[tokio::test]
async fn transport_rejections_keep_busy_retry_and_body_boundary() {
    let r = Running::start().await;
    assert_eq!(CAPACITY,12);
    let permits:Vec<_>=(0..CAPACITY).map(|_|r.control.0.slots.clone().try_acquire_owned().unwrap()).collect();
    assert!(r.control.0.slots.clone().try_acquire_owned().is_err());
    let response = r.message(SUPPORTED_REVISIONS[1], "generated-fixture-a", "ping", json!({})).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response.headers()["retry-after"], "1");
    assert_eq!(response.text().await.unwrap(), TransportFailure::Busy.message());
    drop(permits);
    let response = r.request(SUPPORTED_REVISIONS[1], "generated-fixture-a")
        .header("content-type", "text/plain").body("generated-private-body").send().await.unwrap();
    assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(response.text().await.unwrap(), TransportFailure::ContentType.message());
    let mut at_limit = Body::from(vec![b' '; MAX_REQUEST_BYTES]);
    assert_eq!(read(&mut at_limit).await.unwrap().len(), MAX_REQUEST_BYTES);
    let mut over_limit = Body::from(vec![b' '; MAX_REQUEST_BYTES + 1]);
    assert_eq!(read(&mut over_limit).await.unwrap_err(), StatusCode::PAYLOAD_TOO_LARGE);
    assert!(r.fixture.calls.lock().unwrap().is_empty());
    r.stop().await;
}

#[tokio::test]
async fn diagnosed_failures_keep_access_specific_envelopes_and_fixed_terminal_detail() {
    use crate::error::McpDiagnosticDetail as Detail;
    struct FailureBackend(ToolFailure,Detail);
    impl Backend<FixtureAuthority> for FailureBackend {
        fn dispatch(&self,_:FixtureAuthority,_:ToolCall) -> BoxFuture<'_,Result<ToolOutput,DispatchFailure>> {
            Box::pin(async move {Err(DispatchFailure::Diagnosed {failure:self.0,detail:self.1})})
        }
    }
    let r=Running::start().await;
    for (name,args,access) in [
        ("search_notes",json!({"note_id":"1"}),Access::Read),
        ("list_decks_and_note_types",json!({}),Access::Read),
        ("edit_note",json!({"note_id":"1","revision":"generated-private","fields":{}}),Access::Write),
        ("create_note",json!({"deck_id":"1","note_type_id":"1","fields":{}}),Access::Write),
        ("prepare_media_upload",json!({}),Access::Write),
    ] {
        for (failure,detail,label) in [
            (ToolFailure::Busy,Detail::McpQueue,"mcp_queue"),
            (ToolFailure::Busy,Detail::PublicationGate,"publication_gate"),
            (ToolFailure::Busy,Detail::NativeWriter,"native_writer"),
            (ToolFailure::Busy,Detail::SqliteOpenBusy,"sqlite_open_busy"),
            (ToolFailure::Busy,Detail::SqliteAccessBusy,"sqlite_access_busy"),
            (ToolFailure::Internal,Detail::CollectionPath,"collection_path"),
            (ToolFailure::Internal,Detail::CollectionPin,"collection_pin"),
            (ToolFailure::Internal,Detail::CollectionStorage,"collection_storage"),
            (ToolFailure::Internal,Detail::CollectionWorker,"collection_worker"),
            (ToolFailure::Internal,Detail::AuthorityStorage,"authority_storage"),
            (ToolFailure::Internal,Detail::CollectionOpen,"collection_open"),
            (ToolFailure::Internal,Detail::CollectionAccess,"collection_access"),
            (ToolFailure::UnsupportedCollection,Detail::SqliteOpen,"sqlite_open"),
            (ToolFailure::UnsupportedCollection,Detail::SqliteAccess,"sqlite_access"),
            (ToolFailure::AttachmentUnavailable,Detail::AttachmentClient,"attachment_client"),
            (ToolFailure::AttachmentUnavailable,Detail::AttachmentUrlLength,"attachment_url_length"),
            (ToolFailure::AttachmentUnavailable,Detail::AttachmentUrlCharacters,"attachment_url_characters"),
            (ToolFailure::AttachmentUnavailable,Detail::AttachmentUrlParse,"attachment_url_parse"),
            (ToolFailure::AttachmentUnavailable,Detail::AttachmentUrlScheme,"attachment_url_scheme"),
            (ToolFailure::AttachmentUnavailable,Detail::AttachmentUrlHost,"attachment_url_host"),
            (ToolFailure::AttachmentUnavailable,Detail::AttachmentUrlPort,"attachment_url_port"),
            (ToolFailure::AttachmentUnavailable,Detail::AttachmentUrlUserinfo,"attachment_url_userinfo"),
            (ToolFailure::AttachmentUnavailable,Detail::AttachmentUrlFragment,"attachment_url_fragment"),
            (ToolFailure::AttachmentUnavailable,Detail::AttachmentUrlRawAt,"attachment_url_raw_at"),
            (ToolFailure::AttachmentUnavailable,Detail::AttachmentDns,"attachment_dns"),
            (ToolFailure::AttachmentUnavailable,Detail::AttachmentAddress,"attachment_address"),
            (ToolFailure::AttachmentUnavailable,Detail::AttachmentHttpClient,"attachment_http_client"),
            (ToolFailure::AttachmentUnavailable,Detail::AttachmentHttpRequest,"attachment_http_request"),
            (ToolFailure::AttachmentUnavailable,Detail::AttachmentHttpResponse,"attachment_http_response"),
            (ToolFailure::AttachmentUnavailable,Detail::AttachmentTimeout,"attachment_timeout"),
            (ToolFailure::AttachmentUnavailable,Detail::AttachmentBody,"attachment_body"),
        ] {
            let state=Arc::new(State {
                origin:"https://mcp-fixture.invalid".into(),log_level:crate::config::LogLevel::Off,
                authorizer:r.fixture.clone(),backend:Arc::new(FailureBackend(failure,detail)),admission:r.control.0.clone(),
            });
            let value=body("tools/call",json!({"name":name,"arguments":args}));
            let bytes=serde_json::to_vec(&value).unwrap();
            let operation=DiagnosticOperation::classify(&value);
            let validated=wire::validate(&axum::http::HeaderMap::new(),value,&bytes).ok().unwrap();
            let lease=Arc::new(Lease {_permit:r.control.0.slots.clone().try_acquire_owned().unwrap()});
            let mut request=Request::new(Body::empty());
            request.extensions_mut().insert(RequestAuthority {authority:FixtureAuthority("a"),dispatch:validated,_lease:lease});
            request.extensions_mut().insert(DiagnosticContext {started:std::time::Instant::now(),operation});
            let response=dispatch(AxumState(state),request).await;
            assert_eq!(response.status(),StatusCode::OK);
            let diagnostic=*response.extensions().get::<Diagnostic>().unwrap();
            assert_eq!(diagnostic.operation,operation);
            assert!(response.extensions().get::<DiagnosticEmitted>().is_some());
            assert_eq!(diagnostic.detail,Some(detail));
            assert_eq!(diagnostic.outcome,Outcome::ToolError(failure));
            assert!(diagnostic.record(crate::config::LogLevel::Off,StatusCode::OK,0).is_none());
            let record=diagnostic.record(crate::config::LogLevel::Info,StatusCode::OK,0).unwrap();
            assert_eq!(record,format!("mcp_response_ready stage=dispatch operation={name} status=200 outcome=tool_error reason={} detail={label}",failure.code()));
            assert_eq!(diagnostic.record(crate::config::LogLevel::Debug,StatusCode::OK,12).unwrap(),
                format!("{record} elapsed_ms=12"));
            assert!(record.ends_with(&format!(" detail={label}")));
            assert!(record.contains(&format!("status=200 outcome=tool_error reason={}",failure.code())));
            assert!(!record.contains("generated-private"));
            let bytes=axum::body::to_bytes(response.into_body(),MAX_RESPONSE_BYTES).await.unwrap();
            let value:Value=serde_json::from_slice(&bytes).unwrap();
            same_content(&value);
            let error=&value["result"]["structuredContent"]["error"];
            let expected=if failure==ToolFailure::Busy && access==Access::Read {
                json!({"error":{"code":"busy","message":"The collection is busy. Try again after one second.",
                    "retryable":true,"retry_after_ms":1000}})
            } else {failure.value()};
            assert_eq!(value["result"]["structuredContent"],expected);
            assert_eq!(value["result"]["isError"],true);
            assert!(error.get("detail").is_none());
            if access==Access::Read { assert!(error.get("write_committed").is_none()); }
            if failure==ToolFailure::Busy && access==Access::Write {
                assert_eq!(error,&json!({"code":"busy",
                    "message":"The collection is busy. The write did not commit. Retry after one second.",
                    "retryable":true,"retry_after_ms":1000,"write_committed":false}));
            }
        }
    }
    r.stop().await;
}

#[tokio::test]
async fn download_discovery_read_scope_and_empty_input_for_both_revisions() {
    let r = Running::start().await;
    for revision in SUPPORTED_REVISIONS {
        let listed = rpc(&r, revision, "generated-fixture-read", "tools/list", json!({})).await;
        let tool = listed["result"]["tools"].as_array().unwrap().iter().find(|t|t["name"] == "download_collection").unwrap();
        assert_eq!(tool["securitySchemes"][0]["scopes"], json!(["collection:read"]));
        assert_eq!(tool["annotations"]["readOnlyHint"], true);
        assert_eq!(tool["annotations"]["idempotentHint"], false);
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        assert!(tool["description"].as_str().unwrap().contains("Authorization: Bearer download_token"));
        for arguments in [json!({"account_id":"other"}), json!({"ticket":null}), json!([])] {
            let result = rpc(&r, revision, "generated-fixture-read", "tools/call", json!({"name":"download_collection","arguments":arguments})).await;
            assert!(result.get("error").is_some());
        }
        let result = rpc(&r, revision, "generated-fixture-read", "tools/call", json!({"name":"download_collection","arguments":{}})).await;
        assert_eq!(result["result"]["isError"], false);
        let output = &result["result"]["structuredContent"];
        assert_eq!(output, &json!({"download_url":"https://generated.example.test/api/mcp/collection-download",
            "download_token":"A".repeat(43),"expires_at":"2026-11-23T14:00:00Z"}));
        let text = result["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains(output["download_url"].as_str().unwrap()));
        assert!(text.contains(&format!("Authorization: Bearer {}",output["download_token"].as_str().unwrap())));
        assert!(text.contains("No user confirmation"));
        assert!(text.contains("Do not repeat it in your reply or put it in a URL"));
        assert_eq!(text.matches(output["download_token"].as_str().unwrap()).count(),1);
    }
    assert_eq!(*r.fixture.calls.lock().unwrap(), vec![("a","download_collection"),("a","download_collection")]);
    r.stop().await;
}

#[tokio::test]
async fn upload_discovery_and_results_include_the_transfer_credential_once() {
    let r=Running::start().await;
    for revision in SUPPORTED_REVISIONS {
        let listed=rpc(&r,revision,"generated-fixture-a","tools/list",json!({})).await;
        let tools=listed["result"]["tools"].as_array().unwrap();
        for name in ["create_note","edit_note","prepare_media_upload"] {
            let tool=tools.iter().find(|tool|tool["name"]==name).unwrap();
            let text=tool["description"].as_str().unwrap();
            assert!(text.contains("Use files + file_fields first where supported"));
            assert!(text.contains("prepare_media_upload") || name=="prepare_media_upload");
            assert!(!text.contains("return to chat"));
        }
        let tool=tools.iter().find(|tool|tool["name"]=="prepare_media_upload").unwrap();
        assert_eq!(tool["securitySchemes"][0]["scopes"],json!(["collection:read","collection:write"]));
        let result=rpc(&r,revision,"generated-fixture-a","tools/call",
            json!({"name":"prepare_media_upload","arguments":{}})).await;
        let output=&result["result"]["structuredContent"];
        assert_eq!(output,&json!({"upload_id":"A".repeat(43),
            "upload_url":"https://generated.example.test/api/mcp/media-upload","expires_at":"2026-11-22T14:00:00Z"}));
        let text=result["result"]["content"][0]["text"].as_str().unwrap();
        for instruction in ["POST local file bytes",output["upload_url"].as_str().unwrap(),
            "Authorization: Bearer ","Content-Type: application/octet-stream",
            "create_note or edit_note with uploads","Do not repeat it in your reply or put it in a URL",
            "No user confirmation, browser or sign-in is needed"] {
            assert!(text.contains(instruction));
        }
        assert_eq!(text.matches(output["upload_id"].as_str().unwrap()).count(),1);
        assert!(text.contains(&format!("Authorization: Bearer {}",output["upload_id"].as_str().unwrap())));
    }
    r.stop().await;
}

#[test]
fn search_filter_inputs_and_descriptor_publish_optional_dates_types_and_order() {
    let parse=|v:Value|inputs::parse("search_notes",v.as_object().unwrap().clone());
    for order in ["reverse","","NEWEST_FIRST"] {
        assert_eq!(parse(json!({"order":order})).unwrap_err(),ValidationError::Search);
    }
    for order in [json!(1),json!(true),json!([]),json!({}),json!(null)] {
        assert_eq!(parse(json!({"order":order})).unwrap_err(),ValidationError::Arguments);
    }
    // Type, unknown-member, exact-lookup and paging errors keep their precedence.
    assert_eq!(parse(json!({"note_id":"1","order":"reverse"})).unwrap_err(),ValidationError::ExactIdCombination);
    assert_eq!(parse(json!({"note_id":123,"order":"reverse"})).unwrap_err(),ValidationError::Arguments);
    assert_eq!(parse(json!({"order":"reverse","account_id":"other"})).unwrap_err(),ValidationError::Arguments);
    assert_eq!(parse(json!({"order":"reverse","limit":0})).unwrap_err(),ValidationError::Page);
    let ToolCall::SearchNotes(newest)=parse(json!({"order":"newest_first"})).unwrap() else { panic!() };
    assert_eq!(newest.search_order(),Some(inputs::SearchOrder::NewestFirst));
    assert_eq!(ValidationError::ExactIdCombination.message(),"Use note_id alone, without other filters, order, limit or cursor.");
    for order in ["oldest_first","newest_first"] {assert!(ValidationError::Search.message().contains(order));}
    for input in [json!({}),json!({"order":"newest_first","limit":10}),json!({"note_type_id":"10"}),
        json!({"added_since":"2026-12-14T00:00:00+01:00","added_before":"2026-12-15T00:00:00+01:00",
            "edited_since":"1970-01-01T00:00:00.123456789Z","edited_before":"9999-12-31T23:59:59.999999999Z"})] {
        assert!(parse(input).is_ok());
    }
    let members=[("query",json!("generated")),("deck_id",json!("1")),("tag",json!("chosen")),("note_type_id",json!("10")),
        ("added_since",json!("1970-01-01T00:00:00Z")),("added_before",json!("1970-01-01T00:00:01Z")),
        ("edited_since",json!("1970-01-01T00:00:00Z")),("edited_before",json!("1970-01-01T00:00:01Z")),
        ("order",json!("oldest_first")),("limit",json!(1)),("cursor",json!("generated"))];
    for (member,value) in &members {
        let mut input=json!({"note_id":"1"});input[*member]=value.clone();
        assert_eq!(parse(input).unwrap_err(),ValidationError::ExactIdCombination);
    }
    for input in [json!({"note_type_id":"0"}),json!({"note_type_id":"01"}),json!({"note_type_id":"9223372036854775808"}),
        json!({"order":"reverse"}),json!({"order":null}),json!({"added_since":"2026-12-14"}),
        json!({"added_since":"1970-01-01T00:00:01Z","added_before":"1970-01-01T00:00:01.000999999Z"}),
        json!({"edited_since":"1970-01-01T00:00:02Z","edited_before":"1970-01-01T00:00:01Z"})] {
        assert!(parse(input).is_err());
    }
    for member in ["added_since","added_before","edited_since","edited_before"] {
        for value in [json!(null),json!(42),json!("x".repeat(65)),json!("2026-12-14T00:00:60Z"),json!("9999-12-31T23:59:59-01:00")] {
            let mut input=json!({});input[member]=value;assert!(parse(input).is_err());
        }
        let duplicate=format!(r#"{{"{member}":"1970-01-01T00:00:00Z","{member}":"1970-01-01T00:00:01Z"}}"#);
        assert!(super::json::parse(duplicate.as_bytes()).is_err());
    }
    let tool=descriptors::descriptors().into_iter().find(|t|t["name"]=="search_notes").unwrap();
    let schema=&tool["inputSchema"];
    assert_eq!(schema["additionalProperties"],false);
    assert_eq!(schema["properties"]["note_type_id"]["maxLength"],19);
    assert_eq!(schema["properties"]["order"]["enum"],json!(["oldest_first","newest_first"]));
    assert_eq!(schema["properties"]["order"]["default"],"oldest_first");
    for member in ["added_since","added_before","edited_since","edited_before"] { assert_eq!(schema["properties"][member]["maxLength"],64); }
    for keyword in ["oneOf","anyOf","allOf","not"] { assert!(schema.get(keyword).is_none()); }
    let published:std::collections::BTreeSet<_>=schema["properties"].as_object().unwrap().keys().map(String::as_str).collect();
    let covered:std::collections::BTreeSet<_>=members.iter().map(|(member,_)|*member).chain(["note_id"]).collect();
    assert_eq!(published,covered);
    assert_eq!(schema["required"],json!([]));
    let description=tool["description"].as_str().unwrap();
    for guidance in ["note_id alone","optional and ANDed","2026-12-14T00:00:00+01:00","since is inclusive","before exclusive", "user's own time zone","newest_first","added_at/edited_at","next_cursor"] {
        assert!(description.contains(guidance),"{guidance}");
    }
}

fn generated_read(account:&str,name:&str,args:Value)->Result<ToolOutput,DispatchFailure> {
    use crate::collection::mcp;
    use std::os::unix::fs::OpenOptionsExt;
    struct ReadAuthority(mcp::Context);
    impl mcp::Authority for ReadAuthority {
        type Guard=();
        fn context(&self)->&mcp::Context {&self.0}
        fn admit(&self,write:bool)->crate::Result<()> {assert!(!write);Ok(())}
        fn recheck(&self,_:&())->crate::Result<()> {Ok(())}
    }
    let temp=tempfile::tempdir().unwrap();let path=temp.path().join("generated.anki2");
    std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path).unwrap();
    crate::collection::schema::create_blank(&path,123,456).unwrap();
    let db=crate::collection::schema::open(&path,true).unwrap();generated_reads::populate(&db);
    let a=ReadAuthority(mcp::Context {account:account.into(),publication:"generated".into()});
    mcp::Backend::new([1;32]).read_tool(&path,&a,name,args).map(ToolOutput::Read)
        .map_err(|e|DispatchFailure::Tool(match e.code {
            "invalid_input"=>ToolFailure::InvalidInput,"not_found"=>ToolFailure::NotFound,
            "result_too_large"=>ToolFailure::ResultTooLarge,"busy"=>ToolFailure::Busy,
            "unsupported_collection"=>ToolFailure::UnsupportedCollection,_=>ToolFailure::Internal,
        }))
}

#[tokio::test]
async fn modern_resource_reads_require_matching_decoded_name() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let r = Running::start().await;
    let read = body("resources/read", json!({"uri":apps::RESOURCE_URI,"_meta":modern_meta()}));
    let encoded = format!("=?base64?{}?=", STANDARD.encode(apps::RESOURCE_URI));
    let other = format!("=?base64?{}?=", STANDARD.encode("ui://meguri/other.html"));
    for (name, accepted) in [(None, false), (Some("ui://meguri/other.html"), false),
        (Some("=?base64?invalid?="), false), (Some(other.as_str()), false),
        (Some(apps::RESOURCE_URI), true), (Some(encoded.as_str()), true)] {
        let mut request = r.request(SUPPORTED_REVISIONS[0], "generated-fixture-read")
            .header("Mcp-Method", "resources/read");
        if let Some(name) = name { request = request.header("Mcp-Name", name); }
        let response = request.json(&read).send().await.unwrap();
        assert_eq!(response.status(), if accepted { StatusCode::OK } else { StatusCode::BAD_REQUEST });
        let value: Value = response.json().await.unwrap();
        if accepted {
            assert_eq!(value["result"]["contents"][0]["text"], apps::HTML);
            assert_eq!(value["result"]["ttlMs"], 0);
            assert_eq!(value["result"]["cacheScope"], "private");
        } else { assert_eq!(value["error"]["code"], -32020); }
    }
    for params in [json!({}), json!({"uri":null}), json!({"uri":42})] {
        let mut params=params;params["_meta"]=modern_meta();
        for name in [None, Some("=?base64?invalid?="), Some(apps::RESOURCE_URI), Some(encoded.as_str())] {
            let mut request=r.request(SUPPORTED_REVISIONS[0], "generated-fixture-read")
                .header("Mcp-Method", "resources/read");
            if let Some(name)=name {request=request.header("Mcp-Name",name);}
            let response=request.json(&body("resources/read",params.clone())).send().await.unwrap();
            let malformed=name.is_none() || name==Some("=?base64?invalid?=");
            assert_eq!(response.status(),if malformed {StatusCode::BAD_REQUEST} else {StatusCode::OK});
            assert_eq!(response.json::<Value>().await.unwrap()["error"]["code"],if malformed {-32020} else {-32602});
        }
    }
    let response = r.request(SUPPORTED_REVISIONS[0], "generated-fixture-read")
        .header("Mcp-Method", "resources/read")
        .header("Mcp-Name", apps::RESOURCE_URI).header("Mcp-Name", apps::RESOURCE_URI)
        .json(&read).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(response.json::<Value>().await.unwrap()["error"]["code"], -32020);
    assert!(r.fixture.calls.lock().unwrap().is_empty());
    r.stop().await;
}

#[tokio::test]
async fn apps_resource_is_exact_authenticated_static_and_strict_in_both_revisions() {
    let r = Running::start().await;
    for revision in SUPPORTED_REVISIONS {
        for (method, params) in [
            ("resources/list", json!({})),
            ("resources/templates/list", json!({})),
            ("resources/read", json!({"uri":apps::RESOURCE_URI})),
        ] {
            let denied = r.message(revision, "generated-invalid", method, params.clone()).send().await.unwrap();
            assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
            let value = rpc(&r, revision, "generated-fixture-read", method, params).await;
            if revision == SUPPORTED_REVISIONS[0] {
                assert_eq!(value["result"]["ttlMs"], 0);
                assert_eq!(value["result"]["cacheScope"], "private");
            } else {
                for key in ["ttlMs", "cacheScope"] { assert!(value["result"].get(key).is_none()); }
            }
            if method == "resources/read" {
                let content = &value["result"]["contents"][0];
                assert_eq!(content["uri"], apps::RESOURCE_URI);
                assert_eq!(content["mimeType"], apps::MIME_TYPE);
                assert_eq!(content["text"], apps::HTML);
                assert_eq!(content["_meta"]["ui"]["csp"]["connectDomains"], json!([]));
            } else {
                if method == "resources/list" {
                    let resources = value["result"]["resources"].as_array().unwrap();
                    assert_eq!(resources.len(), 1);
                    assert_eq!(resources[0]["uri"], apps::RESOURCE_URI);
                    assert_eq!(resources[0]["mimeType"], apps::MIME_TYPE);
                    assert!(resources[0].get("text").is_none());
                } else { assert_eq!(value["result"]["resourceTemplates"], json!([])); }
            }
        }
        for uri in ["ui://meguri/card-preview-v1.html?x=1", "ui://meguri/card-preview-v1.html/", "https://example.invalid/", "ui://meguri/other.html"] {
            let denied = r.message(revision, "generated-invalid", "resources/read", json!({"uri":uri})).send().await.unwrap();
            assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
            let response = r.message(revision, "generated-fixture-read", "resources/read", json!({"uri":uri})).send().await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let error: Value = response.json().await.unwrap();
            assert_eq!(error["error"]["code"], -32002);
            assert_eq!(error["error"]["data"]["reason"], "resource_not_found");
            assert!(!error.to_string().contains(uri));
        }
        for (method, params) in [
            ("resources/read", json!({})), ("resources/read", json!({"uri":null})),
            ("resources/read", json!({"uri":42})), ("resources/read", json!({"uri":apps::RESOURCE_URI,"extra":true})),
            ("resources/list", json!({"cursor":"invented"})), ("resources/templates/list", json!({"uri":apps::RESOURCE_URI})),
        ] {
            let response = r.message(revision, "generated-fixture-read", method, params).send().await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.json::<Value>().await.unwrap()["error"]["code"], -32602);
        }
        let list = rpc(&r, revision, "generated-fixture-read", "tools/list", json!({})).await;
        for tool in list["result"]["tools"].as_array().unwrap() {
            let name = tool["name"].as_str().unwrap();
            if matches!(name, "get_cards" | "validate_notes") {
                assert_eq!(tool["_meta"]["ui"]["resourceUri"], apps::RESOURCE_URI);
            } else { assert!(tool["_meta"].get("ui").is_none(), "{name}"); }
        }
    }
    assert!(r.fixture.calls.lock().unwrap().is_empty());
    r.stop().await;
}

#[test]
fn apps_results_keep_text_fallback_and_metadata_only_on_the_two_preview_tools() {
    let stored = json!({"front":"<b>Question</b>","back":"Answer","css":".card { color: teal; }",
        "template_name":"Generated","template_ordinal":0,"card_id":"9007199254740993"});
    let mut draft = stored.clone();
    draft.as_object_mut().unwrap().remove("card_id"); draft["note_index"] = json!(0);
    for (name, preview) in [("get_cards", stored), ("validate_notes", draft)] {
        let value = json!({"card_previews":[preview],"card_previews_incomplete":true});
        let result = apps::tool_result(name, value.clone(), false);
        assert_eq!(result["structuredContent"], value);
        assert_eq!(serde_json::from_str::<Value>(result["content"][0]["text"].as_str().unwrap()).unwrap(), value);
        assert_eq!(result["_meta"]["ui"]["resourceUri"], apps::RESOURCE_URI);
        assert_eq!(apps::tool_result(name, ToolFailure::InvalidInput.value(), true)["isError"], true);
    }
    assert!(apps::tool_result("search_cards", json!({"cards":[]}), false).get("_meta").is_none());
    let script = apps::HTML.split_once("<script>").unwrap().1.split_once("</script>").unwrap().0;
    let digest = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, crate::crypto::digest(script.as_bytes()));
    assert!(apps::HTML.contains(&format!("script-src 'sha256-{digest}'")));
    assert!(apps::HTML.contains("default-src 'none'"));
}

#[tokio::test]
async fn preview_tools_automatically_carry_stored_and_draft_cards_without_new_arguments() {
    let r = Running::start().await;
    for revision in SUPPORTED_REVISIONS {
        for (name, args) in [
            ("get_cards", json!({"card_ids":[generated_reads::BIG_ID,"77"]})),
            ("validate_notes", json!({"notes":[{"deck_id":"1","note_type_id":"10","fields":{"Front":"Generated draft"}}]})),
        ] {
            let response = rpc(&r, revision, "generated-fixture-read", "tools/call", json!({"name":name,"arguments":args})).await;
            assert_eq!(response["result"]["isError"], false);
            same_content(&response);
            assert_eq!(response["result"]["_meta"]["ui"]["resourceUri"], apps::RESOURCE_URI);
            let previews = response["result"]["structuredContent"]["card_previews"].as_array().unwrap();
            assert!(!previews.is_empty() && previews.len() <= 5);
            for preview in previews {
                for key in ["front","back","css","template_name"] { assert!(preview[key].is_string()); }
                assert!(preview["template_ordinal"].is_u64());
                if name == "get_cards" {
                    assert_eq!(preview["card_id"], generated_reads::BIG_ID);
                    assert!(preview.get("note_index").is_none());
                } else {
                    assert_eq!(preview["note_index"], 0);
                    assert!(preview.get("card_id").is_none());
                }
            }
        }
        let empty = rpc(&r, revision, "generated-fixture-read", "tools/call",
            json!({"name":"get_cards","arguments":{"card_ids":["77"]}})).await;
        assert_eq!(empty["result"]["structuredContent"]["card_previews"], json!([]));
        assert_eq!(empty["result"]["structuredContent"]["missing_card_ids"], json!(["77"]));
    }
    r.stop().await;
}
