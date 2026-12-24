// SPDX-License-Identifier: MIT
//! All authority is durable and outside transferable collections. U2 must use
//! these functions and this database, rather than a second account store.
use crate::{
    Error, Result, credential,
    files::{self, File},
};
use rusqlite::{Connection, OptionalExtension, config::DbConfig, params};
pub(crate) const VERSION: i64 = 4;
#[derive(Clone)]
pub(crate) struct Authority {
    pub id: String,
    pub generation: i64,
    pub epoch: i64,
    pub current: String,
    pub revision: i64,
}
pub(crate) fn connection(name: &str, create: bool) -> Result<Connection> {
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX
        | rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
        | if create {
            rusqlite::OpenFlags::SQLITE_OPEN_CREATE
        } else {
            rusqlite::OpenFlags::empty()
        };
    let mut db = Connection::open_with_flags(name, flags)?;
    harden(&mut db)?;
    db.execute_batch("PRAGMA journal_mode=MEMORY; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-2048; PRAGMA cache_spill=OFF; PRAGMA mmap_size=0;")?;
    let page_size: i64 = db.pragma_query_value(None, "page_size", |r| r.get(0))?;
    if !(512..=65536).contains(&page_size) || !(page_size as u64).is_power_of_two() {
        return Err(Error::new("invalid_collection"));
    }
    let page_size = u64::try_from(page_size).map_err(|_| Error::new("invalid_collection"))?;
    let max_pages = i64::try_from(crate::COLLECTION_LIMIT / page_size)
        .map_err(|_| Error::new("invalid_collection"))?;
    db.pragma_update(None, "max_page_count", max_pages)?;
    Ok(db)
}
pub(crate) fn harden(db: &mut Connection) -> Result<()> {
    for setting in [
        DbConfig::SQLITE_DBCONFIG_ENABLE_FKEY,
        DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA,
        DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER,
        DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW,
    ] {
        db.set_db_config(setting, false)?;
    }
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    db.pragma_update(None, "ignore_check_constraints", true)?;
    db.busy_timeout(std::time::Duration::ZERO)?;
    db.set_limit(
        rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH,
        4 * 1024 * 1024,
    )?;
    db.set_limit(rusqlite::limits::Limit::SQLITE_LIMIT_SQL_LENGTH, 256 * 1024)?;
    crate::collection::unicase::register(db)?;
    // Bound SQLite VM work for hostile structures independently of byte limits.
    let mut ticks = 0u32;
    db.progress_handler(
        10_000,
        Some(move || {
            ticks += 1;
            ticks > 20_000
        }),
    )?;
    Ok(())
}
pub(crate) fn open() -> Result<Connection> {
    let db = connection("metadata", true)?;
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version == 0 {
        let count: i64 = db.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))?;
        if count != 0 {
            return Err(Error::new("storage_version"));
        }
        db.execute_batch("BEGIN IMMEDIATE")?;
        db.execute_batch(include_str!("authority.sql"))?;
        crate::web::install(&db)?;
        crate::data::install(&db)?;
        crate::oauth::install(&db)?;
        crate::operator::install(&db)?;
        db.execute_batch("COMMIT")?;
    } else if matches!(version, 2 | 3) {
        db.execute_batch("BEGIN IMMEDIATE")?;
        upgrade(&db, version)?;
        db.execute_batch("COMMIT")?;
    } else if version != VERSION {
        return Err(Error::new("storage_version"));
    }
    Ok(db)
}
/// Additive only. The caller owns the transaction.
pub(crate) fn upgrade(db: &Connection, version: i64) -> Result<()> {
    if version == 2 {
        crate::oauth::upgrade_management(db)?;
    }
    crate::web::upgrade_passkeys(db)?;
    db.pragma_update(None, "user_version", VERSION)?;
    Ok(())
}
pub(crate) fn persist(db: Connection) -> Result<()> {
    drop(db);
    File::open("metadata")?.publish()
}
pub(crate) fn clock(db: &Connection, sampled: i64) -> Result<i64> {
    if sampled < 0 {
        return Err(Error::new("storage_unavailable"));
    }
    let previous: i64 =
        db.query_row("SELECT high_clock FROM installation WHERE id=1", [], |r| {
            r.get(0)
        })?;
    // A backwards wall clock cannot safely extend a credential or staging
    // lease. Refuse admission until a fresh sample reaches the durable floor.
    if sampled < previous {
        return Err(Error::new("storage_unavailable"));
    }
    let now = sampled;
    db.execute("UPDATE installation SET high_clock=?1 WHERE id=1", [now])?;
    Ok(now)
}
pub(crate) fn serving(db: &Connection) -> Result<()> {
    if db.query_row("SELECT closed FROM installation WHERE id=1", [], |r| {
        r.get::<_, bool>(0)
    })? {
        return Err(Error::new("admission_closed"));
    }
    Ok(())
}
/// Only digests of the edge's effective address enter durable limiter keys.
/// Old descriptors and old opcode-1 callers share the unknown-client bucket.
pub(crate) fn client_key(peer: &str) -> String {
    use sha2::{Digest, Sha256};
    use std::net::IpAddr;
    let address = peer
        .strip_suffix("/64")
        .unwrap_or(peer)
        .parse::<IpAddr>()
        .ok();
    let canonical = match address {
        Some(IpAddr::V4(ip)) if !peer.ends_with("/64") => ip.to_string(),
        Some(IpAddr::V6(ip)) => match ip.to_ipv4_mapped() {
            Some(ip) => ip.to_string(),
            None => {
                let mut octets = ip.octets();
                octets[8..].fill(0);
                format!("{}/64", std::net::Ipv6Addr::from(octets))
            }
        },
        _ => "unknown".into(),
    };
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(canonical.as_bytes()))
}
/// Native and service stages have independent budgets and a shared hard bound.
pub(crate) fn stage_room(db: &Connection, native: bool, anonymous: bool) -> Result<()> {
    let (total, own, unauthenticated): (i64, i64, i64) = db.query_row(
        "SELECT count(*),coalesce(sum((route GLOB '/sync/*' OR route GLOB '/msync/*')=?1),0),coalesce(sum(((route GLOB '/sync/*' OR route GLOB '/msync/*')=?1) AND account IS NULL),0) FROM stages",
        [native], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    if total >= 20
        || own >= (if native { 8 } else { 12 })
        || anonymous && unauthenticated >= (if native { 2 } else { 6 })
    {
        return Err(Error::new("rate_limited"));
    }
    Ok(())
}
pub(crate) fn bucket(db: &Connection, key: &str, now: i64, max: i64) -> Result<()> {
    let start = now / 60_000;
    db.execute("DELETE FROM buckets WHERE window<?1", [start])?;
    let prior: Option<(i64, i64)> = db
        .query_row(
            "SELECT window,count FROM buckets WHERE name=?1",
            [key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if prior.is_none() {
        let rows: i64 = db.query_row("SELECT count(*) FROM buckets", [], |r| r.get(0))?;
        if rows >= 10_000 {
            return Err(Error::new("rate_limited"));
        }
    }
    let count = match prior {
        Some((window, count)) if window >= start => {
            count.checked_add(1).ok_or(Error::new("rate_limited"))?
        }
        _ => 1,
    };
    if count > max {
        return Err(Error::new("rate_limited"));
    }
    db.execute("INSERT INTO buckets VALUES(?1,?2,?3) ON CONFLICT(name) DO UPDATE SET window=excluded.window,count=excluded.count",params![key,start,count])?;
    Ok(())
}
/// Bounds request rate. Each signed-in account has its own allowance, so
/// anonymous or rejected requests cannot exhaust it.
pub(crate) fn request_bucket(
    db: &Connection,
    family: &str,
    account: Option<&Authority>,
    now: i64,
) -> Result<()> {
    match account {
        Some(a) => bucket(db, &format!("{family}:account:{}", a.id), now, 3000),
        None => bucket(db, family, now, 3000),
    }
}
/// Check the pair atomically, so a refused client never spends the ceiling.
pub(crate) fn client_bucket(
    db: &Connection,
    family: &str,
    peer: &str,
    now: i64,
    max: i64,
    ceiling: i64,
) -> Result<()> {
    db.execute_batch("SAVEPOINT client_budget")?;
    let result = (|| {
        bucket(
            db,
            &format!("{family}:client:{}", client_key(peer)),
            now,
            max,
        )?;
        bucket(db, &format!("{family}:installation"), now, ceiling)
    })();
    if result.is_err() {
        db.execute_batch("ROLLBACK TO client_budget")?;
    }
    db.execute_batch("RELEASE client_budget")?;
    result
}
pub(crate) fn authenticate(db: &Connection, key: &str, _now: i64) -> Result<Authority> {
    let digest = credential::bearer(key).map_err(|_| Error::new("authentication_failed"))?;
    db.query_row("SELECT a.id,a.generation,a.epoch,a.current,a.revision FROM hostkeys k JOIN accounts a ON a.id=k.account AND a.generation=k.generation WHERE k.digest=?1 AND a.enabled=1",[digest.as_slice()],|r|Ok(Authority{id:r.get(0)?,generation:r.get(1)?,epoch:r.get(2)?,current:r.get(3)?,revision:r.get(4)?}))
        .optional()?.ok_or(Error::new("authentication_failed"))
}
pub(crate) fn recheck(db: &Connection, authority: &Authority) -> Result<()> {
    recheck_publication(db, authority)?;
    let enabled: bool = db.query_row(
        "SELECT enabled FROM accounts WHERE id=?1",
        [&authority.id],
        |r| r.get(0),
    )?;
    if enabled {
        Ok(())
    } else {
        Err(Error::new("stale_authority"))
    }
}
/// Target identity/publication fence, independent of whether it can sign in.
/// Administrative callers must separately authenticate and recheck the actor.
pub(crate) fn recheck_publication(db: &Connection, authority: &Authority) -> Result<()> {
    serving(db)?;
    let good=db.query_row("SELECT 1 FROM accounts WHERE id=?1 AND generation=?2 AND epoch=?3 AND current=?4 AND revision=?5",params![authority.id,authority.generation,authority.epoch,authority.current,authority.revision],|_|Ok(())).optional()?.is_some();
    if good {
        Ok(())
    } else {
        Err(Error::new("stale_authority"))
    }
}
pub(crate) fn sweep(db: &Connection, now: i64) -> Result<()> {
    let mut q = db.prepare("SELECT id FROM stages WHERE expires<=?1 LIMIT 32")?;
    let names = q
        .query_map([now], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    for name in names {
        if let Ok(file) = File::open(&name) {
            file.retire()?;
        }
        db.execute("DELETE FROM stages WHERE id=?1", [name])?;
    }
    Ok(())
}
// Password proofs are private, single-use, and host-I/O fenced.
pub(crate) enum Proof {
    Login {
        id: String,
        generation: i64,
        epoch: i64,
        hash: String,
        /// Set when the password itself did not sign in.
        app_code: Option<[u8; 32]>,
    },
}
pub(crate) fn prepare_login(
    db: &Connection,
    request: crate::login::Login,
    now: i64,
) -> Result<Proof> {
    let username =
        credential::username(&request.u).map_err(|_| Error::new("authentication_failed"))?;
    if request.p.len() > 1024 {
        return Err(Error::new("authentication_failed"));
    }
    let stored: Option<(String, i64, i64, String)> = db
        .query_row(
            "SELECT id,generation,epoch,password FROM accounts WHERE username=?1 AND enabled=1",
            [username],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    // Unknown identities still perform the same fixed-cost Argon2 policy.
    let Some((id, generation, epoch, hash)) = stored else {
        let _ = credential::hash_with_salt(&request.p, &files::random::<16>())?;
        return Err(Error::new("authentication_failed"));
    };
    let matched = credential::verify(&request.p, &hash);
    let has_password = !crate::web::passwordless(db, &id)?;
    let live_code = crate::web::live_app_code(db, &id, generation, &request.p, now)?;
    let app_code = match live_code {
        _ if matched && has_password => None,
        Some(code) => Some(code),
        None => return Err(Error::new("authentication_failed")),
    };
    Ok(Proof::Login {
        id,
        generation,
        epoch,
        hash,
        app_code,
    })
}
pub(crate) fn complete(db: &Connection, proof: Proof, now: i64) -> Result<Vec<u8>> {
    serving(db)?;
    match proof {
        Proof::Login {
            id,
            generation,
            epoch,
            hash,
            app_code,
        } => {
            let valid=db.query_row("SELECT 1 FROM accounts WHERE id=?1 AND generation=?2 AND epoch=?3 AND password=?4 AND enabled=1",params![id,generation,epoch,hash],|_|Ok(())).optional()?.is_some();
            if !valid {
                return Err(Error::new("stale_authority"));
            }
            let count: i64 = db.query_row(
                "SELECT count(*) FROM hostkeys WHERE account=?1",
                [&id],
                |r| r.get(0),
            )?;
            if count >= 64 {
                return Err(Error::new("rate_limited"));
            }
            match app_code {
                Some(code) => crate::web::consume_app_code(db, &id, generation, &code, now)?,
                None if crate::web::passwordless(db, &id)? => {
                    return Err(Error::new("authentication_failed"));
                }
                None => (),
            }
            let key = files::token();
            let digest = credential::bearer(&key)?;
            // Metadata v1 retains the legacy expiry column, but native keys
            // authenticate until revocation, including keys issued by old code.
            db.execute(
                "INSERT INTO hostkeys VALUES(?1,?2,?3,?4)",
                params![digest.as_slice(), id, generation, i64::MAX],
            )?;
            Ok(serde_json::to_vec(&serde_json::json!({"key":key}))?)
        }
    }
}

/// Private maintenance hook. Provider tooling must use the same synchronous
/// metadata/file transaction and retire retained runtimes before acknowledgement.
/// Reopening is an explicit operator action, never a recovery side effect.
pub(crate) fn set_closed(db: &Connection, closed: bool) -> Result<()> {
    if db.is_autocommit() {
        return Err(Error::new("storage_unavailable"));
    }
    db.execute("UPDATE installation SET closed=?1 WHERE id=1", [closed])?;
    Ok(())
}
