// SPDX-License-Identifier: MIT
use super::*;

/// Captured browser authority. Native hostkeys never enter this type. Browser
/// checks intentionally ignore data epoch so data resets preserve sign-in;
/// data publishers must additionally call recheck_data after slow work.
#[derive(Clone)]
pub(crate) struct BrowserAuthority {
    pub id: String,
    pub generation: i64,
    pub epoch: i64,
    digest: [u8; 32],
}

fn checked_time(db: &Connection, now: i64) -> Result<i64> {
    if now < 0 {
        return Err(Error::new("storage_unavailable"));
    }
    let high: i64 = db.query_row("SELECT high_clock FROM installation WHERE id=1", [], |r| {
        r.get(0)
    })?;
    Ok(now.max(high))
}

pub(crate) fn authenticate(db: &Connection, req: &Request, now: i64) -> Result<BrowserAuthority> {
    let now = checked_time(db, now)?;
    authority::serving(db)?;
    let digest =
        credential::bearer(&wire::cookie(req)?).map_err(|_| Error::new("authentication_failed"))?;
    let a = db.query_row(
        "SELECT a.id,a.generation,a.epoch FROM web_sessions s JOIN accounts a ON a.id=s.account AND a.generation=s.generation WHERE s.digest=?1 AND s.revoked=0 AND s.expires>?2 AND a.enabled=1 AND a.current<>''",
        params![digest.as_slice(),now], |r| Ok(BrowserAuthority {
            id:r.get(0)?, generation:r.get(1)?, epoch:r.get(2)?, digest,
        })).optional()?.ok_or(Error::new("authentication_failed"))?;
    Ok(a)
}

pub(crate) fn recheck(db: &Connection, a: &BrowserAuthority, now: i64) -> Result<()> {
    let now = checked_time(db, now)?;
    authority::serving(db)?;
    let valid: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM web_sessions s JOIN accounts a ON a.id=s.account AND a.generation=s.generation WHERE s.digest=?1 AND a.id=?2 AND a.generation=?3 AND s.expires>?4 AND s.revoked=0 AND a.enabled=1 AND a.current<>'')",
        params![a.digest.as_slice(),a.id,a.generation,now], |r|r.get(0))?;
    if !valid {
        return Err(Error::new("stale_authority"));
    }
    Ok(())
}

pub(crate) fn recheck_data(db: &Connection, a: &BrowserAuthority, now: i64) -> Result<()> {
    recheck(db, a, now)?;
    let epoch: i64 = db.query_row("SELECT epoch FROM accounts WHERE id=?1", [&a.id], |r| {
        r.get(0)
    })?;
    if epoch != a.epoch {
        return Err(Error::new("stale_authority"));
    }
    Ok(())
}

pub(crate) fn administrator(db: &Connection, a: &BrowserAuthority, now: i64) -> Result<()> {
    recheck(db, a, now)?;
    let admin: bool = db.query_row(
        "SELECT administrator FROM accounts WHERE id=?1",
        [&a.id],
        |r| r.get(0),
    )?;
    if !admin {
        return Err(Error::new("permission_denied"));
    }
    Ok(())
}

pub(crate) fn expected_account(req: &Request, a: &BrowserAuthority, required: bool) -> Result<()> {
    match req.headers.get("x-meguri-expected-account") {
        None if required => Err(invalid()),
        None => Ok(()),
        Some(value) => {
            credential::bearer(value).map_err(|_| invalid())?;
            if value != &a.id {
                return Err(Error::new("stale_authority"));
            }
            Ok(())
        }
    }
}

/// Common entry point for U2b and session-authorized U2c routes. Retain the
/// returned original authority across host I/O, then recheck in their final tx.
pub(crate) fn authorize(
    db: &Connection,
    req: &Request,
    body: &[u8],
    now: i64,
    admin: bool,
    expected_required: bool,
) -> Result<BrowserAuthority> {
    require_transaction(db)?;
    wire::check_request(db, req, body)?;
    let now = authority::clock(db, now)?;
    let a = authenticate(db, req, now)?;
    if admin {
        administrator(db, &a, now)?;
    }
    expected_account(req, &a, expected_required)?;
    Ok(a)
}

pub(super) fn session(db: &Connection, id: &str, generation: i64, now: i64) -> Result<Response> {
    db.execute("DELETE FROM web_sessions WHERE expires<=?1 OR (account=?2 AND (generation<>?3 OR revoked=1))", params![now,id,generation])?;
    let count: i64 = db.query_row(
        "SELECT count(*) FROM web_sessions WHERE account=?1 AND generation=?2 AND revoked=0",
        params![id, generation],
        |r| r.get(0),
    )?;
    if count >= 64 {
        return Err(Error::new("rate_limited"));
    }
    let token = files::token();
    let digest = credential::bearer(&token)?;
    let expires = add(now, YEAR)?;
    db.execute(
        "INSERT INTO web_sessions VALUES(?1,?2,?3,?4,?5,0)",
        params![digest.as_slice(), id, generation, expires, now],
    )?;
    let mut response = Response::data(identity(db, id)?, false)?;
    response.cookie(&token, YEAR / 1000);
    Ok(response)
}

pub(super) fn me(db: &Connection, req: &Request, now: i64) -> Result<Response> {
    let a = authenticate(db, req, now)?;
    let (mut expires, renewed): (i64, i64) = db.query_row(
        "SELECT expires,renewed FROM web_sessions WHERE digest=?1",
        [a.digest.as_slice()],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if now.saturating_sub(renewed) >= DAY || expires.saturating_sub(now) <= YEAR - DAY {
        recheck(db, &a, now)?;
        expires = add(now, YEAR)?;
        db.execute(
            "UPDATE web_sessions SET expires=?2,renewed=?3 WHERE digest=?1",
            params![a.digest.as_slice(), expires, now],
        )?;
    }
    let mut value = identity(db, &a.id)?;
    value["server_url"] = Value::String(format!("{}/", origin(db)?));
    let mut response = Response::data(value, false)?;
    response.cookie(&wire::cookie(req)?, expires.saturating_sub(now) / 1000);
    Ok(response)
}

pub(super) fn logout(db: &Connection, req: &Request) -> Result<Response> {
    let digest =
        credential::bearer(&wire::cookie(req)?).map_err(|_| Error::new("authentication_failed"))?;
    crate::oauth::forget_session(db, &format!("{COOKIE}={}", wire::cookie(req)?))?;
    let changed = db.execute(
        "UPDATE web_sessions SET revoked=1 WHERE digest=?1",
        [digest.as_slice()],
    )?;
    if changed == 0 {
        return Err(Error::new("authentication_failed"));
    }
    let mut response = Response::data(Value::Null, false)?;
    response.cookie("", 0);
    Ok(response)
}

/// Account generation is also U2c's mandatory durable grant revocation fence.
/// Grants/tickets must compare it; merely deleting token rows is insufficient.
pub(crate) fn revoke(db: &Connection, id: &str) -> Result<()> {
    db.execute("UPDATE web_sessions SET revoked=1 WHERE account=?1", [id])?;
    db.execute("DELETE FROM hostkeys WHERE account=?1", [id])?;
    db.execute(
        "UPDATE web_capabilities SET state='revoked' WHERE issuer=?1 OR target=?1",
        [id],
    )?;
    crate::oauth::revoke_account(db, id)?;
    Ok(())
}

pub(super) fn replace_password(db: &Connection, id: &str, password: &str) -> Result<()> {
    let generation: i64 =
        db.query_row("SELECT generation FROM accounts WHERE id=?1", [id], |r| {
            r.get(0)
        })?;
    let next = generation
        .checked_add(1)
        .ok_or(Error::new("storage_unavailable"))?;
    db.execute(
        "UPDATE accounts SET password=?1,generation=?2 WHERE id=?3",
        params![password, next, id],
    )?;
    revoke(db, id)
}

/// No request-header-derived peer identity exists in the U1 host contract. Use
/// an installation-wide bucket as a conservative bound of 20/5m, plus 10/5m per
/// canonical identity/digested capability. The host may add a trusted peer limit,
/// but must never replace this with a client-supplied forwarding-header key.
/// Called outside the mutation savepoint: callers commit these even on failure.
pub(crate) fn attempts(db: &Connection, key: &str, now: i64) -> Result<()> {
    db.execute(
        "DELETE FROM web_attempts WHERE at<=?1",
        [now.saturating_sub(300_000)],
    )?;
    let entries: i64 =
        db.query_row("SELECT count(DISTINCT bucket) FROM web_attempts", [], |r| {
            r.get(0)
        })?;
    for (bucket, max) in [("installation".to_owned(), 20), (key.to_owned(), 10)] {
        let count: i64 = db.query_row(
            "SELECT count(*) FROM web_attempts WHERE bucket=?1",
            [&bucket],
            |r| r.get(0),
        )?;
        if count >= max || (count == 0 && entries >= 9_999) {
            return Err(Error::new("rate_limited"));
        }
    }
    db.execute(
        "INSERT INTO web_attempts(bucket,at) VALUES('installation',?1)",
        [now],
    )?;
    db.execute(
        "INSERT INTO web_attempts(bucket,at) VALUES(?1,?2)",
        params![key, now],
    )?;
    Ok(())
}

pub(super) fn attempt_key(db: &Connection, req: &Request, body: &[u8]) -> Result<Option<String>> {
    if !matches!(
        req.path.as_str(),
        "/api/setup"
            | "/api/invitations/claim"
            | "/api/login"
            | "/api/password"
            | "/api/resets/claim"
    ) || req.method != "POST"
    {
        return Ok(None);
    }
    let value = serde_json::from_slice::<Value>(body).ok();
    let value = value.as_ref();
    let key = if req.path == "/api/login" {
        value
            .and_then(|v| v.get("username"))
            .and_then(Value::as_str)
            .and_then(|v| credential::username(v).ok())
            .unwrap_or_else(|| "invalid".into())
    } else if req.path == "/api/password" {
        let digest = wire::cookie(req)
            .ok()
            .and_then(|v| credential::bearer(&v).ok());
        match digest {
            Some(digest) => db.query_row("SELECT a.username FROM web_sessions s JOIN accounts a ON a.id=s.account WHERE s.digest=?1",
                [digest.as_slice()], |r|r.get::<_,String>(0)).optional()?.unwrap_or_else(|| "invalid".into()),
            None => "invalid".into(),
        }
    } else {
        value
            .and_then(|v| v.get("token"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    };
    use base64::Engine;
    use sha2::{Digest, Sha256};
    Ok(Some(format!(
        "identity:{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(key.as_bytes()))
    )))
}

/// Canonical browser credential for OAuth, derived only after session validation.
pub(crate) fn mirror(db: &Connection, req: &mut Request, now: i64) -> Result<BrowserAuthority> {
    let a = authenticate(db, req, now)?;
    let canonical = format!("{COOKIE}={}", wire::cookie(req)?);
    let expires: i64 = db.query_row(
        "SELECT expires FROM web_sessions WHERE digest=?1",
        [a.digest.as_slice()],
        |r| r.get(0),
    )?;
    let native = crate::service::account(db, &a.id)?;
    crate::oauth::track_session(db, &native, &canonical, expires, now)?;
    req.headers.insert("cookie".into(), canonical);
    Ok(a)
}
