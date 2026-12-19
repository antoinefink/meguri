// SPDX-License-Identifier: MIT
//! Dependency-free MCP Apps resource shared by native and Worker transports.
use serde_json::{Value, json};

pub(super) const RESOURCE_URI: &str = "ui://meguri/card-preview-v1.html";
pub(super) const MIME_TYPE: &str = "text/html;profile=mcp-app";
pub(super) const HTML: &str = include_str!("../../web/mcp/card-preview-v1.html");

pub(super) fn preview_tool(name: &str) -> bool {
    matches!(name, "get_cards" | "validate_notes")
}
pub(super) fn tool_meta() -> Value { json!({"resourceUri":RESOURCE_URI}) }
pub(super) fn tool_result(name: &str, value: Value, error: bool) -> Value {
    let mut result = super::result::tool_result(value, error);
    if preview_tool(name) { result["_meta"]["ui"] = tool_meta(); }
    result
}
fn resource() -> Value {
    json!({"uri":RESOURCE_URI,"name":"Meguri card preview","mimeType":MIME_TYPE,
        "description":"Front and back previews of up to five cards. Active content and external resources are omitted.",
        "_meta":{"ui":{"csp":{"connectDomains":[],"resourceDomains":[],"frameDomains":[],"baseUriDomains":[]},
            "prefersBorder":true}}})
}
pub(super) fn list() -> Value { json!({"resources":[resource()]}) }
pub(super) fn read() -> Value {
    json!({"contents":[{"uri":RESOURCE_URI,"mimeType":MIME_TYPE,"text":HTML,
        "_meta":resource()["_meta"]}]})
}
