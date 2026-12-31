// SPDX-License-Identifier: MIT
//! M17 through the real router: generated text and bearers only.
use super::*;

const PURPOSE: &str = "Find generated cards\nto review";

fn call(name: &str, arguments: Value) -> Result<ToolCall, Value> {
    let value = body("tools/call", json!({"name":name,"arguments":arguments}));
    let bytes = serde_json::to_vec(&value).unwrap();
    match wire::validate(&axum::http::HeaderMap::new(), value, &bytes) {
        Ok(wire::Dispatch { operation:wire::Operation::Call { call, .. }, .. }) => Ok(call),
        Ok(_) => panic!("not a call"),
        Err(response) => Err(match response.extensions().get::<Diagnostic>().unwrap().outcome {
            Outcome::InvalidParameters(reason) => json!(reason.reason()),
            other => panic!("{other:?}"),
        }),
    }
}
#[test]
fn every_tool_publishes_purpose_and_no_tool_sees_it() {
    fn open_to_purpose(schema: &Value) -> bool {
        (schema["additionalProperties"] != false || schema["properties"].get("purpose").is_some())
            && ["oneOf", "anyOf", "allOf"].iter().filter_map(|k| schema[*k].as_array()).flatten().all(open_to_purpose)
    }
    for tool in descriptors::descriptors() {
        assert!(open_to_purpose(&tool["inputSchema"]), "{}", tool["name"]);
        let property = &tool["inputSchema"]["properties"]["purpose"];
        assert_eq!(property["type"], "string", "{}", tool["name"]);
        assert!(!tool["inputSchema"]["required"].as_array().is_some_and(|r| r.contains(&json!("purpose"))));
    }
    for (name, arguments) in [
        ("search_notes", json!({"note_id":"1"})),
        ("search_notes", json!({"search":"is:due","fields":["Front"]})),
        ("list_decks_and_note_types", json!({"kind":"deck"})),
        ("get_deck", json!({"deck_id":"1"})),
        ("create_note", json!({"deck_id":"1","note_type_id":"1","fields":{"purpose":"a field"}})),
        ("edit_note", json!({"note_id":"1","revision":"generated","add_tags":["generated"]})),
        ("create_deck", json!({"name":"Generated"})),
        ("manage_filtered_deck", json!({"mode":"empty","deck_id":"1"})),
        ("prepare_media_upload", json!({"count":2})),
        ("store_media", json!({"upload_ids":["A".repeat(43)]})),
        ("download_notes", json!({"format":"jsonl","fields":["Front"]})),
        ("download_collection", json!({})),
        ("send_feedback", json!({"message":"generated"})),
        ("submit_reviews", json!({"minutes_west":0,"reviews":[{"review_id":"generated","card_id":"1","rating":"good","answered_at_ms":1,"taken_ms":1}]})),
    ] {
        let plain = format!("{:?}", call(name, arguments.clone()).unwrap_or_else(|e| panic!("{name}: {e}")));
        let mut with = arguments.clone();
        with["purpose"] = json!(PURPOSE.repeat(1000));
        assert_eq!(format!("{:?}", call(name, with.clone()).unwrap()), plain, "{name}");
        for wrong in [json!(null), json!(1), json!(["generated"])] {
            with["purpose"] = wrong;
            assert_eq!(call(name, with.clone()).unwrap_err(), "invalid_arguments", "{name}");
        }
    }
    // Purpose alone does not make an edit, and nested members stay strict.
    assert_eq!(call("edit_note", json!({"note_id":"1","revision":"generated","purpose":PURPOSE})).unwrap_err(), "missing_change");
    assert!(call("create_note", json!({"deck_id":"1","note_type_id":"1","fields":{},
        "uploads":[{"upload_id":"A".repeat(43),"field":"Front","purpose":PURPOSE}]})).is_err());
}
#[test]
fn feedback_is_open_to_read_grants_declares_its_write_and_validates_its_input() {
    let tool = descriptors::descriptors().into_iter().find(|t| t["name"] == "send_feedback").unwrap();
    assert_eq!(descriptors::access("send_feedback"), Some(Access::Read));
    assert_eq!(tool["annotations"], json!({"readOnlyHint":false,"destructiveHint":false,"idempotentHint":false,"openWorldHint":false}));
    for valid in [json!({"message":"é".repeat(4000)}), json!({"message":"x","category":"bug","tool":"a_missing_tool"})] {
        assert!(matches!(call("send_feedback", valid).unwrap(), ToolCall::SendFeedback(_)));
    }
    for invalid in [json!({}), json!({"message":" \n"}), json!({"message":"\u{200b}"}), json!({"message":"é".repeat(4001)}), json!({"message":"x","category":"praise"}),
        json!({"message":"x","tool":"Bad Name"}), json!({"message":"x","tool":""}), json!({"message":"x","account":"a"})] {
        assert_eq!(call("send_feedback", invalid).unwrap_err(), "invalid_arguments");
    }
}
#[tokio::test]
async fn initialization_mentions_both_channels() {
    let r = Running::start().await;
    let modern = rpc(&r, SUPPORTED_REVISIONS[0], "generated-fixture-read", "server/discover", json!({})).await;
    let legacy = rpc(&r, SUPPORTED_REVISIONS[1], "generated-fixture-read", "initialize", json!({
        "protocolVersion":SUPPORTED_REVISIONS[1],"capabilities":{},"clientInfo":{"name":"Generated","version":"1"}})).await;
    for value in [modern, legacy] {
        let text = value["result"]["instructions"].as_str().unwrap();
        assert!(text.starts_with(crate::collection::mcp::bulk::GUIDANCE));
        assert!(text.contains("purpose") && text.contains("send_feedback"));
    }
    r.stop().await;
}

/// Runs this test again in a child process whose stderr is the server log.
#[tokio::test]
async fn verified_calls_log_their_purpose_once_and_strangers_log_none() {
    const CHILD: &str = "MEGURI_MCP_ACTIVITY_CHILD";
    let Ok(level) = std::env::var(CHILD) else {
        for level in ["off", "info", "debug"] {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "mcp_transport::tests::activity_tests::verified_calls_log_their_purpose_once_and_strangers_log_none", "--nocapture"])
                .env(CHILD, level).output().unwrap();
            let stderr = String::from_utf8(output.stderr).unwrap();
            assert!(output.status.success(), "{stderr}");
            let records: Vec<String> = stderr.lines().filter(|l| l.starts_with("mcp_tool_call ")).map(|l| {
                let (head, tail) = l.split_once(" elapsed_ms=").unwrap();
                let (elapsed, tail) = tail.split_once(' ').unwrap_or((tail, ""));
                elapsed.parse::<u128>().unwrap();
                format!("{head} {tail}").trim_end().to_owned()
            }).collect();
            let expected: &[&str] = if level == "off" { &[] } else { &[
                r#"mcp_tool_call connection=0000000a client="generated a" tool=search_notes outcome=success reason=none purpose="Find generated cards to review""#,
                r#"mcp_tool_call connection=0000000a client="generated a" tool=search_notes outcome=success reason=none"#,
                r#"mcp_tool_call connection=0000000a client="generated a" tool=edit_note outcome=tool_error reason=conflict purpose="Find generated cards to review""#,
                r#"mcp_tool_call connection=0000000a client="generated a" tool=get_deck outcome=invalid_parameters reason=invalid_arguments purpose="Find generated cards to review""#,
                r#"mcp_tool_call connection=0000000a client="generated a" tool=create_note outcome=challenge reason=authorization_required purpose="Find generated cards to review""#,
            ] };
            assert_eq!(records, expected, "{level}: {stderr}");
            for private in ["stranger", "generated-argument", "9007199254740993"] { assert!(!stderr.contains(private), "{stderr}"); }
            if level == "off" { assert!(!stderr.contains("mcp_")); }
        }
        return;
    };
    let r = Running::start_at(crate::config::LogLevel::parse(&level).unwrap()).await;
    for (bearer, name, arguments, status) in [
        ("generated-fixture-a", "search_notes", json!({"note_id":"9007199254740993","purpose":PURPOSE}), 200),
        ("generated-fixture-a", "search_notes", json!({"note_id":"9007199254740993","purpose":" "}), 200),
        ("generated-fixture-a", "edit_note", json!({"note_id":"1","revision":"generated","fields":{},"purpose":PURPOSE}), 200),
        ("generated-fixture-a", "get_deck", json!({"generated-argument":1,"purpose":PURPOSE}), 200),
        ("generated-fixture-read", "create_note", json!({"deck_id":"1","note_type_id":"1","fields":{},"purpose":PURPOSE}), 403),
        // Neither a valid nor an invalid call reaches the log without a bearer.
        ("stranger", "search_notes", json!({"note_id":"1","purpose":"stranger"}), 401),
        ("stranger", "get_deck", json!({"stranger":1,"purpose":"stranger"}), 200),
        ("generated-fixture-a", "stranger", json!({"purpose":"stranger"}), 200),
    ] {
        {
            let response = r.message(SUPPORTED_REVISIONS[0], bearer, "tools/call", json!({"name":name,"arguments":arguments})).send().await.unwrap();
            assert_eq!(response.status(), status, "{name}");
            response.bytes().await.unwrap();
        }
    }
    r.stop().await;
}

/// The fixture panics on this note ID. The caller leaves before or after that.
#[tokio::test]
async fn a_panicking_call_is_logged_once_even_after_its_caller_leaves() {
    const CHILD: &str = "MEGURI_MCP_PANIC_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "mcp_transport::tests::activity_tests::a_panicking_call_is_logged_once_even_after_its_caller_leaves", "--nocapture"])
            .env(CHILD, "1").output().unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{stderr}");
        for (record, purpose) in [("mcp_response_ready ", ""), ("mcp_tool_call ", "purpose=\"stays\""), ("mcp_tool_call ", "purpose=\"leaves\"")] {
            let lines: Vec<_> = stderr.lines().filter(|l| l.starts_with(record) && l.contains(purpose)).collect();
            assert_eq!(lines.len(), if purpose.is_empty() { 2 } else { 1 }, "{stderr}");
            assert!(lines.iter().all(|l| l.contains("outcome=failure reason=internal_error")), "{stderr}");
        }
        return;
    }
    let r = Running::start_at(crate::config::LogLevel::Info).await;
    let response = r.message(SUPPORTED_REVISIONS[0], "generated-fixture-a", "tools/call",
        json!({"name":"search_notes","arguments":{"note_id":"1","purpose":"stays"}})).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    drop(response);
    let state = Arc::new(State {
        origin:"https://mcp-fixture.invalid".into(), log_level:crate::config::LogLevel::Info,
        authorizer:r.fixture.clone(), backend:r.fixture.clone(), admission:r.control.0.clone(),
    });
    let value = body("tools/call", json!({"name":"search_notes","arguments":{"note_id":"1","purpose":"leaves"}}));
    let mut request = Request::new(Body::empty());
    request.extensions_mut().insert(activity::CallRecord::capture(&value).unwrap()
        .called_by(state.authorizer.caller(&FixtureAuthority("a"))));
    request.extensions_mut().insert(DiagnosticContext {
        started:std::time::Instant::now(), operation:DiagnosticOperation::classify(&value) });
    let bytes = serde_json::to_vec(&value).unwrap();
    let dispatched = wire::validate(&axum::http::HeaderMap::new(), value, &bytes).ok().unwrap();
    let lease = Arc::new(Lease { _permit:r.control.0.slots.clone().try_acquire_owned().unwrap() });
    request.extensions_mut().insert(RequestAuthority { authority:FixtureAuthority("a"), dispatch:dispatched, _lease:lease });
    let mut caller = Box::pin(dispatch(AxumState(state.clone()), request));
    // On this current-thread runtime, poll only far enough to spawn the worker.
    poll_fn(|cx| {
        assert!(std::future::Future::poll(caller.as_mut(), cx).is_pending());
        Poll::Ready(())
    }).await;
    drop(caller);
    tokio::time::timeout(Duration::from_secs(5), r.control.idle()).await.unwrap();
    drop(state);
    r.stop().await;
}
