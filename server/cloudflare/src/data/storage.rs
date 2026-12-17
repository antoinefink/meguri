// SPDX-License-Identifier: MIT
//! Live logical accounting and physical recovery accounting are distinct.
use super::*;
#[derive(Serialize)]
pub(crate) struct AccountStorage {
    collection_bytes: u64,
    media_bytes: u64,
    total_bytes: u64,
}
/// Match native web semantics: current collection plus distinct live media.
pub(crate) fn account_storage(c: &Connection, a: &Authority) -> Result<AccountStorage> {
    fence(c, a, true)?;
    summary_storage(c, a)
}
pub(crate) fn summary_storage(c: &Connection, a: &Authority) -> Result<AccountStorage> {
    fence(c, a, false)?;
    let collection_bytes = File::open(&a.current)?.len()?;
    let media_bytes:u64=c.query_row("SELECT coalesce(sum(size),0) FROM media_blobs b WHERE account=?1 AND EXISTS(SELECT 1 FROM media_names n WHERE n.account=b.account AND n.blob=b.blob)",[&a.id],|r|r.get(0))?;
    Ok(AccountStorage {
        collection_bytes,
        media_bytes,
        total_bytes: collection_bytes
            .checked_add(media_bytes)
            .ok_or_else(unavailable)?,
    })
}
#[derive(Serialize)]
pub(crate) struct RecoveryStorage {
    pub collection_bytes: u64,
    pub media_bytes: u64,
}
/// Unique retained files plus backup-only immutable blobs. This supplements
/// live accounting; the host must count actual blocks, stages and metadata too.
pub(crate) fn recovery_storage(c: &Connection, account: &str) -> Result<RecoveryStorage> {
    let collection_bytes = c.query_row(
        "SELECT coalesce(sum(size),0) FROM data_payloads WHERE account=?1",
        [account],
        |r| r.get(0),
    )?;
    let media_bytes=c.query_row("SELECT coalesce(sum(size),0) FROM data_media_files b WHERE account=?1 AND NOT EXISTS(SELECT 1 FROM media_names n WHERE n.account=b.account AND n.blob=b.blob) AND EXISTS(SELECT 1 FROM data_point_media m JOIN data_points p ON p.id=m.point WHERE p.account=b.account AND m.blob=b.blob)",[account],|r|r.get(0))?;
    Ok(RecoveryStorage {
        collection_bytes,
        media_bytes,
    })
}
pub(super) fn backup_status(c: &Connection) -> Result<Value> {
    let count: u64 = c.query_row("SELECT count(*) FROM data_points", [], |r| r.get(0))?;
    Ok(
        json!({"deployment":"cloudflare","previous_storage":"disk","current_storage":"disk","destination":null,
        "remaining_local_points":count,"remote_points":0}),
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Destination {
    endpoint: String,
    bucket: String,
    region: String,
    access_key_id: String,
    secret_access_key: String,
}
impl Destination {
    pub(super) fn validate(&self) -> Result<()> {
        if [
            &self.endpoint,
            &self.bucket,
            &self.region,
            &self.access_key_id,
            &self.secret_access_key,
        ]
        .iter()
        .any(|s| s.is_empty() || s.len() > 4096 || s.chars().any(char::is_control))
        {
            return Err(invalid());
        }
        let host = self.endpoint.strip_prefix("https://").ok_or_else(invalid)?;
        if host.is_empty()
            || !host.is_ascii()
            || host.contains(['@', '?', '#', '\\'])
            || host.chars().any(char::is_whitespace)
        {
            return Err(invalid());
        }
        Ok(())
    }
}
