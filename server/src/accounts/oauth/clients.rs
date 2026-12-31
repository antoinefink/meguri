// SPDX-License-Identifier: MIT
//! Operator identities are immutable historical records. The active allowlist
//! is a startup-only snapshot, never recovered from the metadata history.
use super::*;
use crate::config::OperatorClient;

fn builtin(id: &str) -> Option<OperatorClient> {
    client(id).ok().map(|c| OperatorClient { id:c.id.into(), redirect:c.redirect.into(), name:c.name.into() })
}
fn has_history(c: &Connection) -> Result<bool> {
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='oauth_operator_clients')", [], |r| r.get(0))?)
}
pub(super) fn stored_client(c: &Connection, id: &str) -> Result<OperatorClient> {
    if let Some(record) = builtin(id) { return Ok(record); }
    if !has_history(c)? { return Err(Error::new("invalid_client")); }
    c.query_row("SELECT id,redirect,name FROM oauth_operator_clients WHERE id=?1", [id], |r| {
        Ok(OperatorClient { id:r.get(0)?, redirect:r.get(1)?, name:r.get(2)? })
    }).optional()?.ok_or(Error::new("invalid_client"))
}
/// The client of a pending request or code, and its hostname if only its own
/// document describes it (M19).
pub(super) fn requested(c: &Connection, request: &Authorization) -> Result<(OperatorClient, Option<String>)> {
    if let Some(name) = &request.document_name {
        return Ok((documents::bound(&request.client,&request.redirect,name)?, Some(documents::client_host(&request.client)?)));
    }
    let client = stored_client(c,&request.client)?;
    if client.redirect != request.redirect { return Err(Error::new("invalid_client")); }
    Ok((client, None))
}
pub(super) fn validate_history(c: &Connection) -> Result<()> {
    if !has_history(c)? { return Ok(()); }
    let mut q = c.prepare("SELECT id,redirect,name FROM oauth_operator_clients")?;
    let records = q.query_map([], |r| Ok(OperatorClient { id:r.get(0)?, redirect:r.get(1)?, name:r.get(2)? }))?;
    for (count, record) in records.enumerate() {
        if count >= crate::config::operator_clients::MAX_HISTORY
            || record?.validate().is_err() { return Err(Error::new("storage_unavailable")); }
    }
    Ok(())
}
impl Service {
    /// Reviewed clients: the immutable built-ins or this process's explicitly
    /// configured allowlist. History is never admission authority.
    pub(crate) fn oauth_client(&self, id: &str) -> Result<OperatorClient> {
        builtin(id).or_else(|| self.oauth_clients.iter().find(|c| c.id == id).cloned())
            .ok_or(Error::new("invalid_client"))
    }
    pub(crate) fn oauth_authorization(&self, p: &std::collections::BTreeMap<String,String>) -> Result<Authorization> {
        let c = self.oauth_client(required(p,"client_id")?)?;
        Authorization::parse_registered(self.config.origin(), p, &c.id, &c.redirect)
    }
    /// Exclusive startup ownership, before any request can run. A client that is
    /// no longer configured loses its authority for good, also in restored
    /// state; a client with the same registration keeps it. A changed one was
    /// refused above. Clients known by their own document keep theirs until the
    /// operator turns them off; those records are deleted, because a release
    /// without them cannot read the store. No live publication barrier is
    /// needed before serving.
    pub(crate) async fn oauth_start_clients(&self) -> Result<()> {
        let configured = self.oauth_clients.clone();
        let documents = self.oauth_documents.is_some();
        self.metadata.run(move |c| {
            let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute_batch("CREATE TABLE IF NOT EXISTS oauth_operator_clients (
                id TEXT PRIMARY KEY NOT NULL, redirect TEXT NOT NULL, name TEXT NOT NULL
            )")?;
            validate_history(&tx)?;
            for record in configured.iter() {
                match stored_client(&tx, &record.id) {
                    Ok(old) if &old != record => return Err(Error::field("mcp_clients")),
                    Ok(_) => {},
                    Err(e) if e.code == "invalid_client" => {
                        room(&tx, "oauth_operator_clients", crate::config::operator_clients::MAX_HISTORY as i64, 1)?;
                        tx.execute("INSERT INTO oauth_operator_clients(id,redirect,name) VALUES(?1,?2,?3)",
                            params![record.id, record.redirect, record.name])?;
                    },
                    Err(e) => return Err(e),
                }
            }
            let active = |id: &str| client(id).is_ok() || configured.iter().any(|c| c.id == id);
            if !documents {
                tx.execute("DELETE FROM oauth_grants WHERE id IN (SELECT grant_id FROM oauth_client_documents)", [])?;
            }
            let granted = tx.prepare("SELECT DISTINCT client FROM oauth_grants WHERE revoked=0 AND id NOT IN (SELECT grant_id FROM oauth_client_documents)")?
                .query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
            for id in granted.iter().filter(|id| !active(id)) {
                tx.execute("UPDATE oauth_grants SET revoked=1 WHERE client=?1 AND id NOT IN (SELECT grant_id FROM oauth_client_documents)", [id])?;
            }
            for table in ["oauth_pending", "oauth_codes"] {
                let mut q = tx.prepare(&format!("SELECT hash,request FROM {table}"))?;
                let mut rows = q.query([])?;
                let mut retire = Vec::new();
                while let Some(row) = rows.next()? {
                    let json: String = row.get(1)?;
                    let request: Authorization = serde_json::from_str(&json).map_err(|_| Error::new("storage_unavailable"))?;
                    if !(if request.document_name.is_some() { documents } else { active(&request.client) }) { retire.push(row.get::<_,Vec<u8>>(0)?); }
                }
                drop(rows); drop(q);
                for hash in retire { tx.execute(&format!("DELETE FROM {table} WHERE hash=?1"), [hash])?; }
            }
            prune(&tx)?;
            tx.commit()?;
            Ok(())
        }).await
    }
}
