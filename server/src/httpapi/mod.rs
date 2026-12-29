// SPDX-License-Identifier: MIT
pub(crate) mod ingress;
mod oauth;
#[cfg(test)]
mod tests;

use crate::{Error, Result, Service, accounts::{BrowserAuthority, NewMethod}, passkey::{Assertion, Registration}};
use axum::{
    Router,
    body::Body,
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tokio::net::TcpListener;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Claim {
    token: String,
    username: String,
    password: Option<String>,
    passkey: Option<Registration>,
}
/// A claim chooses exactly one method.
fn new_method(password: Option<String>, passkey: Option<Registration>) -> Result<NewMethod> {
    match (password, passkey) {
        (Some(password), None) => Ok(NewMethod::Password(password)),
        (None, Some(passkey)) => Ok(NewMethod::Passkey(passkey)),
        _ => Err(Error::new("invalid_request")),
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Login {
    username: String,
    password: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Password {
    current_password: String,
    new_password: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reset {
    token: String,
    new_password: Option<String>,
    passkey: Option<Registration>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClaimOptions {
    kind: String,
    token: String,
    username: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Verify {
    password: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetPassword {
    new_password: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rename {
    name: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}
#[derive(Serialize)]
struct Envelope<T> {
    data: T,
}
fn data<T: Serialize>(value: T, created: bool) -> Response {
    crate::response::json(
        if created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        Envelope { data: value },
    )
}
const COOKIE: &str = "__Host-meguri-session";
fn set_cookie(response: &mut Response, session: Option<(&str, i64)>) {
    let cookie = match session {
        Some((value, expires_at)) => {
            let remaining = (expires_at - crate::accounts::now()).max(0);
            format!("{COOKIE}={value}; Secure; HttpOnly; SameSite=Strict; Path=/; Max-Age={remaining}")
        }
        None => format!("{COOKIE}=; Secure; HttpOnly; SameSite=Strict; Path=/; Max-Age=0"),
    };
    response
        .headers_mut()
        .insert("set-cookie", cookie.parse().expect("base64 cookie"));
}
fn cookie(headers: &HeaderMap) -> Result<String> {
    let mut found = None;
    for header in headers.get_all("cookie").iter() {
        let header = header
            .to_str()
            .map_err(|_| Error::new("authentication_failed"))?;
        for item in header.split(';') {
            if let Some((name, value)) = item.trim().split_once('=') {
                if name == COOKIE {
                    if found.is_some() {
                        return Err(Error::new("authentication_failed"));
                    }
                    found = Some(value.to_owned());
                }
            }
        }
    }
    found.ok_or(Error::new("authentication_failed"))
}
fn origin(headers: &HeaderMap, service: &Service) -> Result<()> {
    let all = headers.get_all("origin");
    let mut values = all.iter();
    if values.next().and_then(|v| v.to_str().ok()) != Some(service.config.origin())
        || values.next().is_some()
    {
        return Err(Error::new("origin_rejected"));
    }
    Ok(())
}
/// Only a trusted *socket peer* can supply a single forwarded address/protocol.
/// Host and X-Forwarded-Host never participate in configured origin/URLs.
pub fn effective_peer(
    headers: &HeaderMap,
    socket: SocketAddr,
    service: &Service,
) -> (IpAddr, bool) {
    if !service.config.trusted_peers.contains(&socket.ip()) {
        return (socket.ip(), false);
    }
    let one = |name: &str| -> Option<&str> {
        if headers.get_all(name).iter().count() != 1 {
            None
        } else {
            headers.get(name)?.to_str().ok()
        }
    };
    let ip = one(service.config.client_ip_header.name())
        .and_then(|v| v.parse().ok())
        .unwrap_or(socket.ip());
    let https = one("x-forwarded-proto") == Some("https");
    (ip, https)
}
fn content_type(headers: &HeaderMap) -> Result<()> {
    let all = headers.get_all("content-type");
    let mut values = all.iter();
    let value = values
        .next()
        .and_then(|v| v.to_str().ok())
        .ok_or(Error::new("unsupported_content_type"))?;
    if values.next().is_some() {
        return Err(Error::new("unsupported_content_type"));
    }
    let mut pieces = value.split(';');
    if !pieces
        .next()
        .is_some_and(|p| p.trim().eq_ignore_ascii_case("application/json"))
    {
        return Err(Error::new("unsupported_content_type"));
    }
    if let Some(charset) = pieces.next() {
        let (name, value) = charset
            .trim()
            .split_once('=')
            .ok_or(Error::new("unsupported_content_type"))?;
        let value = value.trim();
        if !name.trim().eq_ignore_ascii_case("charset")
            || !(value.eq_ignore_ascii_case("utf-8") || value.eq_ignore_ascii_case("\"utf-8\""))
        {
            return Err(Error::new("unsupported_content_type"));
        }
    }
    if pieces.next().is_some() {
        return Err(Error::new("unsupported_content_type"));
    }
    Ok(())
}
// Depth is measured on parsed containers, with the root object at depth one.
// This Value is preflight only: typed deserialization always uses original bytes
// so duplicate known members cannot disappear through map deduplication.
fn container_depth(value: &serde_json::Value) -> usize {
    match value {
        serde_json::Value::Array(items) => 1 + items.iter().map(container_depth).max().unwrap_or(0),
        serde_json::Value::Object(items) => {
            1 + items.values().map(container_depth).max().unwrap_or(0)
        }
        _ => 0,
    }
}
fn parse<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| Error::new("invalid_request"))?;
    if !value.is_object() || container_depth(&value) > 16 {
        return Err(Error::new("invalid_request"));
    }
    serde_json::from_slice(bytes).map_err(|_| Error::new("invalid_request"))
}
async fn authority(service: &Service, headers: &HeaderMap) -> Result<BrowserAuthority> {
    service.browser_authority(&cookie(headers)?).await
}

/// The session of the account that the page shows, when it says which.
async fn displayed(service: &Service, headers: &HeaderMap) -> Result<BrowserAuthority> {
    let authority = authority(service, headers).await?;
    if expected_account(headers)?.is_some_and(|id| id != authority.identity().id) {
        return Err(Error::new("stale_authority"));
    }
    Ok(authority)
}

pub fn router(service: Arc<Service>) -> Router {
    mounted_router(service).0
}
fn mounted_router(service: Arc<Service>) -> (Router, crate::mcp_transport::Control) {
    let bridge = Arc::new(crate::mcp_service::McpService::new(service.clone()));
    let (mcp, control) = crate::mcp_transport::router(&service.config, bridge.clone(), bridge);
    let router = Router::new().fallback(handle).with_state(service).merge(mcp)
        .layer(axum::middleware::from_fn(|request: Request, next: axum::middleware::Next| async move {
            secure(next.run(request).await)
        }));
    (router, control)
}
/// Closing admission wakes unfinished body readers before graceful shutdown.
/// Never time out/drop the server future: accepted workers and response bodies
/// retain root ownership until they actually cease, including cancelled callers.
pub async fn serve(
    listener: TcpListener,
    service: Arc<Service>,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let owner = service.clone();
    let stopping = service.clone();
    let (backup_stop, backup_stopped) = tokio::sync::oneshot::channel::<()>();
    let background = crate::accounts::BackupStop::default();
    let backups = tokio::spawn(backup_sweeps(service.clone(), backup_stopped, background.clone()));
    let (router, mcp) = mounted_router(service);
    let stopping_mcp = mcp.clone();
    let result = axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        shutdown.await;
        background.stop();
        let _ = backup_stop.send(());
        stopping_mcp.close();
        stopping.browser_ingress.close();
        stopping.native_ingress.close();
        #[cfg(feature = "test-hooks")]
        stopping.hooks.hit("backup_shutdown_started").await;
    })
    .await;
    let _ = backups.await;
    mcp.close();
    owner.browser_ingress.close();
    owner.native_ingress.close();
    owner.browser_ingress.idle().await;
    owner.native_ingress.idle().await;
    mcp.idle().await;
    result
}
async fn backup_sweeps(service: Arc<Service>, mut stopped: tokio::sync::oneshot::Receiver<()>, background: crate::accounts::BackupStop) {
    let mut mcp = crate::collection::mcp::maintenance::Cursor::default();
    #[cfg(feature = "test-hooks")]
    crate::test_hooks::before_initial_backup_sweep().await.expect("backup startup fixture gate");
    loop {
        if background.stopped() {break;}
        // Prefer a ready stop over scheduling another sweep. Once started,
        // join the sweep before releasing the service's root ownership.
        tokio::select! {
            biased;
            _ = &mut stopped => break,
            _ = std::future::ready(()) => {},
        }
        let _ = service.sweep_backups(crate::accounts::now,background.clone()).await;
        if background.stopped() {break;}
        if service.sweep_media(crate::accounts::now()).await.is_err() {
            eprintln!("media phase=maintenance outcome=deferred");
        }
        if background.stopped() {break;}
        if mcp.sweep(&service).await.is_err() {
            eprintln!("mcp phase=maintenance outcome=deferred");
        }
        #[cfg(feature = "test-hooks")]
        service.hooks.hit("backup_sweep_complete").await;
        tokio::select! {
            biased;
            _ = &mut stopped => break,
            _ = tokio::time::sleep(Duration::from_secs(300)) => {},
        }
    }
}
// This guard belongs to the handler, never the detached browser worker.
struct RestoreConnection(Arc<crate::accounts::RestoreCaller>);
impl Drop for RestoreConnection {
    fn drop(&mut self) {self.0.cancel();}
}
async fn handle(State(service): State<Arc<Service>>, request: Request) -> Response {
    if request.uri().path().starts_with("/sync/") || request.uri().path().starts_with("/msync/") {
        return secure(crate::protocol::handle(service, request).await);
    }
    let restore_connection = (request.method() == Method::POST
        && backup_restore_id(request.uri().path()).is_some())
        .then(|| RestoreConnection(Arc::default()));
    let browser_api = request.uri().path().starts_with("/api/");
    let oauth_route = oauth::route(request.uri().path());
    let browser = browser_api || oauth_route;
    let exempt = request.method() == Method::GET && request.uri().path() == "/api/status";
    let (parts, body) = request.into_parts();
    let ticket_route = matches!(parts.uri.path(), "/api/mcp/collection-download" | "/api/mcp/media-upload");
    let machine_upload = parts.method == Method::POST && parts.uri.path() == "/api/mcp/media-upload"
        && parts.uri.query().is_none();
    // Keep the incoming receiver alive until the closing response is finished.
    // Dropping it on a refusal could enable HTTP/1 background unread-body drain.
    let response = if browser {
        let early = if (browser_api && !matches!(parts.method, Method::GET | Method::HEAD | Method::OPTIONS)
                && (!machine_upload || parts.headers.contains_key("origin")))
            || (oauth_route && parts.headers.contains_key("origin")) {
            origin(&parts.headers, &service)
        } else {
            Ok(())
        };
        match early {
            Err(e) => ingress::retain(api_error(e, ticket_route), body, None, service),
            Ok(()) if exempt => {
                let response = dispatch(&service, &parts, None, None)
                    .await
                    .unwrap_or_else(IntoResponse::into_response);
                ingress::retain(response, body, None, service)
            }
            Ok(()) => match service.browser_ingress.enter() {
                Err(e) => ingress::retain(api_error(e, ticket_route), body, None, service),
                Ok(permit) => {
                    // At most CAPACITY workers, no waiting/spawn queue. A caller's
                    // cancellation must not free its slot while slow work runs.
                    let deadline =
                        tokio::time::Instant::now() + Duration::from_secs(ingress::BODY_SECONDS);
                    let restore_caller = restore_connection.as_ref().map(|c| c.0.clone());
                    let worker = tokio::spawn(async move {
                        let mut body = body;
                        let response = dispatch_browser(&service, &parts, &mut body, deadline, restore_caller.as_deref())
                            .await
                            .unwrap_or_else(|e| api_error(e, ticket_route));
                        ingress::retain(response, body, Some(permit), service)
                    });
                    worker
                        .await
                        .unwrap_or_else(|_| api_error(Error::new("internal_error"), ticket_route))
                }
            },
        }
    } else {
        // Exact local navigation/assets only. API and native dispatch retain
        // their own envelopes, admission and authentication above.
        match web_asset(&parts) {
            Some(response) => response,
            None => dispatch(&service, &parts, None, None)
                .await
                .unwrap_or_else(IntoResponse::into_response),
        }
    };
    let mut response = response;
    if browser {
        response
            .headers_mut()
            .insert("connection", "close".parse().expect("static header"));
    }
    secure(response)
}
const IMMUTABLE: &str = "public, max-age=31536000, immutable";
#[derive(Clone)]
struct CardFrameDocument;

fn web_asset(parts: &axum::http::request::Parts) -> Option<Response> {
    let deck_query = parts.uri.path() == "/study/deck"
        && parts.uri.query().is_some_and(|query| query.strip_prefix("id=")
            .is_some_and(|id| !id.is_empty() && !id.contains('&')));
    if !matches!(parts.method, Method::GET | Method::HEAD) || (parts.uri.query().is_some() && parts.uri.path() != "/browse" && !deck_query) {
        return None;
    }
    let asset = crate::webassets::lookup(parts.uri.path())?;
    let mut response = Response::new(if parts.method == Method::HEAD {
        Body::empty()
    } else {
        Body::from(asset.bytes)
    });
    response.headers_mut().insert("content-type", asset.content_type.parse().unwrap());
    response.headers_mut().insert("content-length", asset.bytes.len().into());
    // Public library bytes named by their own digest: 12 MB, so keep them.
    if asset.path.starts_with("/assets/card-math-") {
        response.headers_mut().insert("cache-control", IMMUTABLE.parse().expect("static header"));
    }
    if asset.path == crate::webassets::CARD_FRAME_PATH {
        response.extensions_mut().insert(CardFrameDocument);
    }
    Some(response)
}
fn secure(mut response: Response) -> Response {
    for (name, value) in [
        ("cache-control", "no-store"),
        ("referrer-policy", "no-referrer"),
        (
            "content-security-policy",
            "default-src 'self'; script-src 'self'; style-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'; frame-src 'self'; media-src 'self' blob:",
        ),
        ("x-frame-options", "DENY"),
        ("x-content-type-options", "nosniff"),
    ] {
        if name != "cache-control" || response.headers().get("cache-control").is_none_or(|v|v!="private, no-store" && v!=IMMUTABLE) {
            response.headers_mut().insert(name, value.parse().expect("static header"));
        }
    }
    if response.extensions().get::<CardFrameDocument>().is_some() {
        response.headers_mut().remove("x-frame-options");
        response.headers_mut().insert("content-security-policy", crate::webassets::CARD_FRAME_CSP.parse().expect("static header"));
    }
    response
}
async fn dispatch_browser(
    service: &Arc<Service>,
    parts: &axum::http::request::Parts,
    body: &mut Body,
    deadline: tokio::time::Instant,
    restore_caller: Option<&crate::accounts::RestoreCaller>,
) -> Result<Response> {
    if oauth::route(parts.uri.path()) {
        return oauth::dispatch(service, parts, body, deadline).await;
    }
    if parts.uri.query().is_some() {
        return Err(Error::new("invalid_request"));
    }
    if parts.method == Method::GET && parts.uri.path() == "/api/mcp/collection-download" {
        return collection_download(service, parts).await;
    }
    if parts.method != Method::POST {
        return dispatch(service, parts, None, None).await;
    }
    if !mutation(parts.uri.path()) {
        return Err(Error::new("route_not_found"));
    }
    if parts.uri.path() == "/api/mcp/media-upload" {
        return media_upload(service, parts, body, deadline).await;
    }
    content_type(&parts.headers)?;
    if !service.admission_open().await? {
        return Err(Error::new("admission_closed"));
    }
    let bytes = service.browser_ingress.read(body, deadline).await?;
    dispatch(service, parts, Some(&bytes), restore_caller).await
}
// Retain the common admission, unread body and private response headers. Ticket
// failures disclose neither OAuth metadata nor whether a credential ever existed.
fn api_error(error: Error, ticket_route: bool) -> Response {
    if ticket_route && matches!(error.code, "authentication_failed" | "capability_invalid" | "invalid_token") {
        let mut response = Error::new("authentication_failed").into_response();
        response.headers_mut().insert("www-authenticate", "Bearer".parse().unwrap());
        response
    } else if ticket_route && error.code == "conflict" {
        let mut response = error.into_response();
        *response.status_mut() = StatusCode::CONFLICT;
        response
    } else {
        error.into_response()
    }
}
async fn collection_download(service: &Arc<Service>, parts: &axum::http::request::Parts) -> Result<Response> {
    let token = crate::mcp_service::bearer(&parts.headers).map_err(|_| Error::new("authentication_failed"))?;
    crate::crypto::bearer(token).map_err(|_| Error::new("authentication_failed"))?;
    if !service.admission_open().await? { return Err(Error::new("admission_closed")); }
    let socket = parts.extensions.get::<ConnectInfo<SocketAddr>>().ok_or(Error::new("internal_error"))?.0;
    let (ip, _) = effective_peer(&parts.headers, socket, service);
    service.attempts.capability(ip, token)?;
    service.redeem_collection(token).await
}
/// Fixed route/header avoids capabilities or uploaded names in request paths.
async fn media_upload(service: &Service, parts: &axum::http::request::Parts, body: &mut Body, deadline: tokio::time::Instant) -> Result<Response> {
    if parts.headers.get_all("content-type").iter().count() != 1
        || parts.headers.get("content-type").and_then(|v|v.to_str().ok()) != Some("application/octet-stream") {
        return Err(Error::new("unsupported_content_type"));
    }
    let id = crate::mcp_service::bearer(&parts.headers).map_err(|_| Error::new("authentication_failed"))?;
    crate::crypto::bearer(id).map_err(|_| Error::new("authentication_failed"))?;
    let socket = parts.extensions.get::<ConnectInfo<SocketAddr>>().ok_or(Error::new("internal_error"))?.0;
    let (ip,_) = effective_peer(&parts.headers,socket,service);
    // Unavailable IDs spend the ordinary budget without a metadata or body read.
    // Live candidates recheck admission and binding before using the upload bucket.
    let checked=if service.pending_media_upload(id) {service.check_media_upload(id).await}
        else {Err(Error::new("capability_invalid"))};
    service.attempts.media_upload(ip,id,checked.is_ok())?;
    checked?;
    let permit = service.media_upload_slot()?;
    let bytes = service.browser_ingress.read_limit(body,deadline,crate::mcp_service::attachments::FILE_BYTES).await?;
    service.accept_media_upload(id.to_owned(),bytes,permit).await?;
    Ok(data(serde_json::json!({"uploaded":true}),false))
}
fn expected_account(headers: &HeaderMap) -> Result<Option<String>> {
    let all = headers.get_all("x-meguri-expected-account");
    let mut values = all.iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    let value = value.to_str().map_err(|_| Error::new("invalid_request"))?;
    if values.next().is_some() {
        return Err(Error::new("invalid_request"));
    }
    crate::crypto::bearer(value).map_err(|_| Error::new("invalid_request"))?;
    Ok(Some(value.to_owned()))
}
fn backup_restore_id(path: &str) -> Option<&str> {
    path.strip_prefix("/api/me/backups/").and_then(|s|s.strip_suffix("/restore"))
        .filter(|id| !id.is_empty() && !id.contains('/'))
}
fn browse_route(path: &str) -> Option<&str> {
    path.strip_prefix("/api/me/browse/").filter(|s| matches!(*s,"catalog"|"page"|"detail"|"create"|"edit"|"delete"|"suspend"))
}
fn passkey_action(path: &str) -> Option<(&str, &str)> {
    path.strip_prefix("/api/me/passkeys/").and_then(|s| s.split_once('/'))
        .filter(|(id, action)| !id.is_empty() && matches!(*action, "rename" | "remove"))
}
fn mutation(path: &str) -> bool {
    crate::collection::mcp::study::route(path).is_some() || browse_route(path).is_some() || backup_restore_id(path).is_some() || passkey_action(path).is_some() || matches!(
        path,
        "/api/mcp/media-upload"
            | "/api/setup"
            | "/api/invitations/claim"
            | "/api/login"
            | "/api/logout"
            | "/api/password"
            | "/api/passkeys/claim/options"
            | "/api/passkeys/login/options"
            | "/api/passkeys/login"
            | "/api/me/verify"
            | "/api/me/verify/passkey/options"
            | "/api/me/verify/passkey"
            | "/api/me/passkeys/options"
            | "/api/me/passkeys"
            | "/api/me/password/set"
            | "/api/me/password/remove"
            | "/api/me/app-code"
            | "/api/me/api-keys"
            | "/api/me/sign-out-everywhere"
            | "/api/admin/invitations"
            | "/api/admin/backup-storage"
            | "/api/resets/claim"
            | "/api/mcp/authorization/preview"
            | "/api/mcp/authorization/read"
            | "/api/mcp/authorization/decide"
    ) || path
        .strip_prefix("/api/admin/accounts/")
        .and_then(|s| s.split_once('/'))
        .is_some_and(|(id, action)| !id.is_empty() && matches!(action, "reset" | "reset-data" | "disable" | "delete"))
        || ["/api/me/mcp-grants/", "/api/me/api-keys/"].iter().filter_map(|prefix| path.strip_prefix(prefix)).filter_map(|s| s.split_once('/'))
            .any(|(id, action)| !id.is_empty() && action == "revoke")
}
async fn dispatch(
    service: &Arc<Service>,
    parts: &axum::http::request::Parts,
    bytes: Option<&[u8]>,
    restore_caller: Option<&crate::accounts::RestoreCaller>,
) -> Result<Response> {
    let path = parts.uri.path();
    let method = &parts.method;
    // Browser and health routes never act as a native or SPA fallback.
    let browser = path.starts_with("/api/");
    if !browser && path != "/health" {
        return Err(Error::new("route_not_found"));
    }
    if browser && !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        origin(&parts.headers, service)?;
    }
    if parts.uri.query().is_some() {
        return Err(Error::new("invalid_request"));
    }
    if method == Method::GET {
        return match path {
            "/health" => {
                let open = service.admission_open().await?;
                if !open {
                    return Err(Error::new("admission_closed"));
                }
                Ok(data(
                    serde_json::json!({"state":"account_substrate","collection_compatibility":false}),
                    false,
                ))
            }
            "/api/status" => Ok(data(
                serde_json::json!({"setup_required":service.status().await?,"passkeys":service.passkeys_available(),"api_keys":true}),
                false,
            )),
            "/api/me" => {
                let secret = cookie(&parts.headers)?;
                let a = service.browser_authority(&secret).await?;
                let (identity, expires_at) = service.browser_me(a).await?;
                let mut response = data(
                    serde_json::json!({"id":identity.id,"username":identity.username,"role":identity.role,"server_url":service.config.server_url(),"study":crate::collection::mcp::study::AVAILABLE}),
                    false,
                );
                set_cookie(&mut response, Some((&secret, expires_at)));
                Ok(response)
            }
            "/api/me/security" => {
                let a = displayed(service, &parts.headers).await?;
                Ok(data(service.security(a).await?, false))
            }
            "/api/me/backups" => {
                let a = authority(service, &parts.headers).await?;
                Ok(data(service.backups(a, expected_account(&parts.headers)?).await?, false))
            }
            "/api/me/storage" => {
                let a = authority(service, &parts.headers).await?;
                Ok(data(serde_json::json!(service.own_storage(a).await?), false))
            }
            "/api/me/mcp-grants" => {
                let a = authority(service, &parts.headers).await?;
                Ok(data(service.oauth_grants(a).await?, false))
            }
            "/api/me/api-keys" => {
                let a = displayed(service, &parts.headers).await?;
                Ok(data(service.api_keys(a).await?, false))
            }
            "/api/admin/backup-storage" => {
                let a = authority(service, &parts.headers).await?;
                Ok(data(service.backup_storage(a).await?, false))
            }
            "/api/admin/accounts" => {
                let a = authority(service, &parts.headers).await?;
                Ok(data(
                    serde_json::json!({"accounts":service.accounts(a).await?}),
                    false,
                ))
            }
            _ => Err(Error::new("route_not_found")),
        };
    }
    if method != Method::POST {
        return Err(Error::new("route_not_found"));
    }
    content_type(&parts.headers)?;
    let socket = parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .ok_or(Error::new("internal_error"))?
        .0;
    let (ip, _https) = effective_peer(&parts.headers, socket, service);
    let bytes = bytes.ok_or(Error::new("invalid_request"))?;
    if let Some(name) = crate::collection::mcp::study::route(path) {
        let a = authority(service, &parts.headers).await?;
        let expected = expected_account(&parts.headers)?.ok_or_else(|| Error::new("invalid_request"))?;
        if expected != a.identity().id { return Err(Error::new("stale_authority")); }
        if !crate::collection::mcp::study::AVAILABLE { return Err(Error::new("study_unavailable")); }
        let request = crate::collection::mcp::study::Request::parse(name, bytes)?;
        return match service.study(a, expected, request).await? {
            crate::accounts::study::Output::Json(value) => Ok(data(value, false)),
            crate::accounts::study::Output::Media {bytes,kind,reservation} => {
                Ok(crate::accounts::study::media_response(bytes,kind,reservation))
            }
        };
    }
    if let Some(action) = browse_route(path) {
        use crate::{accounts::browse::Operation, collection::mcp};
        if action == "edit" {
            if let Some(request) = mcp::study::edit_request(bytes)? {
                let a = authority(service, &parts.headers).await?;
                let expected = expected_account(&parts.headers)?.ok_or_else(|| Error::new("invalid_request"))?;
                if expected != a.identity().id { return Err(Error::new("stale_authority")); }
                if !mcp::study::AVAILABLE { return Err(Error::new("study_unavailable")); }
                let id = a.identity().id.clone();
                let crate::accounts::study::Output::Json(mut value) = service.study(a, expected, request).await? else { return Err(Error::new("internal_error")); };
                value["account_id"] = id.into();
                return Ok(data(value, false));
            }
        }
        let op = match action {
            "catalog" => Operation::Catalog(parse(bytes)?),
            "page" => Operation::Page(parse(bytes)?),
            "detail" => Operation::Detail(parse(bytes)?),
            "create" => Operation::Create(parse::<mcp::browse::Create>(bytes)?),
            "edit" => Operation::Edit(parse(bytes)?),
            "delete" => Operation::Delete(parse(bytes)?),
            "suspend" => Operation::Suspend(parse(bytes)?),
            _ => return Err(Error::new("route_not_found")),
        };
        let a = authority(service, &parts.headers).await?;
        let expected = expected_account(&parts.headers)?.ok_or_else(|| Error::new("invalid_request"))?;
        if expected != a.identity().id { return Err(Error::new("stale_authority")); }
        return Ok(data(service.browse(a, expected, op).await?, false));
    }
    match path {
        "/api/mcp/authorization/preview" => {
            let body: crate::accounts::oauth::ReadRequest = parse(bytes)?;
            service.attempts.capability(ip, &body.request)?;
            Ok(data(service.oauth_consent_preview(&body.request).await?, false))
        }
        "/api/mcp/authorization/read" => {
            let body: crate::accounts::oauth::ReadRequest = parse(bytes)?;
            service.attempts.capability(ip, &body.request)?;
            let a = authority(service, &parts.headers).await?;
            Ok(data(service.oauth_consent_read(a, &body.request).await?, false))
        }
        "/api/mcp/authorization/decide" => {
            let body: crate::accounts::oauth::DecisionRequest = parse(bytes)?;
            service.attempts.capability(ip, &body.request)?;
            let a = authority(service, &parts.headers).await?;
            Ok(data(serde_json::json!({"redirect_to":service.oauth_consent_decide_request(a, body).await?}), false))
        }
        "/api/setup" | "/api/invitations/claim" => {
            let body: Claim = parse(bytes)?;
            Ok(data(
                service
                    .claim_with(
                        ip,
                        if path == "/api/setup" {
                            "setup"
                        } else {
                            "invite"
                        },
                        body.token,
                        &body.username,
                        new_method(body.password, body.passkey)?,
                    )
                    .await?,
                true,
            ))
        }
        "/api/login" => {
            let body: Login = parse(bytes)?;
            let (identity, secret, expires_at) = service
                .browser_login_session(ip, &body.username, body.password)
                .await?;
            let mut response = data(identity, false);
            set_cookie(&mut response, Some((&secret, expires_at)));
            Ok(response)
        }
        "/api/logout" => {
            let _: Empty = parse(bytes)?;
            service.logout(&cookie(&parts.headers)?).await?;
            let mut response = data((), false);
            set_cookie(&mut response, None);
            Ok(response)
        }
        "/api/password" => {
            let body: Password = parse(bytes)?;
            let a = displayed(service, &parts.headers).await?;
            service
                .change_password(ip, a, body.current_password, body.new_password)
                .await?;
            let mut response = data((), false);
            set_cookie(&mut response, None);
            Ok(response)
        }
        "/api/passkeys/claim/options" => {
            let body: ClaimOptions = parse(bytes)?;
            Ok(data(service.passkey_claim_options(ip, &body.kind, &body.token, body.username.as_deref()).await?, false))
        }
        "/api/passkeys/login/options" => {
            let _: Empty = parse(bytes)?;
            Ok(data(service.passkey_login_options()?, false))
        }
        "/api/passkeys/login" => {
            let body: Assertion = parse(bytes)?;
            let (identity, secret, expires_at) = service.passkey_login(ip, body).await?;
            let mut response = data(identity, false);
            set_cookie(&mut response, Some((&secret, expires_at)));
            Ok(response)
        }
        "/api/me/verify" => {
            let body: Verify = parse(bytes)?;
            let a = displayed(service, &parts.headers).await?;
            Ok(data(service.verify_password(a, body.password).await?, false))
        }
        "/api/me/verify/passkey/options" => {
            let _: Empty = parse(bytes)?;
            let a = displayed(service, &parts.headers).await?;
            Ok(data(service.verify_passkey_options(a).await?, false))
        }
        "/api/me/verify/passkey" => {
            let body: Assertion = parse(bytes)?;
            let a = displayed(service, &parts.headers).await?;
            Ok(data(service.verify_passkey(a, body).await?, false))
        }
        "/api/me/passkeys/options" => {
            let _: Empty = parse(bytes)?;
            let a = displayed(service, &parts.headers).await?;
            Ok(data(service.passkey_options(a).await?, false))
        }
        "/api/me/passkeys" => {
            let body: Registration = parse(bytes)?;
            let a = displayed(service, &parts.headers).await?;
            Ok(data(service.add_passkey(a, body).await?, true))
        }
        "/api/me/password/set" => {
            let body: SetPassword = parse(bytes)?;
            let a = displayed(service, &parts.headers).await?;
            service.set_password(a, body.new_password).await?;
            Ok(data((), false))
        }
        "/api/me/password/remove" => {
            let _: Empty = parse(bytes)?;
            let a = displayed(service, &parts.headers).await?;
            service.remove_password(a).await?;
            let mut response = data((), false);
            set_cookie(&mut response, None);
            Ok(response)
        }
        "/api/me/sign-out-everywhere" => {
            let _: Empty = parse(bytes)?;
            let a = displayed(service, &parts.headers).await?;
            service.sign_out_everywhere(a).await?;
            let mut response = data((), false);
            set_cookie(&mut response, None);
            Ok(response)
        }
        "/api/me/app-code" => {
            let _: Empty = parse(bytes)?;
            let a = displayed(service, &parts.headers).await?;
            Ok(data(service.app_code(a).await?, true))
        }
        "/api/me/api-keys" => {
            let body: crate::accounts::oauth::keys::CreateKey = parse(bytes)?;
            let a = displayed(service, &parts.headers).await?;
            Ok(data(service.create_api_key(a, body).await?, true))
        }
        "/api/admin/backup-storage" => {
            let body: crate::backup_storage::Destination = parse(bytes)?;
            let a = authority(service, &parts.headers).await?;
            Ok(data(service.save_backup_storage(a, body).await?, false))
        }
        "/api/admin/invitations" => {
            let _: Empty = parse(bytes)?;
            let a = authority(service, &parts.headers).await?;
            Ok(data(service.invitation(a).await?, true))
        }
        "/api/resets/claim" => {
            let body: Reset = parse(bytes)?;
            service
                .reset_claim_with(ip, body.token, new_method(body.new_password, body.passkey)?)
                .await?;
            Ok(data((), false))
        }
        _ => {
            if let Some((id, action)) = passkey_action(path) {
                if action == "rename" {
                    let body: Rename = parse(bytes)?;
                    let a = displayed(service, &parts.headers).await?;
                    return Ok(data(service.rename_passkey(a, id.into(), &body.name).await?, false));
                }
                let _: Empty = parse(bytes)?;
                let a = displayed(service, &parts.headers).await?;
                service.remove_passkey(a, id.into()).await?;
                return Ok(data((), false));
            }
            if let Some(id) = backup_restore_id(path) {
                let _: Empty = parse(bytes)?;
                let a = authority(service, &parts.headers).await?;
                let account_id = service.restore_backup_for_caller(
                    a, id.into(), expected_account(&parts.headers)?, restore_caller,
                ).await?;
                return Ok(data(serde_json::json!({"account_id": account_id}), false));
            }
            if let Some((id, "revoke")) = path.strip_prefix("/api/me/mcp-grants/").and_then(|s| s.split_once('/')) {
                if !id.is_empty() {
                    let _: Empty = parse(bytes)?;
                    let a = authority(service, &parts.headers).await?;
                    return Ok(data(service.oauth_revoke(a, id.into()).await?, false));
                }
            }
            if let Some((id, "revoke")) = path.strip_prefix("/api/me/api-keys/").and_then(|s| s.split_once('/')) {
                if !id.is_empty() {
                    let _: Empty = parse(bytes)?;
                    let a = displayed(service, &parts.headers).await?;
                    return Ok(data(service.revoke_api_key(a, id.into()).await?, false));
                }
            }
            if let Some(suffix) = path.strip_prefix("/api/admin/accounts/") {
                if let Some((id, action)) = suffix.split_once('/') {
                    if !id.is_empty() && matches!(action, "reset" | "reset-data" | "disable" | "delete") {
                        let _: Empty = parse(bytes)?;
                        let a = authority(service, &parts.headers).await?;
                        return if action == "reset" {
                            Ok(data(service.reset_link(a, id.into()).await?, true))
                        } else if action == "reset-data" {
                            Ok(data(service.reset_data(a, id.into()).await?, false))
                        } else {
                            if action == "delete" {
                                service.delete_member(a, id.into()).await?;
                            } else {
                                service.disable(a, id.into()).await?;
                            }
                            Ok(data((), false))
                        };
                    }
                }
            }
            Err(Error::new("route_not_found"))
        }
    }
}
