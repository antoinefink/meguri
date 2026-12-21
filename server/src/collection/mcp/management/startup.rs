// SPDX-License-Identifier: MIT
//! Exclusive startup only, after lifecycle recovery and before serving requests.
//! This proves journal outcomes; it grants no MCP authority and never writes a
//! collection. Unreadable/ambiguous evidence retains the durable account fence.
use super::*;
use crate::storage::{self, DataRoot};
use rusqlite::OpenFlags;
use std::collections::BTreeMap;

const MAX_OPERATIONS: usize = 1024;
const MAX_BYTES: usize = 64 * 1024 * 1024;

pub(crate) fn reconcile(root: &DataRoot, key: [u8; 32]) -> Result<()> {
    let metadata = storage::inspect(root.database())?;
    crate::accounts::admission(&metadata)?;
    let path = root.state().join("mcp-operations.sqlite");
    let journal = journal::Journal::open(&path)?;
    storage::private_collection_file(&path)?;
    // Catalogue reads are separate from Journal's FULL-synchronous status
    // writes. Both connections enable secure deletion before any recovery SQL.
    let catalogue = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_NOFOLLOW | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    catalogue.busy_timeout(std::time::Duration::ZERO)?;
    catalogue.pragma_update(None, "trusted_schema", false)?;
    catalogue.pragma_update(None, "secure_delete", true)?;
    let mut accounts = BTreeMap::<String, Vec<i64>>::new();
    {
        let mut q = catalogue.prepare("SELECT seq,account FROM mcp_operations WHERE status='prepared' ORDER BY seq LIMIT ?1")?;
        let mut rows = q.query([MAX_OPERATIONS as i64])?;
        while let Some(row) = rows.next()? {
            // Opaque synthetic rows are fences, never startup failures or paths.
            let Ok(account) = row.get_ref(1)?.as_str() else { continue };
            if account.len() > 128 || crypto::bearer(account).is_err() { continue; }
            accounts.entry(account.into()).or_default().push(row.get(0)?);
        }
    }
    let backend = Backend::new(key);
    let mut remaining = MAX_BYTES;
    for (account, sequences) in accounts {
        // A damaged or pending account must not bar recovery of another one.
        let _ = reconcile_account(root, &metadata, &catalogue, &journal, &backend,
            &account, &sequences, &mut remaining);
    }
    Ok(())
}

fn reconcile_account(root: &DataRoot, metadata: &Connection, catalogue: &Connection,
    journal: &journal::Journal, backend: &Backend, account: &str,
    sequences: &[i64], remaining: &mut usize,
) -> Result<()> {
    let Some(active) = crate::accounts::read_account(metadata, account)?
        .filter(|a| a.enabled && a.state == "ready") else { return Ok(()) };
    let epoch = storage::reset::admitted_epoch(metadata, account)?;
    if storage::deletion::read(metadata, account)?.is_some() { return Ok(()); }
    let path = root.collection_path(account)?;
    let directory = path.parent().and_then(Path::file_name).and_then(|p| p.to_str())
        .ok_or_else(|| Error::new("storage_unavailable"))?;
    let current = Context { account: account.into(),
        publication: format!("{}:{epoch}:{directory}", active.generation) };
    let _pin = root.pin_collection(&path)?;
    let mut collection = super::super::super::schema::open_mcp(&path, false)?;
    // One account's SQLite work has the same instruction/time bounds as M12
    // staging. There are at most 1024 candidates and 64 MiB parsed per startup.
    let work = WorkBudget::bounded(&mut collection, 300_000, 12)?;
    let tx = work.0.unchecked_transaction()?;
    tx.query_row("SELECT mod FROM col WHERE id=1", [], |r| r.get::<_, i64>(0))?;
    for seq in sequences {
        let operation = read_operation(catalogue, *seq, account, remaining);
        let Ok(Some(mut op)) = operation else { continue };
        if same_collection(&op.plan.binding.context, &current)
            || op.post_context.as_ref().is_some_and(|post| same_collection(post, &current)) {
            // The helper uses the ORIGINAL revision context, including after
            // password rotation. Errors leave the intent fenced; never replay.
            let _ = super::reconcile_at(backend, &tx, journal, &mut op, &current);
        }
    }
    tx.commit()?;
    Ok(())
}

fn read_operation(c: &Connection, seq: i64, account: &str, remaining: &mut usize)
    -> Result<Option<journal::Operation>>
{
    let mut q = c.prepare("SELECT id,grant_id,publication,request_id,created,status,CASE WHEN typeof(body)='text' AND octet_length(body)<=?3 THEN body END FROM mcp_operations WHERE seq=?1 AND account=?2 AND status='prepared'")?;
    let mut rows = q.query(rusqlite::params![seq, account, *remaining as i64])?;
    let Some(row) = rows.next()? else { return Ok(None) };
    let Some(body) = row.get_ref(6)?.as_str_or_null().map_err(|_| unsupported())? else { return Ok(None) };
    *remaining -= body.len();
    meguri_model::json_text::parse(body).ok_or_else(unsupported)?;
    let op: journal::Operation = serde_json::from_str(body).map_err(|_| unsupported())?;
    // Do not let a malformed body redirect status() to a different operation.
    if op.operation_id != row.get::<_, String>(0)? || op.plan.binding.context.account != account
        || op.plan.binding.grant != row.get::<_, String>(1)?
        || op.plan.binding.context.publication != row.get::<_, String>(2)?
        || op.request_id != row.get::<_, String>(3)? || op.created != row.get::<_, i64>(4)?
        || op.status != row.get::<_, String>(5)? || op.status != "prepared"
        || op.created.checked_add(RETRY_SECONDS).is_none() || op.created.checked_add(PLAN_SECONDS).is_none()
        || op.plan.changes.len() > MAX_CHANGES || !valid_images(&op.plan.changes)
    { return Ok(None); }
    Ok(Some(op))
}

fn valid_images(changes: &[images::Change]) -> bool {
    changes.iter().all(|ch| {
        let l = &ch.layout;
        super::super::super::schema::TABLES.contains(&l.table.as_str())
            && !l.columns.is_empty() && l.columns.len() <= 256 && !l.keys.is_empty()
            && l.keys.len() == ch.key.len() && l.keys.iter().all(|i| *i < l.columns.len())
            && (ch.before.is_some() || ch.after.is_some())
            && ch.before.iter().chain(ch.after.iter()).all(|row| row.len() == l.columns.len()
                && l.keys.iter().enumerate().all(|(k, i)| row[*i] == ch.key[k]))
    })
}

#[cfg(test)]
#[path = "startup_tests.rs"]
mod tests;
