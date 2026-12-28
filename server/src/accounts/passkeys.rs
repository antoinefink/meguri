// SPDX-License-Identifier: MIT
//! Sign-in methods beside the password (meguri-sync-web W13).
use super::*;
use super::provision::{read_cap, valid_cap};
use crate::passkey::{self, Assertion, Challenge, Expected, NewPasskey, Purpose, Registration, StoredPasskey};
use crate::storage::passkeys::supported;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use std::{collections::HashMap, sync::Mutex};

/// The one method a claim leaves the account with.
pub enum NewMethod {
    Password(String),
    Passkey(Registration),
}

/// Restarting forgets the secret, which ends every open ceremony and makes
/// forgetting the accepted ones safe.
pub(crate) struct Challenges {
    key: [u8; 32],
    used: Mutex<HashMap<[u8; 16], Used>>,
}
/// Its expiry and, for a passkey added to an account, that account.
type Used = (i64, Option<String>);
impl Challenges {
    pub fn new() -> Result<Self> {
        Ok(Self { key: random()?, used: Mutex::default() })
    }
    fn issue(&self, purpose: &Purpose) -> Result<String> {
        Ok(passkey::challenge(&self.key, random()?, now(), purpose))
    }
    /// Call last before committing what the ceremony authorizes. Signing in and
    /// verifying spend an attempt budget; `adding` bounds the account instead,
    /// so that no member can fill the shared record.
    fn accept(&self, challenge: &Challenge, adding: Option<&str>, failure: &'static str) -> Result<()> {
        let mut used = self.used.lock().map_err(|_| Error::new("internal_error"))?;
        let now = now();
        used.retain(|_, (expires, _)| *expires > now);
        if challenge.expires <= now || used.contains_key(&challenge.nonce) {
            return Err(Error::new(failure));
        }
        let added = adding.map_or(0, |id| used.values().filter(|(_, by)| by.as_deref() == Some(id)).count());
        if used.len() >= 10_000 || added >= 50 {
            return Err(Error::limited(60));
        }
        used.insert(challenge.nonce, (challenge.expires, adding.map(str::to_owned)));
        Ok(())
    }
}
fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| Error::new("internal_error"))?;
    Ok(bytes)
}

/// A credential hint for the browser's own chooser.
#[derive(Serialize)]
pub struct Hint {
    id: String,
    transports: Vec<String>,
}
#[derive(Serialize)]
pub struct Creation {
    challenge: String,
    rp_id: String,
    rp_name: &'static str,
    user_id: String,
    username: String,
    exclude: Vec<Hint>,
}
#[derive(Serialize)]
pub struct Request {
    challenge: String,
    rp_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    allow: Option<Vec<Hint>>,
}
#[derive(Serialize)]
pub struct Passkey {
    id: String,
    name: String,
    created_at: String,
    last_used_at: Option<String>,
    synced: bool,
    /// False when it was made for a former host name.
    usable: bool,
}
#[derive(Serialize)]
pub struct Security {
    account_id: String,
    password: bool,
    passkeys: Vec<Passkey>,
    verified_until: Option<String>,
}
#[derive(Serialize)]
pub struct Verified {
    verified_until: String,
}
#[derive(Serialize)]
pub struct AppCode {
    code: String,
    expires_at: String,
}

/// A checked registration on its way into the transaction that accepts it.
pub(super) struct ClaimedPasskey {
    passkey: NewPasskey,
    rp_id: String,
    challenge: Challenge,
}
impl ClaimedPasskey {
    /// Makes this passkey the account's only method; the caller has replaced
    /// the stored hash with one of a secret that is not a password.
    pub fn adopt(&self, tx: &Connection, challenges: &Challenges, account: &str) -> Result<()> {
        insert(tx, account, &self.rp_id, &self.passkey)?;
        tx.execute("INSERT INTO passwordless VALUES(?1)", [account])?;
        challenges.accept(&self.challenge, None, "passkey_invalid")
    }
}

fn insert(tx: &Connection, account: &str, rp_id: &str, new: &NewPasskey) -> Result<String> {
    if tx.query_row("SELECT EXISTS(SELECT 1 FROM passkeys WHERE credential=?1)", [&new.credential], |r| r.get(0))? {
        return Err(Error::new("passkey_exists"));
    }
    if count(tx, account)? >= passkey::MAX_PASSKEYS {
        return Err(Error::new("passkey_limit"));
    }
    let id = crypto::random_token()?;
    tx.execute(
        "INSERT INTO passkeys(id,account_id,rp_id,credential,public_key,counter,eligible,transports,name,created_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![id, account, rp_id, new.credential, new.key.as_slice(), new.counter, new.eligible, new.transports, new.name, now()],
    )?;
    Ok(id)
}
fn count(c: &Connection, account: &str) -> Result<i64> {
    Ok(c.query_row("SELECT count(*) FROM passkeys WHERE account_id=?1", [account], |r| r.get(0))?)
}
/// Another passkey that works at this address. One made for a former host name
/// is no way in.
fn usable(c: &Connection, account: &str, rp_id: Option<&str>, except: Option<&str>) -> Result<bool> {
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM passkeys WHERE account_id=?1 AND rp_id=?2 AND id IS NOT ?3)",
        params![account, rp_id, except], |r| r.get(0))?)
}
/// Whether the stored hash is not a password, so that every check refuses it.
pub(crate) fn passwordless(c: &Connection, account: &str) -> Result<bool> {
    Ok(supported(c)? && c.query_row("SELECT EXISTS(SELECT 1 FROM passwordless WHERE account_id=?1)", [account], |r| r.get(0))?)
}
/// Forgets every passkey, and that the account had no password.
pub(super) fn clear(c: &Connection, account: &str) -> Result<()> {
    if supported(c)? {
        c.execute("DELETE FROM passkeys WHERE account_id=?1", [account])?;
        c.execute("DELETE FROM passwordless WHERE account_id=?1", [account])?;
    }
    Ok(())
}
pub(super) fn end_app_code(c: &Connection, account: &str) -> Result<()> {
    if supported(c)? {
        c.execute("DELETE FROM app_codes WHERE account_id=?1", [account])?;
    }
    Ok(())
}
/// Whether this digest is the account's live code. Nothing is consumed.
pub(super) fn live_app_code(c: &Connection, account: &Account, digest: &[u8; 32]) -> Result<bool> {
    let stored: Option<Vec<u8>> = c.query_row(
        "SELECT hash FROM app_codes WHERE account_id=?1 AND generation=?2 AND expires_at>?3",
        params![account.identity.id, account.generation, now()], |r| r.get(0)).optional()?;
    Ok(stored.is_some_and(|stored| crypto::same_digest(&stored, digest)))
}
/// Records that the session's holder just proved a password or a passkey. The
/// first proof is the sign-in itself.
pub(super) fn prove(c: &Connection, session: &[u8; 32], passkey: Option<&str>) -> Result<i64> {
    let now = now();
    c.execute(
        "INSERT INTO session_proofs VALUES(?1,?2,?3,?3) ON CONFLICT(session) DO UPDATE SET verified_at=excluded.verified_at,verified_with=excluded.verified_with",
        params![session.as_slice(), now, passkey])?;
    Ok(now + passkey::VERIFIED_SECONDS)
}
fn verified_until(c: &Connection, session: &[u8; 32]) -> Result<Option<i64>> {
    let at: Option<i64> = c.query_row("SELECT verified_at FROM session_proofs WHERE session=?1", [session.as_slice()], |r| r.get(0)).optional()?;
    Ok(at.map(|at| at + passkey::VERIFIED_SECONDS).filter(|until| *until > now()))
}
pub(super) fn check_verified(c: &Connection, authority: &BrowserAuthority) -> Result<Account> {
    let account = check_browser(c, authority, "authentication_failed")?;
    verified_until(c, &authority.hash)?.ok_or(Error::new("verification_required"))?;
    Ok(account)
}
fn passkeys(c: &Connection, account: &str, rp_id: Option<&str>, id: Option<&str>) -> Result<Vec<Passkey>> {
    let mut query = c.prepare("SELECT id,name,created_at,last_used_at,eligible,rp_id IS ?3 FROM passkeys WHERE account_id=?1 AND (?2 IS NULL OR id=?2) ORDER BY created_at,rowid")?;
    let mut rows = query.query(params![account, id, rp_id])?;
    let mut found = Vec::new();
    while let Some(r) = rows.next()? {
        found.push(Passkey {
            id: r.get(0)?, name: r.get(1)?, created_at: rfc3339(r.get(2)?)?,
            last_used_at: r.get::<_, Option<i64>>(3)?.map(rfc3339).transpose()?, synced: r.get(4)?, usable: r.get(5)?,
        });
    }
    Ok(found)
}
fn one_passkey(c: &Connection, account: &str, rp_id: &str, id: &str) -> Result<Passkey> {
    passkeys(c, account, Some(rp_id), Some(id))?.pop().ok_or(Error::new("route_not_found"))
}
fn hints(c: &Connection, account: &str) -> Result<Vec<Hint>> {
    let mut query = c.prepare("SELECT credential,transports FROM passkeys WHERE account_id=?1 ORDER BY created_at,rowid")?;
    let hints = query.query_map([account], |r| Ok(Hint {
        id: URL_SAFE_NO_PAD.encode(r.get::<_, Vec<u8>>(0)?),
        transports: passkey::transport_list(&r.get::<_, String>(1)?).into_iter().map(str::to_owned).collect(),
    }))?.collect::<rusqlite::Result<_>>()?;
    Ok(hints)
}
fn stored(c: &Connection, credential: &[u8]) -> Result<(String, StoredPasskey)> {
    c.query_row("SELECT id,account_id,public_key,counter,eligible FROM passkeys WHERE credential=?1", [credential], |r| {
        Ok((r.get(0)?, StoredPasskey { account: r.get(1)?, key: r.get(2)?, counter: r.get(3)?, eligible: r.get(4)? }))
    }).optional()?.ok_or(Error::new("authentication_failed"))
}

/// An assertion whose signature was checked against the stored passkey.
struct Asserted {
    assertion: Assertion,
    account: String,
}
impl Asserted {
    /// Checks everything again inside the accepting transaction, against the
    /// passkey as it is stored now, and returns its ID.
    fn accept(&self, tx: &Connection, challenges: &Challenges, origin: &str, purpose: Purpose) -> Result<String> {
        let (id, stored) = stored(tx, &self.assertion.credential()?)?;
        let (challenge, counter) = self.assertion.verify(&Expected { origin, key: &challenges.key, now: now(), purpose }, &stored)?;
        tx.execute("UPDATE passkeys SET counter=?2,last_used_at=?3 WHERE id=?1", params![id, counter, now()])?;
        challenges.accept(&challenge, None, "authentication_failed")?;
        Ok(id)
    }
}

impl Service {
    pub fn passkeys_available(&self) -> bool {
        passkey::rp_id(self.config.origin()).is_some()
    }
    fn rp_id(&self) -> Result<String> {
        passkey::rp_id(self.config.origin()).map(str::to_owned).ok_or(Error::new("route_not_found"))
    }
    pub(super) fn claim_secret(&self, registration: &Registration, token: &str) -> Result<String> {
        Ok(passkey::claim_secret(token, &registration.credential(self.config.origin())?))
    }
    pub(super) fn claimed_passkey(&self, registration: &Registration, kind: &str, capability: &[u8; 32], account: &Identity) -> Result<ClaimedPasskey> {
        let passkey = registration.credential(self.config.origin())?;
        let challenge = registration.verify(&Expected {
            origin: self.config.origin(), key: &self.challenges.key, now: now(),
            purpose: Purpose::Claim { kind, capability, username: &account.username, account: &account.id },
        })?;
        Ok(ClaimedPasskey { passkey, rp_id: self.rp_id()?, challenge })
    }
    pub async fn passkey_claim_options(&self, ip: IpAddr, kind: &str, token: &str, name: Option<&str>) -> Result<Creation> {
        let rp_id = self.rp_id()?;
        let kind = match (kind, name) {
            ("setup", Some(_)) => "setup",
            ("invite", Some(_)) => "invite",
            ("reset", None) => "reset",
            _ => return Err(Error::new("invalid_request")),
        };
        self.attempts.capability(ip, token)?;
        let capability = crypto::bearer(token)?;
        let name = name.map(str::to_owned);
        let account = self.metadata.run(move |c| {
            admission(c)?;
            let cap = read_cap(c, &capability)?;
            valid_cap(c, &cap, kind)?;
            if cap.reserved.is_some() { return Err(Error::new("claim_in_progress")); }
            let Some(name) = name else {
                let target = cap.target.ok_or(Error::new("capability_invalid"))?;
                return Ok(read_account(c, &target)?.ok_or(Error::new("capability_invalid"))?.identity);
            };
            let username = crypto::username(&name)?;
            if c.query_row("SELECT EXISTS(SELECT 1 FROM accounts WHERE username=?1)", [&username], |r| r.get(0))? {
                return Err(Error::new("username_unavailable"));
            }
            Ok(Identity { id: crypto::random_token()?, username, role: String::new() })
        }).await?;
        let challenge = self.challenges.issue(&Purpose::Claim {
            kind, capability: &capability, username: &account.username, account: &account.id,
        })?;
        // A reset replaces every passkey, so none of them is excluded.
        Ok(Creation { challenge, rp_id, rp_name: passkey::RP_NAME, user_id: account.id, username: account.username, exclude: Vec::new() })
    }
    pub fn passkey_login_options(&self) -> Result<Request> {
        Ok(Request { rp_id: self.rp_id()?, challenge: self.challenges.issue(&Purpose::Login)?, allow: None })
    }
    async fn assert(&self, assertion: Assertion, session: Option<&BrowserAuthority>) -> Result<Asserted> {
        let credential = assertion.credential()?;
        let (_, stored) = self.metadata.run(move |c| { admission(c)?; stored(c, &credential) }).await?;
        let purpose = match session {
            Some(a) if stored.account != a.account.identity.id => return Err(Error::new("authentication_failed")),
            Some(a) => verification(a),
            None => Purpose::Login,
        };
        assertion.verify(&Expected { origin: self.config.origin(), key: &self.challenges.key, now: now(), purpose }, &stored)?;
        Ok(Asserted { assertion, account: stored.account })
    }
    pub async fn passkey_login(&self, ip: IpAddr, assertion: Assertion) -> Result<(Identity, String, i64)> {
        self.rp_id()?;
        self.attempts.client(ip)?;
        let asserted = self.assert(assertion, None).await?;
        self.pause("passkey_login_after_proof").await;
        let gate = self.barriers.get(&asserted.account)?;
        let guard = gate.enter().await;
        let token = crypto::random_token()?;
        let session = crypto::bearer(&token)?;
        let (challenges, origin) = (self.challenges.clone(), self.config.origin().to_owned());
        let (identity, expires) = self.metadata.run(move |c| {
            let _publication = (gate, guard);
            let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            admission(&tx)?;
            let account = read_account(&tx, &asserted.account)?.filter(Account::usable).ok_or(Error::new("authentication_failed"))?;
            let passkey = asserted.accept(&tx, &challenges, &origin, Purpose::Login)?;
            let expires = credentials::start_session(&tx, &account, &session, Some(&passkey))?;
            tx.commit()?;
            Ok((account.identity, expires))
        }).await?;
        Ok((identity, token, expires))
    }

    pub async fn security(&self, authority: BrowserAuthority) -> Result<Security> {
        let rp_id = passkey::rp_id(self.config.origin()).map(str::to_owned);
        self.metadata.run(move |c| {
            let tx = c.transaction()?;
            admission(&tx)?;
            let id = check_browser(&tx, &authority, "authentication_failed")?.identity.id;
            Ok(Security {
                password: !passwordless(&tx, &id)?, passkeys: passkeys(&tx, &id, rp_id.as_deref(), None)?,
                verified_until: verified_until(&tx, &authority.hash)?.map(rfc3339).transpose()?, account_id: id,
            })
        }).await
    }
    pub async fn verify_password(&self, authority: BrowserAuthority, password: String) -> Result<Verified> {
        self.attempts.account(&authority.account.identity.id)?;
        let phc = authority.account.phc.clone();
        let proved = self.hashes.run(move || Ok(crypto::verify(&password, &phc))).await?;
        self.pause("verify_after_proof").await;
        self.metadata.run(move |c| {
            let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            admission(&tx)?;
            let current = check_browser(&tx, &authority, "authentication_failed")?;
            if !proved || current.phc != authority.account.phc || passwordless(&tx, &current.identity.id)? {
                return Err(Error::new("proof_rejected"));
            }
            let until = prove(&tx, &authority.hash, None)?;
            tx.commit()?;
            Ok(Verified { verified_until: rfc3339(until)? })
        }).await
    }
    pub async fn verify_passkey_options(&self, authority: BrowserAuthority) -> Result<Request> {
        let rp_id = self.rp_id()?;
        let challenge = self.challenges.issue(&verification(&authority))?;
        let allow = self.metadata.run(move |c| {
            admission(c)?;
            hints(c, &check_browser(c, &authority, "authentication_failed")?.identity.id)
        }).await?;
        Ok(Request { challenge, rp_id, allow: Some(allow) })
    }
    pub async fn verify_passkey(&self, authority: BrowserAuthority, assertion: Assertion) -> Result<Verified> {
        self.rp_id()?;
        self.attempts.account(&authority.account.identity.id)?;
        let asserted = self.assert(assertion, Some(&authority)).await.map_err(rejected)?;
        self.pause("verify_after_proof").await;
        let (challenges, origin) = (self.challenges.clone(), self.config.origin().to_owned());
        self.metadata.run(move |c| {
            let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            admission(&tx)?;
            check_browser(&tx, &authority, "authentication_failed")?;
            let passkey = asserted.accept(&tx, &challenges, &origin, verification(&authority)).map_err(rejected)?;
            let until = prove(&tx, &authority.hash, Some(&passkey))?;
            tx.commit()?;
            Ok(Verified { verified_until: rfc3339(until)? })
        }).await
    }

    pub async fn passkey_options(&self, authority: BrowserAuthority) -> Result<Creation> {
        let rp_id = self.rp_id()?;
        let challenge = self.challenges.issue(&registration_purpose(&authority))?;
        self.metadata.run(move |c| {
            admission(c)?;
            let Identity { id, username, .. } = check_verified(c, &authority)?.identity;
            let exclude = hints(c, &id)?;
            if exclude.len() as i64 >= passkey::MAX_PASSKEYS { return Err(Error::new("passkey_limit")); }
            Ok(Creation { challenge, rp_id, rp_name: passkey::RP_NAME, user_id: id, username, exclude })
        }).await
    }
    pub async fn add_passkey(&self, authority: BrowserAuthority, registration: Registration) -> Result<Passkey> {
        let rp_id = self.rp_id()?;
        if registration.account_id.is_some() { return Err(Error::new("invalid_request")); }
        let origin = self.config.origin();
        let new = registration.credential(origin)?;
        let challenge = registration.verify(&Expected {
            origin, key: &self.challenges.key, now: now(), purpose: registration_purpose(&authority),
        })?;
        self.pause("passkey_add_before_commit").await;
        let challenges = self.challenges.clone();
        self.metadata.run(move |c| {
            let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            admission(&tx)?;
            let account = check_verified(&tx, &authority)?.identity.id;
            let id = insert(&tx, &account, &rp_id, &new)?;
            let added = one_passkey(&tx, &account, &rp_id, &id)?;
            challenges.accept(&challenge, Some(&account), "passkey_invalid")?;
            tx.commit()?;
            Ok(added)
        }).await
    }
    pub async fn rename_passkey(&self, authority: BrowserAuthority, id: String, name: &str) -> Result<Passkey> {
        let rp_id = self.rp_id()?;
        let name = passkey::passkey_name(name)?;
        self.metadata.run(move |c| {
            let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            admission(&tx)?;
            let account = check_browser(&tx, &authority, "authentication_failed")?.identity.id;
            tx.execute("UPDATE passkeys SET name=?3 WHERE id=?1 AND account_id=?2", params![id, account, name])?;
            let renamed = one_passkey(&tx, &account, &rp_id, &id)?;
            tx.commit()?;
            Ok(renamed)
        }).await
    }
    pub async fn remove_passkey(&self, authority: BrowserAuthority, id: String) -> Result<()> {
        let rp_id = self.rp_id()?;
        // Like sign-out, this ends sessions: wait for their collection commits.
        let gate = self.barriers.get(&authority.account.identity.id)?;
        let guard = gate.enter_browser_commit().await;
        self.pause("passkey_remove_before_commit").await;
        self.metadata.run(move |c| {
            let _browser_commit = (gate, guard);
            let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            admission(&tx)?;
            let account = check_verified(&tx, &authority)?.identity.id;
            one_passkey(&tx, &account, &rp_id, &id)?;
            if passwordless(&tx, &account)? && !usable(&tx, &account, Some(&rp_id), Some(&id))? {
                return Err(Error::new("last_sign_in_method"));
            }
            tx.execute("DELETE FROM passkeys WHERE id=?1", [&id])?;
            tx.execute(
                "UPDATE credentials SET revoked=1 WHERE account_id=?1 AND hash<>?2 AND hash IN (SELECT session FROM session_proofs WHERE ?3 IN (signed_in_with,verified_with))",
                params![account, authority.hash.as_slice(), id])?;
            // Whoever held the passkey may have made the live code.
            end_app_code(&tx, &account)?;
            tx.commit()?;
            Ok(())
        }).await
    }

    pub async fn set_password(&self, authority: BrowserAuthority, password: String) -> Result<()> {
        crypto::new_password(&password).map_err(|_| Error::field("new_password"))?;
        let check = |c: &Connection, authority: &BrowserAuthority| {
            admission(c)?;
            let account = check_verified(c, authority)?;
            if !passwordless(c, &account.identity.id)? { return Err(Error::new("password_exists")); }
            Ok(account.identity.id)
        };
        self.attempts.account(&authority.account.identity.id)?;
        let actor = authority.clone();
        self.metadata.run(move |c| check(c, &actor)).await?;
        let phc = self.hashes.run(move || crypto::hash(&password)).await?;
        self.pause("password_set_before_commit").await;
        self.metadata.run(move |c| {
            let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let id = check(&tx, &authority)?;
            // Nothing is revoked, so the credential generation stays.
            tx.execute("UPDATE accounts SET password_phc=?2,password_revision=password_revision+1 WHERE id=?1", params![id, phc])?;
            tx.execute("DELETE FROM passwordless WHERE account_id=?1", [&id])?;
            tx.commit()?;
            Ok(())
        }).await
    }
    pub async fn remove_password(&self, authority: BrowserAuthority) -> Result<()> {
        let rp_id = passkey::rp_id(self.config.origin()).map(str::to_owned);
        let check = move |c: &Connection, authority: &BrowserAuthority| {
            admission(c)?;
            let id = check_verified(c, authority)?.identity.id;
            if passwordless(c, &id)? || !usable(c, &id, rp_id.as_deref(), None)? { return Err(Error::new("last_sign_in_method")); }
            Ok(id)
        };
        self.attempts.account(&authority.account.identity.id)?;
        let (actor, recheck) = (authority.clone(), check.clone());
        let id = self.metadata.run(move |c| check(c, &actor)).await?;
        let secret = crypto::random_token()?;
        let phc = self.hashes.run(move || crypto::hash(&secret)).await?;
        let gate = self.barriers.get(&id)?;
        let guard = gate.enter().await;
        self.pause("password_remove_with_barrier").await;
        self.metadata.run(move |c| {
            let _guard = guard;
            let _gate = gate.clone();
            let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let id = recheck(&tx, &authority)?;
            gate.retire()?;
            replace_password(&tx, &id, &phc)?;
            tx.execute("INSERT INTO passwordless VALUES(?1)", [&id])?;
            tx.commit()?;
            Ok(())
        }).await
    }
    /// Ends every session, app, code and MCP connection of the account, and
    /// keeps its sign-in methods and API keys.
    pub async fn sign_out_everywhere(&self, authority: BrowserAuthority) -> Result<()> {
        let gate = self.barriers.get(&authority.account.identity.id)?;
        let guard = gate.enter().await;
        self.metadata.run(move |c| {
            let _guard = guard;
            let _gate = gate.clone();
            let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            admission(&tx)?;
            let id = check_verified(&tx, &authority)?.identity.id;
            gate.retire()?;
            tx.execute("UPDATE accounts SET generation=generation+1 WHERE id=?1", [&id])?;
            revoke(&tx, &id)?;
            tx.commit()?;
            Ok(())
        }).await
    }
    pub async fn app_code(&self, authority: BrowserAuthority) -> Result<AppCode> {
        let code = passkey::app_code(&random()?);
        let digest = passkey::app_code_digest(&code).ok_or(Error::new("internal_error"))?;
        let expires = self.metadata.run(move |c| {
            let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            admission(&tx)?;
            let account = check_verified(&tx, &authority)?;
            let expires = now() + passkey::APP_CODE_SECONDS;
            tx.execute("INSERT OR REPLACE INTO app_codes VALUES(?1,?2,?3,?4)",
                params![account.identity.id, digest.as_slice(), account.generation, expires])?;
            tx.commit()?;
            Ok(expires)
        }).await?;
        Ok(AppCode { code, expires_at: rfc3339(expires)? })
    }
}
fn verification(a: &BrowserAuthority) -> Purpose<'_> {
    Purpose::Verify { account: &a.account.identity.id, generation: a.account.generation, session: &a.hash }
}
fn registration_purpose(a: &BrowserAuthority) -> Purpose<'_> {
    Purpose::Register { account: &a.account.identity.id, generation: a.account.generation, session: &a.hash }
}
/// The session is fine; only the proof was refused.
fn rejected(e: Error) -> Error {
    if e.code == "authentication_failed" { Error::new("proof_rejected") } else { e }
}
