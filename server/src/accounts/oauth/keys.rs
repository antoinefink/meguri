// SPDX-License-Identifier: MIT
//! API keys (meguri-sync-api P1, P5). A key resolves to the same `Authority`
//! as an OAuth grant, so every later check of collection work is shared.
use super::*;
use crate::accounts::passkeys::check_verified;

pub(crate) const PREFIX: &str = "meguri_";
/// The client label of every key in logs and receipts; never an OAuth client.
pub(crate) const CLIENT: &str = "api-key";
const MAX_KEYS: i64 = 20;
const USE_SECONDS: i64 = 3600;

#[derive(Serialize)]
pub(crate) struct KeySummary {
    id: String,
    name: String,
    access: &'static str,
    created_at: String,
    last_used_at: Option<String>,
}
#[derive(Serialize)]
pub(crate) struct KeyList { account_id: String, keys: Vec<KeySummary> }
#[derive(Serialize)]
pub(crate) struct NewKey { account_id: String, key: String, details: KeySummary }
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum KeyAccess { Read, ReadWrite }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateKey { name: String, access: KeyAccess }

/// The digest of a well-formed key, or None for any other bearer.
pub(super) fn digest(token: &str) -> Option<[u8; 32]> {
    crypto::bearer(token.strip_prefix(PREFIX)?).ok()
}
/// The current credential generation is part of the authority although keys
/// outlive it: plans, cursors and safety points are bound to that generation.
pub(super) fn resolve(c: &Connection, hash: [u8; 32]) -> Result<Authority> {
    let mut authority = c.query_row(
        "SELECT k.account_id,a.generation,k.id,k.write_access FROM api_keys k JOIN accounts a ON a.id=k.account_id
         WHERE k.hash=?1 AND a.enabled=1 AND a.provisioning_state='ready'",
        [hash.as_slice()], |r| {
            let write: bool = r.get(3)?;
            Ok(Authority { credential: Credential::Key, id: r.get(0)?, generation: r.get(1)?, data_epoch: 0,
                grant: r.get(2)?, client: CLIENT.into(), resource: String::new(), write, manage: write,
                allow_media: false, permissions_v2: true, required: Access::Read, hash, expires: i64::MAX })
        }).optional()?.ok_or(Error::new("invalid_token"))?;
    authority.data_epoch = crate::storage::reset::admitted_epoch(c, &authority.id)?;
    Ok(authority)
}
/// Best effort and at most hourly, so reads stay reads.
fn record_use(c: &Connection, id: &str) -> Result<()> {
    let now = now();
    let due = "id=?1 AND (last_used_at IS NULL OR last_used_at<=?2)";
    if c.prepare(&format!("SELECT 1 FROM api_keys WHERE {due}"))?.exists(params![id, now - USE_SECONDS])? {
        c.busy_timeout(std::time::Duration::ZERO)?;
        c.execute(&format!("UPDATE api_keys SET last_used_at=?3 WHERE {due}"), params![id, now - USE_SECONDS, now])?;
    }
    Ok(())
}
fn list(c: &Connection, account: &str) -> Result<Vec<KeySummary>> {
    let mut q = c.prepare("SELECT id,name,write_access,created_at,last_used_at FROM api_keys WHERE account_id=?1 ORDER BY created_at,rowid")?;
    let mut rows = q.query([account])?;
    let mut keys = Vec::new();
    while let Some(r) = rows.next()? {
        keys.push(KeySummary { id: r.get(0)?, name: r.get(1)?, access: policy::access_label(r.get(2)?, false),
            created_at: timestamp(r.get(3)?)?, last_used_at: r.get::<_, Option<i64>>(4)?.map(timestamp).transpose()? });
    }
    Ok(keys)
}
/// For the events that end every credential of an account, not for a password
/// change. Offline recovery can still see metadata from before this table.
pub(crate) fn end_keys(c: &Connection, account: &str) -> Result<()> {
    if c.prepare("SELECT 1 FROM sqlite_schema WHERE type='table' AND name='api_keys'")?.exists([])? {
        c.execute("DELETE FROM api_keys WHERE account_id=?1", [account])?;
    }
    Ok(())
}
impl Service {
    pub(super) async fn key_authority(&self, hash: [u8; 32], access: Access) -> Result<Authority> {
        self.metadata.run(move |c| {
            let authority = {
                let tx = c.transaction()?;
                admission(&tx)?;
                resolve(&tx, hash)?.require(access)?
            };
            let _ = record_use(c, &authority.grant);
            Ok(authority)
        }).await
    }
    pub(crate) async fn api_keys(&self, authority: BrowserAuthority) -> Result<KeyList> {
        self.metadata.run(move |c| {
            let tx = c.transaction()?;
            admission(&tx)?;
            let account_id = check_browser(&tx, &authority, "authentication_failed")?.identity.id;
            Ok(KeyList { keys: list(&tx, &account_id)?, account_id })
        }).await
    }
    pub(crate) async fn create_api_key(&self, authority: BrowserAuthority, input: CreateKey) -> Result<NewKey> {
        let name = crate::passkey::passkey_name(&input.name)?;
        let write = matches!(input.access, KeyAccess::ReadWrite);
        let key = format!("{PREFIX}{}", crypto::random_token()?);
        let hash = digest(&key).ok_or(Error::new("internal_error"))?;
        let id = crypto::random_token()?;
        self.metadata.run(move |c| {
            let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
            admission(&tx)?;
            let account_id = check_verified(&tx, &authority)?.identity.id;
            if tx.query_row("SELECT count(*) FROM api_keys WHERE account_id=?1", [&account_id], |r| r.get::<_, i64>(0))? >= MAX_KEYS {
                return Err(Error::new("api_key_limit"));
            }
            let created = now();
            tx.execute("INSERT INTO api_keys(id,account_id,hash,name,write_access,created_at) VALUES(?1,?2,?3,?4,?5,?6)",
                params![id, account_id, hash.as_slice(), name, write, created])?;
            tx.commit()?;
            Ok(NewKey { account_id, key, details: KeySummary { id, name, access: policy::access_label(write, false),
                created_at: timestamp(created)?, last_used_at: None } })
        }).await
    }
    /// Same barrier order and answer as `oauth_revoke`.
    pub(crate) async fn revoke_api_key(&self, authority: BrowserAuthority, id: String) -> Result<RevokeResult> {
        let target = self.metadata.run({
            let authority = authority.clone();
            move |c| {
                admission(c)?;
                Ok(check_browser(c, &authority, "authentication_failed")?.identity.id)
            }
        }).await?;
        let gate = self.barriers.get(&target)?;
        let guard = gate.enter().await;
        self.pause("api_key_revoke_with_barrier").await;
        self.metadata.run(move |c| {
            let _publication = (gate, guard);
            let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
            admission(&tx)?;
            let account_id = check_browser(&tx, &authority, "authentication_failed")?.identity.id;
            tx.execute("DELETE FROM api_keys WHERE id=?1 AND account_id=?2", params![id, account_id])?;
            tx.commit()?;
            Ok(RevokeResult { account_id })
        }).await
    }
}
