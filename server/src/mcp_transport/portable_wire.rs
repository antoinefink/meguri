// SPDX-License-Identifier: MIT
//! Tool and static resource wire validation. No identity is inferred from protocol metadata.
use super::{SUPPORTED_REVISIONS, ToolCall, descriptors, inputs};
/// Portable response description. The native router adds diagnostics at its boundary.
pub(super) struct Failure { pub status: u16, pub id: Value, pub code: i32,
    pub reason: V, pub requested: Option<String> }
fn rpc_error(status: u16, id: Value, code: i32, reason: V) -> Failure {
    Failure { status, id, code, reason, requested: None }
}
/// A singleton reader must reject repeated headers before returning a value.
pub(super) trait Headers { fn singleton(&self, name: &str) -> Result<Option<&str>, ()>; }
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Map, Value};
use inputs::ValidationError as V;

pub(super) const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
pub(super) const CLIENT_INFO: &str = "io.modelcontextprotocol/clientInfo";
pub(super) const CLIENT_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";

#[derive(Clone)]
pub(super) enum Operation {
    Discover,
    Initialize,
    Initialized,
    Ping,
    List,
    Resources,
    ResourceTemplates,
    ReadResource,
    MissingResource,
    Call { name: String, call: ToolCall },
}
#[derive(Clone)]
pub(super) struct Dispatch {
    pub id: Value,
    pub modern: bool,
    pub operation: Operation,
}
impl Dispatch {
    pub fn access(&self) -> descriptors::Access {
        match &self.operation {
            Operation::Call { call, .. } => call.access(),
            _ => descriptors::Access::Read,
        }
    }
    pub fn name(&self) -> Option<&str> {
        match &self.operation { Operation::Call { name, .. } => Some(name), _ => None }
    }
}
fn members(object: &Map<String, Value>, allowed: &[&str]) -> bool {
    object.keys().all(|k| allowed.contains(&k.as_str()))
}
fn contains_null(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(values) => values.iter().any(contains_null),
        Value::Object(values) => values.values().any(contains_null),
        _ => false,
    }
}
fn client_info(value: Option<&Value>) -> bool {
    value.and_then(Value::as_object).is_some_and(|v|
        ["name", "version"].iter().all(|k| v.get(*k).and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())))
}
fn decoded_name(value: &str) -> Result<String, ()> {
    if let Some(encoded) = value.strip_prefix("=?base64?") {
        let encoded = encoded.strip_suffix("?=").ok_or(())?;
        String::from_utf8(STANDARD.decode(encoded).map_err(|_| ())?).map_err(|_| ())
    } else { Ok(value.to_owned()) }
}
fn unsupported_version(id: Value, requested: &str) -> Failure {
    Failure { status:400, id, code:-32022, reason:V::Version, requested:Some(requested.into()) }
}

pub(super) fn validate(headers: &impl Headers, value: Value, bytes: &[u8]) -> Result<Dispatch, Failure> {
    let object = value.as_object().ok_or_else(||
        rpc_error(400, Value::Null, -32600, V::Envelope))?;
    let id = object.get("id").filter(|v| v.is_string() || v.as_i64().is_some()
        || v.as_u64().is_some()).cloned().unwrap_or(Value::Null);
    let invalid = || rpc_error(400, id.clone(), -32600, V::Envelope);
    let mismatch = || rpc_error(400, id.clone(), -32020, V::HeaderMismatch);
    let params_error = || rpc_error(200, id.clone(), -32602, V::Parameters);
    if !members(object, &["jsonrpc", "id", "method", "params"])
        || object.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
        || (object.contains_key("id") && id.is_null()) { return Err(invalid()); }
    let method = object.get("method").and_then(Value::as_str).ok_or_else(invalid)?;
    let empty = Map::new();
    let params = match object.get("params") {
        Some(v) => v.as_object().ok_or_else(params_error)?,
        None => &empty,
    };
    let version = headers.singleton("mcp-protocol-version").map_err(|_| mismatch())?;
    if method != "initialize" && version.is_some_and(|v| !SUPPORTED_REVISIONS.contains(&v)) {
        return Err(unsupported_version(id, version.expect("present unsupported version")));
    }
    let meta = params.get("_meta").map(|v| v.as_object().ok_or_else(params_error)).transpose()?;
    let meta_version = meta.and_then(|m| m.get(VERSION)).and_then(Value::as_str);
    let modern = version == Some(SUPPORTED_REVISIONS[0])
        || (version.is_none() && meta_version == Some(SUPPORTED_REVISIONS[0]));
    if modern {
        if version != Some(SUPPORTED_REVISIONS[0]) || meta_version != version
            || headers.singleton("mcp-method").map_err(|_| mismatch())? != Some(method) {
            return Err(mismatch());
        }
        if !client_info(meta.and_then(|m| m.get(CLIENT_INFO)))
            || !meta.and_then(|m| m.get(CLIENT_CAPABILITIES)).is_some_and(Value::is_object) {
            return Err(params_error());
        }
        let name = headers.singleton("mcp-name").map_err(|_| mismatch())?;
        if method == "tools/call" || method == "resources/read" {
            let name = name.ok_or_else(mismatch).and_then(|s| decoded_name(s).map_err(|_| mismatch()))?;
            let expected = if method == "resources/read" {
                Some(params.get("uri").and_then(Value::as_str).ok_or_else(params_error)?)
            } else { params.get("name").and_then(Value::as_str) };
            if expected != Some(name.as_str()) {
                return Err(mismatch());
            }
        } else if name.is_some() { return Err(mismatch()); }
    } else if let Some(meta_version) = meta_version {
        if meta_version != SUPPORTED_REVISIONS[1] { return Err(mismatch()); }
    }
    let operation = match method {
        "server/discover" if modern => {
            if !members(params, &["_meta"]) { return Err(params_error()); }
            Operation::Discover
        }
        "initialize" if !modern => {
            if !members(params, &["protocolVersion", "capabilities", "clientInfo", "_meta"])
                || !params.get("capabilities").is_some_and(Value::is_object)
                || !client_info(params.get("clientInfo")) { return Err(params_error()); }
            let requested = params.get("protocolVersion").and_then(Value::as_str).ok_or_else(params_error)?;
            // Legacy initialize negotiates our supported legacy revision even
            // for an unsupported proposal. Its optional header must still agree
            // with that proposal; later requests get no old-version exemption.
            if version.is_some_and(|v| v != requested) {
                return Err(mismatch());
            }
            Operation::Initialize
        }
        "notifications/initialized" if !modern && !object.contains_key("id") => {
            if !members(params, &["_meta"]) { return Err(params_error()); }
            Operation::Initialized
        }
        "ping" => {
            if !members(params, &["_meta"]) { return Err(params_error()); }
            Operation::Ping
        }
        "tools/list" => {
            // The descriptors form one complete page; no invented cursor.
            if !members(params, &["_meta"]) { return Err(params_error()); }
            Operation::List
        }
        "resources/list" | "resources/templates/list" => {
            if !members(params, &["_meta"]) { return Err(params_error()); }
            if method == "resources/list" { Operation::Resources } else { Operation::ResourceTemplates }
        }
        "resources/read" => {
            if !members(params, &["uri", "_meta"]) { return Err(params_error()); }
            let uri = params.get("uri").and_then(Value::as_str).ok_or_else(params_error)?;
            // Retain only the fixed lookup outcome; authorization precedes a
            // missing-resource response and no raw URI reaches dispatch/logging.
            if uri == super::apps::RESOURCE_URI { Operation::ReadResource }
            else { Operation::MissingResource }
        }
        "tools/call" => {
            if !members(params, &["name", "arguments", "_meta"]) { return Err(params_error()); }
            let name = params.get("name").and_then(Value::as_str).ok_or_else(params_error)?;
            if descriptors::access(name).is_none() { return Err(params_error()); }
            let arguments = match params.get("arguments") {
                Some(v) => v.as_object().ok_or_else(params_error)?.clone(),
                None => Map::new(),
            };
            let call = original_arguments(bytes).map_err(|()| V::Arguments)
                .and_then(|raw| tool_call(name, arguments, raw))
                .map_err(|reason| rpc_error(200, id.clone(), -32602, reason))?;
            Operation::Call { name:name.to_owned(), call }
        }
        _ => return Err(rpc_error(404, id, -32601, V::Method)),
    };
    if id.is_null() && !matches!(operation, Operation::Initialized) { return Err(invalid()); }
    Ok(Dispatch { id, modern, operation })
}

/// One tool's parsed arguments with their original bytes, whatever carried them.
pub(super) fn tool_call(name: &str, #[cfg_attr(not(meguri_native_server), allow(unused_mut))] mut arguments: Map<String, Value>, raw: &[u8]) -> Result<ToolCall, V> {
    // Parse original argument bytes before transport map conversion.
    // The bounded JSON preflight has also rejected nested duplicates.
    let raw_validation = backend_arguments(raw, name);
    #[cfg(meguri_native_server)]
    super::activity::take_purpose(&mut arguments).map_err(|()| V::Arguments)?;
    let null = arguments.values().any(contains_null);
    let call = inputs::parse(name, arguments)?;
    if null { return Err(V::Arguments); }
    raw_validation.map_err(|()| V::Arguments)?;
    Ok(call)
}
fn original_arguments(bytes: &[u8]) -> Result<&[u8], ()> {
    use serde::Deserialize;
    use serde_json::value::RawValue;
    #[derive(Deserialize)]
    struct Envelope<'a> { #[serde(borrow)] params: Arguments<'a> }
    #[derive(Deserialize)]
    struct Arguments<'a> { #[serde(borrow)] arguments: Option<&'a RawValue> }
    let envelope: Envelope<'_> = serde_json::from_slice(bytes).map_err(|_| ())?;
    Ok(envelope.params.arguments.map_or("{}", RawValue::get).as_bytes())
}
fn backend_arguments(raw: &[u8], name: &str) -> Result<(), ()> {
    use crate::collection::mcp;
    use serde::Deserialize;
    #[cfg(meguri_native_server)]
    let raw = super::activity::without_purpose(raw);
    #[cfg(meguri_native_server)]
    let raw = raw.as_ref();
    #[cfg(meguri_native_server)]
    if mcp::management::known(name) {
        let value=super::json::parse(raw).map_err(|_|())?;
        return mcp::management::validate(name,&value).map_err(|_|());
    }
    #[cfg(meguri_native_server)]
    if name=="download_notes" {
        let args=mcp::Backend::parse_read(raw).map_err(|_|())?;
        return mcp::bulk::validate_download(&args).map_err(|_|());
    }
    #[cfg(meguri_native_server)]
    if name == "search_notes" {
        let args = mcp::Backend::parse_read(raw).map_err(|_| ())?;
        if mcp::bulk::compact_notes(&args) {
            return mcp::Backend::validate_read(name, &args).map_err(|_| ());
        }
    }
    match name {
        "search_notes" => mcp::Backend::parse::<mcp::SearchInput>(raw).map(|_| ()),
        "list_decks_and_note_types" => mcp::Backend::parse::<mcp::CatalogInput>(raw).map(|_| ()),
        "create_note" => mcp::Backend::parse::<inputs::CreateNote>(raw).map(|_| ()),
        "edit_note" => mcp::Backend::parse::<inputs::EditNote>(raw).map(|_| ()),
        #[cfg(meguri_native_server)]
        "prepare_media_upload" => mcp::Backend::parse::<inputs::PrepareMediaUploads>(raw).map(|_| ()),
        #[cfg(meguri_native_server)]
        "store_media" => mcp::Backend::parse::<inputs::StoreMedia>(raw).map(|_| ()),
        #[cfg(meguri_native_server)]
        "send_feedback" => mcp::Backend::parse::<inputs::SendFeedback>(raw).map(|_| ()),
        #[cfg(meguri_native_server)]
        "submit_reviews" => mcp::Backend::parse::<inputs::SubmitReviews>(raw).map(|_| ()),
        #[cfg(not(meguri_native_server))]
        "prepare_media_upload" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Prepare {}
            mcp::Backend::parse::<Prepare>(raw).map(|_| ())
        }
        "download_collection" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Prepare {}
            mcp::Backend::parse::<Prepare>(raw).map(|_| ())
        }
        _ if mcp::Backend::read_descriptors().iter().any(|(n,_,_)|*n==name) => {
            let args=mcp::Backend::parse_read(raw).map_err(|_|())?;
            mcp::Backend::validate_read(name,&args)
        }
        _ => return Err(()),
    }.map_err(|_| ())
}
