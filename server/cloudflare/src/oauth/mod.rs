// SPDX-License-Identifier: MIT
//! Optional MCP/OAuth service. No route can enable it: the operator must call
//! `set_enabled` through a private, trusted invocation. All calls require the
//! host's single metadata/file transaction, monotonic milliseconds and closed
//! admission checks. Never pass browser authority to machine routes.
mod consent;
#[path = "../../../src/accounts/oauth/policy.rs"]
mod policy;
mod tokens;
mod transfers;
mod transport;
use crate::{Error, Result, authority, credential, files, timestamp, web};
use policy::{Authorization, BOTH, READ, client, form, granted_scopes, required, resource};
use rusqlite::{Connection, OptionalExtension, params};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::BTreeMap;
// The native policy uses this deliberately small crypto seam, without clocks,
// entropy, filesystem operations, services or HTTP dependencies.
mod crypto {
    pub(crate) use crate::credential::digest;
}
#[derive(Clone)]
pub(crate) struct Authority {
    account: authority::Authority,
    grant: String,
    token: Vec<u8>,
    client: String,
    resource: String,
    write: bool,
    manage: bool,
    expires: i64,
}
impl Authority {
    fn can_write(&self) -> bool {
        self.write
    }
    fn client_id(&self) -> &str {
        &self.client
    }
}
/// Additive metadata extension. Absence of an approval always means no manage
/// access; neither upgrading nor enabling MCP changes an existing grant.
pub(crate) fn upgrade_management(c: &Connection) -> Result<()> {
    c.execute_batch("CREATE TABLE IF NOT EXISTS cf_oauth_management(grant_id TEXT PRIMARY KEY NOT NULL) WITHOUT ROWID;")?;
    Ok(())
}
pub(crate) fn install(c: &Connection) -> Result<()> {
    c.execute_batch(include_str!("schema.sql"))?;
    c.execute(
        "INSERT INTO cf_oauth_config VALUES(1,0,?1)",
        [files::random::<32>().as_slice()],
    )?;
    Ok(())
}
/// Private operator invocation only. Disabling permanently revokes live grants,
/// pending requests and tickets; enabling later never resurrects credentials.
pub(crate) fn set_enabled(c: &Connection, enabled: bool) -> Result<()> {
    authority::serving(c)?;
    if !enabled {
        c.execute("UPDATE cf_oauth_grants SET revoked=1", [])?;
        c.execute("DELETE FROM cf_oauth_pending", [])?;
        c.execute("DELETE FROM cf_oauth_codes", [])?;
        transfers::clear(c)?;
    }
    c.execute(
        "UPDATE cf_oauth_config SET enabled=?1 WHERE id=1",
        [enabled],
    )?;
    Ok(())
}
fn enabled(c: &Connection) -> Result<bool> {
    authority::serving(c)?;
    Ok(
        c.query_row("SELECT enabled FROM cf_oauth_config WHERE id=1", [], |r| {
            r.get(0)
        })?,
    )
}
fn hash(value: &str, failure: &'static str) -> Result<Vec<u8>> {
    Ok(credential::bearer(value)
        .map_err(|_| Error::new(failure))?
        .to_vec())
}
fn plus(now: i64, duration: i64) -> Result<i64> {
    now.checked_add(duration)
        .filter(|_| now >= 0)
        .ok_or(Error::new("storage_unavailable"))
}
fn room(c: &Connection, table: &str, limit: i64, additional: i64) -> Result<()> {
    // Only module-owned literal table names reach this function.
    let n: i64 = c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?;
    if n + additional > limit {
        return Err(Error::new("rate_limited"));
    }
    Ok(())
}
fn prune_credentials(c: &Connection, now: i64) -> Result<()> {
    for table in ["cf_oauth_pending", "cf_oauth_codes", "cf_oauth_sessions"] {
        c.execute(&format!("DELETE FROM {table} WHERE expires<=?1"), [now])?;
    }
    c.execute("DELETE FROM cf_oauth_management WHERE grant_id NOT IN (SELECT id FROM cf_oauth_grants WHERE expires>?1 AND revoked=0)",[now])?;
    c.execute("DELETE FROM cf_oauth_tokens WHERE expires<=?1", [now])?;
    c.execute("DELETE FROM cf_oauth_tokens WHERE grant_id IN (SELECT id FROM cf_oauth_grants WHERE expires<=?1 OR revoked=1)",[now])?;
    c.execute(
        "DELETE FROM cf_oauth_grants WHERE expires<=?1 OR revoked=1",
        [now],
    )?;
    Ok(())
}
pub(crate) fn sweep(c: &Connection, now: i64) -> Result<()> {
    prune_credentials(c, now)?;
    transfers::sweep(c, now)
}
fn revoke_grant(c: &Connection, grant: &str, id: &str) -> Result<()> {
    if c.execute(
        "UPDATE cf_oauth_grants SET revoked=1 WHERE id=?1 AND account=?2",
        params![grant, id],
    )? != 0
    {
        transfers::revoke_grant(c, grant)?;
    }
    Ok(())
}
/// Drops an account's mirrored browser sessions after some of them ended. Each
/// live one is mirrored again by its next validated request.
pub(crate) fn forget_sessions(c: &Connection, id: &str) -> Result<()> {
    c.execute("DELETE FROM cf_oauth_sessions WHERE account=?1", [id])?;
    Ok(())
}
/// Call at credential reset/disable/delete/recovery/restore in the same transaction.
/// Do not call on data-only reset: that preserves grants and browser sessions.
/// Generation+epoch checks independently reject stale records before sweeping.
pub(crate) fn revoke_account(c: &Connection, id: &str) -> Result<()> {
    c.execute(
        "UPDATE cf_oauth_grants SET revoked=1 WHERE account=?1",
        [id],
    )?;
    for table in ["cf_oauth_pending", "cf_oauth_codes", "cf_oauth_sessions"] {
        c.execute(&format!("DELETE FROM {table} WHERE account=?1"), [id])?;
    }
    transfers::revoke_account(c, id)
}
fn current(c: &Connection, id: &str, generation: i64, epoch: i64) -> Result<authority::Authority> {
    authority::serving(c)?;
    c.query_row("SELECT current,revision FROM accounts WHERE id=?1 AND generation=?2 AND epoch=?3 AND enabled=1",
        params![id,generation,epoch],|r|Ok(authority::Authority{id:id.into(),generation,epoch,current:r.get(0)?,revision:r.get(1)?}))
        .optional()?.ok_or(Error::new("invalid_token"))
}
// A durable grant survives data reset for the same credential generation.
// Capture the fresh data epoch at each request, then pin it through release.
fn identity_current(c: &Connection, id: &str, generation: i64) -> Result<authority::Authority> {
    authority::serving(c)?;
    c.query_row(
        "SELECT epoch,current,revision FROM accounts WHERE id=?1 AND generation=?2 AND enabled=1",
        params![id, generation],
        |r| {
            Ok(authority::Authority {
                id: id.into(),
                generation,
                epoch: r.get(0)?,
                current: r.get(1)?,
                revision: r.get(2)?,
            })
        },
    )
    .optional()?
    .ok_or(Error::new("invalid_token"))
}
fn resolve(c: &Connection, digest: &[u8], origin: &str, now: i64) -> Result<Authority> {
    let row:Option<(String,String,i64,i64,String,String,bool,i64,bool)>=c.query_row(
        "SELECT g.id,g.account,g.generation,g.epoch,g.client,g.resource,g.write_scope,t.expires,EXISTS(SELECT 1 FROM cf_oauth_management m WHERE m.grant_id=g.id) FROM cf_oauth_tokens t JOIN cf_oauth_grants g ON g.id=t.grant_id WHERE t.hash=?1 AND t.kind='access' AND t.expires>?2 AND g.expires>?2 AND g.revoked=0",
        params![digest,now],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?,r.get(8)?))).optional()?;
    let (grant, id, generation, _epoch, client, target, write, expires, manage) =
        row.ok_or(Error::new("invalid_token"))?;
    if target != format!("{origin}/mcp") || policy::client(&client).is_err() {
        return Err(Error::new("invalid_token"));
    }
    Ok(Authority {
        account: identity_current(c, &id, generation)?,
        grant,
        token: digest.into(),
        client,
        resource: target,
        write,
        manage,
        expires,
    })
}
fn recheck(
    c: &Connection,
    a: &Authority,
    now: i64,
    access: impl Into<transport::descriptors::Access>,
) -> Result<()> {
    let access = access.into();
    if !enabled(c)? {
        return Err(Error::new("invalid_token"));
    }
    let origin = a
        .resource
        .strip_suffix("/mcp")
        .ok_or(Error::new("invalid_token"))?;
    let next = resolve(c, &a.token, origin, now)?;
    if next.grant != a.grant
        || next.account.id != a.account.id
        || next.account.generation != a.account.generation
        || next.client != a.client
        || next.resource != a.resource
        || next.write != a.write
        || next.manage != a.manage
        || next.expires != a.expires
    {
        return Err(Error::new("invalid_token"));
    }
    if !access.permits(next.write, next.manage) {
        return Err(Error::new("insufficient_scope"));
    }
    if next.account.epoch != a.account.epoch
        || next.account.current != a.account.current
        || next.account.revision != a.account.revision
    {
        return Err(Error::new("conflict"));
    }
    Ok(())
}
fn response(status: u16, value: Value) -> Result<web::Response> {
    Ok(web::Response {
        status,
        headers: BTreeMap::from([
            ("content-type".into(), "application/json".into()),
            ("cache-control".into(), "no-store".into()),
            ("referrer-policy".into(), "no-referrer".into()),
            ("x-content-type-options".into(), "nosniff".into()),
        ]),
        body: serde_json::to_vec(&value)?,
    })
}
fn data(value: Value) -> Result<web::Response> {
    response(200, json!({"data":value}))
}
fn redirect(location: String) -> Result<web::Response> {
    let mut r = response(302, Value::Null)?;
    r.headers.insert("location".into(), location);
    r.body.clear();
    Ok(r)
}
fn oauth_error(e: Error) -> Result<web::Response> {
    let (status, code) = match e.code {
        "invalid_request"
        | "invalid_grant"
        | "invalid_scope"
        | "invalid_client"
        | "invalid_target"
        | "unsupported_grant_type" => (400, e.code),
        "request_too_large" => (413, "invalid_request"),
        "unsupported_content_type" => (415, "invalid_request"),
        "rate_limited" => (429, "temporarily_unavailable"),
        "storage_unavailable" | "admission_closed" => (503, "temporarily_unavailable"),
        _ => (500, "server_error"),
    };
    let mut r = response(status, json!({"error":code}))?;
    if status == 429 {
        r.headers.insert("retry-after".into(), "60".into());
    }
    Ok(r)
}
fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T> {
    if body.len() > 16 * 1024 {
        return Err(Error::new("request_too_large"));
    }
    transport::preflight(body).map_err(|_| Error::new("invalid_request"))?;
    Ok(serde_json::from_slice(body)?)
}
fn json_type(req: &web::Request) -> Result<()> {
    if !req.headers.get("content-type").is_some_and(|v| {
        v.split(';')
            .next()
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))
    }) {
        return Err(Error::new("unsupported_content_type"));
    }
    Ok(())
}
fn bearer(req: &web::Request) -> Result<&str> {
    let v = req
        .headers
        .get("authorization")
        .ok_or(Error::new("capability_invalid"))?;
    let (scheme, token) = v.split_once(' ').ok_or(Error::new("capability_invalid"))?;
    if !scheme.eq_ignore_ascii_case("Bearer") {
        return Err(Error::new("capability_invalid"));
    }
    credential::bearer(token).map_err(|_| Error::new("capability_invalid"))?;
    Ok(token)
}
fn browser_route(path: &str) -> bool {
    matches!(
        path,
        "/api/mcp/authorization/preview"
            | "/api/mcp/authorization/read"
            | "/api/mcp/authorization/decide"
            | "/api/me/mcp-grants"
    ) || path.starts_with("/api/me/mcp-grants/")
}
/// Only after browser authentication and the pinned-origin check. Keep the
/// account UI usable while disabled without mirroring a session (which prunes
/// grants), resolving capabilities or reading any grant records.
pub(crate) fn disabled_grants(
    c: &Connection,
    req: &web::Request,
    user: &authority::Authority,
) -> Result<Option<web::Response>> {
    if req.method == "GET"
        && req.path == "/api/me/mcp-grants"
        && req.query.is_empty()
        && !enabled(c)?
    {
        return Ok(Some(data(json!({"account_id":user.id,"grants":[]}))?));
    }
    Ok(None)
}
/// Durable accounting precedes the service mutation savepoint, so malformed
/// requests and denied exchanges cannot refund anonymous budgets.
pub(crate) fn admission(
    c: &Connection,
    req: &web::Request,
    now: i64,
) -> Result<Option<web::Response>> {
    if !enabled(c)? {
        return Ok(None);
    }
    if req.path == "/oauth/token" && req.method == "POST" {
        if let Err(e) = authority::client_bucket(c, "cf-oauth-token", req.client(), now, 120, 600) {
            return Ok(Some(oauth_error(e)?));
        }
    } else if req.path == "/oauth/authorize" && req.method == "GET" {
        if authority::client_bucket(c, "cf-oauth-begin", req.client(), now, 60, 600).is_err() {
            return Ok(Some(consent::unavailable(req)?));
        }
    } else if req.path == "/api/mcp/authorization/preview" && req.method == "POST" {
        authority::client_bucket(c, "cf-oauth-preview", req.client(), now, 120, 600)?;
    } else if req.path.starts_with("/api/me/mcp-grants")
        || matches!(
            req.path.as_str(),
            "/api/mcp/authorization/read" | "/api/mcp/authorization/decide"
        )
    {
        let a = web::authenticate(c, req, now)?;
        authority::bucket(c, &format!("cf-oauth-owner:{}", a.id), now, 120)?;
    }
    Ok(None)
}
pub(crate) enum BodyAdmission {
    Ready(Option<authority::Authority>),
    Denied(web::Response),
}
/// Authenticate large machine bodies before the host creates a private spool.
/// Execution reauthorizes after reading; no capability is consumed here.
pub(crate) fn admit_body(c: &Connection, req: &web::Request, now: i64) -> Result<BodyAdmission> {
    if !matches!(req.path.as_str(), "/mcp" | "/api/mcp/media-upload") {
        return Ok(BodyAdmission::Ready(None));
    }
    if !enabled(c)? {
        return Ok(BodyAdmission::Denied(response(
            404,
            json!({"error":"route_not_found"}),
        )?));
    }
    if req.path == "/mcp" {
        transport::admit_body(c, req, now)
    } else {
        transfers::admit_body(c, req, now)
    }
}

pub(crate) fn recheck_body(c: &Connection, stage: &str, a: &authority::Authority) -> Result<()> {
    let valid: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM stages WHERE id=?1 AND account=?2 AND generation=?3 AND epoch=?4)",
        params![stage, a.id, a.generation, a.epoch],
        |r| r.get(0),
    )?;
    if !valid {
        return Err(Error::new("stale_authority"));
    }
    Ok(())
}

pub(crate) fn handle(
    c: &Connection,
    req: &web::Request,
    body: &[u8],
    user: Option<&authority::Authority>,
    now: i64,
    stage: &str,
) -> Result<web::Response> {
    // The host rejects duplicate headers before constructing this map and never
    // derives the trusted origin from request headers. Optional stays off at boot.
    if !browser_route(&req.path) && user.is_some() {
        return Err(Error::new("invalid_request"));
    }
    if !enabled(c)? {
        return response(404, json!({"error":"route_not_found"}));
    }
    if req.headers.get("origin").is_some_and(|v| v != &req.origin) {
        return response(403, json!({"error":"invalid_origin"}));
    }
    if req.path == "/mcp" {
        return transport::handle(c, req, body, now, stage);
    }
    if req.path == "/api/mcp/collection-download" {
        // Streaming is intentionally a separate entry point; never buffer a DB.
        return Err(Error::new("invalid_request"));
    }
    if req.path == "/api/mcp/media-upload" {
        return transfers::upload(c, req, body, now);
    }
    if browser_route(&req.path) {
        if !req.query.is_empty() {
            return Err(Error::new("invalid_request"));
        }
        if req.method == "POST" {
            if req.headers.get("origin") != Some(&req.origin) {
                return Err(Error::new("authentication_failed"));
            }
            json_type(req)?;
        }
        return consent::handle(c, req, body, user, now);
    }
    if req.method == "GET" {
        match req.path.as_str() {
            "/.well-known/oauth-protected-resource/mcp" if req.query.is_empty() => {
                return response(
                    200,
                    json!({
                "resource":format!("{}/mcp",req.origin),"authorization_servers":[req.origin],"scopes_supported":[READ,"collection:write"],"bearer_methods_supported":["header"]}),
                );
            }
            "/.well-known/oauth-authorization-server" if req.query.is_empty() => {
                return response(
                    200,
                    json!({
                "issuer":req.origin,"authorization_endpoint":format!("{}/oauth/authorize",req.origin),"token_endpoint":format!("{}/oauth/token",req.origin),
                "response_types_supported":["code"],"grant_types_supported":["authorization_code","refresh_token"],"code_challenge_methods_supported":["S256"],
                "token_endpoint_auth_methods_supported":["none"],"scopes_supported":[READ,"collection:write"],"client_id_metadata_document_supported":true,"authorization_response_iss_parameter_supported":true}),
                );
            }
            "/oauth/authorize" => return consent::begin(c, req, now),
            _ => {}
        }
    }
    if req.path == "/oauth/token" && req.method == "POST" {
        let result = (|| {
            if !req.query.is_empty() || req.headers.contains_key("authorization") {
                return Err(Error::new("invalid_request"));
            }
            tokens::content_type(req)?;
            tokens::exchange(c, &req.origin, form(body)?, now)
        })();
        return match result {
            Ok(r) => Ok(r),
            Err(e) => oauth_error(e),
        };
    }
    if matches!(
        req.path.as_str(),
        "/oauth/token"
            | "/oauth/authorize"
            | "/.well-known/oauth-protected-resource/mcp"
            | "/.well-known/oauth-authorization-server"
    ) {
        let mut r = response(405, Value::Null)?;
        r.headers.insert(
            "allow".into(),
            if req.path == "/oauth/token" {
                "POST"
            } else {
                "GET"
            }
            .into(),
        );
        return Ok(r);
    }
    Err(Error::new("route_not_found"))
}
pub(crate) use consent::{forget_session, track_session};
pub(crate) use transfers::download;
pub(crate) use transport::{busy, collection_replaced, mutation_target};

#[cfg(test)]
mod tests;

/// Call on an engine/isolate restart before serving any route. Native transfer
/// stores are process-local too; durable grants and browser consent survive.
pub(crate) fn discard_transfers(c: &Connection) -> Result<()> {
    transfers::clear(c)
}

/// Account deletion removes metadata as well as revoking credential authority.
pub(crate) fn erase_account(c: &Connection, id: &str) -> Result<()> {
    // This additive table has no FK: remove approvals while the account
    // relationship is still available, before deleting its grants.
    c.execute("DELETE FROM cf_oauth_management WHERE grant_id IN (SELECT id FROM cf_oauth_grants WHERE account=?1)",[id])?;
    c.execute("DELETE FROM cf_oauth_tokens WHERE grant_id IN (SELECT id FROM cf_oauth_grants WHERE account=?1)",[id])?;
    c.execute("DELETE FROM cf_oauth_grants WHERE account=?1", [id])?;
    c.execute("DELETE FROM cf_oauth_publications WHERE account=?1", [id])?;
    Ok(())
}

/// Only trusted host configuration may opt in. Never accepts an HTTP value.
pub(crate) fn configure(c: &Connection, value: bool) -> Result<()> {
    let prior: bool = c.query_row("SELECT enabled FROM cf_oauth_config WHERE id=1", [], |r| {
        r.get(0)
    })?;
    if value != prior {
        set_enabled(c, value)?;
    }
    Ok(())
}
pub(crate) fn reset_data(c: &Connection, id: &str) -> Result<()> {
    transfers::revoke_account(c, id)?;
    collection_replaced(c, id)
}
