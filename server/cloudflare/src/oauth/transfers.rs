// SPDX-License-Identifier: MIT
//! Private, bounded machine transfers; never accept cookies as credentials.
use super::transport::inputs::UploadInput;
use super::*;
#[path = "../../../src/mcp_service/attachments/format.rs"]
mod format;
const FILE_BYTES: usize = 8 * 1024 * 1024;
const TOTAL_BYTES: usize = 16 * 1024 * 1024;
#[derive(Clone)]
struct Transfer {
    digest: Vec<u8>,
    account: String,
    generation: i64,
    epoch: i64,
    publication: String,
    revision: i64,
    access: Vec<u8>,
    expires: i64,
    file: Option<String>,
    extension: Option<String>,
    grant: String,
}
fn read(c: &Connection, digest: &[u8], kind: &str, now: i64) -> Result<Transfer> {
    c.query_row("SELECT account,generation,epoch,publication,revision,access,expires,file,extension,grant_id FROM cf_oauth_transfers WHERE hash=?1 AND kind=?2 AND expires>?3",
        params![digest,kind,now],|r|Ok(Transfer{digest:digest.into(),account:r.get(0)?,generation:r.get(1)?,epoch:r.get(2)?,publication:r.get(3)?,revision:r.get(4)?,access:r.get(5)?,expires:r.get(6)?,file:r.get(7)?,extension:r.get(8)?,grant:r.get(9)?}))
        .optional()?.ok_or(Error::new("capability_invalid"))
}
fn bound(c: &Connection, t: &Transfer, origin: &str, now: i64, upload: bool) -> Result<Authority> {
    if !enabled(c)? {
        return Err(Error::new("capability_invalid"));
    }
    let resolved = (|| {
        if !upload {
            return resolve(c, &t.access, origin, now);
        }
        // Upload authority is the original grant, independent of the access
        // credential's lifetime. This authority must be rechecked through bound,
        // never the access-token recheck used by MCP calls and downloads.
        let row:Option<(String,String,i64)>=c.query_row(
            "SELECT client,resource,expires FROM cf_oauth_grants WHERE id=?1 AND account=?2 AND generation=?3 AND revoked=0 AND expires>?4 AND write_scope=1",
            params![t.grant,t.account,t.generation,now],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
        let (client, resource, expires) = row.ok_or(Error::new("invalid_token"))?;
        if resource != format!("{origin}/mcp") || policy::client(&client).is_err() {
            return Err(Error::new("invalid_token"));
        }
        Ok(Authority {
            account: identity_current(c, &t.account, t.generation)?,
            grant: t.grant.clone(),
            token: t.access.clone(),
            client,
            resource,
            write: true,
            manage: c.query_row(
                "SELECT EXISTS(SELECT 1 FROM cf_oauth_management WHERE grant_id=?1)",
                [&t.grant],
                |r| r.get(0),
            )?,
            expires,
        })
    })();
    let a = resolved.map_err(|e| {
        if e.code == "invalid_token" {
            Error::new("capability_invalid")
        } else {
            e
        }
    })?;
    if t.expires <= now
        || a.grant != t.grant
        || a.account.id != t.account
        || a.account.generation != t.generation
        || a.account.epoch != t.epoch
        || (upload && !a.write)
    {
        return Err(Error::new("capability_invalid"));
    }
    if upload && transport::publication(c, &a.account.id)? != t.publication {
        return Err(Error::new("capability_invalid"));
    }
    Ok(a)
}
pub(super) fn sweep(c: &Connection, now: i64) -> Result<()> {
    // Missing grants include credentials already pruned by the account sweep.
    c.execute("UPDATE cf_oauth_transfers SET expires=?1 WHERE NOT EXISTS (SELECT 1 FROM cf_oauth_grants g WHERE g.id=cf_oauth_transfers.grant_id AND g.revoked=0 AND g.expires>?1)",[now])?;
    let mut q = c.prepare(
        "SELECT file FROM cf_oauth_transfers WHERE expires<=?1 AND file IS NOT NULL LIMIT 64",
    )?;
    let names = q
        .query_map([now], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    for name in names {
        if let Ok(file) = files::File::open(&name) {
            file.retire()?;
        }
        c.execute("DELETE FROM cf_oauth_upload_sizes WHERE file=?1", [&name])?;
    }
    c.execute("DELETE FROM cf_oauth_transfers WHERE expires<=?1", [now])?;
    Ok(())
}
pub(super) fn clear(c: &Connection) -> Result<()> {
    let mut q = c.prepare("SELECT file FROM cf_oauth_transfers WHERE file IS NOT NULL")?;
    let names = q
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    for name in names {
        if let Ok(file) = files::File::open(&name) {
            file.retire()?;
        }
        c.execute("DELETE FROM cf_oauth_upload_sizes WHERE file=?1", [&name])?;
    }
    c.execute("DELETE FROM cf_oauth_transfers", [])?;
    Ok(())
}
pub(super) fn revoke_account(c: &Connection, id: &str) -> Result<()> {
    let mut q =
        c.prepare("SELECT file FROM cf_oauth_transfers WHERE account=?1 AND file IS NOT NULL")?;
    let names = q
        .query_map([id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    for name in names {
        if let Ok(file) = files::File::open(&name) {
            file.retire()?;
        }
        c.execute("DELETE FROM cf_oauth_upload_sizes WHERE file=?1", [&name])?;
    }
    c.execute("DELETE FROM cf_oauth_transfers WHERE account=?1", [id])?;
    Ok(())
}
pub(super) fn revoke_grant(c: &Connection, grant: &str) -> Result<()> {
    let mut q =
        c.prepare("SELECT file FROM cf_oauth_transfers WHERE grant_id=?1 AND file IS NOT NULL")?;
    let names = q
        .query_map([grant], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    for name in names {
        files::File::open(&name)?.retire()?;
        c.execute("DELETE FROM cf_oauth_upload_sizes WHERE file=?1", [&name])?;
    }
    c.execute("DELETE FROM cf_oauth_transfers WHERE grant_id=?1", [grant])?;
    Ok(())
}
pub(super) fn prepare(
    c: &Connection,
    req: &web::Request,
    a: &Authority,
    upload: bool,
    now: i64,
) -> Result<Value> {
    recheck(c, a, now, upload)?;
    sweep(c, now)?;
    let kind = if upload { "upload" } else { "download" };
    let total: i64 = c.query_row(
        "SELECT count(*) FROM cf_oauth_transfers WHERE kind=?1",
        [kind],
        |r| r.get(0),
    )?;
    let own: i64 = c.query_row(
        "SELECT count(*) FROM cf_oauth_transfers WHERE kind=?1 AND account=?2",
        params![kind, a.account.id],
        |r| r.get(0),
    )?;
    if total >= 64 || own >= 8 {
        return Err(Error::new("busy"));
    }
    let token = files::token();
    let expiry = plus(now, 600_000)?;
    let expiry = if upload {
        expiry
    } else {
        expiry.min(a.expires)
    };
    c.execute(
        "INSERT INTO cf_oauth_transfers VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,NULL,NULL,?10)",
        params![
            hash(&token, "internal_error")?,
            kind,
            a.account.id,
            a.account.generation,
            a.account.epoch,
            transport::publication(c, &a.account.id)?,
            a.account.revision,
            a.token,
            expiry,
            a.grant
        ],
    )?;
    Ok(if upload {
        json!({"upload_id":token,"upload_url":format!("{}/api/mcp/media-upload",req.origin),"expires_at":timestamp(expiry)?})
    } else {
        json!({"download_token":token,"download_url":format!("{}/api/mcp/collection-download",req.origin),"expires_at":timestamp(expiry)?})
    })
}
fn unauthorized() -> Result<web::Response> {
    let mut r = response(401, json!({"error":"capability_invalid"}))?;
    r.headers.insert("www-authenticate".into(), "Bearer".into());
    Ok(r)
}
pub(super) fn admit_body(c: &Connection, req: &web::Request, now: i64) -> Result<BodyAdmission> {
    let resolved = (|| {
        let digest = hash(bearer(req)?, "capability_invalid")?;
        let t = read(c, &digest, "upload", now)?;
        let a = bound(c, &t, &req.origin, now, true)?;
        if t.file.is_some() {
            return Err(Error::new("capability_invalid"));
        }
        Ok((t, a.account))
    })();
    let (t, a) = match resolved {
        Ok(pair) => pair,
        Err(e) if e.code == "capability_invalid" => {
            return Ok(BodyAdmission::Denied(unauthorized()?));
        }
        Err(e) => return Err(e),
    };
    if req.headers.get("content-type").map(String::as_str) != Some("application/octet-stream") {
        return Err(Error::new("unsupported_content_type"));
    }
    authority::bucket(c, &format!("upload-body:{}", t.account), now, 60)?;
    Ok(BodyAdmission::Ready(Some(a)))
}
pub(super) fn upload(
    c: &Connection,
    req: &web::Request,
    body: &[u8],
    now: i64,
) -> Result<web::Response> {
    if req.method != "POST" {
        let mut r = response(405, Value::Null)?;
        r.headers.insert("allow".into(), "POST".into());
        return Ok(r);
    }
    if !req.query.is_empty() {
        return unauthorized();
    }
    sweep(c, now)?;
    let resolved = (|| {
        let digest = hash(bearer(req)?, "capability_invalid")?;
        let t = read(c, &digest, "upload", now)?;
        bound(c, &t, &req.origin, now, true)?;
        if t.file.is_some() {
            return Err(Error::new("capability_invalid"));
        }
        Ok(t)
    })();
    let t = match resolved {
        Ok(v) => v,
        Err(e) if e.code == "capability_invalid" => return unauthorized(),
        Err(e) => return Err(e),
    };
    if req.headers.get("content-type").map(String::as_str) != Some("application/octet-stream") {
        return Err(Error::new("unsupported_content_type"));
    }
    if body.is_empty() || body.len() > FILE_BYTES {
        return Err(Error::new("attachment_invalid"));
    }
    let extension = format::detect(body).ok_or(Error::new("attachment_invalid"))?;
    let used: i64 = c.query_row(
        "SELECT coalesce(sum(size),0) FROM cf_oauth_upload_sizes",
        [],
        |r| r.get(0),
    )?;
    if used
        .checked_add(body.len() as i64)
        .is_none_or(|v| v > 64 * 1024 * 1024)
    {
        return Err(Error::new("busy"));
    }
    let a = match bound(c, &t, &req.origin, now, true) {
        Ok(a) => a,
        Err(e) if e.code == "capability_invalid" => return unauthorized(),
        Err(e) => return Err(e),
    };
    let file = files::File::create("stage")?;
    file.write_at(0, body)?;
    crate::web::register_file(c, &a.account.id, &file.name)?;
    file.publish()?;
    if c.execute(
        "UPDATE cf_oauth_transfers SET file=?2,extension=?3 WHERE hash=?1 AND file IS NULL",
        params![t.digest, file.name, extension],
    )? != 1
    {
        return Err(Error::new("storage_unavailable"));
    }
    c.execute(
        "INSERT INTO cf_oauth_upload_sizes VALUES(?1,?2)",
        params![file.name, body.len() as i64],
    )?;
    data(json!({"uploaded":true}))
}
pub(super) struct Attachments {
    pub references: Vec<(String, String)>,
    items: Vec<(Transfer, String, Vec<u8>, Vec<u8>, String)>,
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
pub(super) fn attachments(
    c: &Connection,
    a: &Authority,
    uploads: &[UploadInput],
    now: i64,
) -> Result<Attachments> {
    use sha2::Digest;
    if uploads.len() > 4 {
        return Err(Error::new("attachment_invalid"));
    }
    let mut result = Attachments {
        references: Vec::new(),
        items: Vec::new(),
    };
    let mut total = 0usize;
    for upload in uploads {
        let digest = hash(&upload.upload_id, "attachment_unavailable")?;
        let t = read(c, &digest, "upload", now).map_err(|e| {
            if e.code == "capability_invalid" {
                Error::new("attachment_unavailable")
            } else {
                e
            }
        })?;
        let origin = a
            .resource
            .strip_suffix("/mcp")
            .ok_or(Error::new("invalid_token"))?;
        let original = bound(c, &t, origin, now, true).map_err(|e| {
            if e.code == "capability_invalid" {
                Error::new("attachment_unavailable")
            } else {
                e
            }
        })?;
        if original.grant != a.grant || original.account.id != a.account.id {
            return Err(Error::new("attachment_unavailable"));
        }
        let file = files::File::open(
            t.file
                .as_deref()
                .ok_or(Error::new("attachment_unavailable"))?,
        )?;
        let size = usize::try_from(file.len()?).map_err(|_| Error::new("attachment_invalid"))?;
        total = total
            .checked_add(size)
            .ok_or(Error::new("attachment_invalid"))?;
        if size == 0 || size > FILE_BYTES || total > TOTAL_BYTES {
            return Err(Error::new("attachment_invalid"));
        }
        let mut bytes = vec![0; size];
        file.read_at(0, &mut bytes)?;
        let extension = format::detect(&bytes).ok_or(Error::new("attachment_invalid"))?;
        if t.extension.as_deref() != Some(extension) {
            return Err(Error::new("storage_unavailable"));
        }
        let sha256 = sha2::Sha256::digest(&bytes).to_vec();
        let sha1 = sha1::Sha1::digest(&bytes).to_vec();
        let name = format!("meguri-{}.{}", hex(&sha256), extension);
        let reference = match extension {
            "pdf" => {
                format!("<a href=\"{name}\">Open PDF</a><object data=\"{name}\" hidden></object>")
            }
            "ogg" => format!("<audio controls src=\"{name}\"></audio>"),
            "mp3" | "wav" | "flac" | "aac" | "m4a" | "aiff" | "aifc" | "caf" => {
                format!("[sound:{name}]")
            }
            _ => format!("<img src=\"{name}\">"),
        };
        result.references.push((upload.field.clone(), reference));
        result.items.push((t, name, sha1, sha256, extension.into()));
    }
    Ok(result)
}
/// Read-only check of every referenced name before any file publication. The
/// host keeps this and write_collection in the same serialized transaction.
pub(super) fn preflight_attachments(
    c: &Connection,
    a: &Authority,
    attachments: &Attachments,
    now: i64,
) -> Result<()> {
    for (t, name, _, sha256, _) in &attachments.items {
        recheck(c, a, now, true)?;
        // Every supplied ticket is grant-bound, including aliases in one call.
        let origin = a
            .resource
            .strip_suffix("/mcp")
            .ok_or(Error::new("invalid_token"))?;
        let owner = bound(c, t, origin, now, true)?;
        if owner.grant != a.grant {
            return Err(Error::new("attachment_unavailable"));
        }
        let staged = t
            .file
            .as_deref()
            .ok_or(Error::new("attachment_unavailable"))?;
        let existing:Option<(String,Vec<u8>)>=c.query_row("SELECT n.blob,b.sha256 FROM media_names n JOIN media_blobs b ON b.account=n.account AND b.blob=n.blob WHERE n.account=?1 AND n.name=?2",params![a.account.id,name],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        if let Some((blob, digest)) = existing {
            if digest != *sha256 {
                return Err(Error::new("attachment_conflict"));
            }
            // Verify stored content, not merely advisory catalog digests.
            let file = files::File::open(&blob)?;
            let source = files::File::open(staged)?;
            if file.len()? != source.len()? {
                return Err(Error::new("attachment_conflict"));
            }
            let mut at = 0;
            let mut left = [0; 65536];
            let mut right = [0; 65536];
            while at < file.len()? {
                let n = ((file.len()? - at) as usize).min(left.len());
                file.read_at(at, &mut left[..n])?;
                source.read_at(at, &mut right[..n])?;
                if left[..n] != right[..n] {
                    return Err(Error::new("attachment_conflict"));
                }
                at += n as u64;
            }
        } else {
            let occupied:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM media_names WHERE account=?1 AND name=?2 AND blob IS NOT NULL)",params![a.account.id,name],|r|r.get(0))?;
            if occupied {
                return Err(Error::new("attachment_conflict"));
            }
        }
    }
    Ok(())
}
/// Publish only after all names passed preflight and collection validation
/// succeeded. Every failure here must reach the host's file rollback boundary.
pub(super) fn publish_attachments(
    c: &Connection,
    a: &Authority,
    attachments: &Attachments,
    now: i64,
) -> Result<()> {
    for (t, name, sha1, sha256, _) in &attachments.items {
        recheck(c, a, now, true)?;
        // Preflight verified any existing live name byte-for-byte. The host
        // cannot interleave another mutation; repeated names in this call reuse
        // the first publication too.
        let exists: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM media_names WHERE account=?1 AND name=?2 AND blob IS NOT NULL)",
            params![a.account.id, name],
            |r| r.get(0),
        )?;
        if !exists {
            let staged = t
                .file
                .as_deref()
                .ok_or(Error::new("attachment_unavailable"))?;
            let source = files::File::open(staged)?;
            let size = source.len()?;
            let blob = files::File::create("blob")?;
            let mut offset = 0;
            let mut buffer = [0; 65536];
            while offset < size {
                let n = ((size - offset) as usize).min(buffer.len());
                source.read_at(offset, &mut buffer[..n])?;
                blob.write_at(offset, &buffer[..n])?;
                offset += n as u64;
            }
            crate::web::register_file(c, &a.account.id, &blob.name)?;
            blob.publish()?;
            let old: i64 = c.query_row(
                "SELECT media_usn FROM accounts WHERE id=?1",
                [&a.account.id],
                |r| r.get(0),
            )?;
            let next = old
                .checked_add(1)
                .filter(|n| *n <= i64::from(i32::MAX))
                .ok_or(Error::new("storage_unavailable"))?;
            c.execute(
                "INSERT INTO media_blobs VALUES(?1,?2,?3,?4,?5)",
                params![a.account.id, blob.name, size as i64, hex(sha1), sha256],
            )?;
            c.execute("INSERT INTO media_names VALUES(?1,?2,?3,?4) ON CONFLICT(account,name) DO UPDATE SET usn=excluded.usn,blob=excluded.blob",params![a.account.id,name,next,blob.name])?;
            c.execute(
                "UPDATE accounts SET media_usn=?2 WHERE id=?1",
                params![a.account.id, next],
            )?;
        }
        // Upload IDs remain reusable by this grant until expiry, including
        // after refresh. A second POST remains forbidden by the staged flag.
    }
    crate::media::admission(c, &a.account.id)?;
    Ok(())
}
/// GET /api/mcp/collection-download only. On success returns private immutable
/// committed bytes at offset zero, with the ticket consumed in this transaction.
/// The host commits before streaming and retains the file/reservation until end,
/// cancellation or five minutes; retires it in a later host transaction.
pub(crate) fn download(
    c: &Connection,
    req: &web::Request,
    now: i64,
) -> Result<(web::Response, Option<files::File>)> {
    if req.path != "/api/mcp/collection-download" {
        return Err(Error::new("route_not_found"));
    }
    if !enabled(c)? {
        return Ok((response(404, json!({"error":"route_not_found"}))?, None));
    }
    if req.method != "GET" {
        let mut r = response(405, Value::Null)?;
        r.headers.insert("allow".into(), "GET".into());
        return Ok((r, None));
    }
    if req.headers.get("origin").is_some_and(|v| v != &req.origin) {
        return Ok((response(403, Value::Null)?, None));
    }
    let resolved = (|| {
        if !req.query.is_empty() {
            return Err(Error::new("capability_invalid"));
        }
        let digest = hash(bearer(req)?, "capability_invalid")?;
        let t = read(c, &digest, "download", now)?;
        let a = bound(c, &t, &req.origin, now, false)?;
        Ok((t, a))
    })();
    let (t, a) = match resolved {
        Ok(v) => v,
        Err(e) if e.code == "capability_invalid" => return Ok((unauthorized()?, None)),
        Err(e) => return Err(e),
    };
    if a.account.revision != t.revision {
        return Err(Error::new("conflict"));
    }
    recheck(c, &a, now, false)?;
    let source = files::File::open(&a.account.current)?;
    if source.len()? > crate::COLLECTION_LIMIT {
        return Err(Error::new("request_too_large"));
    }
    // Published collection files are immutable, with all SQLite connections
    // closed and journal_mode=MEMORY. This copies committed bytes including all
    // opaque pages, without a WAL or native filesystem/backup API.
    let file = source.copy()?;
    // Validate the private copy using the existing hardened schema validator.
    let check = authority::connection(&file.name, false)?;
    crate::collection::schema::validate(&check)?;
    drop(check);
    recheck(c, &a, now, false)?;
    let again = read(c, &t.digest, "download", now)?;
    if again.access != t.access || again.expires != t.expires {
        return Err(Error::new("storage_unavailable"));
    }
    c.execute("DELETE FROM cf_oauth_transfers WHERE hash=?1", [t.digest])?;
    file.publish()?;
    file.retire()?;
    let mut r = response(200, Value::Null)?;
    r.body.clear();
    r.headers
        .insert("content-type".into(), "application/vnd.sqlite3".into());
    r.headers.insert(
        "content-disposition".into(),
        "attachment; filename=\"collection.anki2\"".into(),
    );
    r.headers
        .insert("content-length".into(), file.len()?.to_string());
    Ok((r, Some(file)))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{grant, secret, setup};
    use super::*;
    fn fixture() -> (Connection, Transfer) {
        let c = setup();
        grant(&c, true);
        let access = hash(&secret(20), "invalid_token").unwrap();
        c.execute(
            "INSERT INTO cf_oauth_tokens VALUES(?1,'grant','access',2000,0)",
            [&access],
        )
        .unwrap();
        c.execute(
            "INSERT INTO cf_oauth_publications VALUES('owner','publication')",
            [],
        )
        .unwrap();
        let digest = hash(&secret(21), "capability_invalid").unwrap();
        c.execute("INSERT INTO cf_oauth_transfers VALUES(?1,'upload','owner',1,1,'publication',0,?2,601000,NULL,NULL,'grant')",params![digest,access]).unwrap();
        let t = read(&c, &digest, "upload", 1000).unwrap();
        (c, t)
    }
    #[test]
    fn uploads_keep_grant_authority_after_original_access_expiry_and_pruning() {
        let (c, t) = fixture();
        let origin = super::super::tests::ORIGIN;
        assert!(bound(&c, &t, origin, 1999, true).is_ok());
        assert_eq!(
            bound(&c, &t, origin, 2000, false).err().unwrap().code,
            "capability_invalid"
        );
        prune_credentials(&c, 2000).unwrap();
        assert_eq!(
            c.query_row("SELECT count(*) FROM cf_oauth_tokens", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        // Refresh can issue another access credential without changing this
        // ticket's original binding or extending its fixed ten-minute expiry.
        c.execute(
            "INSERT INTO cf_oauth_tokens VALUES(?1,'grant','access',902000,0)",
            [hash(&secret(22), "invalid_token").unwrap()],
        )
        .unwrap();
        sweep(&c, 2000).unwrap();
        assert!(bound(&c, &t, origin, 601000 - 1, true).is_ok());
        assert_eq!(
            bound(&c, &t, origin, 601000, true).err().unwrap().code,
            "capability_invalid"
        );
        assert!(read(&c, &t.digest, "upload", 601000).is_err());
    }
    #[test]
    fn upload_binding_fences_grant_account_epoch_scope_resource_client_and_publication() {
        for change in [
            "UPDATE cf_oauth_grants SET revoked=1",
            "UPDATE cf_oauth_grants SET expires=2000",
            "UPDATE cf_oauth_grants SET write_scope=0",
            "UPDATE cf_oauth_grants SET resource='https://other.test/mcp'",
            "UPDATE cf_oauth_grants SET client='https://unknown.test/client'",
            "UPDATE cf_oauth_grants SET account='other'",
            "UPDATE accounts SET generation=2",
            "UPDATE accounts SET epoch=2",
            "UPDATE accounts SET enabled=0",
            "UPDATE cf_oauth_publications SET publication='replacement'",
        ] {
            let (c, t) = fixture();
            c.execute(change, []).unwrap();
            assert_eq!(
                bound(&c, &t, super::super::tests::ORIGIN, 2000, true)
                    .err()
                    .unwrap()
                    .code,
                "capability_invalid",
                "{change}"
            );
        }
        let (c, t) = fixture();
        c.execute(
            "UPDATE accounts SET current='collection-edited',revision=1",
            [],
        )
        .unwrap();
        assert!(bound(&c, &t, super::super::tests::ORIGIN, 2000, true).is_ok());
    }
    #[test]
    fn publication_fence_has_generic_upload_and_attachment_errors() {
        let (c, t) = fixture();
        let origin = super::super::tests::ORIGIN;
        let a = resolve(&c, &t.access, origin, 1000).unwrap();
        c.execute(
            "UPDATE cf_oauth_publications SET publication='replacement'",
            [],
        )
        .unwrap();
        let req = web::Request {
            method: "POST".into(),
            path: "/api/mcp/media-upload".into(),
            query: String::new(),
            origin: origin.into(),
            headers: BTreeMap::from([("authorization".into(), format!("Bearer {}", secret(21)))]),
        };
        let r = upload(&c, &req, &[], 1000).unwrap();
        assert_eq!(r.status, 401);
        assert_eq!(r.headers["www-authenticate"], "Bearer");
        assert_eq!(
            attachments(
                &c,
                &a,
                &[UploadInput {
                    upload_id: secret(21),
                    field: "Back".into()
                }],
                1000
            )
            .err()
            .unwrap()
            .code,
            "attachment_unavailable"
        );
    }
    #[test]
    fn expired_and_revoked_transfers_do_not_hold_record_quota() {
        let (c, t) = fixture();
        c.execute("UPDATE cf_oauth_transfers SET expires=1000", [])
            .unwrap();
        sweep(&c, 1000).unwrap();
        assert!(read(&c, &t.digest, "upload", 1000).is_err());
        let (c, t) = fixture();
        c.execute("UPDATE cf_oauth_grants SET revoked=1", [])
            .unwrap();
        sweep(&c, 1000).unwrap();
        assert!(read(&c, &t.digest, "upload", 1000).is_err());
        let (c, t) = fixture();
        super::super::revoke_grant(&c, "grant", "foreign").unwrap();
        assert!(read(&c, &t.digest, "upload", 1000).is_ok());
        super::super::revoke_grant(&c, "grant", "owner").unwrap();
        assert!(read(&c, &t.digest, "upload", 1000).is_err());
    }
}
