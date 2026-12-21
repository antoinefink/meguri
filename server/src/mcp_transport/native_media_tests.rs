// SPDX-License-Identifier: MIT
//! Native media protocol fixtures; storage semantics belong to the service suite.
use super::*;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};

pub(super) fn upload_ids(count:usize)->Vec<String> {
    (0..count).map(|i|URL_SAFE_NO_PAD.encode([i as u8;32])).collect()
}

fn accepts_raw(revision:&str,name:&str,raw:&str)->bool {
    let mut headers=axum::http::HeaderMap::new();
    headers.insert("mcp-protocol-version",revision.parse().unwrap());
    let mut params=json!({"name":name,"arguments":null});
    if revision==SUPPORTED_REVISIONS[0] {
        params["_meta"]=modern_meta();
        headers.insert("mcp-method","tools/call".parse().unwrap());
        headers.insert("mcp-name",name.parse().unwrap());
    }
    let bytes=serde_json::to_string(&body("tools/call",params)).unwrap()
        .replace("\"arguments\":null",&format!("\"arguments\":{raw}")).into_bytes();
    // Deliberately erase duplicate evidence in Value: raw preflight must catch it.
    let value=serde_json::from_slice(&bytes).unwrap();
    match wire::validate(&headers,value,&bytes) {
        Ok(dispatch) => {
            let expected=if name=="store_media" {Access::Manage} else {Access::Write};
            assert_eq!(dispatch.access(),expected);
            let arguments=serde_json::from_str::<Value>(raw).unwrap().as_object().unwrap().clone();
            assert_eq!(inputs::parse(name,arguments).unwrap().access(),expected);
            true
        }
        Err(_) => false,
    }
}

#[test]
fn native_media_admission_checks_both_protocols_and_raw_boundaries() {
    let ids=upload_ids(100);
    for revision in SUPPORTED_REVISIONS {
        for count in [1,100] {
            assert!(accepts_raw(revision,"prepare_media_upload",&json!({"count":count}).to_string()));
        }
        assert!(accepts_raw(revision,"prepare_media_upload","{}"));
        for raw in [r#"{"count":0}"#,r#"{"count":101}"#,r#"{"count":-1}"#,
            r#"{"count":1.0}"#,r#"{"count":"1"}"#,r#"{"count":null}"#,
            r#"{"count":1,"count":2}"#,r#"{"count":1,"account_id":"other"}"#,
            r#"{"count":4294967296}"#] {
            assert!(!accepts_raw(revision,"prepare_media_upload",raw),"{raw}");
        }
        for count in [1,100] {
            for args in [json!({"upload_ids":&ids[..count]}),
                json!({"upload_ids":&ids[..count],"name_stems":vec!["a".repeat(48);count]})] {
                assert!(accepts_raw(revision,"store_media",&args.to_string()),"{args}");
            }
        }
        for args in [json!({}),json!({"upload_ids":[]}),json!({"upload_ids":upload_ids(101)}),
            json!({"upload_ids":[&ids[0],&ids[0]]}),json!({"upload_ids":null}),
            json!({"upload_ids":&ids[..1],"name_stems":null}),
            json!({"upload_ids":&ids[..1],"name_stems":[]}),
            json!({"upload_ids":&ids[..1],"name_stems":["one","two"]}),
            json!({"upload_ids":&ids[..1],"unknown":true}),
            json!({"upload_ids":[1]}),json!({"upload_ids":&ids[..1],"name_stems":[1]})] {
            assert!(!accepts_raw(revision,"store_media",&args.to_string()),"{args}");
        }
        for id in [String::new(),"A".repeat(42),"A".repeat(44),format!("{}B","A".repeat(42)),
            format!("{}=","A".repeat(42)),format!("{}+A","A".repeat(41)),"é".repeat(43)] {
            assert!(!accepts_raw(revision,"store_media",&json!({"upload_ids":[id]}).to_string()));
        }
        for stem in ["".into(),"a".repeat(49),"Upper".into(),"_leading".into(),"-leading".into(),
            "a.png".into(),"a/b".into(),"a b".into(),"é".into()] {
            assert!(!accepts_raw(revision,"store_media",&json!({"upload_ids":&ids[..1],"name_stems":[stem]}).to_string()));
        }
        for stem in ["0","a","a_b-9"] {
            assert!(accepts_raw(revision,"store_media",&json!({"upload_ids":&ids[..1],"name_stems":[stem]}).to_string()));
        }
        for raw in [format!(r#"{{"upload_ids":["{}"],"upload_ids":["{}"]}}"#,ids[0],ids[1]),
            format!(r#"{{"upload_ids":["{}"],"name_stems":["a"],"name_stems":["b"]}}"#,ids[0])] {
            assert!(!accepts_raw(revision,"store_media",&raw));
        }
    }
}

#[tokio::test]
async fn native_media_batches_publish_schemas_credentials_and_order_on_both_protocols() {
    assert_eq!(generated_reads::EXPECTED_TOOLS.len(),32);
    assert_eq!(descriptors::access("store_media"),Some(Access::Manage));
    let r=Running::start().await;
    for revision in SUPPORTED_REVISIONS {
        let listed=rpc(&r,revision,"generated-fixture-a","tools/list",json!({})).await;
        let tools=listed["result"]["tools"].as_array().unwrap();
        for name in ["prepare_media_upload","store_media"] {
            let tool=tools.iter().find(|t|t["name"]==name).unwrap();
            assert_eq!(tool["securitySchemes"][0]["scopes"],json!(["collection:read","collection:write"]));
            assert_eq!(tool["annotations"]["readOnlyHint"],false);
            assert_eq!(tool["annotations"]["idempotentHint"],false);
            assert_eq!(tool["inputSchema"]["additionalProperties"],false);
        }
        let prepare=&tools.iter().find(|t|t["name"]=="prepare_media_upload").unwrap()["inputSchema"];
        assert_eq!(prepare["properties"]["count"],json!({"type":"integer","minimum":1,"maximum":100}));
        let store=&tools.iter().find(|t|t["name"]=="store_media").unwrap()["inputSchema"];
        assert_eq!(store["required"],json!(["upload_ids"]));
        assert_eq!(store["properties"]["upload_ids"]["uniqueItems"],true);
        assert_eq!(store["properties"]["upload_ids"]["maxItems"],100);
        assert_eq!(store["properties"]["name_stems"]["items"]["pattern"],"^[a-z0-9][a-z0-9_-]{0,47}$");
        for name in ["create_note","edit_note","prepare_media_upload"] {
            let text=tools.iter().find(|t|t["name"]==name).unwrap()["description"].as_str().unwrap();
            for instruction in ["ChatGPT-provided files.oaiusercontent.com files","never public URLs","SVG is unsupported","PNG","store_media"] {
                assert!(text.contains(instruction),"{name}: {instruction}");
            }
        }
        for count in [1,100] {
            let reply=rpc(&r,revision,"generated-fixture-a","tools/call",
                json!({"name":"prepare_media_upload","arguments":{"count":count}})).await;
            assert_eq!(reply["result"]["isError"],false);
            let output=&reply["result"]["structuredContent"];
            let ids=upload_ids(count);
            assert_eq!(output,&json!({"upload_ids":ids,"upload_url":"https://generated.example.test/api/mcp/media-upload",
                "expires_at":"2026-11-22T14:00:00Z"}));
            assert!(output.get("upload_id").is_none());
            let text=reply["result"]["content"][0]["text"].as_str().unwrap();
            let structured=serde_json::to_string(output).unwrap();
            for id in &ids {
                assert_eq!(text.matches(id.as_str()).count(),1);
                assert_eq!(structured.matches(id.as_str()).count(),1);
                assert!(text.contains(&format!("Authorization: Bearer {id}")));
            }
            for instruction in ["8 MiB","four concurrent","256 MiB","ten minutes","Content-Type: application/octet-stream",
                "store_media","import_notes","Do not repeat them in your reply or put them in a URL"] {
                assert!(text.contains(instruction),"{instruction}");
            }
            let stems=(0..count).map(|i|format!("file_{i}")).collect::<Vec<_>>();
            for name_stems in [None,Some(stems)] {
                let mut args=json!({"upload_ids":ids});
                if let Some(stems)=&name_stems {args["name_stems"]=json!(stems);}
                let reply=rpc(&r,revision,"generated-fixture-managed","tools/call",json!({"name":"store_media","arguments":args})).await;
                let expected=(0..count).map(|i| if name_stems.is_some() {format!("generated-{i}-file_{i}.png")}
                    else {format!("generated-{i}.png")}).collect::<Vec<_>>();
                assert_eq!(reply["result"]["structuredContent"],json!({"filenames":expected}));
                same_content(&reply);
            }
        }
        let denied=r.message(revision,"generated-fixture-a","tools/call",
            json!({"name":"store_media","arguments":{"upload_ids":upload_ids(1)}})).send().await.unwrap();
        assert_eq!(denied.status(),StatusCode::FORBIDDEN);
        for (name,args) in [("prepare_media_upload",json!({"count":1})),("store_media",json!({"upload_ids":upload_ids(1)}))] {
            let response=r.message(revision,"generated-fixture-read","tools/call",json!({"name":name,"arguments":args})).send().await.unwrap();
            assert_eq!(response.status(),StatusCode::FORBIDDEN);
        }
    }
    assert!(r.fixture.calls.lock().unwrap().iter().all(|(_,name)| matches!(*name,"prepare_media_upload"|"store_media")));
    r.stop().await;
}

#[test]
fn native_upload_capacity_has_actionable_non_busy_errors_and_fixed_diagnostics() {
    let failure=ToolFailure::UploadCapacity;
    let value=failure.value_for_access(Access::Manage);
    assert_eq!(value["error"]["code"],"upload_capacity");
    let message=value["error"]["message"].as_str().unwrap();
    for text in ["slot quota","2048 per account","4096 globally","store_media","smaller batches","ten minutes"] {assert!(message.contains(text));}
    for key in ["retryable","retry_after_ms","write_committed"] {assert!(value["error"].get(key).is_none());}
    assert_ne!(value,ToolFailure::Busy.value());
    let operation=DiagnosticOperation::classify(&json!({"method":"tools/call","params":{"name":"store_media",
        "arguments":{"upload_ids":["generated-private"],"name_stems":["generated-private"]}}}));
    assert_eq!(operation,DiagnosticOperation::StoreMedia);
    let record=Diagnostic {stage:Stage::Dispatch,operation,outcome:Outcome::ToolError(failure),detail:None}
        .record(crate::config::LogLevel::Info,StatusCode::OK,0).unwrap();
    assert_eq!(record,"mcp_response_ready stage=dispatch operation=store_media status=200 outcome=tool_error reason=upload_capacity");
}

#[test]
fn native_batch_outputs_reject_empty_oversized_duplicate_and_invalid_ids() {
    for ids in [vec![],upload_ids(101),vec!["A".repeat(43);2],vec!["invalid".into()],vec![format!("{}B","A".repeat(42))]] {
        assert!(!ToolOutput::Uploads {upload_ids:ids,upload_url:"https://generated.example.test/upload".into(),expires_at:"generated".into()}.bounded());
    }
    assert!(!ToolOutput::StoredMedia {filenames:vec![]}.bounded());
    assert!(!ToolOutput::StoredMedia {filenames:vec!["generated.png".into();101]}.bounded());
}
