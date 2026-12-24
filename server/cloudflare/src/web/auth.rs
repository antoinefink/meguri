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
    pub(super) digest: [u8; 32],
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

/// Signing in is itself a recent verification, by password or this passkey.
pub(super) fn session(
    db: &Connection,
    id: &str,
    generation: i64,
    passkey: Option<&str>,
    now: i64,
) -> Result<Response> {
    db.execute("DELETE FROM web_sessions WHERE expires<=?1 OR (account=?2 AND (generation<>?3 OR revoked=1))", params![now,id,generation])?;
    db.execute(
        "DELETE FROM web_session_proofs WHERE session NOT IN (SELECT digest FROM web_sessions)",
        [],
    )?;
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
    passkeys::prove(db, &digest, passkey, now)?;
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
    passkeys::end_app_code(db, id)
}

pub(super) fn replace_password(db: &Connection, id: &str, password: &str) -> Result<()> {
    db.execute(
        "UPDATE accounts SET password=?1 WHERE id=?2",
        params![password, id],
    )?;
    revoke_everything(db, id)
}
/// Starts a new credential generation, so that work in flight ends as well.
pub(super) fn revoke_everything(db: &Connection, id: &str) -> Result<()> {
    let generation: i64 =
        db.query_row("SELECT generation FROM accounts WHERE id=?1", [id], |r| {
            r.get(0)
        })?;
    let next = generation
        .checked_add(1)
        .ok_or(Error::new("storage_unavailable"))?;
    db.execute(
        "UPDATE accounts SET generation=?1 WHERE id=?2",
        params![next, id],
    )?;
    revoke(db, id)
}

/// Rolling windows reuse the deployed table. Check every pool before adding
/// anything: capacity or identity refusal never leaves a partial client charge.
fn charge(db: &Connection, budgets: &[(String, i64, &str)], now: i64) -> Result<()> {
    db.execute(
        "DELETE FROM web_attempts WHERE at<=?1",
        [now.saturating_sub(300_000)],
    )?;
    for (bucket, max, pool) in budgets {
        let count: i64 = db.query_row(
            "SELECT count(*) FROM web_attempts WHERE bucket=?1",
            [bucket],
            |r| r.get(0),
        )?;
        if count >= *max {
            return Err(Error::new("rate_limited"));
        }
        if count == 0 {
            let entries: i64 = db.query_row(
                "SELECT count(DISTINCT bucket) FROM web_attempts WHERE bucket GLOB ?1",
                [*pool],
                |r| r.get(0),
            )?;
            if entries >= 10_000 {
                return Err(Error::new("rate_limited"));
            }
        }
    }
    for (bucket, _, _) in budgets {
        db.execute(
            "INSERT INTO web_attempts(bucket,at) VALUES(?1,?2)",
            params![bucket, now],
        )?;
    }
    Ok(())
}
/// Sign-in names that cannot be canonical share this key. It is not itself a
/// valid name, so they never spend a real account's budget.
pub(crate) const MALFORMED_NAME: &str = "!malformed";
/// The limiter pool of a key. Signed-in accounts have their own pool, which
/// anonymous names and capabilities cannot fill.
fn pool(key: &str) -> &'static str {
    match key.split(':').next() {
        Some("cap") => "cap:*",
        Some("account") => "account:*",
        _ => "identity:*",
    }
}
pub(crate) fn identity_key(pool: &str, value: &str) -> String {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    format!(
        "{pool}:{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(value.as_bytes()))
    )
}
pub(crate) fn attempt_identity(db: &Connection, key: &str, now: i64) -> Result<()> {
    let pool = pool(key);
    charge(db, &[(key.into(), 10, pool)], now)
}
pub(crate) fn attempts_for(db: &Connection, peer: &str, key: Option<&str>, now: i64) -> Result<()> {
    let mut budgets = vec![
        (
            format!("client:{}", authority::client_key(peer)),
            20,
            "client:*",
        ),
        ("installation".into(), 200, "installation"),
    ];
    if let Some(key) = key {
        budgets.push((key.into(), 10, pool(key)));
    }
    charge(db, &budgets, now)
}
pub(crate) fn attempts(db: &Connection, key: &str, now: i64) -> Result<()> {
    attempts_for(db, "unknown", Some(key), now)
}
/// Routes whose attempts a live session spends from its own account's budget.
pub(crate) fn spends_account(path: &str) -> bool {
    matches!(
        path,
        "/api/password"
            | "/api/me/verify"
            | "/api/me/verify/passkey"
            | "/api/me/password/set"
            | "/api/me/password/remove"
    )
}
pub(super) fn attempt_key(
    db: &Connection,
    req: &Request,
    body: &[u8],
    now: i64,
) -> Result<Option<String>> {
    if req.method != "POST"
        || !(spends_account(&req.path)
            || matches!(
                req.path.as_str(),
                "/api/setup"
                    | "/api/invitations/claim"
                    | "/api/login"
                    | "/api/resets/claim"
                    | "/api/passkeys/claim/options"
                    | "/api/passkeys/login"
            ))
        || req.path.contains("/passkey") && !passkeys::available(req)
    {
        return Ok(None);
    }
    if req.path == "/api/passkeys/login" {
        // The credential names no account until its signature is checked.
        return Ok(Some(String::new()));
    }
    let value = serde_json::from_slice::<Value>(body).ok();
    let value = value.as_ref();
    if spends_account(&req.path) {
        // Only a live session can select the independent signed-in budget.
        return Ok(Some(match authenticate(db, req, now) {
            Ok(a) => identity_key("account", &a.id),
            Err(e) if e.code == "authentication_failed" => String::new(),
            Err(e) => return Err(e),
        }));
    }
    let (pool, key) = if req.path == "/api/login" {
        (
            "identity",
            value
                .and_then(|v| v.get("username"))
                .and_then(Value::as_str)
                .and_then(|v| credential::username(v).ok())
                .unwrap_or_else(|| MALFORMED_NAME.into()),
        )
    } else {
        (
            "cap",
            value
                .and_then(|v| v.get("token"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
        )
    };
    Ok(Some(identity_key(pool, &key)))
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
