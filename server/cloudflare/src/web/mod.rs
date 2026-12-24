// SPDX-License-Identifier: MIT
//! Browser account authority over U1's metadata. Both entry points require a
//! caller-owned metadata transaction. Commit even Err to persist attempt/clock
//! accounting: mutation savepoints below roll back everything else on failure.
//! Never send a response until metadata and host block publication are durable.
mod accounts;
mod auth;
mod cleanup;
#[cfg(test)]
mod cleanup_regressions;
#[cfg(test)]
mod passkey_tests;
mod passkeys;
#[cfg(test)]
mod tests;
mod wire;

use crate::{Error, Result, authority, credential, files, invalid, passkey::Registration};
pub(crate) use accounts::{empty_collection, summary};
pub(crate) use auth::{
    BrowserAuthority, MALFORMED_NAME, administrator, attempt_identity, attempts, attempts_for,
    authenticate, authorize, identity_key, mirror, recheck, recheck_data, revoke, spends_account,
};
pub(crate) use cleanup::{
    acknowledge_retirement, deletion_pending, deletions_pending, finish_deletions,
    pending_retirements, reconcile_files, register_file, retirement_batch,
};
use passkeys::{ClaimedPasskey, Hashed};
pub(crate) use passkeys::{
    account_route, consume_app_code, install as upgrade_passkeys, live_app_code, passwordless,
    rotate_challenges,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
pub(crate) use wire::{Request, Response, check_request, parse};

const COOKIE: &str = "__Host-meguri-session";
const DAY: i64 = 86_400_000;
const YEAR: i64 = 365 * DAY;

/// Must be called only on creation alongside U1's authority.sql. Never silently
/// repair an unknown/partially initialized schema on ordinary opens.
pub(crate) fn install(db: &Connection) -> Result<()> {
    db.execute_batch(include_str!("schema.sql"))?;
    upgrade_passkeys(db)
}

/// Private host configuration, also called on setup-secret rotation before
/// bootstrap. A rotation after prepare invalidates the outstanding setup proof.
/// The 32 RANDOM BYTES are base64url encoded, not a 32-character password.
pub(crate) fn configure_setup(db: &Connection, setup: &str) -> Result<()> {
    let claimed: bool = db.query_row("SELECT claimed FROM installation WHERE id=1", [], |r| {
        r.get(0)
    })?;
    if !claimed {
        let digest = credential::bearer(setup).map_err(|_| Error::new("admission_closed"))?;
        db.execute(
            "UPDATE web_installation SET setup_digest=?1 WHERE id=1",
            [digest.as_slice()],
        )?;
    }
    Ok(())
}

pub(crate) enum Step {
    Done(Response),
    Pending(Proof),
}
/// Opaque and single-use in the host. Contains password hashes, never plaintext
/// passwords or cookies. Do not serialize, expose, log or clone this value.
pub(crate) struct Proof {
    at: i64,
    operation: Operation,
}
enum Operation {
    Claim {
        site: String,
        kind: &'static str,
        capability: [u8; 32],
        id: String,
        username: String,
        password: String,
        passkey: Option<ClaimedPasskey>,
    },
    Login {
        original: Snapshot,
    },
    Password {
        original: Snapshot,
        actor: BrowserAuthority,
        password: String,
    },
    Reset {
        capability: [u8; 32],
        password: String,
        passkey: Option<ClaimedPasskey>,
    },
    Account {
        actor: BrowserAuthority,
        work: Hashed,
    },
    Recovery {
        original: Snapshot,
        password: String,
        reenable: bool,
    },
    Rejected,
}
struct Snapshot {
    id: String,
    generation: i64,
    epoch: i64,
    password: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Claim {
    token: String,
    username: String,
    password: Option<String>,
    passkey: Option<Registration>,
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
/// A claim chooses exactly one method.
enum Method {
    Password(String),
    Passkey(Registration),
}
fn method(password: Option<String>, passkey: Option<Registration>) -> Result<Method> {
    match (password, passkey) {
        (Some(password), None) => Ok(Method::Password(password)),
        (None, Some(passkey)) => Ok(Method::Passkey(passkey)),
        _ => Err(invalid()),
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

fn add(now: i64, duration: i64) -> Result<i64> {
    now.checked_add(duration)
        .ok_or(Error::new("storage_unavailable"))
}
fn require_transaction(db: &Connection) -> Result<()> {
    if db.is_autocommit() {
        return Err(Error::new("storage_unavailable"));
    }
    let version: i64 =
        db.query_row("SELECT version FROM web_installation WHERE id=1", [], |r| {
            r.get(0)
        })?;
    if version != 1 {
        return Err(Error::new("storage_version"));
    }
    Ok(())
}
fn mutations<T>(db: &Connection, f: impl FnOnce() -> Result<T>) -> Result<T> {
    db.execute_batch("SAVEPOINT web_mutations")?;
    match f() {
        Ok(result) => {
            db.execute_batch("RELEASE web_mutations")?;
            Ok(result)
        }
        Err(error) => {
            db.execute_batch("ROLLBACK TO web_mutations; RELEASE web_mutations")?;
            Err(error)
        }
    }
}
fn origin(db: &Connection) -> Result<String> {
    db.query_row("SELECT origin FROM web_installation WHERE id=1", [], |r| {
        r.get::<_, Option<String>>(0)
    })?
    .ok_or(Error::new("admission_closed"))
}
fn identity(db: &Connection, id: &str) -> Result<Value> {
    db.query_row(
        "SELECT username,administrator FROM accounts WHERE id=?1",
        [id],
        |r| {
            let username: String = r.get(0)?;
            let admin: bool = r.get(1)?;
            Ok(json!({"id":id,"username":username,"role":if admin {"admin"} else {"member"},"study":false}))
        },
    )
    .optional()?
    .ok_or(Error::new("route_not_found"))
}
fn snapshot(db: &Connection, id: &str) -> Result<Snapshot> {
    db.query_row(
        "SELECT id,generation,epoch,password FROM accounts WHERE id=?1",
        [id],
        |r| {
            Ok(Snapshot {
                id: r.get(0)?,
                generation: r.get(1)?,
                epoch: r.get(2)?,
                password: r.get(3)?,
            })
        },
    )
    .optional()?
    .ok_or(Error::new("authentication_failed"))
}
fn unchanged(db: &Connection, original: &Snapshot, usable: bool) -> Result<()> {
    let valid:bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?1 AND generation=?2 AND epoch=?3 AND password=?4 AND (?5=0 OR (enabled=1 AND current<>'' AND NOT EXISTS(SELECT 1 FROM web_passwordless WHERE account=id))))",
        params![original.id,original.generation,original.epoch,original.password,usable], |r|r.get(0))?;
    if !valid {
        return Err(Error::new("authentication_failed"));
    }
    Ok(())
}
/// Checks a setup, invitation or reset link. A reset names its account.
fn open_capability(
    db: &Connection,
    kind: &str,
    token: &str,
    setup: &str,
    now: i64,
) -> Result<([u8; 32], Option<String>)> {
    let digest = credential::bearer(token).map_err(|_| Error::new("capability_invalid"))?;
    if kind != "setup" {
        let capability = accounts::capability(db, &digest, kind, now)?;
        return Ok((digest, capability.target));
    }
    let claimed: bool = db.query_row("SELECT claimed FROM installation WHERE id=1", [], |r| {
        r.get(0)
    })?;
    if claimed {
        return Err(Error::new("capability_invalid"));
    }
    let configured = credential::bearer(setup).map_err(|_| Error::new("admission_closed"))?;
    if !credential::same_digest(&digest, &configured) {
        return Err(Error::new("capability_invalid"));
    }
    Ok((digest, None))
}
fn password_hash(password: &str) -> Result<String> {
    credential::hash_with_salt(password, &files::random::<16>())
}
fn pending(at: i64, operation: Operation) -> Step {
    Step::Pending(Proof { at, operation })
}
fn done(value: Value, created: bool) -> Result<Step> {
    Ok(Step::Done(Response::data(value, created)?))
}

pub(crate) fn prepare(
    db: &Connection,
    req: &Request,
    body: &[u8],
    setup: &str,
    now: i64,
) -> Result<Step> {
    let now = admission(db, req, body, now)?;
    prepare_admitted(db, req, body, setup, now)
}
pub(crate) fn admission(db: &Connection, req: &Request, body: &[u8], now: i64) -> Result<i64> {
    require_transaction(db)?;
    check_request(db, req, body)?;
    authority::serving(db)?;
    let now = authority::clock(db, now)?;
    if let Some(key) = auth::attempt_key(db, req, body, now)? {
        if spends_account(&req.path) && !key.is_empty() {
            attempt_identity(db, &key, now)?;
        } else {
            attempts_for(
                db,
                req.client(),
                if key.is_empty() {
                    None
                } else {
                    Some(key.as_str())
                },
                now,
            )?;
        }
    }
    Ok(now)
}
pub(crate) fn prepare_admitted(
    db: &Connection,
    req: &Request,
    body: &[u8],
    setup: &str,
    now: i64,
) -> Result<Step> {
    mutations(db, || dispatch(db, req, body, setup, now))
}

fn dispatch(db: &Connection, req: &Request, body: &[u8], setup: &str, now: i64) -> Result<Step> {
    authority::serving(db)?;
    if req.method == "GET" && req.path == "/api/status" {
        let claimed: bool =
            db.query_row("SELECT claimed FROM installation WHERE id=1", [], |r| {
                r.get(0)
            })?;
        return done(
            json!({"setup_required":!claimed,"deployment":"cloudflare","passkeys":passkeys::available(req)}),
            false,
        );
    }
    if req.method == "GET" {
        return match req.path.as_str() {
            "/api/me" => Ok(Step::Done(auth::me(db, req, now)?)),
            "/api/me/security" => passkeys::get(db, req, now),
            "/api/admin/accounts" => {
                let a = authenticate(db, req, now)?;
                administrator(db, &a, now)?;
                done(json!({"accounts":accounts::list(db)?}), false)
            }
            _ => Err(Error::new("route_not_found")),
        };
    }
    if req.method != "POST" {
        return Err(Error::new("route_not_found"));
    }
    if req.path.starts_with("/api/me/study/") {
        let actor = auth::authorize(db, req, body, now, false, true)?;
        auth::recheck_data(db, &actor, now)?;
        return Err(Error::new("study_unavailable"));
    }
    if let Some(step) = passkeys::public(db, req, body, setup, now)? {
        return Ok(step);
    }
    if account_route(&req.path) {
        return passkeys::account(db, req, body, now);
    }
    match req.path.as_str() {
        "/api/setup" | "/api/invitations/claim" => {
            let request: Claim = parse(body)?;
            let kind = if req.path == "/api/setup" {
                "setup"
            } else {
                "invite"
            };
            let method = method(request.password, request.passkey)?;
            let (capability, _) = open_capability(db, kind, &request.token, setup, now)?;
            let username = match credential::username(&request.username) {
                Ok(v) => v,
                Err(_) => return Ok(Step::Done(Response::field("username"))),
            };
            if let Method::Password(password) = &method {
                if credential::new_password(password).is_err() {
                    return Ok(Step::Done(Response::field("password")));
                }
            }
            accounts::available_name(db, &username)?;
            let (id, secret, passkey) = match method {
                Method::Password(password) => (files::token(), password, None),
                Method::Passkey(registration) => {
                    let id = registration.account_id.clone().ok_or_else(invalid)?;
                    let passkey = ClaimedPasskey::check(
                        db,
                        req,
                        &registration,
                        kind,
                        &capability,
                        (&id, &username),
                        now,
                    )?;
                    (id, passkey.secret(&request.token), Some(passkey))
                }
            };
            if kind == "setup" {
                configure_setup(db, setup)?;
            }
            let password = password_hash(&secret)?;
            Ok(pending(
                now,
                Operation::Claim {
                    site: req.origin.clone(),
                    kind,
                    capability,
                    id,
                    username,
                    password,
                    passkey,
                },
            ))
        }
        "/api/login" => {
            let request: Login = parse(body)?;
            let username = credential::username(&request.username).ok();
            let id: Option<String> = match username {
                Some(name) => db
                    .query_row(
                        "SELECT id FROM accounts WHERE username=?1 AND enabled=1 AND current<>''",
                        [name],
                        |r| r.get(0),
                    )
                    .optional()?,
                None => None,
            };
            let original = id.as_deref().map(|id| snapshot(db, id)).transpose()?;
            const DUMMY: &str = "$argon2id$v=19$m=19456,t=2,p=1$AAECAwQFBgcICQoLDA0ODw$krbozlfmG/YbBoj1y9KHSlgK7HHNhVNfzFmZ8bEcWH4";
            let hash = original.as_ref().map_or(DUMMY, |v| v.password.as_str());
            let verified =
                request.password.len() <= 1024 && credential::verify(&request.password, hash);
            let operation = match original {
                Some(original) if verified && !passwordless(db, &original.id)? => {
                    Operation::Login { original }
                }
                _ => Operation::Rejected,
            };
            Ok(pending(now, operation))
        }
        "/api/logout" => {
            let _: Empty = parse(body)?;
            Ok(Step::Done(auth::logout(db, req)?))
        }
        "/api/password" => {
            let request: Password = parse(body)?;
            let actor = authenticate(db, req, now)?;
            auth::expected_account(req, &actor, false)?;
            if credential::new_password(&request.new_password).is_err() {
                return Ok(Step::Done(Response::field("new_password")));
            }
            let original = snapshot(db, &actor.id)?;
            if request.current_password.len() > 1024
                || !credential::verify(&request.current_password, &original.password)
                || passwordless(db, &actor.id)?
            {
                return Ok(pending(now, Operation::Rejected));
            }
            let password = password_hash(&request.new_password)?;
            Ok(pending(
                now,
                Operation::Password {
                    original,
                    actor,
                    password,
                },
            ))
        }
        "/api/resets/claim" => {
            let request: Reset = parse(body)?;
            let method = method(request.new_password, request.passkey)?;
            let (capability, target) = open_capability(db, "reset", &request.token, setup, now)?;
            let (secret, passkey) = match method {
                Method::Password(password) => {
                    if credential::new_password(&password).is_err() {
                        return Ok(Step::Done(Response::field("new_password")));
                    }
                    (password, None)
                }
                Method::Passkey(registration) => {
                    if registration.account_id.is_some() {
                        return Err(invalid());
                    }
                    let id = target.ok_or(Error::new("capability_invalid"))?;
                    let username = passkeys::username(db, &id)?;
                    let passkey = ClaimedPasskey::check(
                        db,
                        req,
                        &registration,
                        "reset",
                        &capability,
                        (&id, &username),
                        now,
                    )?;
                    (files::token(), Some(passkey))
                }
            };
            let password = password_hash(&secret)?;
            Ok(pending(
                now,
                Operation::Reset {
                    capability,
                    password,
                    passkey,
                },
            ))
        }
        "/api/admin/invitations" => {
            let _: Empty = parse(body)?;
            let a = authenticate(db, req, now)?;
            administrator(db, &a, now)?;
            done(accounts::link(db, &a, None, now)?, true)
        }
        _ => {
            let Some((id, action)) = req
                .path
                .strip_prefix("/api/admin/accounts/")
                .and_then(|s| s.split_once('/'))
            else {
                return Err(Error::new("route_not_found"));
            };
            if !matches!(action, "reset" | "disable" | "delete" | "reset-data")
                || id.is_empty()
                || action.contains('/')
            {
                return Err(Error::new("route_not_found"));
            }
            let _: Empty = parse(body)?;
            let a = authenticate(db, req, now)?;
            administrator(db, &a, now)?;
            // reset-data belongs to U2b; its dispatcher must run before this one.
            if action == "reset-data" {
                return Err(Error::new("route_not_found"));
            }
            match action {
                "reset" => done(accounts::link(db, &a, Some(id), now)?, true),
                "disable" => {
                    accounts::disable(db, &a, id, now)?;
                    done(Value::Null, false)
                }
                "delete" => {
                    cleanup::delete(db, &a, id, now)?;
                    done(Value::Null, false)
                }
                _ => Err(Error::new("route_not_found")),
            }
        }
    }
}

/// Called only after the actual I/O boundary, never immediately after prepare.
/// Failed finishes leave no account/session/capability mutation behind.
pub(crate) fn finish(db: &Connection, proof: Proof, now: i64) -> Result<Response> {
    require_transaction(db)?;
    let now = authority::clock(db, now)?;
    mutations(db, || {
        if now < proof.at || now.saturating_sub(proof.at) >= crate::LEASE_MS {
            return Err(Error::new("stale_authority"));
        }
        if !matches!(&proof.operation, Operation::Recovery { .. }) {
            authority::serving(db)?;
        }
        match proof.operation {
            Operation::Rejected => Err(Error::new("authentication_failed")),
            Operation::Login { original } => {
                unchanged(db, &original, true)?;
                auth::session(db, &original.id, original.generation, None, now)
            }
            Operation::Claim {
                site,
                kind,
                capability,
                id,
                username,
                password,
                passkey,
            } => {
                if kind == "setup" {
                    let (claimed,configured):(bool,Option<Vec<u8>>) = db.query_row(
                        "SELECT i.claimed,w.setup_digest FROM installation i JOIN web_installation w ON w.id=i.id WHERE i.id=1", [], |r|Ok((r.get(0)?,r.get(1)?)))?;
                    if claimed
                        || !configured
                            .as_ref()
                            .is_some_and(|h| credential::same_digest(h, &capability))
                    {
                        return Err(Error::new("capability_invalid"));
                    }
                } else {
                    accounts::capability(db, &capability, "invite", now)?;
                }
                let pinned: Option<String> =
                    db.query_row("SELECT origin FROM web_installation WHERE id=1", [], |r| {
                        r.get(0)
                    })?;
                if pinned.as_ref().is_some_and(|s| s != &site) {
                    return Err(Error::new("origin_rejected"));
                }
                accounts::available_name(db, &username)?;
                accounts::create(db, &id, &username, &password, kind == "setup", now)?;
                if let Some(passkey) = passkey {
                    passkey.adopt(db, &id, now)?;
                }
                if kind == "setup" {
                    db.execute("UPDATE installation SET claimed=1 WHERE id=1", [])?;
                    db.execute(
                        "UPDATE web_installation SET origin=?1,setup_digest=NULL WHERE id=1",
                        [site],
                    )?;
                } else {
                    db.execute(
                        "UPDATE web_capabilities SET state='consumed' WHERE digest=?1",
                        [capability.as_slice()],
                    )?;
                }
                Response::data(identity(db, &id)?, true)
            }
            Operation::Password {
                original,
                actor,
                password,
            } => {
                recheck(db, &actor, now)?;
                // Sign-in survives data-only epoch changes. Credential/hash and
                // the captured session must still be identical after CPU work.
                let valid:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?1 AND generation=?2 AND password=?3 AND enabled=1 AND current<>'' AND NOT EXISTS(SELECT 1 FROM web_passwordless WHERE account=id))",params![original.id,original.generation,original.password],|r|r.get(0))?;
                if !valid {
                    return Err(Error::new("stale_authority"));
                }
                auth::replace_password(db, &actor.id, &password)?;
                let mut response = Response::data(Value::Null, false)?;
                response.cookie("", 0);
                Ok(response)
            }
            Operation::Account { actor, work } => passkeys::finish(db, actor, work, now),
            Operation::Reset {
                capability,
                password,
                passkey,
            } => {
                let cap = accounts::capability(db, &capability, "reset", now)?;
                let id = cap.target.ok_or(Error::new("capability_invalid"))?;
                if cap.issuer == id {
                    accounts::another_admin(db, &id)?;
                }
                auth::replace_password(db, &id, &password)?;
                passkeys::clear(db, &id)?;
                if let Some(passkey) = passkey {
                    passkey.adopt(db, &id, now)?;
                }
                db.execute(
                    "UPDATE web_capabilities SET state='consumed' WHERE digest=?1",
                    [capability.as_slice()],
                )?;
                Response::data(Value::Null, false)
            }
            Operation::Recovery {
                original,
                password,
                reenable,
            } => {
                unchanged(db, &original, false)?;
                let admin: bool = db.query_row(
                    "SELECT administrator FROM accounts WHERE id=?1 AND current<>''",
                    [&original.id],
                    |r| r.get(0),
                )?;
                if !admin {
                    return Err(Error::new("permission_denied"));
                }
                auth::replace_password(db, &original.id, &password)?;
                passkeys::clear(db, &original.id)?;
                if reenable {
                    db.execute("UPDATE accounts SET enabled=1 WHERE id=?1", [&original.id])?;
                }
                // Closed restore admission is deliberately preserved.
                Response::data(Value::Null, false)
            }
        }
    })
}

/// PRIVATE provider-controlled maintenance invocation only. Never route from
/// HTTP, even with a setup secret. Serialize with publication; no public recovery
/// endpoint, no setup re-opening and no implicit admission reopening.
pub(crate) fn prepare_recovery(
    db: &Connection,
    id: &str,
    password: &str,
    reenable: bool,
    now: i64,
) -> Result<Proof> {
    require_transaction(db)?;
    let now = authority::clock(db, now)?;
    let original = snapshot(db, id)?;
    let admin: bool = db.query_row(
        "SELECT administrator FROM accounts WHERE id=?1 AND current<>''",
        [id],
        |r| r.get(0),
    )?;
    if !admin {
        return Err(Error::new("permission_denied"));
    }
    credential::new_password(password)?;
    let password = password_hash(password)?;
    Ok(Proof {
        at: now,
        operation: Operation::Recovery {
            original,
            password,
            reenable,
        },
    })
}
