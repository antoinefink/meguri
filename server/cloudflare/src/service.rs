// SPDX-License-Identifier: MIT
//! Synchronous service integration. The host owns the outer block rollback
//! boundary; each error commits only accounting after reverting this savepoint.
use crate::{
    Error, Result,
    authority::{self, Authority},
    data,
    engine::{Engine, Output},
    files::{self, File},
    oauth, web,
};
use rusqlite::{Connection, OptionalExtension, params};
use std::{collections::BTreeMap, io::Read};

pub(crate) fn account(c: &Connection, id: &str) -> Result<Authority> {
    c.query_row(
        "SELECT generation,epoch,current,revision FROM accounts WHERE id=?1",
        [id],
        |r| {
            Ok(Authority {
                id: id.into(),
                generation: r.get(0)?,
                epoch: r.get(1)?,
                current: r.get(2)?,
                revision: r.get(3)?,
            })
        },
    )
    .optional()?
    .ok_or(Error::new("route_not_found"))
}
fn body(stage: &str, limit: usize) -> Result<Vec<u8>> {
    if stage.is_empty() {
        return Ok(Vec::new());
    }
    let file = File::open(stage)?;
    if file.len()? > limit as u64 {
        return Err(Error::new("request_too_large"));
    }
    let mut out = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut out)?;
    if out.len() > limit {
        return Err(Error::new("request_too_large"));
    }
    Ok(out)
}
fn service_lease(c: &Connection, req: &web::Request, stage: &str, now: i64) -> Result<()> {
    let valid: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM stages WHERE id=?1 AND route=?2 AND expires>?3)",
        params![stage, req.path, now],
        |r| r.get(0),
    )?;
    if valid {
        Ok(())
    } else {
        Err(Error::new("invalid_session"))
    }
}
fn persist(c: Connection) -> Result<()> {
    c.execute_batch("COMMIT")?;
    authority::persist(c)
}
fn mirrored_response(c: &Connection, r: &web::Response, now: i64) -> Result<()> {
    if let Some(pair) = r
        .headers
        .get("set-cookie")
        .and_then(|s| s.split(';').next())
    {
        if pair.len() > "__Host-meguri-session=".len() {
            let mut req = web::Request::new(
                "GET".into(),
                "/api/me".into(),
                String::new(),
                String::new(),
                BTreeMap::from([("cookie".into(), pair.into())]),
            );
            web::mirror(c, &mut req, now)?;
        }
    }
    Ok(())
}
fn data_route(path: &str) -> bool {
    path.starts_with("/api/me/browse/")
        || path.starts_with("/api/me/backups")
        || matches!(path, "/api/me/storage" | "/api/admin/backup-storage")
}
fn oauth_route(path: &str) -> bool {
    path == "/mcp"
        || path.starts_with("/oauth/")
        || path.starts_with("/.well-known/")
        || path.starts_with("/api/mcp/")
        || path.starts_with("/api/me/mcp-grants")
}
fn browser_oauth(path: &str) -> bool {
    matches!(
        path,
        "/api/mcp/authorization/read" | "/api/mcp/authorization/decide" | "/api/me/mcp-grants"
    ) || path.starts_with("/api/me/mcp-grants/")
}
fn authorize_body(c: &Connection, req: &web::Request, now: i64) -> Result<()> {
    if web::spends_account(&req.path) {
        match web::authenticate(c, req, now) {
            Ok(_) => (),
            Err(e) if e.code == "authentication_failed" => {
                web::attempts_for(c, req.client(), None, now)?;
                return Err(e);
            }
            Err(e) => return Err(e),
        }
    }
    if req.path.starts_with("/api/me/study/")
        || data_route(&req.path)
        || browser_oauth(&req.path)
        || req.path == "/api/password"
        || web::account_route(&req.path)
    {
        web::authorize(
            c,
            req,
            &[],
            now,
            req.path == "/api/admin/backup-storage",
            req.path.starts_with("/api/me/browse/") || req.path.starts_with("/api/me/study/"),
        )?;
    }
    Ok(())
}
/// Resolves who is sending a body, for capacity and rate classification.
fn classify_body(c: &Connection, req: &web::Request, now: i64) -> Result<oauth::BodyAdmission> {
    authorize_body(c, req, now)?;
    let admitted = oauth::admit_body(c, req, now)?;
    // Machine routes never inherit an ambient browser cookie.
    if matches!(admitted, oauth::BodyAdmission::Ready(None))
        && (!oauth_route(&req.path) || browser_oauth(&req.path))
    {
        match web::authenticate(c, req, now) {
            Ok(browser) => return Ok(oauth::BodyAdmission::Ready(Some(account(c, &browser.id)?))),
            Err(e) if e.code == "authentication_failed" => (),
            Err(e) => return Err(e),
        }
    }
    Ok(admitted)
}
fn mutates_data(req: &web::Request) -> bool {
    req.method == "POST"
        && (req.path.ends_with("/restore")
            || ["create", "edit", "delete", "suspend"]
                .iter()
                .any(|op| req.path == format!("/api/me/browse/{op}")))
}
fn reset_data(
    c: &Connection,
    req: &web::Request,
    bytes: &[u8],
    now: i64,
    busy: &str,
) -> Result<web::Response> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Empty {}
    let _: Empty = web::parse(bytes)?;
    let actor = web::authorize(c, req, bytes, now, true, false)?;
    let id = req
        .path
        .strip_prefix("/api/admin/accounts/")
        .and_then(|s| s.strip_suffix("/reset-data"))
        .filter(|s| !s.is_empty() && !s.contains('/'))
        .ok_or(Error::new("route_not_found"))?;
    let a = account(c, id)?;
    if id == busy {
        return Err(Error::new("busy"));
    }
    authority::recheck_publication(c, &a)?;
    web::administrator(c, &actor, now)?;
    data::erase_account(c, id)?;
    oauth::reset_data(c, id)?;
    let file = web::empty_collection(now)?;
    let mut q=c.prepare("SELECT blob FROM media_names WHERE account=?1 AND blob IS NOT NULL UNION SELECT blob FROM media_blobs WHERE account=?1")?;
    let names = q
        .query_map([id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    for name in names {
        if let Ok(f) = File::open(&name) {
            f.retire()?;
        }
    }
    c.execute("DELETE FROM media_names WHERE account=?1", [id])?;
    c.execute("DELETE FROM media_blobs WHERE account=?1", [id])?;
    let epoch = a
        .epoch
        .checked_add(1)
        .ok_or(Error::new("storage_unavailable"))?;
    let revision = a
        .revision
        .checked_add(1)
        .ok_or(Error::new("storage_unavailable"))?;
    if c.execute("UPDATE accounts SET current=?1,epoch=?2,revision=?3,media_usn=0 WHERE id=?4 AND generation=?5 AND epoch=?6 AND current=?7 AND revision=?8",params![file.name,epoch,revision,id,a.generation,a.epoch,a.current,a.revision])?!=1 {return Err(Error::new("stale_authority"));}
    web::register_file(c, id, &file.name)?;
    File::open(&a.current)?.retire()?;
    let summary = web::summary(c, id)?;
    web::administrator(c, &actor, now)?;
    web::Response::data(summary, false)
}
fn dispatch(
    c: &Connection,
    req: &mut web::Request,
    bytes: &[u8],
    setup: &str,
    now: i64,
    busy: &str,
    stage: &str,
) -> Result<(web::Step, Option<File>)> {
    web::check_request(c, req, bytes)?;
    authority::serving(c)?;
    if req.path.ends_with("/reset-data") && req.method == "POST" {
        return Ok((web::Step::Done(reset_data(c, req, bytes, now, busy)?), None));
    }
    if data_route(&req.path) || browser_oauth(&req.path) {
        let browser = web::authorize(
            c,
            req,
            bytes,
            now,
            req.path == "/api/admin/backup-storage",
            req.path.starts_with("/api/me/browse/"),
        )?;
        let a = account(c, &browser.id)?;
        if let Some(r) = oauth::disabled_grants(c, req, &a)? {
            web::recheck(c, &browser, now)?;
            return Ok((web::Step::Done(r), None));
        }
        web::mirror(c, req, now)?;
        if data_route(&req.path) {
            if mutates_data(req) && a.id == busy {
                return Err(Error::new("busy"));
            }
            let r = data::handle(c, req, bytes, Some(&a), now)?;
            // Restore deliberately changes epoch. The same browser credential
            // remains live; other writes/reads require the original data fence.
            if req.path.ends_with("/restore") {
                web::recheck(c, &browser, now)?;
            } else {
                web::recheck_data(c, &browser, now)?;
            }
            return Ok((web::Step::Done(r), None));
        }
        let r = oauth::handle(c, req, bytes, Some(&a), now, stage)?;
        web::recheck(c, &browser, now)?;
        return Ok((web::Step::Done(r), None));
    }
    if oauth_route(&req.path) {
        if req.path == "/api/mcp/collection-download" {
            let (r, file) = oauth::download(c, req, now)?;
            return Ok((web::Step::Done(r), file));
        }
        if let Some(a) = oauth::mutation_target(c, req, bytes, now)? {
            if a.id == busy {
                return Ok((web::Step::Done(oauth::busy(req, bytes)?), None));
            }
        }
        return Ok((
            web::Step::Done(oauth::handle(c, req, bytes, None, now, stage)?),
            None,
        ));
    }
    // Populate OAuth's mirror only from validated sessions, including renewals.
    if matches!(
        req.path.as_str(),
        "/api/me" | "/api/admin/accounts" | "/api/admin/invitations" | "/api/password"
    ) || web::account_route(&req.path)
        || req.path.starts_with("/api/admin/accounts/")
    {
        web::mirror(c, req, now)?;
    }
    let result = web::prepare_admitted(c, req, bytes, setup, now)?;
    if let web::Step::Done(r) = &result {
        mirrored_response(c, r, now)?;
    }
    Ok((result, None))
}
impl Engine {
    pub(crate) fn service_admit(&mut self, raw: &str) -> Result<Output> {
        let req: web::Request = serde_json::from_str(raw)?;
        let c = authority::open()?;
        c.execute_batch("BEGIN IMMEDIATE")?;
        let now = authority::clock(&c, files::now())?;
        let result = (|| {
            web::check_request(&c, &req, &[])?;
            authority::serving(&c)?;
            authority::sweep(&c, now)?;
            // Classification can spend attempt or upload budgets. A refusal for
            // lack of capacity gives those charges back.
            c.execute_batch("SAVEPOINT body_charges")?;
            let admitted = classify_body(&c, &req, now);
            let capacity = match &admitted {
                Ok(oauth::BodyAdmission::Ready(a)) => {
                    authority::request_bucket(&c, "service", a.as_ref(), now)
                        .and_then(|()| authority::stage_room(&c, false, a.is_none()))
                }
                _ => authority::request_bucket(&c, "service", None, now),
            };
            if capacity.is_err() {
                c.execute_batch("ROLLBACK TO body_charges")?;
            }
            c.execute_batch("RELEASE body_charges")?;
            capacity?;
            let a = match admitted? {
                oauth::BodyAdmission::Ready(a) => a,
                oauth::BodyAdmission::Denied(r) => return Ok(Output::Web(r, None, false)),
            };
            self.identity = a.as_ref().map(|a| a.id.clone()).unwrap_or_default();
            let file = File::create("stage")?;
            c.execute(
                "INSERT INTO stages(id,account,generation,epoch,expires,route) VALUES(?1,?2,?3,?4,?5,?6)",
                params![
                    file.name,
                    a.as_ref().map(|a| &a.id),
                    a.as_ref().map(|a| a.generation),
                    a.as_ref().map(|a| a.epoch),
                    now.checked_add(crate::LEASE_MS)
                        .ok_or(Error::new("storage_unavailable"))?,
                    req.path
                ],
            )?;
            Ok(Output::Stage(file.name))
        })();
        persist(c)?;
        Ok(match result {
            Ok(v) => v,
            Err(e) => Output::Web(web::Response::error(e), None, true),
        })
    }

    pub(crate) fn service_renew(&mut self, raw: &str, stage: &str) -> Result<Output> {
        let req: web::Request = serde_json::from_str(raw)?;
        let c = authority::open()?;
        c.execute_batch("BEGIN IMMEDIATE")?;
        let now = authority::clock(&c, files::now())?;
        authority::serving(&c)?;
        web::check_request(&c, &req, &[])?;
        service_lease(&c, &req, stage, now)?;
        authorize_body(&c, &req, now)?;
        // Preflight is read-only apart from its admission bucket. Renewal must
        // not charge another body admission; rollback that nested accounting.
        c.execute_batch("SAVEPOINT renewal_auth")?;
        let admission = oauth::admit_body(&c, &req, now)?;
        c.execute_batch("ROLLBACK TO renewal_auth; RELEASE renewal_auth")?;
        match admission {
            oauth::BodyAdmission::Ready(Some(a)) => oauth::recheck_body(&c, stage, &a)?,
            oauth::BodyAdmission::Ready(None) => (),
            oauth::BodyAdmission::Denied(_) => return Err(Error::new("authentication_failed")),
        }
        c.execute(
            "UPDATE stages SET expires=?1 WHERE id=?2",
            params![
                now.checked_add(crate::LEASE_MS)
                    .ok_or(Error::new("storage_unavailable"))?,
                stage
            ],
        )?;
        persist(c)?;
        Ok(Output::Bytes(Vec::new(), 0))
    }
    pub(crate) fn fence_round(&mut self) -> Result<Output> {
        if let Some(round) = &self.round {
            let c = authority::open()?;
            match round.recheck(&c) {
                Ok(()) => (),
                Err(e) if matches!(e.code, "stale_authority" | "admission_closed") => {
                    self.round.take();
                }
                Err(e) => return Err(e),
            }
        }
        Ok(Output::Bytes(Vec::new(), 0))
    }
    pub(crate) fn service(
        &mut self,
        raw: &str,
        stage: &str,
        setup: &str,
        enabled: &str,
        busy: &str,
    ) -> Result<Output> {
        let mut req: web::Request = serde_json::from_str(raw)?;
        let bytes = body(stage, 8 * 1024 * 1024)?;
        let c = authority::open()?;
        c.execute_batch("BEGIN IMMEDIATE")?;
        let now = authority::clock(&c, files::now())?;
        web::configure_setup(&c, setup)?;
        oauth::configure(&c, enabled == "true")?;
        authority::serving(&c)?;
        service_lease(&c, &req, stage, now)?;
        if !data_route(&req.path) && !oauth_route(&req.path) && !req.path.ends_with("/reset-data") {
            if let Err(e) = web::admission(&c, &req, &bytes, now) {
                persist(c)?;
                return Ok(Output::Web(web::Response::error(e), None, true));
            }
        }
        if oauth_route(&req.path) {
            match oauth::admission(&c, &req, now) {
                Ok(None) => (),
                Ok(Some(r)) => {
                    persist(c)?;
                    return Ok(Output::Web(r, None, false));
                }
                Err(e) => {
                    persist(c)?;
                    return Ok(Output::Web(web::Response::error(e), None, true));
                }
            }
        }
        c.execute_batch("SAVEPOINT service_mutation")?;
        let result = dispatch(&c, &mut req, &bytes, setup, now, busy, stage);
        let output = match result {
            Ok((web::Step::Pending(proof), _)) => {
                self.service_pending = Some(proof);
                Output::Pending
            }
            Ok((web::Step::Done(r), file)) => {
                // Tool validation errors are HTTP 200; their attempted writes
                // must still roll back metadata and host files as one unit.
                let failed = req.path == "/mcp"
                    && serde_json::from_slice::<serde_json::Value>(&r.body)
                        .ok()
                        .is_some_and(|v| v["result"]["isError"] == true);
                if failed {
                    c.execute_batch("ROLLBACK TO service_mutation")?;
                }
                Output::Web(r, file, failed)
            }
            Err(e) => {
                c.execute_batch("ROLLBACK TO service_mutation")?;
                Output::Web(web::Response::error(e), None, true)
            }
        };
        c.execute_batch("RELEASE service_mutation")?;
        persist(c)?;
        Ok(output)
    }
    pub(crate) fn service_finish(&mut self) -> Result<Output> {
        let proof = self
            .service_pending
            .take()
            .ok_or(Error::new("invalid_session"))?;
        let c = authority::open()?;
        c.execute_batch("BEGIN IMMEDIATE")?;
        let now = authority::clock(&c, files::now())?;
        c.execute_batch("SAVEPOINT service_finish")?;
        let result = web::finish(&c, proof, now).and_then(|r| {
            mirrored_response(&c, &r, now)?;
            Ok(r)
        });
        let out = match result {
            Ok(r) => Output::Web(r, None, false),
            Err(e) => {
                c.execute_batch("ROLLBACK TO service_finish")?;
                Output::Web(web::Response::error(e), None, true)
            }
        };
        c.execute_batch("RELEASE service_finish")?;
        persist(c)?;
        Ok(out)
    }
    pub(crate) fn configure(&mut self, setup: &str, enabled: &str) -> Result<Output> {
        let c = authority::open()?;
        c.execute_batch("BEGIN IMMEDIATE")?;
        web::configure_setup(&c, setup)?;
        oauth::configure(&c, enabled == "true")?;
        c.execute_batch(
            "CREATE INDEX IF NOT EXISTS media_blobs_by_blob_account ON media_blobs(blob,account);
             CREATE INDEX IF NOT EXISTS media_names_by_blob_account ON media_names(blob,account)",
        )?;
        oauth::discard_transfers(&c)?;
        web::pending_retirements(&c)?; // Validate the entire journal before startup cleanup.
        persist(c)?;
        Ok(Output::Bytes(Vec::new(), 0))
    }
    pub(crate) fn discard_transfers(&mut self) -> Result<Output> {
        let c = authority::open()?;
        c.execute_batch("BEGIN IMMEDIATE")?;
        oauth::discard_transfers(&c)?;
        persist(c)?;
        Ok(Output::Bytes(Vec::new(), 0))
    }
    pub(crate) fn service_maintenance(&mut self, after: &str, busy: &str) -> Result<Output> {
        let c = authority::open()?;
        c.execute_batch("BEGIN IMMEDIATE")?;
        let now = authority::clock(&c, files::now())?;
        authority::serving(&c)?;
        // One account per host transaction: failure cannot block later accounts.
        let accounts = data::maintenance_accounts(&c, after)?;
        let next = accounts.first().map(|a| a.id.clone()).unwrap_or_default();
        c.execute_batch("SAVEPOINT account_maintenance")?;
        let result = oauth::sweep(&c, now).and_then(|_| {
            if let Some(a) = accounts.first().filter(|a| a.id != busy) {
                data::maintain_account(&c, a, now)
            } else {
                Ok(())
            }
        });
        if result.is_err() {
            c.execute_batch("ROLLBACK TO account_maintenance")?;
        }
        c.execute_batch("RELEASE account_maintenance")?;
        persist(c)?;
        if result.is_err() {
            Ok(Output::Web(
                web::Response::new(503, next.into_bytes()),
                None,
                true,
            ))
        } else {
            Ok(Output::Bytes(next.into_bytes(), 0))
        }
    }
    pub(crate) fn admission_state(&mut self) -> Result<Output> {
        let c = authority::open()?;
        let closed: bool = c.query_row("SELECT closed FROM installation WHERE id=1", [], |r| {
            r.get(0)
        })?;
        Ok(Output::Bytes(vec![closed as u8], 1))
    }
    pub(crate) fn orphan(&mut self, after: &str) -> Result<Output> {
        let c = authority::open()?;
        c.execute_batch("BEGIN IMMEDIATE")?;
        authority::serving(&c)?;
        let id:Option<String>=c.query_row("SELECT account FROM (SELECT account FROM data_points UNION SELECT account FROM data_payloads UNION SELECT account FROM data_media_files) WHERE account>?1 AND NOT EXISTS(SELECT 1 FROM accounts WHERE id=account) ORDER BY account LIMIT 1",[after],|r|r.get(0)).optional()?;
        c.execute_batch("SAVEPOINT orphan_cleanup")?;
        let result = match &id {
            Some(id) => data::erase_account(&c, id),
            None => Ok(()),
        };
        if result.is_err() {
            c.execute_batch("ROLLBACK TO orphan_cleanup")?;
        }
        c.execute_batch("RELEASE orphan_cleanup")?;
        persist(c)?;
        let next = id.unwrap_or_default().into_bytes();
        if result.is_err() {
            Ok(Output::Web(web::Response::new(503, next), None, true))
        } else {
            Ok(Output::Bytes(next, 0))
        }
    }
    pub(crate) fn deletions(&mut self, id: &str) -> Result<Output> {
        let c = authority::open()?;
        c.execute_batch("BEGIN IMMEDIATE")?;
        authority::serving(&c)?;
        for (id, name) in web::retirement_batch(&c)? {
            File::retire_named(&name)?;
            web::acknowledge_retirement(&c, &id, &name)?;
        }
        web::finish_deletions(&c)?;
        let target_pending = !id.is_empty() && web::deletion_pending(&c, id)?;
        let pending = web::deletions_pending(&c)?;
        persist(c)?;
        // Bounded progress is durable even when this exact deletion needs
        // another batch. Never roll it back merely to return an HTTP 503.
        if target_pending {
            Ok(Output::Web(
                web::Response::error(Error::new("storage_unavailable")),
                None,
                false,
            ))
        } else {
            Ok(Output::Bytes(vec![pending as u8], 0))
        }
    }
    /// The host hides retained overlays during this command, so the snapshot
    /// reads committed pages using a separate connection in the shared runtime.
    pub(crate) fn native_snapshot(&mut self, id: &str, raw: &str) -> Result<Output> {
        let c = authority::open()?;
        c.execute_batch("BEGIN IMMEDIATE")?;
        let now = authority::clock(&c, files::now())?;
        let h: crate::login::Header = crate::codec::json(raw.as_bytes())?;
        let a = authority::authenticate(&c, &h.k, now)?;
        let valid:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM stages WHERE id=?1 AND account=?2 AND generation=?3 AND epoch=?4 AND expires>?5)",params![id,a.id,a.generation,a.epoch,now],|r|r.get(0))?;
        if !valid {
            return Err(Error::new("stale_authority"));
        }
        data::snapshot(&c, &a, now)?;
        persist(c)?;
        Ok(Output::Bytes(Vec::new(), 0))
    }
}
