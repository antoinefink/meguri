// SPDX-License-Identifier: MIT
//! Sign-in methods beside the password (meguri-sync-web W13). The shared
//! passkey policy works in seconds and this database in milliseconds.
use super::*;
use crate::{
    passkey::{
        self, APP_CODE_SECONDS, Assertion, Challenge, Expected, MAX_PASSKEYS, NewPasskey, Purpose,
        RP_NAME, Registration, StoredPasskey, VERIFIED_SECONDS,
    },
    timestamp,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};

pub(crate) fn install(db: &Connection) -> Result<()> {
    db.execute_batch(include_str!("passkeys.sql"))?;
    rotate_challenges(db)
}
/// Ends every open ceremony, which makes forgetting the accepted ones safe.
pub(crate) fn rotate_challenges(db: &Connection) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO web_challenge_key VALUES(1,?1)",
        [files::random::<32>().as_slice()],
    )?;
    db.execute("DELETE FROM web_used_challenges", [])?;
    Ok(())
}

pub(crate) fn available(req: &Request) -> bool {
    passkey::rp_id(&req.origin).is_some()
}
fn rp_id(req: &Request) -> Result<&str> {
    passkey::rp_id(&req.origin).ok_or(Error::new("route_not_found"))
}
fn challenge_key(db: &Connection) -> Result<[u8; 32]> {
    Ok(
        db.query_row("SELECT key FROM web_challenge_key WHERE id=1", [], |r| {
            r.get(0)
        })?,
    )
}
fn issue(db: &Connection, now: i64, purpose: &Purpose) -> Result<String> {
    let key = challenge_key(db)?;
    Ok(passkey::challenge(
        &key,
        files::random(),
        now / 1000,
        purpose,
    ))
}
/// Call in the transaction that commits what the ceremony authorizes. Signing
/// in and verifying spend an attempt budget; `adding` bounds the account
/// instead, so that no member can fill the shared record.
fn accept(
    db: &Connection,
    challenge: &Challenge,
    adding: Option<&str>,
    failure: &'static str,
    now: i64,
) -> Result<()> {
    db.execute("DELETE FROM web_used_challenges WHERE expires<=?1", [now])?;
    let expires = challenge.expires.saturating_mul(1000);
    let used: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM web_used_challenges WHERE nonce=?1)",
        [challenge.nonce.as_slice()],
        |r| r.get(0),
    )?;
    if expires <= now || used {
        return Err(Error::new(failure));
    }
    let (open, added): (i64, i64) = db.query_row(
        "SELECT count(*),count(*) FILTER(WHERE adding=?1) FROM web_used_challenges",
        [adding],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if open >= 10_000 || added >= 50 {
        return Err(Error::new("rate_limited"));
    }
    db.execute(
        "INSERT INTO web_used_challenges VALUES(?1,?2,?3)",
        params![challenge.nonce.as_slice(), expires, adding],
    )?;
    Ok(())
}

pub(crate) fn passwordless(db: &Connection, account: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM web_passwordless WHERE account=?1)",
        [account],
        |r| r.get(0),
    )?)
}
/// Forgets every passkey, and that the account had no password.
pub(super) fn clear(db: &Connection, account: &str) -> Result<()> {
    db.execute("DELETE FROM web_passkeys WHERE account=?1", [account])?;
    db.execute("DELETE FROM web_passwordless WHERE account=?1", [account])?;
    Ok(())
}
pub(super) fn end_app_code(db: &Connection, account: &str) -> Result<()> {
    db.execute("DELETE FROM web_app_codes WHERE account=?1", [account])?;
    Ok(())
}
/// The digest of a typed app sign-in code that is live for this account.
/// Nothing is consumed: `consume_app_code` decides.
pub(crate) fn live_app_code(
    db: &Connection,
    account: &str,
    generation: i64,
    typed: &str,
    now: i64,
) -> Result<Option<[u8; 32]>> {
    let Some(digest) = passkey::app_code_digest(typed) else {
        return Ok(None);
    };
    let stored: Option<Vec<u8>> = db
        .query_row(
            "SELECT digest FROM web_app_codes WHERE account=?1 AND generation=?2 AND expires>?3",
            params![account, generation, now],
            |r| r.get(0),
        )
        .optional()?;
    Ok(stored
        .is_some_and(|stored| credential::same_digest(&stored, &digest))
        .then_some(digest))
}
/// Call last in the transaction that issues the hostkey.
pub(crate) fn consume_app_code(
    db: &Connection,
    account: &str,
    generation: i64,
    digest: &[u8; 32],
    now: i64,
) -> Result<()> {
    let consumed = db.execute(
        "DELETE FROM web_app_codes WHERE account=?1 AND generation=?2 AND digest=?3 AND expires>?4",
        params![account, generation, digest.as_slice(), now],
    )?;
    if consumed != 1 {
        return Err(Error::new("authentication_failed"));
    }
    Ok(())
}

/// Records that the session's holder just proved a password or a passkey. The
/// first proof is the sign-in itself.
pub(super) fn prove(
    db: &Connection,
    session: &[u8; 32],
    passkey: Option<&str>,
    now: i64,
) -> Result<i64> {
    db.execute(
        "INSERT INTO web_session_proofs VALUES(?1,?2,?3,?3) ON CONFLICT(session) DO UPDATE SET verified=excluded.verified,verified_with=excluded.verified_with",
        params![session.as_slice(), now, passkey],
    )?;
    add(now, VERIFIED_SECONDS * 1000)
}
fn verified_until(db: &Connection, session: &[u8; 32], now: i64) -> Result<Option<i64>> {
    let verified: Option<i64> = db
        .query_row(
            "SELECT verified FROM web_session_proofs WHERE session=?1",
            [session.as_slice()],
            |r| r.get(0),
        )
        .optional()?;
    Ok(verified
        .map(|at| at.saturating_add(VERIFIED_SECONDS * 1000))
        .filter(|until| *until > now))
}
/// Here `authentication_failed` always means that the session has ended.
fn live(db: &Connection, actor: &BrowserAuthority, now: i64) -> Result<()> {
    recheck(db, actor, now).map_err(|e| match e.code {
        "stale_authority" => Error::new("authentication_failed"),
        _ => e,
    })
}
fn verified(db: &Connection, actor: &BrowserAuthority, now: i64) -> Result<()> {
    live(db, actor, now)?;
    verified_until(db, &actor.digest, now)?.ok_or(Error::new("verification_required"))?;
    Ok(())
}

fn count(db: &Connection, account: &str) -> Result<i64> {
    Ok(db.query_row(
        "SELECT count(*) FROM web_passkeys WHERE account=?1",
        [account],
        |r| r.get(0),
    )?)
}
/// Another passkey that works at this address. One made for a former host name
/// is no way in.
fn usable(
    db: &Connection,
    account: &str,
    rp_id: Option<&str>,
    except: Option<&str>,
) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM web_passkeys WHERE account=?1 AND rp_id=?2 AND id IS NOT ?3)",
        params![account, rp_id, except],
        |r| r.get(0),
    )?)
}
fn insert(
    db: &Connection,
    account: &str,
    rp_id: &str,
    new: &NewPasskey,
    now: i64,
) -> Result<String> {
    let taken: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM web_passkeys WHERE credential=?1)",
        [&new.credential],
        |r| r.get(0),
    )?;
    if taken {
        return Err(Error::new("passkey_exists"));
    }
    if count(db, account)? >= MAX_PASSKEYS {
        return Err(Error::new("passkey_limit"));
    }
    let id = files::token();
    db.execute(
        "INSERT INTO web_passkeys VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,NULL)",
        params![
            id,
            account,
            rp_id,
            new.credential,
            new.key.as_slice(),
            new.counter,
            new.eligible,
            new.transports,
            new.name,
            now
        ],
    )?;
    Ok(id)
}
fn list(
    db: &Connection,
    account: &str,
    rp_id: Option<&str>,
    id: Option<&str>,
) -> Result<Vec<Value>> {
    let mut q = db.prepare(
        "SELECT id,name,created,used,eligible,rp_id IS ?3 FROM web_passkeys WHERE account=?1 AND (?2 IS NULL OR id=?2) ORDER BY created,rowid",
    )?;
    let mut rows = q.query(params![account, id, rp_id])?;
    let mut found = Vec::new();
    while let Some(r) = rows.next()? {
        let used: Option<i64> = r.get(3)?;
        found.push(json!({
            "id": r.get::<_, String>(0)?,
            "name": r.get::<_, String>(1)?,
            "created_at": timestamp(r.get(2)?)?,
            "last_used_at": used.map(timestamp).transpose()?,
            "synced": r.get::<_, bool>(4)?,
            // False when it was made for a former host name.
            "usable": r.get::<_, bool>(5)?,
        }));
    }
    Ok(found)
}
/// Unknown and foreign IDs are the same.
fn one(db: &Connection, account: &str, rp_id: &str, id: &str) -> Result<Value> {
    list(db, account, Some(rp_id), Some(id))?
        .pop()
        .ok_or(Error::new("route_not_found"))
}
/// Credential hints for the browser's own chooser.
fn hints(db: &Connection, account: &str) -> Result<Vec<Value>> {
    let mut q = db.prepare(
        "SELECT credential,transports FROM web_passkeys WHERE account=?1 ORDER BY created,rowid",
    )?;
    Ok(q.query_map([account], |r| {
        let (credential, transports): (Vec<u8>, String) = (r.get(0)?, r.get(1)?);
        Ok(json!({
            "id": URL_SAFE_NO_PAD.encode(credential),
            "transports": passkey::transport_list(&transports),
        }))
    })?
    .collect::<rusqlite::Result<_>>()?)
}

/// A checked registration on its way into the transaction that accepts it.
pub(super) struct ClaimedPasskey {
    passkey: NewPasskey,
    rp_id: String,
    challenge: Challenge,
}
impl ClaimedPasskey {
    /// `account` is `(id, username)`.
    pub fn check(
        db: &Connection,
        req: &Request,
        registration: &Registration,
        kind: &str,
        capability: &[u8; 32],
        (account, username): (&str, &str),
        now: i64,
    ) -> Result<Self> {
        // Without a host name there is no passkey that could be valid.
        let rp_id = passkey::rp_id(&req.origin).ok_or(Error::new("passkey_invalid"))?;
        Ok(Self {
            passkey: registration.credential(&req.origin)?,
            rp_id: rp_id.into(),
            challenge: registration.verify(&Expected {
                origin: &req.origin,
                key: &challenge_key(db)?,
                now: now / 1000,
                purpose: Purpose::Claim {
                    kind,
                    capability,
                    username,
                    account,
                },
            })?,
        })
    }
    pub fn secret(&self, token: &str) -> String {
        passkey::claim_secret(token, &self.passkey)
    }
    /// Makes this passkey the account's only method; the caller has stored the
    /// hash of a secret that is not a password.
    pub fn adopt(&self, db: &Connection, account: &str, now: i64) -> Result<()> {
        insert(db, account, &self.rp_id, &self.passkey, now)?;
        db.execute("INSERT INTO web_passwordless VALUES(?1)", [account])?;
        accept(db, &self.challenge, None, "passkey_invalid", now)
    }
}

/// The session of the account that the page shows, when it says which.
fn displayed(db: &Connection, req: &Request, now: i64) -> Result<BrowserAuthority> {
    let actor = authenticate(db, req, now)?;
    auth::expected_account(req, &actor, false)?;
    Ok(actor)
}
fn verification(actor: &BrowserAuthority) -> Purpose<'_> {
    Purpose::Verify {
        account: &actor.id,
        generation: actor.generation,
        session: &actor.digest,
    }
}
fn registration(actor: &BrowserAuthority) -> Purpose<'_> {
    Purpose::Register {
        account: &actor.id,
        generation: actor.generation,
        session: &actor.digest,
    }
}
/// Checks and accepts an assertion, by this account when one is given, and
/// returns the passkey's ID and account.
fn assert(
    db: &Connection,
    req: &Request,
    assertion: &Assertion,
    purpose: Purpose,
    account: Option<&str>,
    now: i64,
) -> Result<(String, String)> {
    let (id, stored) = db
        .query_row(
            "SELECT id,account,public_key,counter,eligible FROM web_passkeys WHERE credential=?1",
            [assertion.credential()?],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    StoredPasskey {
                        account: r.get(1)?,
                        key: r.get(2)?,
                        counter: r.get(3)?,
                        eligible: r.get(4)?,
                    },
                ))
            },
        )
        .optional()?
        .filter(|(_, stored)| account.is_none_or(|account| account == stored.account))
        .ok_or(Error::new("authentication_failed"))?;
    let (challenge, counter) = assertion.verify(
        &Expected {
            origin: &req.origin,
            key: &challenge_key(db)?,
            now: now / 1000,
            purpose,
        },
        &stored,
    )?;
    accept(db, &challenge, None, "authentication_failed", now)?;
    db.execute(
        "UPDATE web_passkeys SET counter=?2,used=?3 WHERE id=?1",
        params![id, counter, now],
    )?;
    Ok((id, stored.account))
}

/// Work that crosses the host I/O boundary after password hashing.
pub(super) enum Hashed {
    Verify { original: Snapshot, matched: bool },
    Set { password: String },
    Remove { site: String, password: String },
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

fn passkey_action(path: &str) -> Option<(&str, &str)> {
    path.strip_prefix("/api/me/passkeys/")?
        .split_once('/')
        .filter(|(id, action)| !id.is_empty() && matches!(*action, "rename" | "remove"))
}
/// Routes of this module that act for the current browser session.
pub(crate) fn account_route(path: &str) -> bool {
    matches!(
        path,
        "/api/me/security"
            | "/api/me/verify"
            | "/api/me/verify/passkey/options"
            | "/api/me/verify/passkey"
            | "/api/me/passkeys/options"
            | "/api/me/passkeys"
            | "/api/me/password/set"
            | "/api/me/password/remove"
            | "/api/me/app-code"
            | "/api/me/sign-out-everywhere"
    ) || passkey_action(path).is_some()
}

pub(super) fn get(db: &Connection, req: &Request, now: i64) -> Result<Step> {
    let actor = displayed(db, req, now)?;
    done(
        json!({
            "account_id": actor.id,
            "password": !passwordless(db, &actor.id)?,
            "passkeys": list(db, &actor.id, passkey::rp_id(&req.origin), None)?,
            "verified_until": verified_until(db, &actor.digest, now)?.map(timestamp).transpose()?,
        }),
        false,
    )
}

/// The public endpoints. None when the path belongs to another module.
pub(super) fn public(
    db: &Connection,
    req: &Request,
    body: &[u8],
    setup: &str,
    now: i64,
) -> Result<Option<Step>> {
    let step = match req.path.as_str() {
        "/api/passkeys/claim/options" => claim_options(db, req, parse(body)?, setup, now)?,
        "/api/passkeys/login/options" => {
            let _: Empty = parse(body)?;
            done(
                json!({"rp_id":rp_id(req)?,"challenge":issue(db, now, &Purpose::Login)?}),
                false,
            )?
        }
        "/api/passkeys/login" => {
            let assertion: Assertion = parse(body)?;
            rp_id(req)?;
            let (passkey, account) = assert(db, req, &assertion, Purpose::Login, None, now)?;
            let generation: Option<i64> = db
                .query_row(
                    "SELECT generation FROM accounts WHERE id=?1 AND enabled=1 AND current<>''",
                    [&account],
                    |r| r.get(0),
                )
                .optional()?;
            let generation = generation.ok_or(Error::new("authentication_failed"))?;
            Step::Done(auth::session(
                db,
                &account,
                generation,
                Some(&passkey),
                now,
            )?)
        }
        _ => return Ok(None),
    };
    Ok(Some(step))
}
fn claim_options(
    db: &Connection,
    req: &Request,
    request: ClaimOptions,
    setup: &str,
    now: i64,
) -> Result<Step> {
    let rp_id = rp_id(req)?;
    let kind = match (request.kind.as_str(), &request.username) {
        ("setup", Some(_)) => "setup",
        ("invite", Some(_)) => "invite",
        ("reset", None) => "reset",
        _ => return Err(invalid()),
    };
    let (capability, target) = open_capability(db, kind, &request.token, setup, now)?;
    let (account, username) = match (&request.username, target) {
        (None, Some(target)) => {
            let username = username(db, &target)?;
            (target, username)
        }
        (Some(name), _) => {
            let username = credential::username(name).map_err(|_| Error::field("username"))?;
            accounts::available_name(db, &username)?;
            (files::token(), username)
        }
        _ => return Err(Error::new("capability_invalid")),
    };
    let challenge = issue(
        db,
        now,
        &Purpose::Claim {
            kind,
            capability: &capability,
            username: &username,
            account: &account,
        },
    )?;
    // A reset replaces every passkey, so none of them is excluded.
    done(
        creation(challenge, rp_id, &account, &username, vec![]),
        false,
    )
}
fn creation(
    challenge: String,
    rp_id: &str,
    account: &str,
    username: &str,
    exclude: Vec<Value>,
) -> Value {
    json!({"challenge":challenge,"rp_id":rp_id,"rp_name":RP_NAME,"user_id":account,"username":username,"exclude":exclude})
}
pub(super) fn username(db: &Connection, account: &str) -> Result<String> {
    Ok(db.query_row(
        "SELECT username FROM accounts WHERE id=?1",
        [account],
        |r| r.get(0),
    )?)
}

/// The signed-in POST routes of `account_route`.
pub(super) fn account(db: &Connection, req: &Request, body: &[u8], now: i64) -> Result<Step> {
    if let Some((id, action)) = passkey_action(&req.path) {
        return if action == "rename" {
            let request: Rename = parse(body)?;
            rename(db, req, id, &request.name, now)
        } else {
            let _: Empty = parse(body)?;
            remove(db, req, id, now)
        };
    }
    match req.path.as_str() {
        "/api/me/verify" => {
            let request: Verify = parse(body)?;
            let actor = displayed(db, req, now)?;
            let original = snapshot(db, &actor.id)?;
            let matched = request.password.len() <= 1024
                && credential::verify(&request.password, &original.password);
            hashed(now, actor, Hashed::Verify { original, matched })
        }
        "/api/me/verify/passkey/options" => {
            let _: Empty = parse(body)?;
            let actor = displayed(db, req, now)?;
            done(
                json!({
                    "rp_id": rp_id(req)?,
                    "challenge": issue(db, now, &verification(&actor))?,
                    "allow": hints(db, &actor.id)?,
                }),
                false,
            )
        }
        "/api/me/verify/passkey" => {
            let assertion: Assertion = parse(body)?;
            let actor = displayed(db, req, now)?;
            rp_id(req)?;
            let (passkey, _) = assert(
                db,
                req,
                &assertion,
                verification(&actor),
                Some(&actor.id),
                now,
            )
            .map_err(|e| match e.code {
                // The session is fine; only the proof was refused.
                "authentication_failed" => Error::new("proof_rejected"),
                _ => e,
            })?;
            proved(prove(db, &actor.digest, Some(&passkey), now)?).map(Step::Done)
        }
        "/api/me/passkeys/options" => {
            let _: Empty = parse(body)?;
            let actor = displayed(db, req, now)?;
            let rp_id = rp_id(req)?;
            verified(db, &actor, now)?;
            let exclude = hints(db, &actor.id)?;
            if exclude.len() as i64 >= MAX_PASSKEYS {
                return Err(Error::new("passkey_limit"));
            }
            let challenge = issue(db, now, &registration(&actor))?;
            let username = username(db, &actor.id)?;
            done(
                creation(challenge, rp_id, &actor.id, &username, exclude),
                false,
            )
        }
        "/api/me/passkeys" => {
            let request: Registration = parse(body)?;
            let actor = displayed(db, req, now)?;
            let rp_id = rp_id(req)?;
            if request.account_id.is_some() {
                return Err(invalid());
            }
            let new = request.credential(&req.origin)?;
            let challenge = request.verify(&Expected {
                origin: &req.origin,
                key: &challenge_key(db)?,
                now: now / 1000,
                purpose: registration(&actor),
            })?;
            verified(db, &actor, now)?;
            let id = insert(db, &actor.id, rp_id, &new, now)?;
            accept(db, &challenge, Some(&actor.id), "passkey_invalid", now)?;
            done(one(db, &actor.id, rp_id, &id)?, true)
        }
        "/api/me/password/set" => {
            let request: SetPassword = parse(body)?;
            let actor = displayed(db, req, now)?;
            credential::new_password(&request.new_password)
                .map_err(|_| Error::field("new_password"))?;
            may_set(db, &actor, now)?;
            let password = password_hash(&request.new_password)?;
            hashed(now, actor, Hashed::Set { password })
        }
        "/api/me/password/remove" => {
            let _: Empty = parse(body)?;
            let actor = displayed(db, req, now)?;
            may_remove(db, &actor, passkey::rp_id(&req.origin), now)?;
            let password = password_hash(&files::token())?;
            let site = req.origin.clone();
            hashed(now, actor, Hashed::Remove { site, password })
        }
        "/api/me/sign-out-everywhere" => {
            let _: Empty = parse(body)?;
            let actor = displayed(db, req, now)?;
            verified(db, &actor, now)?;
            auth::revoke_everything(db, &actor.id)?;
            let mut response = Response::data(Value::Null, false)?;
            response.cookie("", 0);
            Ok(Step::Done(response))
        }
        "/api/me/app-code" => {
            let _: Empty = parse(body)?;
            let actor = displayed(db, req, now)?;
            verified(db, &actor, now)?;
            let code = passkey::app_code(&files::random());
            let digest =
                passkey::app_code_digest(&code).ok_or(Error::new("storage_unavailable"))?;
            let expires = add(now, APP_CODE_SECONDS * 1000)?;
            db.execute(
                "INSERT OR REPLACE INTO web_app_codes VALUES(?1,?2,?3,?4)",
                params![actor.id, digest.as_slice(), actor.generation, expires],
            )?;
            done(json!({"code":code,"expires_at":timestamp(expires)?}), true)
        }
        _ => Err(Error::new("route_not_found")),
    }
}
fn rename(db: &Connection, req: &Request, id: &str, name: &str, now: i64) -> Result<Step> {
    let actor = displayed(db, req, now)?;
    let rp_id = rp_id(req)?;
    let name = passkey::passkey_name(name)?;
    db.execute(
        "UPDATE web_passkeys SET name=?3 WHERE id=?1 AND account=?2",
        params![id, actor.id, name],
    )?;
    done(one(db, &actor.id, rp_id, id)?, false)
}
fn remove(db: &Connection, req: &Request, id: &str, now: i64) -> Result<Step> {
    let actor = displayed(db, req, now)?;
    let rp_id = rp_id(req)?;
    verified(db, &actor, now)?;
    one(db, &actor.id, rp_id, id)?;
    if passwordless(db, &actor.id)? && !usable(db, &actor.id, Some(rp_id), Some(id))? {
        return Err(Error::new("last_sign_in_method"));
    }
    db.execute("DELETE FROM web_passkeys WHERE id=?1", [id])?;
    db.execute(
        "UPDATE web_sessions SET revoked=1 WHERE account=?1 AND digest<>?2 AND digest IN (SELECT session FROM web_session_proofs WHERE ?3 IN (signed_in_with,verified_with))",
        params![actor.id, actor.digest.as_slice(), id],
    )?;
    // Whoever held the passkey may have made the live code.
    end_app_code(db, &actor.id)?;
    crate::oauth::forget_sessions(db, &actor.id)?;
    done(Value::Null, false)
}

fn hashed(now: i64, actor: BrowserAuthority, work: Hashed) -> Result<Step> {
    Ok(pending(now, Operation::Account { actor, work }))
}
fn proved(until: i64) -> Result<Response> {
    Response::data(json!({"verified_until":timestamp(until)?}), false)
}
fn may_set(db: &Connection, actor: &BrowserAuthority, now: i64) -> Result<()> {
    verified(db, actor, now)?;
    if !passwordless(db, &actor.id)? {
        return Err(Error::new("password_exists"));
    }
    Ok(())
}
fn may_remove(
    db: &Connection,
    actor: &BrowserAuthority,
    rp_id: Option<&str>,
    now: i64,
) -> Result<()> {
    verified(db, actor, now)?;
    if passwordless(db, &actor.id)? || !usable(db, &actor.id, rp_id, None)? {
        return Err(Error::new("last_sign_in_method"));
    }
    Ok(())
}
pub(super) fn finish(
    db: &Connection,
    actor: BrowserAuthority,
    work: Hashed,
    now: i64,
) -> Result<Response> {
    match work {
        Hashed::Verify { original, matched } => {
            live(db, &actor, now)?;
            let current = snapshot(db, &actor.id)?;
            if !matched || current.password != original.password || passwordless(db, &actor.id)? {
                return Err(Error::new("proof_rejected"));
            }
            proved(prove(db, &actor.digest, None, now)?)
        }
        Hashed::Set { password } => {
            may_set(db, &actor, now)?;
            // Nothing is revoked, so the credential generation stays.
            db.execute(
                "UPDATE accounts SET password=?2 WHERE id=?1",
                params![actor.id, password],
            )?;
            db.execute("DELETE FROM web_passwordless WHERE account=?1", [&actor.id])?;
            Response::data(Value::Null, false)
        }
        Hashed::Remove { site, password } => {
            may_remove(db, &actor, passkey::rp_id(&site), now)?;
            auth::replace_password(db, &actor.id, &password)?;
            db.execute("INSERT INTO web_passwordless VALUES(?1)", [&actor.id])?;
            let mut response = Response::data(Value::Null, false)?;
            response.cookie("", 0);
            Ok(response)
        }
    }
}
