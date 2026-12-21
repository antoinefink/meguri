// SPDX-License-Identifier: MIT
//! Synchronous HTTP boundary using the native wire/input/descriptor/result code.
use super::*;
use crate::collection::mcp;
use crate::collection::mcp::read_json as bounded;
#[path = "../../../src/mcp_transport/apps.rs"]
mod apps;
#[path = "../../../src/mcp_transport/descriptors.rs"]
pub(super) mod descriptors;
#[path = "../../../src/mcp_transport/failure.rs"]
mod failure;
#[path = "../../../src/mcp_transport/inputs.rs"]
pub(super) mod inputs;
#[path = "../../../src/mcp_transport/result.rs"]
mod result;
#[path = "../../../src/mcp_transport/portable_wire.rs"]
mod wire;
use descriptors::Access;
use inputs::ToolCall;
const SUPPORTED_REVISIONS: [&str; 2] = ["2026-07-28", "2025-11-25"];
pub(super) fn preflight(body: &[u8]) -> std::result::Result<Value, serde_json::Error> {
    bounded::parse(body)
}
impl wire::Headers for BTreeMap<String, String> {
    fn singleton(&self, name: &str) -> std::result::Result<Option<&str>, ()> {
        // Host must reject duplicates, including duplicate Authorization/Cookie,
        // rather than joining them while constructing the request map.
        Ok(self.get(name).map(String::as_str))
    }
}
fn challenge(req: &web::Request, error: Option<&str>, access: impl Into<Access>) -> String {
    let scope = if error == Some("insufficient_scope") {
        access.into().scope()
    } else {
        BOTH
    };
    let suffix = match error {
        Some("insufficient_scope") => {
            ", error=\"insufficient_scope\", error_description=\"Additional collection permission required\""
        }
        Some(_) => ", error=\"invalid_token\", error_description=\"Credential unavailable\"",
        None => "",
    };
    format!(
        "Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource/mcp\", scope=\"{scope}\"{suffix}",
        req.origin
    )
}
fn denied(
    req: &web::Request,
    error: Option<&str>,
    access: impl Into<Access>,
) -> Result<web::Response> {
    let mut r = response(
        if error == Some("insufficient_scope") {
            403
        } else {
            401
        },
        Value::Null,
    )?;
    r.body.clear();
    r.headers
        .insert("www-authenticate".into(), challenge(req, error, access));
    Ok(r)
}
fn scope_denial(
    req: &web::Request,
    a: &Authority,
    dispatch: &wire::Dispatch,
    access: Access,
) -> Result<Option<web::Response>> {
    if access.permits(a.write, a.manage) {
        return Ok(None);
    }
    if a.client == "https://chatgpt.com/oauth/client.json" && dispatch.name().is_some() {
        return Ok(Some(response(
            200,
            completed(
                dispatch,
                json!({"isError":true,"content":[{"type":"text","text":"Additional collection permission required"}],"_meta":{"mcp/www_authenticate":[challenge(req,Some("insufficient_scope"),access)]}}),
            ),
        )?));
    }
    Ok(Some(denied(req, Some("insufficient_scope"), access)?))
}
fn protocol_error(e: wire::Failure) -> Result<web::Response> {
    let mut data = json!({"reason":e.reason.reason()});
    if let Some(requested) = e.requested {
        data["requested"] = json!(requested);
        data["supported"] = json!(SUPPORTED_REVISIONS);
    }
    response(
        e.status,
        json!({"jsonrpc":"2.0","id":e.id,"error":{"code":e.code,"message":e.reason.message(),"data":data}}),
    )
}
fn validate(req: &web::Request, body: &[u8]) -> std::result::Result<wire::Dispatch, web::Response> {
    let v = bounded::parse(body).map_err(|e| {
        protocol_error(wire::Failure {
            status: 400,
            id: Value::Null,
            code: if e.is_data() { -32600 } else { -32700 },
            reason: if e.is_data() {
                inputs::ValidationError::Envelope
            } else {
                inputs::ValidationError::Json
            },
            requested: None,
        })
        .unwrap_or_else(|_| web::Response {
            status: 500,
            headers: BTreeMap::new(),
            body: Vec::new(),
        })
    })?;
    wire::validate(&req.headers, v, body).map_err(|e| {
        protocol_error(e).unwrap_or_else(|_| web::Response {
            status: 500,
            headers: BTreeMap::new(),
            body: Vec::new(),
        })
    })
}
fn authorized(c: &Connection, req: &web::Request, now: i64) -> Result<Authority> {
    resolve(c, &hash(bearer(req)?, "invalid_token")?, &req.origin, now)
}
pub(super) fn admit_body(c: &Connection, req: &web::Request, now: i64) -> Result<BodyAdmission> {
    json_type(req)?;
    let a = match authorized(c, req, now) {
        Ok(a) => a,
        Err(e) if matches!(e.code, "capability_invalid" | "invalid_token") => {
            return Ok(BodyAdmission::Denied(denied(
                req,
                req.headers
                    .contains_key("authorization")
                    .then_some("invalid_token"),
                false,
            )?));
        }
        Err(e) => return Err(e),
    };
    authority::bucket(c, &format!("mcp-body:{}", a.account.id), now, 120)?;
    Ok(BodyAdmission::Ready(Some(a.account)))
}
/// Optional host preflight to locate the server-resolved target for the active
/// native-round check. Use only after transport admission; never cache the result.
pub(crate) fn mutation_target(
    c: &Connection,
    req: &web::Request,
    body: &[u8],
    now: i64,
) -> Result<Option<authority::Authority>> {
    if req.path != "/mcp" || req.method != "POST" || !enabled(c)? || body.len() > 1024 * 1024 {
        return Ok(None);
    }
    let dispatch = match validate(req, body) {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };
    if dispatch.access() == Access::Read {
        return Ok(None);
    }
    let a = match authorized(c, req, now) {
        Ok(a) => a,
        Err(e) if matches!(e.code, "capability_invalid" | "invalid_token") => return Ok(None),
        Err(e) => return Err(e),
    };
    if !dispatch.access().permits(a.write, a.manage) {
        return Ok(None);
    }
    Ok(Some(a.account))
}
fn completed(req: &wire::Dispatch, mut value: Value) -> Value {
    if req.modern {
        value["resultType"] = json!("complete");
        value["_meta"][wire::VERSION] = json!(SUPPORTED_REVISIONS[0]);
    }
    json!({"jsonrpc":"2.0","id":req.id,"result":value})
}
/// Keep native descriptors intact; the Worker supports staged uploads only.
fn worker_descriptors() -> Vec<Value> {
    let mut tools = descriptors::descriptors();
    for tool in &mut tools {
        if let Some(meta) = tool["_meta"].as_object_mut() {
            meta.remove("openai/fileParams");
        }
        match tool["name"].as_str() {
            Some("create_note" | "edit_note") => {
                let schema = &mut tool["inputSchema"];
                if let Some(properties) = schema["properties"].as_object_mut() {
                    properties.remove("files");
                    properties.remove("file_fields");
                }
                if let Some(object) = schema.as_object_mut() {
                    object.remove("dependentRequired");
                }
                if let Some(branches) = schema.get_mut("anyOf").and_then(Value::as_array_mut) {
                    branches.retain(|branch| {
                        !branch["required"].as_array().is_some_and(|required| {
                            required
                                .iter()
                                .any(|name| name == "files" || name == "file_fields")
                        })
                    });
                }
                if let Some(description) = tool["description"].as_str() {
                    tool["description"] = json!(description.replace(
                        "Use files + file_fields first where supported; if direct transfer is unavailable, use prepare_media_upload",
                        "Use prepare_media_upload",
                    ));
                }
            }
            Some("prepare_media_upload") => {
                if let Some(description) = tool["description"].as_str() {
                    tool["description"] = json!(description.replace(
                        "Use files + file_fields first where supported. If direct transfer is unavailable, prepare",
                        "Prepare",
                    ));
                }
            }
            _ => {}
        }
    }
    tools
}
pub(super) fn handle(
    c: &Connection,
    req: &web::Request,
    body: &[u8],
    now: i64,
    stage: &str,
) -> Result<web::Response> {
    if req.method != "POST" {
        let mut r = response(405, Value::Null)?;
        r.headers.insert("allow".into(), "POST".into());
        return Ok(r);
    }
    if let Err(e) = json_type(req) {
        return response(
            if e.code == "unsupported_content_type" {
                415
            } else {
                400
            },
            Value::Null,
        );
    }
    if body.len() > 1024 * 1024 {
        return response(413, Value::Null);
    }
    let a = match authorized(c, req, now) {
        Ok(a) => a,
        Err(e) if matches!(e.code, "capability_invalid" | "invalid_token") => {
            return denied(
                req,
                req.headers
                    .contains_key("authorization")
                    .then_some("invalid_token"),
                false,
            );
        }
        Err(e) => return Err(e),
    };
    let dispatch = match validate(req, body) {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let access = dispatch.access();
    if let Some(denied) = scope_denial(req, &a, &dispatch, access)? {
        return Ok(denied);
    }
    // Admission precedes the asynchronous body read. A durable grant can
    // survive replacement, but this request must retain its admitted epoch.
    recheck_body(c, stage, &a.account)?;
    let cache = matches!(
        &dispatch.operation,
        wire::Operation::Discover
            | wire::Operation::List
            | wire::Operation::Resources
            | wire::Operation::ResourceTemplates
            | wire::Operation::ReadResource
    );
    let info = json!({"name":"Meguri","version":env!("CARGO_PKG_VERSION")});
    let mut result = match &dispatch.operation {
        wire::Operation::Discover => {
            json!({"resultType":"complete","supportedVersions":SUPPORTED_REVISIONS,"capabilities":{"tools":{},"resources":{}},"_meta":{"io.modelcontextprotocol/serverInfo":info}})
        }
        wire::Operation::Initialize => {
            json!({"protocolVersion":SUPPORTED_REVISIONS[1],"capabilities":{"tools":{},"resources":{}},"serverInfo":info})
        }
        wire::Operation::Initialized => {
            let mut r = response(202, Value::Null)?;
            r.body.clear();
            return Ok(r);
        }
        wire::Operation::Ping => json!({}),
        wire::Operation::List => json!({"tools":worker_descriptors()}),
        wire::Operation::Resources => apps::list(),
        wire::Operation::ResourceTemplates => json!({"resourceTemplates":[]}),
        wire::Operation::ReadResource => apps::read(),
        wire::Operation::MissingResource => {
            return protocol_error(wire::Failure {
                status: 200,
                id: dispatch.id.clone(),
                code: -32002,
                reason: inputs::ValidationError::Resource,
                requested: None,
            });
        }
        wire::Operation::Call { name, call } => {
            let outcome = dispatch_tool(c, req, &a, call.clone(), body, now);
            let (value, error) = match outcome {
                Ok(v) => (v, false),
                Err(e) if e.code == "invalid_token" => {
                    return denied(req, Some("invalid_token"), access);
                }
                Err(e) if e.code == "insufficient_scope" => {
                    return scope_denial(req, &a, &dispatch, access)?
                        .ok_or(Error::new("invalid_token"));
                }
                // A failed publish/metadata write must roll back host file changes.
                Err(e) if matches!(e.code, "storage_unavailable" | "admission_closed") => {
                    return Err(e);
                }
                Err(e) => (tool_failure(e).value_for_access(call.access()), true),
            };
            let value = match bounded::encode(&value, 512 * 1024) {
                Ok(_) => value,
                Err(_) => failure::ToolFailure::ResultTooLarge.value(),
            };
            let too_large = value
                .get("error")
                .and_then(|v| v.get("code"))
                .and_then(Value::as_str)
                == Some("result_too_large");
            apps::tool_result(name, value, error || too_large)
        }
    };
    if dispatch.modern && cache {
        result["ttlMs"] = json!(0);
        result["cacheScope"] = json!("private");
    }
    let value = completed(&dispatch, result);
    let bytes = bounded::encode(&value, 3 * 512 * 1024 + 64 * 1024)
        .map_err(|_| Error::new("result_too_large"))?;
    let mut r = response(200, Value::Null)?;
    r.body = bytes;
    Ok(r)
}
fn tool_failure(e: Error) -> failure::ToolFailure {
    use failure::ToolFailure as F;
    match e.code {
        "not_found" => F::NotFound,
        "conflict" | "stale_authority" => F::Conflict,
        "invalid_input" | "invalid_request" => F::InvalidInput,
        "result_too_large" => F::ResultTooLarge,
        "unsupported_collection" => F::UnsupportedCollection,
        "busy" | "rate_limited" => F::Busy,
        "attachment_invalid" => F::AttachmentInvalid,
        "attachment_conflict" => F::AttachmentConflict,
        "attachment_unavailable" => F::AttachmentUnavailable,
        _ => F::Internal,
    }
}
struct Guarded<'a> {
    metadata: &'a Connection,
    original: &'a Authority,
    context: mcp::Context,
    now: i64,
    write: bool,
    required: Access,
}
impl mcp::Authority for Guarded<'_> {
    type Guard = ();
    fn context(&self) -> &mcp::Context {
        &self.context
    }
    fn admit(&self, write: bool) -> Result<()> {
        if write != self.write {
            return Err(Error::new("invalid_token"));
        }
        recheck(self.metadata, self.original, self.now, self.required)
    }
    fn recheck(&self, _: &()) -> Result<()> {
        recheck(self.metadata, self.original, self.now, self.required)
    }
}
#[derive(serde::Deserialize)]
struct Envelope<'a> {
    #[serde(borrow)]
    params: Arguments<'a>,
}
#[derive(serde::Deserialize)]
struct Arguments<'a> {
    #[serde(borrow)]
    arguments: Option<&'a serde_json::value::RawValue>,
}
fn raw(body: &[u8]) -> Result<&[u8]> {
    let envelope: Envelope<'_> = serde_json::from_slice(body)?;
    Ok(envelope
        .params
        .arguments
        .map_or("{}", serde_json::value::RawValue::get)
        .as_bytes())
}
fn key(c: &Connection) -> Result<[u8; 32]> {
    let bytes: Vec<u8> = c.query_row("SELECT key FROM cf_oauth_config WHERE id=1", [], |r| {
        r.get(0)
    })?;
    bytes
        .try_into()
        .map_err(|_| Error::new("storage_unavailable"))
}
fn dispatch_tool(
    c: &Connection,
    req: &web::Request,
    a: &Authority,
    call: ToolCall,
    body: &[u8],
    now: i64,
) -> Result<Value> {
    recheck(c, a, now, call.access())?;
    let write = call.access() != Access::Read;
    let context = mcp::Context {
        account: a.account.id.clone(),
        publication: format!("{}:{}", a.account.generation, a.account.epoch),
    };
    let guard = Guarded {
        metadata: c,
        original: a,
        context,
        now,
        write,
        required: call.access(),
    };
    let backend = crate::data::backend(c)?;
    let path = std::path::Path::new(&a.account.current);
    match call {
        ToolCall::Read { name, arguments } => {
            if name == "get_capabilities" {
                mcp::Backend::validate_read(&name, &arguments)?;
                let held = mcp::Authority::admit(&guard, false)?;
                let value = mcp::Backend::runtime_capabilities(
                    worker_descriptors(),
                    if a.write && a.manage {
                        Access::Manage.scopes()
                    } else if a.write {
                        Access::Write.scopes()
                    } else {
                        Access::Read.scopes()
                    },
                    false,
                );
                let value = mcp::Backend::capabilities_output(value, arguments["compact"] == true)?;
                mcp::Authority::recheck(&guard, &held)?;
                return Ok(value);
            }
            backend.read_tool(path, &guard, &name, arguments)
        }
        ToolCall::SearchNotes(_) => {
            let v = backend.search_notes(path, &guard, mcp::Backend::parse(raw(body)?)?)?;
            Ok(serde_json::to_value(v)?)
        }
        ToolCall::ListDecksAndNoteTypes(_) => {
            let v = backend.list_decks_and_note_types(
                path,
                &guard,
                mcp::Backend::parse(raw(body)?)?,
            )?;
            Ok(serde_json::to_value(v)?)
        }
        ToolCall::DownloadCollection => transfers::prepare(c, req, a, false, now),
        ToolCall::PrepareMediaUpload => transfers::prepare(c, req, a, true, now),
        ToolCall::CreateNote(input) => {
            // Direct remote downloads cannot meet M8's pinned DNS transport here.
            if input.files.is_some() {
                return Err(Error::new("attachment_unavailable"));
            }
            let attachments =
                transfers::attachments(c, a, input.uploads.as_deref().unwrap_or(&[]), now)?;
            let value = mcp::CreateInput {
                deck_id: input.deck_id,
                note_type_id: input.note_type_id,
                fields: mcp::Fields(input.fields),
                tags: input.tags,
            };
            write_collection(c, a, &guard, now, &attachments, |path, refs| {
                backend.create_note_with_media(
                    path,
                    &guard,
                    value,
                    &crate::data::Runtime::new(now),
                    refs,
                    None,
                )
            })
        }
        ToolCall::EditNote(input) => {
            if input.files.is_some() {
                return Err(Error::new("attachment_unavailable"));
            }
            let attachments =
                transfers::attachments(c, a, input.uploads.as_deref().unwrap_or(&[]), now)?;
            let value = mcp::EditInput {
                note_id: input.note_id,
                revision: input.revision,
                fields: input.fields.map(mcp::Fields),
                add_tags: input.add_tags,
                remove_tags: input.remove_tags,
            };
            write_collection(c, a, &guard, now, &attachments, |path, refs| {
                backend.edit_note_with_media(
                    path,
                    &guard,
                    value,
                    &crate::data::Runtime::new(now),
                    refs,
                    None,
                )
            })
        }
    }
}
fn write_collection(
    c: &Connection,
    a: &Authority,
    guard: &Guarded<'_>,
    now: i64,
    attachments: &transfers::Attachments,
    operation: impl FnOnce(&std::path::Path, &[(String, String)]) -> Result<mcp::WriteResult>,
) -> Result<Value> {
    recheck(c, a, now, true)?;
    // The host serializes this entire write. Check every name and its stored
    // bytes before snapshot or media publication can change any files.
    transfers::preflight_attachments(c, a, attachments, now)?;
    // Snapshot may publish files. Its failure must reach the host rollback
    // boundary, rather than become a successful HTTP tool-error envelope.
    crate::data::snapshot(c, &a.account, now).map_err(|_| Error::new("storage_unavailable"))?;
    let next = files::File::open(&a.account.current)?.copy()?;
    let result = operation(std::path::Path::new(&next.name), &attachments.references);
    let value = match result {
        Ok(v) => v,
        Err(e) => {
            next.retire()?;
            return Err(e);
        }
    };
    let value = serde_json::to_value(value)?;
    if let Err(e) = guard.recheck(&()) {
        next.retire()?;
        return Err(e);
    }
    // Any error after media publication begins must reach the host as Err so
    // its file transaction rolls back every publish and retirement.
    transfers::publish_attachments(c, a, attachments, now)
        .map_err(|_| Error::new("storage_unavailable"))?;
    recheck(c, a, now, true).map_err(|_| Error::new("storage_unavailable"))?;
    let revision = a
        .account
        .revision
        .checked_add(1)
        .ok_or(Error::new("storage_unavailable"))?;
    let changed=c.execute("UPDATE accounts SET current=?1,revision=?2 WHERE id=?3 AND current=?4 AND revision=?5 AND generation=?6 AND epoch=?7 AND enabled=1",
        params![next.name,revision,a.account.id,a.account.current,a.account.revision,a.account.generation,a.account.epoch])?;
    if changed != 1 {
        return Err(Error::new("storage_unavailable"));
    }
    crate::web::register_file(c, &a.account.id, &next.name)?;
    next.publish()?;
    files::File::open(&a.account.current)?.retire()?;
    Ok(value)
}
use mcp::Authority as _;
/// Stable across copy-on-write edits; explicitly rotate on a full replacement.
pub(super) fn publication(c: &Connection, id: &str) -> Result<String> {
    let existing: Option<String> = c
        .query_row(
            "SELECT publication FROM cf_oauth_publications WHERE account=?1",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(p) = existing {
        return Ok(p);
    }
    let p = files::token();
    c.execute(
        "INSERT INTO cf_oauth_publications VALUES(?1,?2)",
        params![id, p],
    )?;
    Ok(p)
}
pub(crate) fn collection_replaced(c: &Connection, id: &str) -> Result<()> {
    c.execute("INSERT INTO cf_oauth_publications VALUES(?1,?2) ON CONFLICT(account) DO UPDATE SET publication=excluded.publication",params![id,files::token()])?;
    Ok(())
}
/// Host-only response after mutation_target resolved and revalidated an actual
/// bearer, but the account's active native round denied admission. Call in the
/// same serialized request; never use this helper instead of authentication.
pub(crate) fn busy(req: &web::Request, body: &[u8]) -> Result<web::Response> {
    let dispatch = match validate(req, body) {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    response(
        200,
        completed(
            &dispatch,
            result::tool_result(
                failure::ToolFailure::Busy.value_for_access(dispatch.access()),
                true,
            ),
        ),
    )
}

#[cfg(test)]
mod management_tests {
    use super::super::tests::{ORIGIN, grant, secret, setup};
    use super::*;
    #[test]
    fn read_write_management_challenges_do_not_grant_old_writers_management() {
        let c = setup();
        grant(&c, true);
        let digest = hash(&secret(24), "invalid_token").unwrap();
        c.execute(
            "INSERT INTO cf_oauth_tokens VALUES(?1,'grant','access',1000000,0)",
            [&digest],
        )
        .unwrap();
        let mut a = resolve(&c, &digest, ORIGIN, 1000).unwrap();
        let req = web::Request {
            method: "POST".into(),
            path: "/mcp".into(),
            query: String::new(),
            origin: ORIGIN.into(),
            headers: BTreeMap::new(),
        };
        // Drive the authorization seam without registering an unavailable tool.
        let dispatch = wire::Dispatch {
            id: json!(9),
            modern: true,
            operation: wire::Operation::Call {
                name: "generated_management_requirement".into(),
                call: ToolCall::PrepareMediaUpload,
            },
        };
        let r = scope_denial(&req, &a, &dispatch, Access::Manage)
            .unwrap()
            .unwrap();
        assert_eq!(r.status, 200);
        let value: Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!(value["result"]["isError"], true);
        assert!(
            value["result"]["_meta"]["mcp/www_authenticate"][0]
                .as_str()
                .unwrap()
                .contains("scope=\"collection:read collection:write\"")
        );
        a.client = "https://claude.ai/oauth/mcp-oauth-client-metadata".into();
        let r = scope_denial(&req, &a, &dispatch, Access::Manage)
            .unwrap()
            .unwrap();
        assert_eq!(r.status, 403);
        assert!(
            r.headers["www-authenticate"].contains("scope=\"collection:read collection:write\"")
        );
        assert!(r.headers["www-authenticate"].contains("insufficient_scope"));
        assert!(
            scope_denial(&req, &a, &dispatch, Access::Write)
                .unwrap()
                .is_none()
        );
        a.manage = true;
        assert!(
            scope_denial(&req, &a, &dispatch, Access::Manage)
                .unwrap()
                .is_none()
        );
        assert!(!challenge(&req, None, Access::Manage).contains("collection:manage"));
    }
}
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "transport_read_tests.rs"]
mod read_tests;
