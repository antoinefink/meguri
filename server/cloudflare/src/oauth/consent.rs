// SPDX-License-Identifier: MIT
use super::*;
use serde::Deserialize;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    request: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decide {
    request: String,
    decision: String,
    #[serde(
        default,
        rename = "allow_review",
        deserialize_with = "policy::disabled_domain"
    )]
    _allow_review: bool,
    #[serde(
        default,
        rename = "allow_media",
        deserialize_with = "policy::disabled_domain"
    )]
    _allow_media: bool,
    #[serde(
        default,
        rename = "allow_backups",
        deserialize_with = "policy::disabled_domain"
    )]
    _allow_backups: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}
fn session_digest(cookie: &str) -> Result<[u8; 32]> {
    if cookie.is_empty() || cookie.len() > 8192 {
        return Err(Error::new("authentication_failed"));
    }
    let mut found = None;
    for item in cookie.split(';') {
        if let Some((name, value)) = item.trim().split_once('=') {
            if name == "__Host-meguri-session" {
                if found.is_some() {
                    return Err(Error::new("authentication_failed"));
                }
                // Match the native browser credential contract; auxiliary
                // cookie values and ordering never enter the session digest.
                credential::bearer(value).map_err(|_| Error::new("authentication_failed"))?;
                found = Some(value);
            }
        }
    }
    Ok(crypto::digest(
        found.ok_or(Error::new("authentication_failed"))?.as_bytes(),
    ))
}
/// Call only after authenticating the actual browser session and CSRF policy.
/// Pass the validated Cookie header, or its single session cookie pair.
/// Register on login/renewal as well as dispatch; forget it on logout. Never
/// accept a request-supplied identity or track unvalidated ambient cookies.
pub(crate) fn track_session(
    c: &Connection,
    a: &authority::Authority,
    cookie: &str,
    expires: i64,
    now: i64,
) -> Result<()> {
    authority::recheck(c, a)?;
    if expires <= now {
        return Err(Error::new("authentication_failed"));
    }
    let digest = session_digest(cookie)?;
    prune_credentials(c, now)?;
    let existing: Option<(String, i64, i64)> = c
        .query_row(
            "SELECT account,generation,epoch FROM cf_oauth_sessions WHERE hash=?1",
            [digest.as_slice()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    if existing
        .as_ref()
        .is_some_and(|(id, g, _)| id != &a.id || *g != a.generation)
    {
        return Err(Error::new("stale_authority"));
    }
    room(
        c,
        "cf_oauth_sessions",
        10_000,
        if existing_count(c, &digest)? { 0 } else { 1 },
    )?;
    c.execute("INSERT INTO cf_oauth_sessions VALUES(?1,?2,?3,?4,?5) ON CONFLICT(hash) DO UPDATE SET epoch=excluded.epoch,expires=excluded.expires",
        params![digest.as_slice(),a.id,a.generation,a.epoch,expires])?;
    Ok(())
}
fn existing_count(c: &Connection, digest: &[u8]) -> Result<bool> {
    Ok(c.query_row(
        "SELECT 1 FROM cf_oauth_sessions WHERE hash=?1",
        [digest],
        |_| Ok(()),
    )
    .optional()?
    .is_some())
}
pub(crate) fn forget_session(c: &Connection, cookie: &str) -> Result<()> {
    let digest = session_digest(cookie)?;
    c.execute(
        "DELETE FROM cf_oauth_pending WHERE session=?1",
        [digest.as_slice()],
    )?;
    c.execute(
        "DELETE FROM cf_oauth_sessions WHERE hash=?1",
        [digest.as_slice()],
    )?;
    Ok(())
}
fn session(
    c: &Connection,
    req: &web::Request,
    a: &authority::Authority,
    now: i64,
) -> Result<Vec<u8>> {
    authority::recheck(c, a)?;
    let cookie = req
        .headers
        .get("cookie")
        .ok_or(Error::new("authentication_failed"))?;
    let digest = session_digest(cookie)?;
    if c.query_row("SELECT 1 FROM cf_oauth_sessions WHERE hash=?1 AND account=?2 AND generation=?3 AND epoch=?4 AND expires>?5",
        params![digest.as_slice(),a.id,a.generation,a.epoch,now],|_|Ok(())).optional()?.is_none() {
        return Err(Error::new("authentication_failed"));
    }
    Ok(digest.to_vec())
}
fn pending(c: &Connection, digest: &[u8], now: i64) -> Result<Authorization> {
    let s:Option<String>=c.query_row("SELECT p.request FROM cf_oauth_pending p WHERE p.hash=?1 AND p.expires>?2 AND (p.session IS NULL OR EXISTS (SELECT 1 FROM cf_oauth_sessions s JOIN accounts a ON a.id=s.account WHERE s.hash=p.session AND s.account=p.account AND s.generation=p.generation AND s.epoch=p.epoch AND s.expires>?2 AND a.generation=p.generation AND a.epoch=p.epoch AND a.enabled=1))",params![digest,now],|r|r.get(0)).optional()?;
    serde_json::from_str(&s.ok_or(Error::new("capability_invalid"))?)
        .map_err(|_| Error::new("storage_unavailable"))
}
fn bound(
    c: &Connection,
    digest: &[u8],
    session: &[u8],
    a: &authority::Authority,
    now: i64,
) -> Result<Authorization> {
    let request = pending(c, digest, now)?;
    if c.query_row("SELECT 1 FROM cf_oauth_pending WHERE hash=?1 AND session=?2 AND account=?3 AND generation=?4 AND epoch=?5",
        params![digest,session,a.id,a.generation,a.epoch],|_|Ok(())).optional()?.is_none() {return Err(Error::new("capability_invalid"));}
    Ok(request)
}
fn local_error() -> Result<web::Response> {
    let mut r = response(400, Value::Null)?;
    r.headers
        .insert("content-type".into(), "text/html; charset=utf-8".into());
    r.body=b"<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>Authorization unavailable</title><h1>Authorization unavailable</h1><p>Return to the client and start again.</p></html>".to_vec();
    Ok(r)
}
pub(super) fn unavailable(req: &web::Request) -> Result<web::Response> {
    match form(req.query.as_bytes()).and_then(|p| Authorization::parse(&req.origin, &p)) {
        Ok(request) => redirect(request.callback(&req.origin, "error", "temporarily_unavailable")),
        Err(_) => local_error(),
    }
}
pub(super) fn begin(c: &Connection, req: &web::Request, now: i64) -> Result<web::Response> {
    let p = match form(req.query.as_bytes()) {
        Ok(p) => p,
        Err(_) => return local_error(),
    };
    let approved = p
        .get("client_id")
        .and_then(|id| client(id).ok())
        .filter(|v| p.get("redirect_uri").is_some_and(|r| r == v.redirect));
    let request = match Authorization::parse(&req.origin, &p) {
        Ok(r) if !r.manage => r,
        Ok(r) => return redirect(r.callback(&req.origin, "error", "invalid_scope")),
        Err(e) => {
            return match approved {
                Some(v) => redirect(policy::callback(
                    &req.origin,
                    v.redirect,
                    p.get("state").map(String::as_str),
                    "error",
                    e.code,
                )),
                None => local_error(),
            };
        }
    };
    sweep(c, now)?;
    room(c, "cf_oauth_pending", 10_000, 1)?;
    let handle = files::token();
    let digest = hash(&handle, "internal_error")?;
    c.execute(
        "INSERT INTO cf_oauth_pending(hash,request,expires) VALUES(?1,?2,?3)",
        params![
            digest,
            serde_json::to_string(&request)?,
            plus(now, 600_000)?
        ],
    )?;
    redirect(format!("{}/oauth/consent#request={handle}", req.origin))
}
pub(super) fn handle(
    c: &Connection,
    req: &web::Request,
    body: &[u8],
    user: Option<&authority::Authority>,
    now: i64,
) -> Result<web::Response> {
    if req.path == "/api/me/mcp-grants" && req.method == "GET" {
        let a = user.ok_or(Error::new("authentication_failed"))?;
        session(c, req, a, now)?;
        let mut q=c.prepare("SELECT id,client,write_scope,created,EXISTS(SELECT 1 FROM cf_oauth_management m WHERE m.grant_id=cf_oauth_grants.id) FROM cf_oauth_grants WHERE account=?1 AND generation=?2 AND revoked=0 AND expires>?3 ORDER BY created,id")?;
        let mut rows = q.query(params![a.id, a.generation, now])?;
        let mut grants = Vec::new();
        while let Some(r) = rows.next()? {
            let identity: String = r.get(1)?;
            grants.push(json!({"id":r.get::<_,String>(0)?,"client_name":client(&identity)?.name,"access":policy::access_label(r.get(2)?,r.get(4)?),"created_at":timestamp(r.get(3)?)?}));
        }
        return data(json!({"account_id":a.id,"grants":grants}));
    }
    if req.method != "POST" {
        let mut r = response(405, Value::Null)?;
        r.headers.insert("allow".into(), "POST".into());
        return Ok(r);
    }
    match req.path.as_str() {
        "/api/mcp/authorization/preview" => {
            let input: Read = parse(body)?;
            let digest = hash(&input.request, "capability_invalid")?;
            let request = pending(c, &digest, now)?;
            data(json!({"client_name":client(&request.client)?.name}))
        }
        "/api/mcp/authorization/read" => {
            let input: Read = parse(body)?;
            let digest = hash(&input.request, "capability_invalid")?;
            let a = user.ok_or(Error::new("authentication_failed"))?;
            let s = session(c, req, a, now)?;
            pending(c, &digest, now)?;
            c.execute("UPDATE cf_oauth_pending SET session=?2,account=?3,generation=?4,epoch=?5 WHERE hash=?1 AND session IS NULL AND expires>?6",params![digest,s,a.id,a.generation,a.epoch,now])?;
            let request = bound(c, &digest, &s, a, now)?;
            let identity = client(&request.client)?;
            let username: String =
                c.query_row("SELECT username FROM accounts WHERE id=?1", [&a.id], |r| {
                    r.get(0)
                })?;
            data(
                json!({"account_id":a.id,"username":username,"client_name":identity.name,"redirect_host":url::Url::parse(identity.redirect).map_err(|_|Error::new("storage_unavailable"))?.host_str(),"access_options":policy::access_options(request.write,false)}),
            )
        }
        "/api/mcp/authorization/decide" => {
            prune_credentials(c, now)?;
            let input: Decide = parse(body)?;
            let digest = hash(&input.request, "capability_invalid")?;
            let a = user.ok_or(Error::new("authentication_failed"))?;
            let s = session(c, req, a, now)?;
            let mut request = bound(c, &digest, &s, a, now)?;
            // Management consent records remain supported, but no management
            // actions are enabled here, so no new management approval is offered.
            if input.decision != "deny"
                && input.decision != "read"
                && !(input.decision == "read_write" && request.write)
            {
                return Err(Error::new("invalid_request"));
            }
            let location = if input.decision == "deny" {
                request.callback(&req.origin, "error", "access_denied")
            } else {
                room(c, "cf_oauth_codes", 10_000, 1)?;
                let code = files::token();
                request.write = input.decision == "read_write" || input.decision == "manage";
                request.manage = input.decision == "manage";
                c.execute(
                    "INSERT INTO cf_oauth_codes VALUES(?1,?2,?3,?4,?5,?6,NULL)",
                    params![
                        hash(&code, "internal_error")?,
                        a.id,
                        a.generation,
                        a.epoch,
                        serde_json::to_string(&request)?,
                        plus(now, 60_000)?
                    ],
                )?;
                request.callback(&req.origin, "code", &code)
            };
            c.execute("DELETE FROM cf_oauth_pending WHERE hash=?1", [digest])?;
            data(json!({"redirect_to":location}))
        }
        path => {
            if let Some(id) = path
                .strip_prefix("/api/me/mcp-grants/")
                .and_then(|v| v.strip_suffix("/revoke"))
                .filter(|v| !v.is_empty() && !v.contains('/'))
            {
                let _: Empty = parse(body)?;
                let a = user.ok_or(Error::new("authentication_failed"))?;
                session(c, req, a, now)?;
                revoke_grant(c, id, &a.id)?;
                return data(json!({"account_id":a.id}));
            }
            Err(Error::new("route_not_found"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unsupported_domains_and_duplicate_decisions_are_rejected() {
        for flag in ["allow_review", "allow_media", "allow_backups"] {
            for value in [json!(true), json!("true"), Value::Null, json!(1)] {
                let mut input = json!({"request":"generated","decision":"manage"});
                input[flag] = value;
                assert!(serde_json::from_value::<Decide>(input).is_err());
            }
            let mut input = json!({"request":"generated","decision":"read"});
            input[flag] = json!(false);
            assert!(serde_json::from_value::<Decide>(input).is_ok());
        }
        for input in [
            r#"{"request":"generated","decision":"read","decision":"manage"}"#,
            r#"{"request":"generated","decision":"read","allow_media":false,"allow_media":false}"#,
        ] {
            assert!(serde_json::from_str::<Decide>(input).is_err());
        }
    }
}
