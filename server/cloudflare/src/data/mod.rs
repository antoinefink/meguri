// SPDX-License-Identifier: MIT
//! Shared-collection web operations and account-local recovery points.
//!
//! The host serializes dispatch and atomically commits metadata, VFS blocks,
//! file publications and retirements. No method is safe outside that boundary.
mod browse;
#[cfg(test)]
mod maintenance_regressions;
mod recovery;
mod retention;
mod storage;
#[cfg(test)]
mod tests;

use crate::web::{Request, Response};
use crate::{
    Error, Result,
    authority::{self, Authority},
    files::{self, File},
};
pub(crate) use recovery::{
    erase_account, maintain_account, maintenance_accounts, retained_blob, snapshot,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
pub(crate) use storage::{account_storage, summary_storage};

pub(crate) fn install(c: &Connection) -> Result<()> {
    c.execute_batch(include_str!("schema.sql"))?;
    c.execute(
        "INSERT INTO data_settings VALUES(1,?1)",
        [files::random::<32>().as_slice()],
    )?;
    Ok(())
}

/// Shared private signing key, including cross-surface note revision handles.
pub(crate) fn backend(c: &Connection) -> Result<crate::collection::mcp::Backend> {
    let key: Vec<u8> = c.query_row("SELECT token_key FROM data_settings WHERE id=1", [], |r| {
        r.get(0)
    })?;
    Ok(crate::collection::mcp::Backend::new(
        key.try_into().map_err(|_| unavailable())?,
    ))
}

/// The exact native P4 seeded position calculation; entropy is only for GUIDs.
pub(crate) struct Runtime {
    now: i64,
}
impl Runtime {
    pub(crate) fn new(now: i64) -> Self {
        Self { now }
    }
}
impl crate::collection::mcp::WriteRuntime for Runtime {
    fn now_millis(&self) -> Result<i64> {
        if self.now <= 0 {
            return Err(unavailable());
        }
        Ok(self.now)
    }
    fn guid_random_u64(&self) -> Result<u64> {
        Ok(u64::from_le_bytes(files::random::<8>()))
    }
    fn random_position(&self, counter: u32) -> Result<u32> {
        use rand::{Rng, SeedableRng, rngs::StdRng};
        Ok(StdRng::seed_from_u64(u64::from(counter)).random_range(1..counter.max(1000)))
    }
}

fn unavailable() -> Error {
    Error::new("storage_unavailable")
}
fn invalid() -> Error {
    Error::new("invalid_request")
}
fn busy() -> Error {
    Error::new("busy")
}

/// Recheck the captured publication as well as credentials. U1's ordinary
/// recheck deliberately permits fresh work after an incremental revision.
fn fence(c: &Connection, a: &Authority, enabled: bool) -> Result<()> {
    authority::serving(c)?;
    let found = c.query_row("SELECT 1 FROM accounts WHERE id=?1 AND generation=?2 AND epoch=?3 AND current=?4 AND revision=?5 AND (?6=0 OR enabled=1)",
        params![a.id,a.generation,a.epoch,a.current,a.revision,enabled], |_| Ok(())).optional()?.is_some();
    if found {
        Ok(())
    } else {
        Err(Error::new("stale_authority"))
    }
}
fn expected(req: &Request, a: &Authority, required: bool) -> Result<()> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let Some(value) = req.headers.get("x-meguri-expected-account") else {
        return if required { Err(invalid()) } else { Ok(()) };
    };
    let bytes = URL_SAFE_NO_PAD.decode(value).map_err(|_| invalid())?;
    if bytes.len() != 32 || URL_SAFE_NO_PAD.encode(&bytes) != *value {
        return Err(invalid());
    }
    if value != &a.id {
        return Err(Error::new("stale_authority"));
    }
    Ok(())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}
fn check_body(body: &[u8]) -> Result<()> {
    if body.len() > crate::collection::mcp::MAX_REQUEST_BYTES {
        return Err(Error::new("request_too_large"));
    }
    let (mut depth, mut quoted, mut escaped) = (0usize, false, false);
    for &byte in body {
        if quoted {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                quoted = false;
            }
        } else {
            match byte {
                b'"' => quoted = true,
                b'{' | b'[' => {
                    depth += 1;
                    if depth > 16 {
                        return Err(invalid());
                    }
                }
                b'}' | b']' => depth = depth.checked_sub(1).ok_or_else(invalid)?,
                _ => {}
            }
        }
    }
    Ok(())
}
fn parse<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T> {
    check_body(body)?;
    if body.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{') {
        return Err(invalid());
    }
    serde_json::from_slice(body).map_err(|_| invalid())
}
fn response(value: impl Serialize) -> Result<Response> {
    Ok(Response {
        status: 200,
        headers: BTreeMap::from([
            (
                "content-type".into(),
                "application/json; charset=utf-8".into(),
            ),
            ("cache-control".into(), "no-store".into()),
            ("x-content-type-options".into(), "nosniff".into()),
            ("referrer-policy".into(), "no-referrer".into()),
            (
                "content-security-policy".into(),
                "default-src 'none'; frame-ancestors 'none'".into(),
            ),
        ]),
        body: serde_json::to_vec(&json!({"data":value}))?,
    })
}

/// Session/CSRF checks and active-round write exclusion belong to the caller.
/// Caller must also reject duplicate security headers before constructing maps.
pub(crate) fn handle(
    c: &Connection,
    req: &Request,
    body: &[u8],
    user: Option<&Authority>,
    now: i64,
) -> Result<Response> {
    let a = user.ok_or(Error::new("authentication_failed"))?;
    authority::recheck(c, a)?;
    if !req.query.is_empty() || now < 0 {
        return Err(invalid());
    }
    if req.method == "POST" {
        if req.headers.get("origin") != Some(&req.origin) {
            return Err(Error::new("origin_rejected"));
        }
        if !req.headers.get("content-type").is_some_and(|s| {
            let mut parts = s.split(';');
            parts
                .next()
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))
                && parts.all(|v| v.trim().eq_ignore_ascii_case("charset=utf-8"))
        }) {
            return Err(Error::new("unsupported_content_type"));
        }
        check_body(body)?;
    } else if req.method != "GET" || !body.is_empty() {
        return Err(Error::new("route_not_found"));
    }
    if req.path == "/api/admin/backup-storage" {
        let admin: bool = c.query_row(
            "SELECT administrator FROM accounts WHERE id=?1",
            [&a.id],
            |r| r.get(0),
        )?;
        if !admin {
            return Err(Error::new("permission_denied"));
        }
        return if req.method == "GET" {
            response(storage::backup_status(c)?)
        } else {
            let destination: storage::Destination = parse(body)?;
            destination.validate()?;
            // No outbound request: Workers cannot guarantee the pinned IP
            // policy required by native backup storage. Never save credentials.
            Err(Error::new("backup_storage_unavailable"))
        };
    }
    if let Some(op) = req.path.strip_prefix("/api/me/browse/") {
        expected(req, a, true)?;
        if req.method != "POST" {
            return Err(Error::new("route_not_found"));
        }
        return response(browse::handle(c, a, op, body, now)?);
    }
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/me/backups") => {
            expected(req, a, false)?;
            fence(c, a, true)?;
            response(json!({"account_id":a.id,"backups":recovery::history(c,&a.id)?}))
        }
        ("GET", "/api/me/storage") => {
            fence(c, a, true)?;
            response(account_storage(c, a)?)
        }
        ("POST", path) => {
            let id = path
                .strip_prefix("/api/me/backups/")
                .and_then(|s| s.strip_suffix("/restore"))
                .filter(|s| !s.is_empty() && !s.contains('/'))
                .ok_or(Error::new("route_not_found"))?;
            expected(req, a, false)?;
            let _: Empty = parse(body)?;
            recovery::restore(c, a, id, now)?;
            response(json!({"account_id":a.id}))
        }
        _ => Err(Error::new("route_not_found")),
    }
}
