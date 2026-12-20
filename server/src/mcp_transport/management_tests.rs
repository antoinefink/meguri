// SPDX-License-Identifier: MIT
//! Both wire revisions use the production registry and typed domain schemas.
use super::*;
use axum::http::HeaderMap;
#[test]
fn every_native_management_descriptor_uses_read_write_scopes_and_dispatches_as_manage() {
    for (name,_,schema) in crate::collection::mcp::management::descriptors() {
        let access=descriptors::access(name).unwrap();
        assert_eq!(access,Access::Manage);
        assert!(!access.permits(true,false),"legacy writer must be denied: {name}");
        assert!(access.permits(true,true));
        assert_eq!(schema["type"],"object");
        let d=descriptors::descriptors().into_iter().find(|d|d["name"]==name).unwrap();
        assert_eq!(d["securitySchemes"],d["_meta"]["securitySchemes"]);
        assert_eq!(d["securitySchemes"][0]["scopes"],json!(["collection:read","collection:write"]));
        assert_eq!(d["annotations"]["destructiveHint"],json!(crate::collection::mcp::management::writes(name)));
        assert_eq!(d["annotations"]["readOnlyHint"],json!(!crate::collection::mcp::management::writes(name)));
        assert_eq!(d["annotations"]["idempotentHint"],json!(matches!(name,"get_operation"|"list_operations")));
        if name=="preview_changes" {
            assert!(d["inputSchema"].get("oneOf").is_none());
            assert_eq!(d["inputSchema"]["additionalProperties"],false);
        }
        if crate::collection::mcp::management::domains().iter().any(|d|d.0==name) {
            assert!(d["description"].as_str().unwrap().contains("expected_revision is optional"));
            assert!(schema["required"].as_array().is_none_or(|r|!r.contains(&json!("expected_revision"))));
        }
        assert!(inputs::parse(name,json!({"account_id":"other"}).as_object().unwrap().clone()).is_err());
    }
}
#[test]
fn wire_rejects_duplicate_nested_members_unknowns_nulls_and_invalid_request_ids() {
    let h=HeaderMap::new();
    for arguments in [r#"{"plan_id":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","request_id":"a","request_id":"b"}"#,
        r#"{"plan_id":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","request_id":null}"#,
        r#"{"plan_id":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","request_id":"a","extra":1}"#,
        r#"{"plan_id":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","request_id":"contains spaces"}"#] {
        let bytes=format!(r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"apply_changes","arguments":{arguments}}}}}"#).into_bytes();
        let rejected=match json::parse(&bytes) {Err(_)=>true,Ok(v)=>wire::validate(&h,v,&bytes).is_err()};assert!(rejected);
    }
    for revision in SUPPORTED_REVISIONS {
        let modern=revision==SUPPORTED_REVISIONS[0];let mut h=HeaderMap::new();h.insert("mcp-protocol-version",revision.parse().unwrap());
        let mut v=json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_operations","arguments":{}}});
        if modern {h.insert("mcp-method","tools/call".parse().unwrap());h.insert("mcp-name","list_operations".parse().unwrap());v["params"]["_meta"]=json!({"io.modelcontextprotocol/protocolVersion":revision,"io.modelcontextprotocol/clientInfo":{"name":"generated","version":"1"},"io.modelcontextprotocol/clientCapabilities":{}});}
        let bytes=serde_json::to_vec(&v).unwrap();let dispatch=wire::validate(&h,v,&bytes).ok().unwrap();assert_eq!(dispatch.access(),Access::Manage);
    }
}

#[test]
fn management_busy_results_follow_parsed_mode_without_reducing_required_scopes() {
    for name in ["preview_changes","undo_operation","get_operation","list_operations","apply_changes"] {
        let call=ToolCall::Management {name:name.into(),arguments:json!({})};
        assert_eq!(call.access(),Access::Manage);
        let busy=ToolFailure::Busy.value_for_access(call.busy_access());
        if name=="apply_changes" {assert_eq!(busy["error"]["write_committed"],false);}
        else {assert!(busy["error"].get("write_committed").is_none());}
    }
}

#[test]
fn wire_duplicate_preflight_keeps_nested_domain_evidence() {
    let raw=br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"preview_changes","arguments":{"action":"set_card_flags","arguments":{"flag":1,"flag":2}}}}"#;
    assert!(json::parse(raw).is_err());
}

fn accepts_call(revision:&str,name:&str,arguments:Value)->bool {
    let mut h=HeaderMap::new();h.insert("mcp-protocol-version",revision.parse().unwrap());
    let mut v=json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":arguments}});
    if revision==SUPPORTED_REVISIONS[0] {
        h.insert("mcp-method","tools/call".parse().unwrap());h.insert("mcp-name",name.parse().unwrap());
        v["params"]["_meta"]=json!({"io.modelcontextprotocol/protocolVersion":revision,
            "io.modelcontextprotocol/clientInfo":{"name":"generated","version":"1"},
            "io.modelcontextprotocol/clientCapabilities":{}});
    }
    let raw=serde_json::to_vec(&v).unwrap();wire::validate(&h,v,&raw).is_ok()
}

#[test]
fn both_revisions_admit_optional_preview_revisions_but_validate_typed_arguments() {
    for revision in SUPPORTED_REVISIONS {
        for expected in [None,Some(json!("r".repeat(43)))] {
            let arguments=json!({"card_ids":["9007199254740993"],"flag":2});
            let mut direct=arguments.clone();let mut wrapper=json!({"action":"set_card_flags","arguments":arguments});
            if let Some(expected)=expected {direct["expected_revision"]=expected.clone();wrapper["expected_revision"]=expected;}
            assert!(accepts_call(revision,"set_card_flags",direct));
            assert!(accepts_call(revision,"preview_changes",wrapper));
        }
        for arguments in [json!({"card_ids":["1","1"],"flag":2}),json!({"card_ids":[1],"flag":2}),
            json!({"card_ids":["1"],"flag":null}),json!({"card_ids":["1"],"flag":8}),
            json!({"card_ids":["1"],"flag":2,"plan_id":"p".repeat(43)})] {
            assert!(!accepts_call(revision,"set_card_flags",arguments.clone()));
            assert!(!accepts_call(revision,"preview_changes",json!({"action":"set_card_flags","arguments":arguments})));
        }
        assert!(!accepts_call(revision,"preview_changes",json!({"action":"unsupported","arguments":{}})));
        assert!(!accepts_call(revision,"preview_changes",json!({"action":"set_card_flags","arguments":{"card_ids":["1"],"flag":2},"expected_revision":"bad"})));
    }
}

#[test]
fn both_revisions_reject_invalid_history_before_dispatch_and_accept_epoch_start() {
    for revision in SUPPORTED_REVISIONS {
        assert!(accepts_call(revision,"get_review_history",json!({"start_time_ms":"0","end_time_ms":"1"})));
        assert!(accepts_call(revision,"get_card_history",json!({"card_id":"9007199254740993","start_time_ms":"0"})));
        assert!(accepts_call(revision,"get_review_history",json!({"end_time_ms":"9223372036854775807","deck_id":"1","include_descendants":true})));
        for arguments in [json!({"start_time_ms":0}),json!({"start_time_ms":"00"}),json!({"end_time_ms":"0"}),
            json!({"start_time_ms":"1","end_time_ms":"1"}),json!({"start_time_ms":"2","end_time_ms":"1"}),
            json!({"end_time_ms":"9223372036854775808"}),json!({"include_descendants":true}),
            json!({"limit":1.0}),json!({"card_id":1}),json!({"unknown":true})] {
            assert!(!accepts_call(revision,"get_review_history",arguments));
        }
        assert!(!accepts_call(revision,"get_card_history",json!({})));
        for name in ["get_collection_stats","get_study_activity","get_due_forecast"] {
            assert!(accepts_call(revision,name,json!({"days":366,"deck_id":"1","include_descendants":true})));
            assert!(!accepts_call(revision,name,json!({"days":367})));
            assert!(!accepts_call(revision,name,json!({"include_descendants":true})));
        }
        assert!(!accepts_call(revision,"get_sync_status",json!({"days":1})));
    }
}

#[test]
fn native_search_selectors_atomic_plans_and_filtered_modes_are_discoverable_and_parse_both_revisions() {
    for revision in SUPPORTED_REVISIONS {
        for (name,args) in [
            ("search_cards_advanced",json!({"search":"deck:\"Generated Deck\" prop:r<0.8","numeric_fields":[{"field":"Frequency","operator":"<=","value":500}],"fields":["Frequency"],"numeric_sort_field":"Frequency","limit":1000})),
            ("count_cards",json!({"search":"is:new","group_by":"state"})),
            ("simulate_workload",json!({"search":"is:due","desired_retention":0.9,"new_per_day":20,"days":30,"backlog_spread_days":30})),
            ("manage_tags",json!({"search":{"search":"tag:generated"},"mode":"apply","tags":["generated::selected"]})),
            ("set_card_state",json!({"search":{"search":"is:new"},"state":"suspend"})),
            ("move_cards",json!({"search":{"search":"is:due"},"deck_id":"2"})),
            ("set_due_date",json!({"search":{"search":"prop:due<0"},"days":"1-30","spread":true})),
            ("atomic_plan",json!({"actions":[{"action":"set_card_state","arguments":{"search":{"search":"is:new"},"state":"suspend"}}]})),
            ("manage_filtered_deck",json!({"mode":"create","name":"Generated filtered","search":"is:due","limit":100,"order":6,"reschedule":true})),
            ("manage_filtered_deck",json!({"mode":"rebuild","deck_id":"2"})),
        ] {
            assert!(descriptors::descriptors().iter().any(|d|d["name"]==name));
            assert!(accepts_call(revision,name,args.clone()),"{name} {args}");
            if crate::collection::mcp::management::known(name) {assert!(accepts_call(revision,"preview_changes",json!({"action":name,"arguments":args})));}
        }
        assert!(!accepts_call(revision,"set_card_state",json!({"search":{"search":"is:new"},"card_ids":["1"],"state":"suspend"})));
        assert!(!accepts_call(revision,"atomic_plan",json!({"actions":[{"action":"apply_changes","arguments":{}}]})));
        assert!(!accepts_call(revision,"atomic_plan",json!({"actions":[{"action":"atomic_plan","arguments":{"actions":[]}}]})));
    }
}
#[test]
fn measured_size_errors_send_numbers_and_units_without_collection_content() {
    let failure=ToolFailure::MeasuredTooLarge {actual:17_000_001,limit:16_777_216,unit:"bytes"};
    let value=failure.value();assert_eq!(value["error"]["code"],"result_too_large");
    assert_eq!(value["error"]["actual"],17_000_001);assert_eq!(value["error"]["limit"],16_777_216);assert_eq!(value["error"]["unit"],"bytes");
    let diagnostic=diagnostics::Diagnostic::new(diagnostics::Stage::Dispatch,diagnostics::Outcome::ToolError(failure)).record(crate::config::LogLevel::Debug,axum::http::StatusCode::OK,1).unwrap();
    assert!(!diagnostic.contains("17000001"));assert!(!diagnostic.contains("16777216"));
}

#[test]
fn collection_revision_conflict_keeps_code_and_gives_matching_text_and_structured_guidance() {
    let failure=ToolFailure::CollectionRevisionConflict;
    let value=failure.value();assert_eq!(value["error"]["code"],"conflict");
    let message=value["error"]["message"].as_str().unwrap();
    for text in ["expected_revision","current collection revision","object revision","readback.revision","omit","preview again","stale plans"] {
        assert!(message.contains(text),"{text}");
    }
    let result=result::tool_result(value.clone(),true);
    assert_eq!(result["isError"],true);assert_eq!(result["structuredContent"],value);
    assert_eq!(serde_json::from_str::<Value>(result["content"][0]["text"].as_str().unwrap()).unwrap(),value);
    for name in ["update_note_type","preview_changes"] {
        let descriptor=descriptors::descriptors().into_iter().find(|d|d["name"]==name).unwrap();
        let description=descriptor["description"].as_str().unwrap();
        assert!(description.contains("collection revision"));assert!(description.contains("readback.revision"));
        let revision=&descriptor["inputSchema"]["properties"]["expected_revision"];
        assert_eq!(revision["minLength"],43);assert_eq!(revision["maxLength"],43);
        let description=revision["description"].as_str().unwrap();
        assert!(description.contains("Object revisions"));assert!(description.contains("Omit"));
    }
    for revision in SUPPORTED_REVISIONS {
        let arguments=json!({"note_type_id":"10","templates":[{"ordinal":0,"front":"{{action}}"}]});
        assert!(accepts_call(revision,"update_note_type",arguments.clone()));
        assert!(accepts_call(revision,"preview_changes",json!({"action":"update_note_type","arguments":arguments,"expected_revision":"r".repeat(43)})));
    }
}
