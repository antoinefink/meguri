// SPDX-License-Identifier: MIT
use super::*;

pub(super) struct Capability {
    pub issuer: String,
    pub target: Option<String>,
}

/// Validates the issue-time administrator generation and target generation on
/// every read, including the final post-hash transaction. Issuer sign-out alone
/// does not invalidate already issued links; credential revocation does.
pub(super) fn capability(
    db: &Connection,
    digest: &[u8; 32],
    kind: &str,
    now: i64,
) -> Result<Capability> {
    let row:Option<(String,String,i64,Option<String>,Option<i64>,i64,String)> = db.query_row(
        "SELECT kind,issuer,issuer_generation,target,target_generation,expires,state FROM web_capabilities WHERE digest=?1",
        [digest.as_slice()], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))).optional()?;
    let (stored_kind, issuer, generation, target, target_generation, expires, state) =
        row.ok_or(Error::new("capability_invalid"))?;
    if stored_kind != kind || state != "available" || now >= expires {
        return Err(Error::new("capability_invalid"));
    }
    let valid:bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?1 AND generation=?2 AND enabled=1 AND administrator=1 AND current<>'')",
        params![issuer,generation], |r|r.get(0))?;
    if !valid {
        return Err(Error::new("capability_invalid"));
    }
    if kind == "reset" {
        let id = target.as_deref().ok_or(Error::new("capability_invalid"))?;
        let valid:bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?1 AND generation=?2 AND enabled=1 AND current<>'')",
            params![id,target_generation], |r|r.get(0))?;
        if !valid {
            return Err(Error::new("capability_invalid"));
        }
    }
    Ok(Capability { issuer, target })
}

pub(super) fn available_name(db: &Connection, username: &str) -> Result<()> {
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM accounts WHERE username=?1)",
        [username],
        |r| r.get(0),
    )?;
    if exists {
        return Err(Error::new("username_unavailable"));
    }
    Ok(())
}

/// Reuse the production schema by path; never copy it into this target.
/// Host file staging/publication must join the caller's durable transaction.
pub(crate) fn empty_collection(now: i64) -> Result<files::File> {
    let file = files::File::create("collection")?;
    let db = authority::connection(&file.name, true)?;
    db.execute_batch(include_str!("../../../src/collection/schema.sql"))?;
    db.execute("INSERT INTO col(id,crt,mod,scm,ver,dty,usn,ls,conf,models,decks,dconf,tags) VALUES(1,?1,0,?2,18,0,0,0,'','','','','')", params![now/1000,now])?;
    drop(db);
    file.publish()?;
    Ok(file)
}

pub(super) fn create(
    db: &Connection,
    username: &str,
    password: &str,
    admin: bool,
    now: i64,
) -> Result<String> {
    let count: i64 = db.query_row("SELECT count(*) FROM accounts", [], |r| r.get(0))?;
    if count >= 32 {
        return Err(Error::new("rate_limited"));
    }
    let id = files::token();
    let file = empty_collection(now)?;
    db.execute("INSERT INTO accounts(id,username,password,generation,epoch,enabled,administrator,current,revision,media_usn) VALUES(?1,?2,?3,1,1,1,?4,?5,0,0)",
        params![id,username,password,admin,file.name])?;
    register_file(db, &id, &file.name)?;
    Ok(id)
}

pub(super) fn another_admin(db: &Connection, id: &str) -> Result<()> {
    let exists:bool = db.query_row("SELECT EXISTS(SELECT 1 FROM accounts WHERE id<>?1 AND administrator=1 AND enabled=1 AND current<>'')", [id], |r|r.get(0))?;
    if !exists {
        return Err(Error::new("sole_administrator"));
    }
    Ok(())
}

/// The manifest intentionally has no time-formatting feature. Construct the
/// RFC3339 UTC representation from time's checked calendar components.
fn timestamp(ms: i64) -> Result<String> {
    let t = time::OffsetDateTime::from_unix_timestamp(ms / 1000)
        .map_err(|_| Error::new("storage_unavailable"))?;
    if !(0..=9999).contains(&t.year()) {
        return Err(Error::new("storage_unavailable"));
    }
    Ok(format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        t.year(),
        u8::from(t.month()),
        t.day(),
        t.hour(),
        t.minute(),
        t.second()
    ))
}

pub(super) fn link(
    db: &Connection,
    actor: &BrowserAuthority,
    target: Option<&str>,
    now: i64,
) -> Result<Value> {
    administrator(db, actor, now)?;
    let (kind, expires, generation) = if let Some(id) = target {
        let generation: Option<i64> = db
            .query_row(
                "SELECT generation FROM accounts WHERE id=?1 AND enabled=1 AND current<>''",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        let generation = generation.ok_or(Error::new("route_not_found"))?;
        if id == actor.id {
            another_admin(db, id)?;
        }
        db.execute(
            "UPDATE web_capabilities SET state='revoked' WHERE kind='reset' AND target=?1",
            [id],
        )?;
        ("reset", add(now, 30 * 60_000)?, Some(generation))
    } else {
        ("invite", add(now, 7 * DAY)?, None)
    };
    // Bound capability metadata even if an administrator repeatedly creates
    // links without redemption. Expired/consumed entries can be discarded.
    db.execute(
        "DELETE FROM web_capabilities WHERE expires<=?1 OR state<>'available'",
        [now],
    )?;
    let count: i64 = db.query_row("SELECT count(*) FROM web_capabilities", [], |r| r.get(0))?;
    if count >= 1024 {
        return Err(Error::new("rate_limited"));
    }
    let token = files::token();
    let digest = credential::bearer(&token)?;
    db.execute(
        "INSERT INTO web_capabilities VALUES(?1,?2,?3,?4,?5,?6,?7,'available')",
        params![
            digest.as_slice(),
            kind,
            actor.id,
            actor.generation,
            target,
            generation,
            expires
        ],
    )?;
    Ok(
        json!({"url":format!("{}/{}#token={token}",origin(db)?,if kind=="reset" {"reset"} else {"invite"}),"expires_at":timestamp(expires)?}),
    )
}

pub(super) fn disable(db: &Connection, actor: &BrowserAuthority, id: &str, now: i64) -> Result<()> {
    administrator(db, actor, now)?;
    let target: Option<(bool, bool, i64)> = db
        .query_row(
            "SELECT administrator,enabled,generation FROM accounts WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let (admin, enabled, generation) = target.ok_or(Error::new("route_not_found"))?;
    if admin && enabled {
        another_admin(db, id)?;
    }
    let generation = generation
        .checked_add(1)
        .ok_or(Error::new("storage_unavailable"))?;
    db.execute(
        "UPDATE accounts SET enabled=0,generation=?2 WHERE id=?1",
        params![id, generation],
    )?;
    revoke(db, id)
}

/// U2b may replace null storage with its measured result, then recheck the
/// original browser authority after releasing file snapshots before responding.
pub(crate) fn summary(db: &Connection, id: &str) -> Result<Value> {
    let mut value = identity(db, id)?;
    let (enabled, current): (bool, String) = db.query_row(
        "SELECT enabled,current FROM accounts WHERE id=?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    value["enabled"] = json!(enabled);
    value["provisioning_state"] = json!(if current.is_empty() {
        "provisioning"
    } else {
        "ready"
    });
    let a = crate::service::account(db, id)?;
    value["storage"] = crate::data::summary_storage(db, &a)
        .ok()
        .and_then(|v| serde_json::to_value(v).ok())
        .unwrap_or(Value::Null);
    Ok(value)
}
pub(super) fn list(db: &Connection) -> Result<Vec<Value>> {
    let mut q = db.prepare("SELECT id FROM accounts ORDER BY username,id")?;
    let ids = q
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    ids.iter().map(|id| summary(db, id)).collect()
}
