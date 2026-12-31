// SPDX-License-Identifier: MIT
//! Collection OAuth authority; no collection operations or native credentials.
mod policy;
mod tokens;
mod clients;
pub(crate) mod documents;
pub(crate) mod keys;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod pruning_tests;
pub(crate) use documents::builtin_host;
pub(crate) use policy::{Authorization, CLIENTS, READ, granted_scopes, callback, client, direct_file_client, form, required, resource, scopes};
use super::*;
use crate::mcp_transport::Access;
use rusqlite::TransactionBehavior;
use serde::{Deserialize, Serialize};

const PENDING_SECONDS: i64 = 600;
const CODE_SECONDS: i64 = 60;
const ACCESS_SECONDS: i64 = 900;
/// A grant ends this long after its tokens were last issued. Access tokens are
/// short, so an application in use always refreshes within it.
const FAMILY_SECONDS: i64 = 30 * 86400;
const RECORD_LIMIT: i64 = 10_000;
const TOKEN_LIMIT: i64 = 100_000;

fn secret_hash(value: &str, failure: &'static str) -> Result<[u8;32]> {
    crypto::bearer(value).map_err(|_| Error::new(failure))
}
fn timestamp(value: i64) -> Result<String> {
    time::OffsetDateTime::from_unix_timestamp(value)
        .map_err(|_| Error::new("storage_unavailable"))?
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(|_| Error::new("storage_unavailable"))
}
/// Must be called only in a short writer. Pruning never discards live replay
/// correlations, and global caps bound retained state across process restarts.
fn prune(c: &Connection) -> Result<()> {
    let t = now();
    c.execute("DELETE FROM oauth_pending WHERE expires_at<=?1", [t])?;
    c.execute("DELETE FROM oauth_codes WHERE expires_at<=?1", [t])?;
    // Revoked grants retain their history and replay correlations until expiry.
    // Retire only their approval: revocation has already ended all authority.
    c.execute(
        "DELETE FROM oauth_management WHERE grant_id IN (SELECT id FROM oauth_grants WHERE revoked=1)",
        [],
    )?;
    c.execute(
        "DELETE FROM oauth_permissions_v2 WHERE grant_id IN (SELECT id FROM oauth_grants WHERE revoked=1)",
        [],
    )?;
    c.execute("DELETE FROM oauth_grants WHERE expires_at<=?1", [t])?;
    // A grant in use outlives its consumed refresh tokens. Each is kept for the
    // time it could have been presented, so its replay still ends the grant.
    c.execute("DELETE FROM oauth_tokens WHERE expires_at<=?1", [t])?;
    Ok(())
}
fn room(c: &Connection, table: &'static str, limit: i64, additional: i64) -> Result<()> {
    // Table names are internal constants, never protocol data.
    let count: i64 = c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?;
    if count + additional > limit { return Err(Error::limited(60)); }
    Ok(())
}
#[derive(Serialize)]
pub(crate) struct ConsentPreview {
    client_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    client_host: Option<String>,
}
#[derive(Serialize)]
pub(crate) struct Consent {
    username: String,
    client_name: String,
    /// Present only for a client that nobody reviewed; its name is its own claim.
    #[serde(skip_serializing_if = "Option::is_none")]
    client_host: Option<String>,
    redirect_host: String,
    access_options: Vec<&'static str>,
    permission_version: u8,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReadRequest { pub request: String }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DecisionRequest {
    pub request: String,
    pub decision: String,
    #[serde(default, rename="allow_review", deserialize_with="policy::disabled_domain")]
    _allow_review: bool,
    #[serde(default, deserialize_with="decision_allow_media")]
    pub allow_media: Option<bool>,
    #[serde(default, deserialize_with="permission_version")]
    pub permission_version: Option<u8>,
    #[serde(default, rename="allow_backups", deserialize_with="policy::disabled_domain")]
    _allow_backups: bool,
}
fn decision_allow_media<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Option<bool>, D::Error> {
    policy::disabled_domain(deserializer).map(Some)
}
// Missing means a stale page using the original, narrower permission model.
// A present value must explicitly confirm v2; null is never omission.
fn permission_version<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Option<u8>, D::Error> {
    match u8::deserialize(deserializer)? {
        2 => Ok(Some(2)),
        _ => Err(serde::de::Error::custom("Unsupported permission version")),
    }
}
#[derive(Serialize)]
pub(crate) struct GrantSummary {
    id: String,
    client_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    client_host: Option<String>,
    access: &'static str,
    created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    permission_version: Option<u8>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    allow_media: bool,
}
#[derive(Serialize)]
pub(crate) struct GrantList {
    account_id: String,
    grants: Vec<GrantSummary>,
}
#[derive(Serialize)]
pub(crate) struct RevokeResult { account_id: String }
fn pending(c: &Connection, hash: &[u8;32], a: &BrowserAuthority) -> Result<Authorization> {
    let row: Option<(String,Option<Vec<u8>>,Option<String>,Option<i64>)> = c.query_row(
        "SELECT request,session,account_id,generation FROM oauth_pending WHERE hash=?1 AND expires_at>?2",
        params![hash.as_slice(),now()], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
    let (json, session, id, generation) = row.ok_or(Error::new("capability_invalid"))?;
    // A decision cannot be the first binding read.
    if !session.is_some_and(|s| crypto::same_digest(&s,&a.hash))
        || id.as_deref() != Some(a.account.identity.id.as_str()) || generation != Some(a.account.generation)
    { return Err(Error::new("capability_invalid")); }
    serde_json::from_str(&json).map_err(|_| Error::new("storage_unavailable"))
}
impl Service {
    /// Anonymous display only. This read never binds, consumes or approves a request.
    pub(crate) async fn oauth_consent_preview(&self, handle: &str) -> Result<ConsentPreview> {
        let hash = secret_hash(handle,"capability_invalid")?;
        self.metadata.run(move |c| {
            let tx = c.transaction()?;
            admission(&tx)?;
            let json: String = tx.query_row(
                "SELECT p.request FROM oauth_pending p WHERE p.hash=?1 AND p.expires_at>?2
                 AND (p.session IS NULL OR EXISTS (
                   SELECT 1 FROM credentials c JOIN accounts a ON a.id=c.account_id
                   WHERE c.hash=p.session AND c.kind='session' AND c.revoked=0 AND c.expires_at>?2
                   AND c.account_id=p.account_id AND c.generation=p.generation
                   AND a.generation=p.generation AND a.enabled=1 AND a.provisioning_state='ready'))",
                params![hash.as_slice(),now()], |r| r.get(0))
                .optional()?.ok_or(Error::new("capability_invalid"))?;
            let request: Authorization = serde_json::from_str(&json).map_err(|_| Error::new("storage_unavailable"))?;
            let (identity, client_host) = clients::requested(&tx, &request).map_err(|_| Error::new("capability_invalid"))?;
            Ok(ConsentPreview { client_name: identity.name, client_host })
        }).await
    }
    pub(crate) async fn oauth_begin(&self, request: Authorization) -> Result<String> {
        // A document was accepted for exactly this client and callback.
        if request.document_name.is_none() && self.oauth_client(&request.client)?.redirect != request.redirect {
            return Err(Error::new("invalid_request"));
        }
        let handle = crypto::random_token()?;
        let hash = crypto::bearer(&handle)?;
        let json = serde_json::to_string(&request).map_err(|_| Error::new("internal_error"))?;
        self.metadata.run(move |c| {
            let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
            admission(&tx)?;
            prune(&tx)?;
            room(&tx,"oauth_pending",RECORD_LIMIT,1)?;
            tx.execute("INSERT INTO oauth_pending(hash,request,expires_at) VALUES(?1,?2,?3)", params![hash.as_slice(),json,now()+PENDING_SECONDS])?;
            tx.commit()?;
            Ok(())
        }).await?;
        Ok(format!("{}/oauth/consent#request={handle}",self.config.origin()))
    }
    pub(crate) async fn oauth_consent_read(&self, authority: BrowserAuthority, handle: &str) -> Result<Consent> {
        let hash = secret_hash(handle,"capability_invalid")?;
        self.metadata.run(move |c| {
            let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
            admission(&tx)?;
            let account = check_browser(&tx,&authority,"authentication_failed")?;
            tx.execute("UPDATE oauth_pending SET session=?2,account_id=?3,generation=?4 WHERE hash=?1 AND session IS NULL AND expires_at>?5",
                params![hash.as_slice(),authority.hash.as_slice(),account.identity.id,account.generation,now()])?;
            let request = pending(&tx,&hash,&authority)?;
            let (client, client_host) = clients::requested(&tx, &request)?;
            let result = Consent { username:account.identity.username,client_name:client.name,client_host,
                redirect_host:url::Url::parse(&client.redirect).expect("reviewed URI").host_str().expect("reviewed host").into(),
                access_options:policy::access_options(request.write,false),
                permission_version:2 };
            tx.commit()?;
            Ok(result)
        }).await
    }
    pub(crate) async fn oauth_consent_decide_request(&self, authority: BrowserAuthority, body: DecisionRequest) -> Result<String> {
        if !matches!(body.decision.as_str(), "read" | "read_write" | "deny")
            || body.allow_media == Some(true) || body.permission_version.is_some_and(|v| v != 2)
            || (body.permission_version == Some(2) && body.allow_media.is_some())
        { return Err(Error::new("invalid_request")); }
        self.oauth_decide(authority, &body.request, &body.decision, false, body.permission_version == Some(2)).await
    }
    #[cfg(test)]
    pub(crate) async fn oauth_consent_decide(&self, authority: BrowserAuthority, handle: &str, decision: &str) -> Result<String> {
        self.oauth_consent_decide_media(authority, handle, decision, false).await
    }
    /// Historical consent fixtures only; public HTTP cannot approve these bits.
    #[cfg(test)]
    pub(crate) async fn oauth_consent_decide_media(&self, authority: BrowserAuthority, handle: &str, decision: &str, allow_media: bool) -> Result<String> {
        self.oauth_decide(authority, handle, decision, allow_media, false).await
    }
    async fn oauth_decide(&self, authority: BrowserAuthority, handle: &str, decision: &str, allow_media: bool, permissions_v2: bool) -> Result<String> {
        let hash = secret_hash(handle,"capability_invalid")?;
        let decision = decision.to_owned();
        let code = crypto::random_token()?;
        let code_hash = crypto::bearer(&code)?;
        let origin = self.config.origin().to_owned();
        self.metadata.run(move |c| {
            let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
            admission(&tx)?;
            let account = check_browser(&tx,&authority,"authentication_failed")?;
            let mut request = pending(&tx,&hash,&authority)?;
            if allow_media && (decision != "manage" || !request.write || !request.manage || !request.media_offered) {
                return Err(Error::new("invalid_request"));
            }
            if decision != "deny" && decision != "read" && !(decision == "read_write" && request.write) && !(decision == "manage" && request.manage) {
                return Err(Error::new("invalid_request"));
            }
            let redirect = if decision == "deny" {
                request.callback(&origin,"error","access_denied")
            } else {
                prune(&tx)?;
                room(&tx,"oauth_codes",RECORD_LIMIT,1)?;
                request.write = decision == "read_write" || decision == "manage";
                request.manage = decision == "manage";
                request.media_offered &= request.manage;
                request.allow_media = allow_media;
                request.permissions_v2 = permissions_v2;
                let json = serde_json::to_string(&request).map_err(|_| Error::new("internal_error"))?;
                tx.execute("INSERT INTO oauth_codes(hash,account_id,generation,request,expires_at) VALUES(?1,?2,?3,?4,?5)",
                    params![code_hash.as_slice(),account.identity.id,account.generation,json,now()+CODE_SECONDS])?;
                request.callback(&origin,"code",&code)
            };
            tx.execute("DELETE FROM oauth_pending WHERE hash=?1",[hash.as_slice()])?;
            tx.commit()?;
            Ok(redirect)
        }).await
    }
    pub(crate) async fn oauth_grants(&self, authority: BrowserAuthority) -> Result<GrantList> {
        self.metadata.run(move |c| {
            let tx = c.transaction()?;
            admission(&tx)?;
            let account = check_browser(&tx,&authority,"authentication_failed")?;
            let mut q = tx.prepare("SELECT id,client,write_scope,created_at,EXISTS(SELECT 1 FROM oauth_management m WHERE m.grant_id=oauth_grants.id),EXISTS(SELECT 1 FROM oauth_preview_media p JOIN oauth_management m ON m.grant_id=p.grant_id WHERE p.grant_id=oauth_grants.id),EXISTS(SELECT 1 FROM oauth_permissions_v2 v WHERE v.grant_id=oauth_grants.id),(SELECT name FROM oauth_client_documents d WHERE d.grant_id=oauth_grants.id) FROM oauth_grants WHERE account_id=?1 AND generation=?2 AND revoked=0 AND expires_at>?3 ORDER BY created_at,id")?;
            let mut rows = q.query(params![account.identity.id,account.generation,now()])?;
            let mut grants = Vec::new();
            while let Some(row) = rows.next()? {
                let client_id: String = row.get(1)?;
                let permissions_v2: bool = row.get(6)?;
                let (client_name, client_host) = match row.get::<_,Option<String>>(7)? {
                    Some(name) => (name, Some(documents::client_host(&client_id)?)),
                    None => (clients::stored_client(&tx, &client_id)?.name, None),
                };
                grants.push(GrantSummary { id:row.get(0)?,client_name,client_host,
                    access:policy::access_label(row.get(2)?,!permissions_v2 && row.get(4)?),created_at:timestamp(row.get(3)?)?,
                    permission_version:permissions_v2.then_some(2),
                    allow_media:!permissions_v2 && row.get::<_,bool>(2)? && row.get(5)? });
            }
            Ok(GrantList { account_id:account.identity.id,grants })
        }).await
    }
    pub(crate) async fn oauth_revoke(&self, authority: BrowserAuthority, grant: String) -> Result<RevokeResult> {
        // Resolve only the requester before taking its barrier. Even absent or
        // foreign IDs revalidate that original authority in the committing writer.
        let target = self.metadata.run({
            let a = authority.clone();
            move |c| {
                admission(c)?;
                let account = check_browser(c,&a,"authentication_failed")?;
                Ok(account.identity.id)
            }
        }).await?;
        let gate = self.barriers.get(&target)?;
        let guard = gate.enter().await;
        self.pause("oauth_revoke_with_barrier").await;
        self.metadata.run(move |c| {
            let _publication = (gate,guard);
            let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
            admission(&tx)?;
            let account = check_browser(&tx,&authority,"authentication_failed")?;
            tx.execute("UPDATE oauth_grants SET revoked=1 WHERE id=?1 AND account_id=?2",params![grant,account.identity.id])?;
            prune(&tx)?;
            tx.commit()?;
            Ok(RevokeResult { account_id:account.identity.id })
        }).await
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Credential { Grant, Key }
/// This authority cannot be converted to native sync authority. The adapter
/// derives account/storage selection only from account_id(), never tool input.
#[derive(Clone)]
pub(crate) struct Authority {
    credential: Credential,
    id: String,
    generation: i64,
    data_epoch: i64,
    grant: String,
    client: String,
    resource: String,
    write: bool,
    manage: bool,
    allow_media: bool,
    permissions_v2: bool,
    required: Access,
    hash: [u8;32],
    expires: i64,
}
impl Authority {
    pub(crate) fn account_id(&self) -> &str { &self.id }
    pub(crate) fn access_expires_at(&self) -> i64 { self.expires }
    pub(crate) fn data_epoch(&self) -> i64 { self.data_epoch }
    // Keep the outer handle schema stable; content stamps never enter it.
    pub(crate) fn publication_context(&self, publication: &str) -> String {
        format!("{}:{}:{publication}", self.generation, self.data_epoch)
    }
    pub(crate) fn grant_id(&self) -> &str { &self.grant }
    pub(crate) fn client_id(&self) -> &str { &self.client }
    pub(crate) fn can_write(&self) -> bool { self.write }
    pub(crate) fn is_key(&self) -> bool { self.credential == Credential::Key }
    pub(crate) fn can_manage(&self) -> bool { self.write && self.manage }
    pub(crate) fn can_preview_media(&self) -> bool { self.permissions_v2 || (self.can_manage() && self.allow_media) }
    pub(crate) fn require(mut self, access: Access) -> Result<Self> {
        if !access.permits(self.write, self.manage) { return Err(Error::new("insufficient_scope")); }
        self.required = access;
        Ok(self)
    }
    pub(crate) fn same_upload_binding(&self, other: &Self) -> bool {
        self.id == other.id && self.generation == other.generation && self.data_epoch == other.data_epoch
            && self.grant == other.grant && self.client == other.client && self.resource == other.resource && self.write && other.write
    }
}
fn resolve_authority(c: &Connection, hash: [u8;32]) -> Result<Authority> {
    let mut authority = c.query_row("SELECT g.account_id,g.generation,g.id,g.client,g.resource,g.write_scope,t.expires_at,EXISTS(SELECT 1 FROM oauth_management m WHERE m.grant_id=g.id),EXISTS(SELECT 1 FROM oauth_preview_media p WHERE p.grant_id=g.id),EXISTS(SELECT 1 FROM oauth_permissions_v2 v WHERE v.grant_id=g.id) FROM oauth_tokens t JOIN oauth_grants g ON g.id=t.grant_id JOIN accounts a ON a.id=g.account_id WHERE t.hash=?1 AND t.kind='access' AND t.consumed=0 AND t.expires_at>?2 AND g.expires_at>?2 AND g.revoked=0 AND a.enabled=1 AND a.provisioning_state='ready' AND a.generation=g.generation",
        params![hash.as_slice(),now()],|r| Ok(Authority {credential:Credential::Grant,data_epoch:0,id:r.get(0)?,generation:r.get(1)?,grant:r.get(2)?,client:r.get(3)?,resource:r.get(4)?,write:r.get(5)?,expires:r.get(6)?,manage:r.get::<_,bool>(5)? && (r.get::<_,bool>(7)? || r.get::<_,bool>(9)?),allow_media:r.get(8)?,permissions_v2:r.get(9)?,required:Access::Read,hash}))
        .optional()?.ok_or(Error::new("invalid_token"))?;
    authority.data_epoch = crate::storage::reset::admitted_epoch(c, &authority.id)?;
    Ok(authority)
}
/// Synchronous seam when a collection worker already has a metadata read. This
/// does not acquire a publication barrier. Own that account's barrier before
/// the final write check and retain it through durable collection commit.
pub(crate) fn check_authority(c: &Connection, original: &Authority, write: bool) -> Result<()> {
    admission(c)?;
    let a = match original.credential {
        Credential::Grant => resolve_authority(c,original.hash)?,
        Credential::Key => keys::resolve(c,original.hash)?,
    };
    // A key outlives a password change and a data reset, but work begun
    // before them does not.
    if original.credential == Credential::Key && (a.generation != original.generation || a.data_epoch != original.data_epoch) { return Err(Error::new("conflict")); }
    if a.data_epoch != original.data_epoch || a.id != original.id || a.generation != original.generation || a.grant != original.grant
        || a.client != original.client || a.resource != original.resource || a.write != original.write || a.manage != original.manage || a.allow_media != original.allow_media || a.permissions_v2 != original.permissions_v2 || a.expires != original.expires
    { return Err(Error::new("invalid_token")); }
    if (write && !a.write) || !original.required.permits(a.write,a.manage) { return Err(Error::new("insufficient_scope")); }
    Ok(())
}
/// Pending machine uploads survive access-token rotation, but never their grant,
/// credential generation, reset epoch, or grant expiry. No bearer is substituted.
pub(crate) fn check_upload_binding(c: &Connection, original: &Authority) -> Result<()> {
    if original.credential == Credential::Key {
        // The original call already required write access, which never changes.
        return check_authority(c,original,true).map_err(|e| match e.code {
            "invalid_token" | "insufficient_scope" | "conflict" => Error::new("capability_invalid"),
            _ => e,
        });
    }
    admission(c)?;
    let valid: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM oauth_grants g JOIN accounts a ON a.id=g.account_id WHERE g.id=?1 AND g.account_id=?2 AND g.generation=?3 AND g.client=?4 AND g.resource=?5 AND g.write_scope=1 AND g.revoked=0 AND g.expires_at>?6 AND a.generation=g.generation AND a.enabled=1 AND a.provisioning_state='ready')",
        params![original.grant, original.id, original.generation, original.client, original.resource, now()], |r| r.get(0))?;
    if !valid || crate::storage::reset::admitted_epoch(c, &original.id)? != original.data_epoch { return Err(Error::new("capability_invalid")); }
    Ok(())
}
impl Service {
    pub(crate) async fn mcp_authority(&self, token: &str, required_access: impl Into<Access>) -> Result<Authority> {
        let required_access = required_access.into();
        if token.starts_with(keys::PREFIX) { return self.api_authority(token,required_access).await; }
        let hash = secret_hash(token,"invalid_token")?;
        let resource = format!("{}/mcp",self.config.origin());
        self.metadata.run(move |c| {
            let tx = c.transaction()?;
            admission(&tx)?;
            let a = resolve_authority(&tx,hash)?;
            if a.resource != resource { return Err(Error::new("invalid_token")); }
            a.require(required_access)
        }).await
    }
    /// An API key, not an OAuth access token.
    pub(crate) async fn api_authority(&self, token: &str, access: Access) -> Result<Authority> {
        self.key_authority(keys::digest(token).ok_or(Error::new("invalid_token"))?,access).await
    }
    /// Recheck the original bearer, never substitute a newly resolved grant.
    /// Call at collection admission and immediately before commit; for reads,
    /// check original publication plus this authority before releasing results.
    pub(crate) async fn mcp_recheck(&self, authority: Authority, write: bool) -> Result<()> {
        self.metadata.run(move |c| {
            let tx = c.transaction()?;
            check_authority(&tx,&authority,write)
        }).await
    }
    /// Resolve/check, release metadata, then return the shared account barrier.
    /// Move the Arc and its guard into the blocking collection worker so that
    /// cancellation cannot release ownership before its final check/commit.
    pub(crate) async fn mcp_publication_barrier(&self, authority: &Authority) -> Result<Arc<PublicationBarrier>> {
        self.mcp_recheck(authority.clone(),false).await?;
        self.barriers.get(authority.account_id())
    }
}

/// Called under the account lifecycle writer (and its publication barrier).
/// Legacy v1-v3 stopped recovery has no OAuth records to invalidate.
pub(crate) fn revoke_account(c: &Connection, id: &str) -> Result<()> {
    let version: i64 = c.pragma_query_value(None,"user_version",|r| r.get(0))?;
    if version < 4 { return Ok(()); }
    c.execute("UPDATE oauth_grants SET revoked=1 WHERE account_id=?1",[id])?;
    c.execute("DELETE FROM oauth_codes WHERE account_id=?1",[id])?;
    c.execute("DELETE FROM oauth_pending WHERE account_id=?1",[id])?;
    // Offline lifecycle operations can still see pre-management metadata.
    let management: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='oauth_management')",[],|r|r.get(0))?;
    if management { c.execute("DELETE FROM oauth_management WHERE grant_id IN (SELECT id FROM oauth_grants WHERE account_id=?1)",[id])?; }
    let permissions_v2: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='oauth_permissions_v2')",[],|r|r.get(0))?;
    if permissions_v2 { c.execute("DELETE FROM oauth_permissions_v2 WHERE grant_id IN (SELECT id FROM oauth_grants WHERE account_id=?1)",[id])?; }
    Ok(())
}

/// Fail closed on unsupported restored records before serving or migration.
pub(crate) fn validate(c: &Connection) -> Result<()> {
    let bad = || Error::new("storage_unavailable");
    clients::validate_history(c)?;
    for table in ["oauth_pending","oauth_codes"] {
        let mut q = c.prepare(&format!("SELECT request FROM {table}"))?;
        let mut rows = q.query([])?;
        while let Some(row) = rows.next()? {
            let json: String = row.get(0)?;
            let request: Authorization = serde_json::from_str(&json).map_err(|_| bad())?;
            clients::requested(c, &request).map_err(|_| bad())?;
            let url = url::Url::parse(&request.resource).map_err(|_| bad())?;
            if resource(&url.origin().ascii_serialization(),&request.resource).is_err()
                || (request.permissions_v2 && (table == "oauth_pending" || request.manage || request.media_offered || request.allow_media))
                || (request.manage && !request.write)
                || (request.media_offered && !request.manage)
                || (request.allow_media && (!request.media_offered || table == "oauth_pending"))
                || policy::challenge(&request.challenge).is_err() { return Err(bad()); }
        }
    }
    // Pre-management metadata remains valid before the additive startup upgrade.
    let management: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='oauth_management')",[],|r|r.get(0))?;
    if management && c.prepare("SELECT 1 FROM oauth_management m LEFT JOIN oauth_grants g ON g.id=m.grant_id WHERE g.id IS NULL OR g.write_scope<>1")?.exists([])? {
        return Err(bad());
    }
    let media: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='oauth_preview_media')",[],|r|r.get(0))?;
    if media && (!management || c.prepare("SELECT 1 FROM oauth_preview_media p LEFT JOIN oauth_management m ON m.grant_id=p.grant_id WHERE m.grant_id IS NULL")?.exists([])?) {
        return Err(bad());
    }
    let permissions_v2: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='oauth_permissions_v2')",[],|r|r.get(0))?;
    if permissions_v2 {
        if c.prepare("SELECT 1 FROM oauth_permissions_v2 v LEFT JOIN oauth_grants g ON g.id=v.grant_id WHERE g.id IS NULL")?.exists([])? {
            return Err(bad());
        }
        for (exists, table) in [(management,"oauth_management"),(media,"oauth_preview_media")] {
            if exists && c.prepare(&format!("SELECT 1 FROM oauth_permissions_v2 v JOIN {table} l ON l.grant_id=v.grant_id"))?.exists([])? {
                return Err(bad());
            }
        }
    }
    // Absent before the additive startup upgrade.
    let documents: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='oauth_client_documents')",[],|r|r.get(0))?;
    let mut document = documents.then(|| c.prepare("SELECT redirect,name FROM oauth_client_documents WHERE grant_id=?1")).transpose()?;
    if documents && c.prepare("SELECT 1 FROM oauth_client_documents d LEFT JOIN oauth_grants g ON g.id=d.grant_id WHERE g.id IS NULL")?.exists([])? {
        return Err(bad());
    }
    let mut q = c.prepare("SELECT id,client,resource FROM oauth_grants")?;
    let mut rows = q.query([])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let identity: String = row.get(1)?;
        let target: String = row.get(2)?;
        let url = url::Url::parse(&target).map_err(|_| bad())?;
        let own: Option<(String,String)> = match &mut document {
            Some(q) => q.query_row([&id],|r| Ok((r.get(0)?,r.get(1)?))).optional()?,
            None => None,
        };
        let known = match own {
            Some((redirect,name)) => documents::bound(&identity,&redirect,&name).is_ok(),
            None => clients::stored_client(c,&identity).is_ok(),
        };
        if crypto::bearer(&id).is_err() || !known
            || resource(&url.origin().ascii_serialization(),&target).is_err() { return Err(bad()); }
    }
    if c.prepare("SELECT 1 FROM oauth_grants g JOIN accounts a ON a.id=g.account_id WHERE g.generation>a.generation OR (g.revoked=0 AND (g.generation<>a.generation OR a.enabled<>1 OR a.provisioning_state<>'ready'))")?.exists([])? {
        return Err(bad());
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(crate) enum BearerFailure { Missing, Invalid, InsufficientScope, ManagementConsentRequired }
/// Both HTTP challenges and any hosted-client tool-level challenge must reuse
/// this server-built value. No request strings are interpolated in the header.
pub(crate) struct BearerChallenge {
    pub status: axum::http::StatusCode,
    pub value: String,
}
impl Service {
    pub(crate) fn mcp_challenge(&self, failure: BearerFailure, access: impl Into<Access>) -> BearerChallenge {
        use axum::http::StatusCode;
        let access = access.into();
        let (status,error,scope) = match failure {
            BearerFailure::Missing => (StatusCode::UNAUTHORIZED,"",policy::BOTH),
            BearerFailure::Invalid => (StatusCode::UNAUTHORIZED,", error=\"invalid_token\", error_description=\"Credential unavailable\"",policy::BOTH),
            BearerFailure::InsufficientScope => (StatusCode::FORBIDDEN,", error=\"insufficient_scope\", error_description=\"Additional collection permission required\"",access.scope()),
            BearerFailure::ManagementConsentRequired => (StatusCode::FORBIDDEN,", error=\"insufficient_scope\", error_description=\"Reconnect Meguri and choose Read + Write\"",access.scope()),
        };
        BearerChallenge { status,value:format!("Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource/mcp\", scope=\"{scope}\"{error}",self.config.origin()) }
    }
}
