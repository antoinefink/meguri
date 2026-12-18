// SPDX-License-Identifier: MIT
use super::*;
pub(super) fn content_type(req: &web::Request) -> Result<()> {
    let v = req
        .headers
        .get("content-type")
        .ok_or(Error::new("unsupported_content_type"))?;
    let mut parts = v.split(';');
    if !parts.next().is_some_and(|p| {
        p.trim()
            .eq_ignore_ascii_case("application/x-www-form-urlencoded")
    }) {
        return Err(Error::new("unsupported_content_type"));
    }
    if let Some(p) = parts.next() {
        let (key, value) = p
            .trim()
            .split_once('=')
            .ok_or(Error::new("unsupported_content_type"))?;
        if !key.trim().eq_ignore_ascii_case("charset")
            || !(value.trim().eq_ignore_ascii_case("utf-8")
                || value.trim().eq_ignore_ascii_case("\"utf-8\""))
        {
            return Err(Error::new("unsupported_content_type"));
        }
    }
    if parts.next().is_some() {
        return Err(Error::new("unsupported_content_type"));
    }
    Ok(())
}
fn pair(
    c: &Connection,
    grant: &str,
    write: bool,
    manage: bool,
    expiry: i64,
    now: i64,
) -> Result<web::Response> {
    room(c, "cf_oauth_tokens", 100_000, 2)?;
    let access = files::token();
    let refresh = files::token();
    let access_expiry = plus(now, 900_000)?.min(expiry);
    for (secret, kind, end) in [
        (&access, "access", access_expiry),
        (&refresh, "refresh", expiry),
    ] {
        c.execute(
            "INSERT INTO cf_oauth_tokens VALUES(?1,?2,?3,?4,0)",
            params![hash(secret, "internal_error")?, grant, kind, end],
        )?;
    }
    response(
        200,
        json!({"access_token":access,"token_type":"Bearer","expires_in":(access_expiry-now)/1000,"refresh_token":refresh,"scope":granted_scopes(write,manage)}),
    )
}
/// Keep replay revocation as Ok(Response); returning Err would undo revocation
/// in the caller's transaction. Other exchange failures undo all token writes.
pub(super) fn exchange(
    c: &Connection,
    origin: &str,
    p: BTreeMap<String, String>,
    now: i64,
) -> Result<web::Response> {
    c.execute_batch("SAVEPOINT cf_oauth_exchange")?;
    let result = inner(c, origin, p, now);
    if result.is_err() {
        c.execute_batch("ROLLBACK TO cf_oauth_exchange")?;
    }
    c.execute_batch("RELEASE cf_oauth_exchange")?;
    result
}
fn inner(
    c: &Connection,
    origin: &str,
    p: BTreeMap<String, String>,
    now: i64,
) -> Result<web::Response> {
    let kind = required(&p, "grant_type")?;
    let target = resource(origin, required(&p, "resource")?)?;
    match kind {
        "authorization_code" => {
            let digest = hash(required(&p, "code")?, "invalid_grant")?;
            let identity = required(&p, "client_id")?;
            client(identity)?;
            let challenge = policy::verifier(required(&p, "code_verifier")?)?;
            let row:Option<(String,i64,i64,String,Option<String>)>=c.query_row("SELECT account,generation,epoch,request,grant_id FROM cf_oauth_codes WHERE hash=?1 AND expires>?2",params![digest,now],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional()?;
            let (id, generation, epoch, serialized, prior) =
                row.ok_or(Error::new("invalid_grant"))?;
            let request: Authorization =
                serde_json::from_str(&serialized).map_err(|_| Error::new("storage_unavailable"))?;
            if identity != request.client
                || target != request.resource
                || !credential::same_digest(challenge.as_bytes(), request.challenge.as_bytes())
                || p.get("redirect_uri")
                    .is_some_and(|v| v != &request.redirect)
            {
                return Err(Error::new("invalid_grant"));
            }
            identity_current(c, &id, generation).map_err(|e| {
                if e.code == "invalid_token" {
                    Error::new("invalid_grant")
                } else {
                    e
                }
            })?;
            if let Some(grant) = prior {
                revoke_grant(c, &grant, &id)?;
                return oauth_error(Error::new("invalid_grant"));
            }
            prune_credentials(c, now)?;
            room(c, "cf_oauth_grants", 10_000, 1)?;
            let grant = files::token();
            let expiry = plus(now, 30 * 86_400_000)?;
            c.execute(
                "INSERT INTO cf_oauth_grants VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,0)",
                params![
                    grant,
                    id,
                    generation,
                    epoch,
                    identity,
                    target,
                    request.write,
                    now,
                    expiry
                ],
            )?;
            if request.manage {
                c.execute(
                    "INSERT INTO cf_oauth_management(grant_id) VALUES(?1)",
                    [&grant],
                )?;
            }
            let r = pair(c, &grant, request.write, request.manage, expiry, now)?;
            c.execute(
                "UPDATE cf_oauth_codes SET grant_id=?2 WHERE hash=?1",
                params![digest, grant],
            )?;
            Ok(r)
        }
        "refresh_token" => {
            let digest = hash(required(&p, "refresh_token")?, "invalid_grant")?;
            let row:Option<(String,String,i64,i64,String,String,bool,i64,bool,bool)>=c.query_row("SELECT g.id,g.account,g.generation,g.epoch,g.client,g.resource,g.write_scope,g.expires,t.consumed,EXISTS(SELECT 1 FROM cf_oauth_management m WHERE m.grant_id=g.id) FROM cf_oauth_tokens t JOIN cf_oauth_grants g ON g.id=t.grant_id WHERE t.hash=?1 AND t.kind='refresh' AND t.expires>?2 AND g.expires>?2 AND g.revoked=0",params![digest,now],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?,r.get(8)?,r.get(9)?))).optional()?;
            let (grant, id, generation, _epoch, identity, bound, write, expiry, consumed, manage) =
                row.ok_or(Error::new("invalid_grant"))?;
            if target != bound || p.get("client_id").is_some_and(|v| v != &identity) {
                return Err(Error::new("invalid_grant"));
            }
            identity_current(c, &id, generation).map_err(|e| {
                if e.code == "invalid_token" {
                    Error::new("invalid_grant")
                } else {
                    e
                }
            })?;
            if consumed {
                revoke_grant(c, &grant, &id)?;
                return oauth_error(Error::new("invalid_grant"));
            }
            if p.get("scope")
                .map(|v| policy::permissions(v))
                .transpose()?
                .is_some_and(|v| v != (write, manage))
            {
                return Err(Error::new("invalid_scope"));
            }
            prune_credentials(c, now)?;
            let r = pair(c, &grant, write, manage, expiry, now)?;
            c.execute(
                "UPDATE cf_oauth_tokens SET consumed=1 WHERE hash=?1",
                [digest],
            )?;
            Ok(r)
        }
        _ => Err(Error::new("unsupported_grant_type")),
    }
}
