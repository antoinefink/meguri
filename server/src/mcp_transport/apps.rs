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
/// Optional viewer bytes can never replace an otherwise valid base response.
/// Measure the exact envelope, including escaping, RPC ID and revision metadata.
#[cfg(meguri_native_server)]
pub(super) fn encode_envelope(mut envelope: Value, maximum: usize) -> Result<Vec<u8>, Value> {
    encode_with_media(&mut envelope, "/result/_meta", "previewMedia", maximum).ok_or_else(|| envelope["id"].clone())
}
/// `holder` is the JSON pointer of the object whose `member` holds the media.
#[cfg(meguri_native_server)]
pub(super) fn encode_with_media(root: &mut Value, holder: &str, member: &str, maximum: usize) -> Option<Vec<u8>> {
    loop {
        if let Ok(bytes) = super::json::encode(root, maximum) { return Some(bytes); }
        let meta = root.pointer_mut(holder)?.as_object_mut()?;
        let media = meta.get_mut(member)?.as_object_mut()?;
        let largest = media.iter().max_by_key(|(key,value)| {
            // Tuple encoding includes escaped keys and values with a fixed
            // overhead, so it ranks entries by their actual envelope cost.
            let size = serde_json::to_vec(&(key,value)).map_or(usize::MAX, |bytes|bytes.len());
            (size,*key)
        }).map(|(key,_)|key.clone());
        if let Some(key) = largest { media.remove(&key); }
        if media.is_empty() { meta.remove(member); }
    }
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

#[cfg(all(test, meguri_native_server))]
mod tests {
    use super::*;
    #[test]
    fn optional_media_is_trimmed_against_the_exact_envelope_without_losing_base_data() {
        let value = json!({"card_previews":[{"front":"<img src=one.gif>","back":"answer","css":""}],"cards":[{"card_id":"1"}]});
        let base = json!({"jsonrpc":"2.0","id":"escaped\nID","result":tool_result("get_cards",value,false)});
        let maximum = super::super::json::encode(&base,usize::MAX).unwrap().len() + 200;
        let mut envelope = base.clone();
        envelope["result"]["_meta"]["previewMedia"] = json!({
            "one.gif":{"mime":"image/gif","data":"a".repeat(16)},
            "two.gif":{"mime":"image/gif","data":"b".repeat(512)}});
        let bytes = encode_envelope(envelope,maximum).unwrap();
        assert!(bytes.len() <= maximum);
        let mut result: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(result["result"]["_meta"]["previewMedia"].as_object().unwrap().len(),1);
        result["result"]["_meta"].as_object_mut().unwrap().remove("previewMedia");
        assert_eq!(result,base);
        let mut envelope = base.clone();
        envelope["result"]["_meta"]["previewMedia"] = json!({"one.gif":{"mime":"image/gif","data":"x".repeat(1024)}});
        assert_eq!(serde_json::from_slice::<Value>(&encode_envelope(envelope,maximum).unwrap()).unwrap(),base);
    }
    #[test]
    fn trimming_retains_a_tiny_entry_even_when_its_key_sorts_last() {
        let base = json!({"jsonrpc":"2.0","id":1,"result":tool_result("get_cards",json!({"cards":[]}),false)});
        let tiny = json!({"z.gif":{"mime":"image/gif","data":"tiny"}});
        let mut expected = base.clone();
        expected["result"]["_meta"]["previewMedia"] = tiny;
        let maximum = super::super::json::encode(&expected,usize::MAX).unwrap().len();
        let mut envelope = expected.clone();
        envelope["result"]["_meta"]["previewMedia"]["a.gif"] = json!({"mime":"image/gif","data":"large".repeat(128)});
        let bytes = encode_envelope(envelope,maximum).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(),expected);
    }
    #[test]
    fn equal_encoded_sizes_discard_the_last_sorted_key_first() {
        let mut envelope = json!({"jsonrpc":"2.0","id":1,"result":tool_result("get_cards",json!({}),false)});
        envelope["result"]["_meta"]["previewMedia"] = json!({
            "a.gif":{"mime":"image/gif","data":"same"},
            "z.gif":{"mime":"image/gif","data":"same"}});
        let maximum = super::super::json::encode(&envelope,usize::MAX).unwrap().len() - 1;
        let bytes = encode_envelope(envelope,maximum).unwrap();
        let result: Value = serde_json::from_slice(&bytes).unwrap();
        let media = result["result"]["_meta"]["previewMedia"].as_object().unwrap();
        assert_eq!(media.len(),1);
        assert!(media.contains_key("a.gif"));
    }
}
