// SPDX-License-Identifier: MIT
//! The published tools over plain HTTP for API keys and OAuth access tokens
//! (meguri-sync-api P2–P4).
//! Only the envelope differs from `/mcp`: admission, argument parsing, dispatch,
//! limits and logs are the shared ones.
use super::*;
use super::backend::ApiRefusal;
use std::sync::LazyLock;

const PREFIX: &str = "/api/v1/";

pub(super) fn router<A: Clone + Send + Sync + 'static>(state: Arc<State<A>>) -> Router {
    Router::new()
        .route("/api/v1/openapi.json", axum::routing::get(openapi).fallback(|| async { method("GET, HEAD") }))
        .route("/api/v1/{tool}", post(handle::<A>).fallback(|| async { method("POST") }))
        .with_state(state)
}

fn error(status: StatusCode, code: &str, message: &str, stage: Stage, outcome: Outcome) -> Response {
    Diagnostic::new(stage, outcome).attach(crate::response::json(status, json!({"error":{"code":code, "message":message}})))
}
fn method(allow: &'static str) -> Response {
    let mut response = error(StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed", "Use the method in the Allow header.",
        Stage::Transport, Outcome::Transport(TransportFailure::Method));
    response.headers_mut().insert("allow", allow.parse().expect("static header"));
    response
}
fn transport(status: StatusCode, reason: TransportFailure) -> Response {
    let (code, message) = match reason {
        TransportFailure::Origin => ("origin_rejected", "Call the API from a server, script or native application, not from another website."),
        TransportFailure::ContentType => ("unsupported_content_type", "Send the arguments as a JSON object with Content-Type: application/json."),
        TransportFailure::Busy => ("busy", reason.message()),
        TransportFailure::Shutdown => ("unavailable", reason.message()),
        TransportFailure::BodyLimit => ("request_too_large", reason.message()),
        TransportFailure::BodyTimeout => ("request_timeout", reason.message()),
        TransportFailure::Method | TransportFailure::BodyRead => ("invalid_input", reason.message()),
    };
    let mut response = error(status, code, message, Stage::Transport, Outcome::Transport(reason));
    if reason == TransportFailure::Busy { retry(&mut response); }
    response
}
fn retry(response: &mut Response) {
    response.headers_mut().insert("retry-after", "1".parse().expect("static header"));
}
fn refused(refusal: ApiRefusal, stage: Stage) -> Response {
    let challenge = |status, code, message, value: &str| {
        let mut response = error(status, code, message, stage, Outcome::Challenge);
        response.headers_mut().insert("www-authenticate", value.parse().expect("server-built header"));
        response
    };
    match refusal {
        ApiRefusal::InvalidKey => challenge(StatusCode::UNAUTHORIZED, "invalid_key",
            "Send a current API key as Authorization: Bearer <key>. Create one on this server's Connection page.", "Bearer"),
        ApiRefusal::InvalidToken(value) => challenge(StatusCode::UNAUTHORIZED, "invalid_token",
            "This access token has expired or its connection has ended. Refresh it, or connect again. An API key starts with meguri_.", &value),
        ApiRefusal::InsufficientScope(value) => challenge(StatusCode::FORBIDDEN, "insufficient_scope",
            "This connection does not allow the call. Connect again and choose Read + Write.", &value),
        ApiRefusal::ReadOnlyKey => error(StatusCode::FORBIDDEN, "read_only_key",
            "This API key can only read. Use a key with Read + Write access.", stage, Outcome::Challenge),
        ApiRefusal::Unavailable => error(StatusCode::SERVICE_UNAVAILABLE, "unavailable",
            "The server cannot check credentials right now. Try again later.", stage, Outcome::Internal),
    }
}
fn invalid(reason: ValidationError) -> Response {
    let message = if reason == ValidationError::Json { "Send the arguments as one JSON object with no duplicate members and within the structure limits." }
        else { reason.message() };
    let mut value = json!({"error":{"code":"invalid_input", "message":message}});
    value["error"]["reason"] = json!(reason.reason());
    Diagnostic::new(Stage::Protocol, Outcome::InvalidParameters(reason)).attach(crate::response::json(StatusCode::BAD_REQUEST, value))
}
fn internal() -> Response {
    error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", ToolFailure::Internal.value()["error"]["message"].as_str().expect("fixed message"),
        Stage::Response, Outcome::Internal)
}
fn status(failure: ToolFailure) -> StatusCode {
    match failure {
        ToolFailure::InvalidInput => StatusCode::BAD_REQUEST,
        ToolFailure::NotFound => StatusCode::NOT_FOUND,
        ToolFailure::Conflict | ToolFailure::CollectionRevisionConflict | ToolFailure::AttachmentConflict => StatusCode::CONFLICT,
        ToolFailure::NoMatchingCards | ToolFailure::ResultTooLarge | ToolFailure::MeasuredTooLarge {..}
            | ToolFailure::ResultTooLargeWithProgress {..} | ToolFailure::MeasuredTooLargeWithProgress {..}
            | ToolFailure::UnsupportedCollection | ToolFailure::AttachmentInvalid
            | ToolFailure::AttachmentUnavailable => StatusCode::UNPROCESSABLE_ENTITY,
        ToolFailure::Busy | ToolFailure::SafetyUnavailable | ToolFailure::UploadCapacity | ToolFailure::ReviewCapacity => StatusCode::SERVICE_UNAVAILABLE,
        ToolFailure::Internal => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

struct Ready<A> { authority: A, call: ToolCall, required: Access }
/// What the logs may say, filled in as the request proves itself.
struct Log { level: crate::config::LogLevel, started: std::time::Instant, operation: DiagnosticOperation, call: Option<CallRecord> }
impl Log {
    fn write(self, mut response: Response) -> Response {
        if let Some(diagnostic) = response.extensions_mut().get_mut::<Diagnostic>() { diagnostic.operation = self.operation; }
        if let Some(call) = self.call { response.extensions_mut().insert(call); }
        emit_diagnostic(self.level, self.started, &response);
        response
    }
}

async fn handle<A: Clone + Send + Sync + 'static>(AxumState(state): AxumState<Arc<State<A>>>, request: Request) -> Response {
    let (parts, mut incoming) = request.into_parts();
    let mut log = Log { level:state.log_level, started:std::time::Instant::now(), operation:DiagnosticOperation::Unknown, call:None };
    let mut lease = None;
    let ready = match prepare(&state, &parts, &mut incoming, &mut lease, &mut log).await {
        Ok(ready) => ready,
        Err(response) => return retain(log.write(response), incoming, lease, state),
    };
    // As for /mcp: a possibly committing call completes and is logged even if
    // its caller leaves, and a panic becomes a response.
    let (backend, authorizer, held) = (state.backend.clone(), state.authorizer.clone(), lease.clone());
    let response = tokio::spawn(async move {
        let _until_logged = held;
        let response = tokio::spawn(async move { respond(&*backend, &*authorizer, ready).await }).await.unwrap_or_else(|_| internal());
        log.write(response)
    }).await.unwrap_or_else(|_| internal());
    retain(response, incoming, lease, state)
}

async fn prepare<A: Clone + Send + Sync + 'static>(
    state: &State<A>, parts: &axum::http::request::Parts, incoming: &mut Body, lease: &mut Option<Arc<Lease>>, log: &mut Log,
) -> Result<Ready<A>, Response> {
    if !origin_ok(&parts.headers, &state.origin) { return Err(transport(StatusCode::FORBIDDEN, TransportFailure::Origin)); }
    let name = parts.uri.path().strip_prefix(PREFIX).and_then(descriptors::published_name).ok_or_else(||
        error(StatusCode::NOT_FOUND, "unknown_tool", "This server has no such tool. See /api/v1/openapi.json.",
            Stage::Protocol, Outcome::Protocol(ValidationError::Method)))?;
    let describe = |arguments: Value| json!({"method":"tools/call","params":{"name":name,"arguments":arguments}});
    log.operation = DiagnosticOperation::classify(&describe(json!({})));
    *lease = Some(enter(state).map_err(|reason| transport(StatusCode::SERVICE_UNAVAILABLE, reason))?);
    let required = descriptors::access(name).ok_or_else(internal)?;
    let logged = log.level != crate::config::LogLevel::Off;
    let capture = |arguments: Value, authority: &A| logged.then(|| CallRecord::capture(&describe(arguments))).flatten()
        .map(|call| call.called_by(state.authorizer.caller(authority)));
    // Strangers never get their body read, nor write to the log.
    let authority = match state.authorizer.authorize_api(&parts.headers, required).await {
        Ok(authority) => authority,
        Err(refusal) => {
            if matches!(refusal, ApiRefusal::ReadOnlyKey | ApiRefusal::InsufficientScope(_)) && logged {
                if let Ok(authority) = state.authorizer.authorize_api(&parts.headers, Access::Read).await { log.call = capture(json!({}), &authority); }
            }
            return Err(refused(refusal, Stage::Authorization));
        }
    };
    log.call = capture(json!({}), &authority);
    if parts.uri.query().is_some() { return Err(invalid(ValidationError::Parameters)); }
    let bytes = read_bounded(incoming).await.map_err(|(status, reason)| transport(status, reason))?;
    let raw: &[u8] = if bytes.is_empty() { b"{}" } else {
        if !json_content_type(&parts.headers) { return Err(transport(StatusCode::UNSUPPORTED_MEDIA_TYPE, TransportFailure::ContentType)); }
        &bytes
    };
    let Ok(Value::Object(arguments)) = json::parse(raw) else { return Err(invalid(ValidationError::Json)); };
    if logged { log.call = capture(Value::Object(arguments.clone()), &authority); }
    let call = portable_wire::tool_call(name, arguments, raw).map_err(invalid)?;
    Ok(Ready { authority, call, required })
}

async fn respond<A: Clone + 'static>(backend: &dyn Backend<A>, authorizer: &dyn Authorizer<A>, ready: Ready<A>) -> Response {
    let called = match call_tool(backend, ready.authority.clone(), ready.call).await {
        Ok(called) => called,
        // The credential ended or lost its account after admission.
        Err(response) => return refused(authorizer.refuse_api(&ready.authority, response.status(), ready.required), Stage::Dispatch),
    };
    let mut value = called.value;
    if let Some(failure) = called.failure {
        let mut response = crate::response::json(status(failure), value);
        if failure == ToolFailure::Busy { retry(&mut response); }
        return Diagnostic::new(Stage::Dispatch, Outcome::ToolError(failure)).with_detail(called.detail).attach(response);
    }
    if let Some(media) = called.media { value["preview_media"] = media; }
    match apps::encode_with_media(&mut value, "", "preview_media", MAX_RESPONSE_BYTES) {
        Some(bytes) => Diagnostic::new(Stage::Dispatch, Outcome::Success)
            .attach(([("content-type", "application/json")], bytes).into_response()),
        None => internal(),
    }
}

static OPENAPI: LazyLock<Bytes> = LazyLock::new(|| serde_json::to_vec(&description()).expect("JSON description").into());
async fn openapi() -> Response { ([("content-type", "application/json")], OPENAPI.clone()).into_response() }
fn description() -> Value {
    let mut paths = serde_json::Map::new();
    for tool in descriptors::descriptors() {
        let name = tool["name"].as_str().expect("tool name");
        let access = if descriptors::access(name) == Some(Access::Read) { "read" } else { "read_write" };
        let scopes = descriptors::access(name).map_or(&[][..], Access::scopes);
        paths.insert(format!("/{name}"), json!({"post":{
            "security":[{"key":[]},{"oauth":scopes}],
            "operationId":name, "summary":name.replace('_', " "), "description":tool["description"], "x-meguri-access":access,
            "requestBody":{"required":false, "content":{"application/json":{"schema":tool["inputSchema"]}}},
            "responses":{
                "200":{"description":"The tool's result.", "content":{"application/json":{"schema":{"type":"object"}}}},
                "default":{"$ref":"#/components/responses/Error"}
            }
        }}));
    }
    json!({
        "openapi":"3.1.0",
        "info":{"title":"Meguri Sync API", "version":env!("CARGO_PKG_VERSION"),
            "description":"Read and change the synced collection of one account. Create a key on the server's Connection page and send it as a bearer, or connect with OAuth if the server's operator registered your application. Tools marked read_write in x-meguri-access need Read + Write access. create_note, edit_note, store_media and submit_reviews save at once. Other changes return a preview; commit it with apply_changes."},
        "servers":[{"url":"/api/v1"}],
        "security":[{"key":[]}],
        "paths":paths,
        "components":{
            "securitySchemes":{"key":{"type":"http", "scheme":"bearer"},
                "oauth":{"type":"oauth2", "description":"Public client with S256 PKCE and no client secret. Send resource with this server's origin followed by /mcp in both requests.",
                    "flows":{"authorizationCode":{"authorizationUrl":"/oauth/authorize", "tokenUrl":"/oauth/token", "refreshUrl":"/oauth/token",
                        "scopes":{"collection:read":"Read the collection", "collection:write":"Change the collection"}}}}},
            "responses":{"Error":{"description":"The request failed.", "content":{"application/json":{"schema":{
                "type":"object", "required":["error"], "properties":{"error":{"type":"object", "required":["code","message"],
                    "properties":{"code":{"type":"string"}, "message":{"type":"string"}}}}}}}}}
        }
    })
}
