// SPDX-License-Identifier: MIT
//! Both wire revisions use the production registry and typed domain schemas.
use super::*;
use axum::http::HeaderMap;
#[test]
fn every_native_management_descriptor_uses_all_three_scopes_and_dispatches_as_manage() {
    for (name,_,schema) in crate::collection::mcp::management::descriptors() {
        assert_eq!(descriptors::access(name),Some(Access::Manage));
        assert_eq!(schema["type"],"object");
        let d=descriptors::descriptors().into_iter().find(|d|d["name"]==name).unwrap();
        assert_eq!(d["securitySchemes"],d["_meta"]["securitySchemes"]);
        assert_eq!(d["securitySchemes"][0]["scopes"],json!(["collection:read","collection:write","collection:manage"]));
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
