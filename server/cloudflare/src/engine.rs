// SPDX-License-Identifier: MIT
use crate::{
    Error, Result,
    authority::{self, Authority, Proof},
    files::{self, File},
    invalid, media, normal,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use std::io::{Seek, SeekFrom};
pub(crate) const NORMAL: &[&str] = &[
    "start",
    "applyGraves",
    "applyChanges",
    "chunk",
    "applyChunk",
    "sanityCheck2",
    "finish",
    "abort",
];
pub(crate) const SYNC: &[&str] = &[
    "hostKey",
    "meta",
    "upload",
    "download",
    "start",
    "applyGraves",
    "applyChanges",
    "chunk",
    "applyChunk",
    "sanityCheck2",
    "finish",
    "abort",
];
pub(crate) const MEDIA: &[&str] = &[
    "begin",
    "mediaChanges",
    "uploadChanges",
    "downloadFiles",
    "mediaSanity",
];
fn small(method: &str, media: bool) -> bool {
    !media
        && matches!(
            method,
            "hostKey"
                | "meta"
                | "download"
                | "start"
                | "chunk"
                | "sanityCheck2"
                | "finish"
                | "abort"
        )
}
fn route(path: &str) -> Result<(&str, bool)> {
    if let Some(method) = path.strip_prefix("/sync/").filter(|p| SYNC.contains(p)) {
        Ok((method, false))
    } else if let Some(method) = path.strip_prefix("/msync/").filter(|p| MEDIA.contains(p)) {
        Ok((method, true))
    } else {
        Err(Error::new("route_not_found"))
    }
}
fn header(_path: &str, raw: &str) -> Result<Option<crate::login::Header>> {
    if raw.len() > 4096 || raw.bytes().any(|b| !(0x20..=0x7e).contains(&b)) {
        return Err(invalid());
    }
    let h: crate::login::Header = crate::codec::json(raw.as_bytes())?;
    if h.v != 11 || h.k.len() > 128 || h.c.len() > 256 || h.s.len() > 256 {
        return Err(invalid());
    }
    Ok(Some(h))
}
struct Lease {
    route: String,
    authority: Option<(String, i64, i64)>,
    expires: i64,
}
fn lease(c: &Connection, id: &str, now: i64) -> Result<Lease> {
    let l = c
        .query_row(
            "SELECT route,account,generation,epoch,expires FROM stages WHERE id=?1",
            [id],
            |r| {
                let account: Option<String> = r.get(1)?;
                Ok(Lease {
                    route: r.get(0)?,
                    authority: match account {
                        Some(a) => Some((a, r.get(2)?, r.get(3)?)),
                        None => None,
                    },
                    expires: r.get(4)?,
                })
            },
        )
        .optional()?
        .ok_or(Error::new("invalid_session"))?;
    if l.expires <= now {
        return Err(Error::new("invalid_session"));
    }
    Ok(l)
}
fn checked_authority(
    c: &Connection,
    l: &Lease,
    h: &Option<crate::login::Header>,
    now: i64,
) -> Result<Option<Authority>> {
    if let Some((id, generation, epoch)) = &l.authority {
        let a = authority::authenticate(c, &h.as_ref().ok_or_else(invalid)?.k, now)?;
        if a.id != *id || a.generation != *generation || a.epoch != *epoch {
            return Err(Error::new("stale_authority"));
        }
        Ok(Some(a))
    } else {
        Ok(None)
    }
}
fn discard(c: &Connection, id: &str) -> Result<()> {
    c.execute("DELETE FROM stages WHERE id=?1", [id])?;
    if let Ok(f) = File::open(id) {
        f.retire()?;
    }
    Ok(())
}
pub(crate) enum Output {
    Stage(String),
    Bytes(Vec<u8>, u64),
    RolledBackBytes(Vec<u8>, u64),
    File(File, u64),
    Pending,
    Web(crate::web::Response, Option<File>, bool),
}
struct Pending {
    proof: Proof,
    stage: String,
    header: String,
    until: f64,
}
#[derive(Default)]
pub(crate) struct Engine {
    pub round: Option<normal::Round>,
    pending: Option<Pending>,
    pub identity: String,
    pub service_pending: Option<crate::web::Proof>,
}
impl Engine {
    pub(crate) fn admit(&mut self, path: &str, raw: &str) -> Result<Output> {
        self.admit_client(path, raw, "unknown")
    }
    pub(crate) fn admit_client(&mut self, path: &str, raw: &str, client: &str) -> Result<Output> {
        let c = authority::open()?;
        c.execute_batch("BEGIN IMMEDIATE")?;
        let now = authority::clock(&c, files::now())?;
        let result = (|| {
            authority::serving(&c)?;
            authority::sweep(&c, now)?;
            let (method, _) = route(path)?;
            let h = header(path, raw)?;
            let a = if method == "hostKey" {
                Ok(None)
            } else {
                h.as_ref()
                    .ok_or_else(invalid)
                    .and_then(|h| authority::authenticate(&c, &h.k, now))
                    .map(Some)
            };
            // Rejected keys share the anonymous allowance, never an account's.
            authority::request_bucket(&c, "native", a.as_ref().ok().and_then(Option::as_ref), now)?;
            let a = a?;
            self.identity = a.as_ref().map(|a| a.id.clone()).unwrap_or_default();
            authority::stage_room(&c, true, a.is_none())?;
            if method == "hostKey" {
                // Before the host reads one body byte, but after every capacity
                // check: a busy server never spends the client's budget.
                crate::web::attempts_for(&c, client, None, now)?;
            }
            if let Some(a) = &a {
                let count: i64 = c.query_row(
                    "SELECT count(*) FROM stages WHERE account=?1 AND (route GLOB '/sync/*' OR route GLOB '/msync/*')",
                    [&a.id],
                    |r| r.get(0),
                )?;
                if count >= 4 {
                    return Err(Error::new("rate_limited"));
                }
            }
            let file = File::create("stage")?;
            c.execute(
                "INSERT INTO stages VALUES(?1,?2,?3,?4,?5,?6)",
                params![
                    file.name,
                    a.as_ref().map(|a| &a.id),
                    a.as_ref().map(|a| a.generation),
                    a.as_ref().map(|a| a.epoch),
                    now.checked_add(crate::LEASE_MS)
                        .ok_or(Error::new("storage_unavailable"))?,
                    path
                ],
            )?;
            Ok(Output::Stage(file.name))
        })();
        // Failed authentication still consumes the durable admission bucket.
        c.execute_batch("COMMIT")?;
        authority::persist(c)?;
        result
    }
    pub(crate) fn execute(&mut self, id: &str, raw: &str, _setup: &str) -> Result<Output> {
        let c = authority::open()?;
        c.execute_batch("BEGIN IMMEDIATE")?;
        let now = authority::clock(&c, files::now())?;
        let mut accounted = false;
        let result = (|| {
            authority::serving(&c)?;
            let l = lease(&c, id, now)?;
            let h = header(&l.route, raw)?;
            let a = checked_authority(&c, &l, &h, now)?;
            self.identity = a.as_ref().map(|a| a.id.clone()).unwrap_or_default();
            let (method, is_media) = route(&l.route)?;
            let mut input = File::open(id)?;
            let small = small(method, is_media);
            let wire_limit = if small { 16_384 } else { crate::WIRE_LIMIT };
            if input.len()? > wire_limit {
                return Err(Error::new("request_too_large"));
            }
            if method == "hostKey" {
                let mut bytes = Vec::new();
                crate::codec::decode_with_window(input, &mut bytes, 16_384, 23)?;
                let login: crate::login::Login = crate::codec::json(&bytes)?;
                let name = crate::credential::username(&login.u)
                    .unwrap_or_else(|_| crate::web::MALFORMED_NAME.into());
                crate::web::attempt_identity(
                    &c,
                    &crate::web::identity_key("identity", &name),
                    now,
                )?;
                c.execute_batch("SAVEPOINT native_mutation")?;
                accounted = true;
                let proof = authority::prepare_login(&c, login, now)?;
                self.pending = Some(Pending {
                    proof,
                    stage: id.into(),
                    header: raw.into(),
                    until: monotonic() + crate::LEASE_MS as f64,
                });
                return Ok(Output::Pending);
            }
            let a = a.ok_or_else(invalid)?;
            if is_media && method == "uploadChanges" {
                let mut decoded = File::create("stage")?;
                crate::codec::decode_with_window(input, &mut decoded, crate::MEDIA_LIMIT, 23)?;
                decoded.seek(SeekFrom::Start(0))?;
                let out = media::upload(&c, &a, decoded.clone())?;
                decoded.retire()?;
                return response(out);
            }
            if !is_media && method == "upload" {
                let mut file = File::create("collection")?;
                crate::codec::decode_with_window(input, &mut file, crate::COLLECTION_LIMIT, 23)?;
                validate_upload(&file)?;
                authority::recheck(&c, &a)?;
                let revision = a
                    .revision
                    .checked_add(1)
                    .ok_or(Error::new("storage_unavailable"))?;
                crate::data::snapshot(&c, &a, now)?;
                let epoch = a
                    .epoch
                    .checked_add(1)
                    .ok_or(Error::new("storage_unavailable"))?;
                if c.execute("UPDATE accounts SET current=?1,revision=?2,epoch=?4 WHERE id=?3 AND current=?5 AND revision=?6 AND generation=?7 AND epoch=?8",params![file.name,revision,a.id,epoch,a.current,a.revision,a.generation,a.epoch])?!=1 {return Err(Error::new("stale_authority"));}
                crate::oauth::collection_replaced(&c, &a.id)?;
                crate::web::register_file(&c, &a.id, &file.name)?;
                file.publish()?;
                File::open(&a.current)?.retire()?;
                self.round.take();
                return response(b"OK".to_vec());
            }
            let bytes = (|| {
                let mut out = Vec::new();
                crate::codec::decode_with_window(
                    &mut input,
                    &mut out,
                    if small { 16_384 } else { crate::JSON_LIMIT },
                    23,
                )?;
                Ok(out)
            })();
            if !is_media && method == "start" {
                crate::data::snapshot(&c, &a, now)?;
            }
            if !is_media && NORMAL.contains(&method) {
                return response(normal::execute(
                    &mut self.round,
                    &c,
                    a,
                    &h.ok_or_else(invalid)?.s,
                    method,
                    bytes,
                    now,
                )?);
            }
            let bytes = bytes?;
            if is_media {
                return match media::small(&c, &a, method, &bytes)? {
                    media::Output::Json(out) => response(out),
                    media::Output::Zip(mut file) => {
                        let output = compress_file(&mut file)?;
                        file.retire()?;
                        Ok(output)
                    }
                };
            }
            match method {
                "meta" => {
                    let _: crate::meta::Request = crate::codec::json(&bytes)?;
                    let db = authority::connection(&a.current, false)?;
                    let mut m = crate::meta::read_at(&db, now / 1000)?;
                    m.media_usn =
                        c.query_row("SELECT media_usn FROM accounts WHERE id=?1", [a.id], |r| {
                            r.get(0)
                        })?;
                    response(serde_json::to_vec(&m)?)
                }
                "download" => {
                    #[derive(Deserialize)]
                    struct Empty {}
                    let _: Empty = crate::codec::json(&bytes)?;
                    self.round.take();
                    crate::data::snapshot(&c, &a, now)?;
                    let source = File::open(&a.current)?;
                    let mut file = source.copy()?;
                    let db = authority::connection(&file.name, false)?;
                    let (usn, modified): (i32, i64) =
                        db.query_row("SELECT usn,mod FROM col WHERE id=1", [], |r| {
                            Ok((r.get(0)?, r.get(1)?))
                        })?;
                    let next = usn
                        .checked_add(1)
                        .ok_or(Error::new("storage_unavailable"))?;
                    db.execute(
                        "UPDATE col SET mod=?1,usn=?2 WHERE id=1",
                        params![modified.max(now), next],
                    )?;
                    drop(db);
                    file.publish()?;
                    let rev = a
                        .revision
                        .checked_add(1)
                        .ok_or(Error::new("storage_unavailable"))?;
                    c.execute(
                        "UPDATE accounts SET current=?1,revision=?2 WHERE id=?3",
                        params![file.name, rev, a.id],
                    )?;
                    crate::web::register_file(&c, &a.id, &file.name)?;
                    source.retire()?;
                    // Encode the candidate in this transaction before host
                    // publication; the response pins these exact download bytes.
                    compress_file(&mut file)
                }
                _ => Err(Error::new("route_not_found")),
            }
        })();
        if accounted {
            // Hash failures and pending proofs keep identity accounting, without
            // publishing any mutation performed during password preparation.
            c.execute_batch("ROLLBACK TO native_mutation; RELEASE native_mutation")?;
            if !matches!(&result, Ok(Output::Pending)) {
                discard(&c, id)?;
            }
            c.execute_batch("COMMIT")?;
            authority::persist(c)?;
            return result;
        }
        self.finish_request(c, id, result)
    }
    fn finish_request(
        &mut self,
        c: Connection,
        id: &str,
        result: Result<Output>,
    ) -> Result<Output> {
        if matches!(&result, Ok(Output::Pending)) {
            c.execute_batch("ROLLBACK")?;
            drop(c);
            return result;
        }
        if result.is_ok() {
            discard(&c, id)?;
            c.execute_batch("COMMIT")?;
        } else {
            c.execute_batch("ROLLBACK; BEGIN IMMEDIATE")?;
            discard(&c, id)?;
            c.execute_batch("COMMIT")?;
        }
        authority::persist(c)?;
        result
    }
    pub(crate) fn cancel_proofs(&mut self) -> Result<Output> {
        self.pending.take();
        self.service_pending.take();
        Ok(Output::Bytes(Vec::new(), 0))
    }
    pub(crate) fn complete(&mut self) -> Result<Output> {
        let p = self.pending.take().ok_or(Error::new("invalid_session"))?;
        let c = authority::open()?;
        c.execute_batch("BEGIN IMMEDIATE")?;
        let now = authority::clock(&c, files::now())?;
        let result = (|| {
            if monotonic() >= p.until {
                return Err(Error::new("invalid_session"));
            }
            let l = lease(&c, &p.stage, now)?;
            let h = header(&l.route, &p.header)?;
            checked_authority(&c, &l, &h, now)?;
            let output = authority::complete(&c, p.proof, now)?;
            response(output)
        })();
        self.finish_request(c, &p.stage, result)
    }
    pub(crate) fn renew(&mut self, id: &str, raw: &str) -> Result<Output> {
        let c = authority::open()?;
        c.execute_batch("BEGIN IMMEDIATE")?;
        let now = authority::clock(&c, files::now())?;
        let l = lease(&c, id, now)?;
        let h = header(&l.route, raw)?;
        authority::serving(&c)?;
        checked_authority(&c, &l, &h, now)?;
        c.execute(
            "UPDATE stages SET expires=?1 WHERE id=?2",
            params![
                now.checked_add(crate::LEASE_MS)
                    .ok_or(Error::new("storage_unavailable"))?,
                id
            ],
        )?;
        c.execute_batch("COMMIT")?;
        authority::persist(c)?;
        Ok(Output::Bytes(Vec::new(), 0))
    }
    pub(crate) fn cancel(&mut self, id: &str) -> Result<Output> {
        let c = authority::open()?;
        c.execute_batch("BEGIN IMMEDIATE")?;
        discard(&c, id)?;
        c.execute_batch("COMMIT")?;
        authority::persist(c)?;
        Ok(Output::Bytes(Vec::new(), 0))
    }
    pub(crate) fn maintenance(&mut self) -> Result<()> {
        normal::expire(&mut self.round);
        let c = authority::open()?;
        c.execute_batch("BEGIN IMMEDIATE")?;
        let now = authority::clock(&c, files::now())?;
        if authority::serving(&c).is_ok() {
            authority::sweep(&c, now)?;
        }
        c.execute_batch("COMMIT")?;
        authority::persist(c)
    }
}
fn monotonic() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        #[link(wasm_import_module = "host")]
        unsafe extern "C" {
            #[link_name = "monotonic_ms"]
            fn host_tick() -> f64;
        }
        unsafe { host_tick() }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        0.0
    }
}
fn validate_upload(file: &File) -> Result<()> {
    if file.len()? < 512 {
        return Err(Error::new("invalid_collection"));
    }
    let mut db = Connection::open_with_flags(
        format!("file:{}?immutable=1", file.name),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
            | rusqlite::OpenFlags::SQLITE_OPEN_URI
            | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    authority::harden(&mut db)?;
    db.execute_batch("PRAGMA temp_store=MEMORY; PRAGMA cache_size=-2048; PRAGMA mmap_size=0")?;
    crate::collection::validation::validate(&db).map_err(|_| Error::new("invalid_collection"))
}
fn response(bytes: Vec<u8>) -> Result<Output> {
    if bytes.len() as u64 > crate::JSON_LIMIT {
        return Err(Error::new("request_too_large"));
    }
    let len = bytes.len() as u64;
    let compressed = zstd::stream::encode_all(bytes.as_slice(), 1)?;
    Ok(Output::Bytes(compressed, len))
}
fn compress_file(source: &mut File) -> Result<Output> {
    source.seek(SeekFrom::Start(0))?;
    let len = source.len()?;
    let output = File::create("response")?;
    let mut encoder = zstd::stream::Encoder::new(output, 1)?;
    encoder.window_log(23)?;
    std::io::copy(source, &mut encoder)?;
    let output = encoder.finish()?;
    Ok(Output::File(output, len))
}
