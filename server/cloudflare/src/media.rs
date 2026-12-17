// SPDX-License-Identifier: MIT
//! Strict, bounded classic ZIP profile. Logical names never become host paths.
use crate::{Error, Result, authority::Authority, files::File, invalid};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use sha1::{Digest, Sha1};
use sha2::Sha256;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read, Seek, SeekFrom, Write},
};
use unicode_normalization::UnicodeNormalization;
pub(crate) fn name(s: &str) -> Result<()> {
    if s.is_empty()
        || s.len() > 255
        || matches!(s, "." | "..")
        || s.contains(['/', '\\', '\0'])
        || !s.nfc().eq(s.chars())
    {
        Err(invalid())
    } else {
        Ok(())
    }
}
fn u16le(b: &[u8], p: usize) -> u16 {
    u16::from_le_bytes([b[p], b[p + 1]])
}
fn u32le(b: &[u8], p: usize) -> u32 {
    u32::from_le_bytes(b[p..p + 4].try_into().expect("fixed field"))
}
fn fixed<const N: usize, R: Read + Seek>(r: &mut R, at: u64, end: u64) -> Result<[u8; N]> {
    if at.checked_add(N as u64).is_none_or(|v| v > end) {
        return Err(invalid());
    }
    r.seek(SeekFrom::Start(at))?;
    let mut b = [0; N];
    r.read_exact(&mut b).map_err(|_| invalid())?;
    Ok(b)
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}
pub(crate) struct Member<W> {
    pub sink: W,
    pub size: u64,
    pub sha1: String,
    pub sha256: Vec<u8>,
}
struct Record {
    key: String,
    flags: u16,
    method: u16,
    crc: u32,
    packed: u64,
    size: u64,
    offset: u64,
}
/// Generic sink makes the exact production ZIP checks available to native unit
/// tests. No claimed length controls an allocation or is used as an EOF proof.
pub(crate) fn parse<R: Read + Seek, W: Write>(
    r: &mut R,
    limit: u64,
    mut create: impl FnMut() -> Result<W>,
) -> Result<Vec<(String, Option<Member<W>>)>> {
    let len = r.seek(SeekFrom::End(0))?;
    if len < 22 || len > crate::MEDIA_LIMIT {
        return Err(invalid());
    }
    let search = (len.min(65557)) as usize;
    let mut tail = vec![0; search];
    r.seek(SeekFrom::Start(len - search as u64))?;
    r.read_exact(&mut tail)?;
    let found = (0..=search - 22)
        .rev()
        .find(|&p| {
            u32le(&tail, p) == 0x0605_4b50 && p + 22 + usize::from(u16le(&tail, p + 20)) == search
        })
        .ok_or_else(invalid)?;
    let footer = len - search as u64 + found as u64;
    let f = &tail[found..];
    let count = u16le(f, 10);
    let directory = u64::from(u32le(f, 16));
    let directory_size = u64::from(u32le(f, 12));
    if u16le(f, 4) != 0
        || u16le(f, 6) != 0
        || u16le(f, 8) != count
        || !(1..=26).contains(&count)
        || directory_size > 128 * 1024
        || directory.checked_add(directory_size) != Some(footer)
    {
        return Err(invalid());
    }
    let mut at = directory;
    let mut records = Vec::new();
    let mut keys = BTreeSet::new();
    let mut expanded = 0u64;
    for _ in 0..count {
        let h = fixed::<46, _>(r, at, footer)?;
        let n = usize::from(u16le(&h, 28));
        let extra = usize::from(u16le(&h, 30));
        let comment = usize::from(u16le(&h, 32));
        let flags = u16le(&h, 8);
        let method = u16le(&h, 10);
        let size = u64::from(u32le(&h, 24));
        let packed = u64::from(u32le(&h, 20));
        let attributes = u32le(&h, 38);
        let kind = (attributes >> 16) & 0o170000;
        if u32le(&h, 0) != 0x0201_4b50
            || u16le(&h, 6) > 20
            || !(1..=5).contains(&n)
            || extra != 0
            || u16le(&h, 34) != 0
            || flags & !0x080e != 0
            || !matches!(method, 0 | 8)
            || (method == 0 && (flags & 6 != 0 || packed != size))
            || (kind != 0 && kind != 0o100000)
            || attributes & 0x10 != 0
            || size == u64::from(u32::MAX)
            || packed == u64::from(u32::MAX)
            || u32le(&h, 42) == u32::MAX
        {
            return Err(invalid());
        }
        let next = at
            .checked_add(46 + (n + comment) as u64)
            .filter(|v| *v <= footer)
            .ok_or_else(invalid)?;
        let mut key = vec![0; n];
        r.read_exact(&mut key)?;
        let key = String::from_utf8(key).map_err(|_| invalid())?;
        if (key != "_meta"
            && (key
                .parse::<u8>()
                .ok()
                .filter(|v| *v < 25)
                .map(|v| v.to_string())
                .as_deref()
                != Some(&key)))
            || !keys.insert(key.clone())
        {
            return Err(invalid());
        }
        if size
            > if key == "_meta" {
                50 * 1024
            } else {
                crate::FILE_LIMIT
            }
            || (key != "_meta" && size == 0)
        {
            return Err(Error::new("request_too_large"));
        }
        expanded = expanded
            .checked_add(size)
            .filter(|v| *v <= limit)
            .ok_or(Error::new("request_too_large"))?;
        records.push(Record {
            key,
            flags,
            method,
            crc: u32le(&h, 16),
            packed,
            size,
            offset: u64::from(u32le(&h, 42)),
        });
        at = next;
    }
    if at != footer {
        return Err(invalid());
    }
    // Validate local-header and descriptor extents before decompressing anything.
    let mut extents = Vec::new();
    let mut spans = BTreeMap::new();
    for rec in &records {
        let h = fixed::<30, _>(r, rec.offset, directory)?;
        let start = rec.offset + 30 + rec.key.len() as u64;
        let end = start
            .checked_add(rec.packed)
            .filter(|v| *v <= directory)
            .ok_or_else(invalid)?;
        if u32le(&h, 0) != 0x0403_4b50
            || u16le(&h, 4) > 20
            || u16le(&h, 6) != rec.flags
            || u16le(&h, 8) != rec.method
            || usize::from(u16le(&h, 26)) != rec.key.len()
            || u16le(&h, 28) != 0
            || start > directory
        {
            return Err(invalid());
        }
        let mut key = vec![0; rec.key.len()];
        r.read_exact(&mut key)?;
        if key != rec.key.as_bytes() {
            return Err(invalid());
        }
        let descriptor = rec.flags & 8 != 0;
        for (local, wanted) in [
            (u32le(&h, 14), rec.crc),
            (u32le(&h, 18), rec.packed as u32),
            (u32le(&h, 22), rec.size as u32),
        ] {
            if local != wanted && (!descriptor || local != 0) {
                return Err(invalid());
            }
        }
        let extent = if descriptor {
            let first = fixed::<4, _>(r, end, directory)?;
            let signed = u32le(&first, 0) == 0x0807_4b50;
            let d = fixed::<12, _>(r, end + if signed { 4 } else { 0 }, directory)?;
            if u32le(&d, 0) != rec.crc
                || u64::from(u32le(&d, 4)) != rec.packed
                || u64::from(u32le(&d, 8)) != rec.size
            {
                return Err(invalid());
            }
            end + if signed { 16 } else { 12 }
        } else {
            end
        };
        extents.push((rec.offset, extent));
        spans.insert(rec.key.clone(), (start, end));
    }
    extents.sort_unstable();
    let mut end = 0;
    for (start, next) in extents {
        if start != end || next < start {
            return Err(invalid());
        }
        end = next;
    }
    if end != directory {
        return Err(invalid());
    }
    let mut members = BTreeMap::new();
    let mut metadata = None;
    for rec in records {
        let (start, end) = spans[&rec.key];
        r.seek(SeekFrom::Start(start))?;
        let mut packed = (&mut *r).take(end - start);
        let mut writer = if rec.key == "_meta" {
            None
        } else {
            Some(create()?)
        };
        let mut meta = Vec::new();
        let mut sha1 = Sha1::new();
        let mut sha256 = Sha256::new();
        let mut crc = crc32fast::Hasher::new();
        let mut actual = 0u64;
        let mut emit = |b: &[u8]| -> Result<()> {
            actual = actual
                .checked_add(b.len() as u64)
                .filter(|v| *v <= rec.size)
                .ok_or(Error::new("request_too_large"))?;
            if let Some(w) = writer.as_mut() {
                w.write_all(b)?;
            } else {
                meta.extend_from_slice(b);
            }
            sha1.update(b);
            sha256.update(b);
            crc.update(b);
            Ok(())
        };
        let mut input = [0; 65536];
        let mut output = [0; 65536];
        if rec.method == 0 {
            loop {
                let n = packed.read(&mut input)?;
                if n == 0 {
                    break;
                }
                emit(&input[..n])?;
            }
        } else {
            let mut decoder = flate2::Decompress::new(false);
            let mut eof = false;
            let mut left = 0;
            let mut used = 0;
            loop {
                if used == left && !eof {
                    left = packed.read(&mut input)?;
                    used = 0;
                    eof = left == 0;
                }
                let before_in = decoder.total_in();
                let before_out = decoder.total_out();
                let status = decoder
                    .decompress(
                        &input[used..left],
                        &mut output,
                        if eof {
                            flate2::FlushDecompress::Finish
                        } else {
                            flate2::FlushDecompress::None
                        },
                    )
                    .map_err(|_| invalid())?;
                let n = (decoder.total_out() - before_out) as usize;
                let read = (decoder.total_in() - before_in) as usize;
                used += read;
                emit(&output[..n])?;
                if status == flate2::Status::StreamEnd {
                    if decoder.total_in() != rec.packed {
                        return Err(invalid());
                    }
                    break;
                }
                if n == 0 && read == 0 && (eof || used != left) {
                    return Err(invalid());
                }
            }
        }
        drop(emit);
        if actual != rec.size || crc.finalize() != rec.crc {
            return Err(invalid());
        }
        if let Some(sink) = writer {
            members.insert(
                rec.key,
                Member {
                    sink,
                    size: actual,
                    sha1: hex(&sha1.finalize()),
                    sha256: sha256.finalize().to_vec(),
                },
            );
        } else {
            metadata = Some(meta);
        }
    }
    let metadata = metadata.ok_or_else(invalid)?;
    let changes: Vec<(String, Option<String>)> =
        serde_json::from_slice(&metadata).map_err(|_| invalid())?;
    if changes.len() > 25 {
        return Err(invalid());
    }
    let mut result = Vec::new();
    let mut logical = BTreeSet::new();
    for (position, (real, key)) in changes.into_iter().enumerate() {
        name(&real)?;
        if !logical.insert(real.clone()) {
            return Err(invalid());
        }
        let member = match key {
            Some(key) => {
                if key != position.to_string() {
                    return Err(invalid());
                }
                Some(members.remove(&key).ok_or_else(invalid)?)
            }
            None => None,
        };
        result.push((real, member));
    }
    if !members.is_empty() {
        return Err(invalid());
    }
    Ok(result)
}
#[derive(Clone)]
struct Content {
    blob: String,
    size: u64,
    sha1: String,
    sha256: Vec<u8>,
}
fn content(c: &Connection, id: &str, name: &str) -> Result<Option<Content>> {
    let stored=c.query_row("SELECT b.blob,b.size,b.sha1,b.sha256 FROM media_names n JOIN media_blobs b ON n.account=b.account AND n.blob=b.blob WHERE n.account=?1 AND n.name=?2",params![id,name],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?,r.get::<_,Vec<u8>>(3)?))).optional()?;
    stored
        .map(|(blob, size, sha1, sha256)| {
            let size = u64::try_from(size).map_err(|_| Error::new("storage_unavailable"))?;
            Ok(Content {
                blob,
                size,
                sha1,
                sha256,
            })
        })
        .transpose()
}
fn cursor(c: &Connection, id: &str) -> Result<i32> {
    Ok(
        c.query_row("SELECT media_usn FROM accounts WHERE id=?1", [id], |r| {
            r.get(0)
        })?,
    )
}
fn verify(value: &Content) -> Result<File> {
    let mut f = File::open(&value.blob)?;
    let mut h = Sha256::new();
    let mut s = Sha1::new();
    let mut block = [0; 65536];
    let mut size = 0;
    loop {
        let n = f.read(&mut block)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > value.size {
            return Err(Error::new("storage_unavailable"));
        }
        h.update(&block[..n]);
        s.update(&block[..n]);
    }
    if size != value.size
        || h.finalize().as_slice() != value.sha256
        || hex(&s.finalize()) != value.sha1
    {
        return Err(Error::new("storage_unavailable"));
    }
    f.seek(SeekFrom::Start(0))?;
    Ok(f)
}
fn equal(a: &Content, b: &Member<File>) -> Result<bool> {
    let mut x = verify(a)?;
    if a.size != b.size || a.sha256 != b.sha256 {
        return Ok(false);
    }
    let mut y = b.sink.clone();
    y.seek(SeekFrom::Start(0))?;
    let mut p = [0; 65536];
    let mut q = [0; 65536];
    loop {
        let n = x.read(&mut p)?;
        y.read_exact(&mut q[..n])?;
        if p[..n] != q[..n] {
            return Ok(false);
        }
        if n == 0 {
            return Ok(true);
        }
    }
}
pub(crate) fn upload(c: &Connection, a: &Authority, mut archive: File) -> Result<Vec<u8>> {
    crate::authority::recheck(c, a)?;
    crate::data::snapshot(c, a, crate::files::now())?;
    let changes = parse(&mut archive, crate::MEDIA_LIMIT, || File::create("blob"))?;
    let processed = changes.len();
    let original_usn = cursor(c, &a.id)?;
    let mut usn = original_usn;
    usn.checked_add(processed as i32)
        .ok_or(Error::new("storage_unavailable"))?;
    for (name, next) in changes {
        let prior = content(c, &a.id, &name)?;
        let changed = match (&prior, &next) {
            (None, None) => false,
            (Some(a), Some(b)) => !equal(a, b)?,
            _ => true,
        };
        if !changed {
            if let Some(member) = next {
                member.sink.retire()?;
            }
            continue;
        }
        usn += 1;
        if let Some(member) = &next {
            crate::web::register_file(c, &a.id, &member.sink.name)?;
            member.sink.publish()?;
            c.execute(
                "INSERT INTO media_blobs VALUES(?1,?2,?3,?4,?5)",
                params![
                    a.id,
                    member.sink.name,
                    member.size,
                    member.sha1,
                    member.sha256
                ],
            )?;
        }
        c.execute("INSERT INTO media_names VALUES(?1,?2,?3,?4) ON CONFLICT(account,name) DO UPDATE SET usn=excluded.usn,blob=excluded.blob",params![a.id,name,usn,next.as_ref().map(|v|v.sink.name.as_str())])?;
        if let Some(prior) = prior {
            // Every inserted blob is random and name-local; downloads copy into
            // private response files before yielding, so retirement cannot race.
            retire_unreferenced(c, &a.id, &prior.blob)?;
        }
    }
    admission(c, &a.id)?;
    if c.execute("UPDATE accounts SET media_usn=?1 WHERE id=?2 AND generation=?3 AND epoch=?4 AND current=?5 AND revision=?6 AND media_usn=?7",params![usn,a.id,a.generation,a.epoch,a.current,a.revision,original_usn])?!=1 {return Err(Error::new("stale_authority"));}
    envelope(&(processed, usn))
}
fn envelope(v: &impl serde::Serialize) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&serde_json::json!({"data":v,"err":""}))?)
}
#[derive(Deserialize)]
struct Begin {
    v: String,
}
#[derive(Deserialize)]
struct Changes {
    #[serde(rename = "lastUsn")]
    last: i32,
}
#[derive(Deserialize)]
struct Sanity {
    local: u32,
}
#[derive(Deserialize)]
struct Files {
    files: Vec<String>,
}
pub(crate) enum Output {
    Json(Vec<u8>),
    Zip(File),
}
pub(crate) fn small(c: &Connection, a: &Authority, route: &str, bytes: &[u8]) -> Result<Output> {
    let out = match route {
        "begin" => {
            let _: Begin = crate::codec::json(bytes)?;
            envelope(&serde_json::json!({"usn":cursor(c,&a.id)?,"sk":""}))?
        }
        "mediaChanges" => {
            let r: Changes = crate::codec::json(bytes)?;
            if r.last < 0 {
                return Err(invalid());
            }
            let mut q=c.prepare("SELECT n.name,n.usn,coalesce(b.sha1,'') FROM media_names n LEFT JOIN media_blobs b ON n.account=b.account AND n.blob=b.blob WHERE n.account=?1 AND n.usn>?2 ORDER BY n.usn LIMIT 1000")?;
            let rows = q
                .query_map(params![a.id, r.last], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i32>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            envelope(&rows)?
        }
        "mediaSanity" => {
            let r: Sanity = crate::codec::json(bytes)?;
            let count: u32 = c.query_row(
                "SELECT count(*) FROM media_names WHERE account=?1 AND blob IS NOT NULL",
                [&a.id],
                |r| r.get(0),
            )?;
            envelope(&if r.local == count {
                "OK"
            } else {
                "mediaSanity"
            })?
        }
        "downloadFiles" => {
            let r: Files = crate::codec::json(bytes)?;
            if r.files.len() > 25 {
                return Err(invalid());
            }
            let mut selected = Vec::new();
            for n in r.files {
                name(&n)?;
                selected.push((
                    n.clone(),
                    content(c, &a.id, &n)?.ok_or(Error::new("missing_media"))?,
                ));
            }
            let mut output = File::create("response")?;
            let mut archive = zip::ZipWriter::new(&mut output);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            let mut meta = BTreeMap::new();
            let mut bytes = 0;
            for (position, (real, content)) in selected.into_iter().enumerate() {
                let mut file = verify(&content)?;
                let key = position.to_string();
                archive
                    .start_file(&key, options)
                    .map_err(|_| Error::new("storage_unavailable"))?;
                bytes += io::copy(&mut file, &mut archive)?;
                meta.insert(key, real);
                if bytes > 2_621_440 {
                    break;
                }
            }
            archive
                .start_file("_meta", options)
                .map_err(|_| Error::new("storage_unavailable"))?;
            archive.write_all(&serde_json::to_vec(&meta)?)?;
            archive
                .finish()
                .map_err(|_| Error::new("storage_unavailable"))?;
            output.seek(SeekFrom::Start(0))?;
            return Ok(Output::Zip(output));
        }
        _ => return Err(Error::new("route_not_found")),
    };
    Ok(Output::Json(out))
}

/// Backup retention and aliases both own the underlying blob.
pub(crate) fn retire_unreferenced(c: &Connection, account: &str, blob: &str) -> Result<()> {
    let live: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM media_names WHERE account=?1 AND blob=?2)",
        params![account, blob],
        |r| r.get(0),
    )?;
    if !live && !crate::data::retained_blob(c, account, blob)? {
        File::open(blob)?.retire()?;
        c.execute(
            "DELETE FROM media_blobs WHERE account=?1 AND blob=?2",
            params![account, blob],
        )?;
    }
    Ok(())
}
pub(crate) fn admission(c: &Connection, account: &str) -> Result<()> {
    let (names,bytes):(i64,i64)=c.query_row("SELECT count(*),coalesce(sum(b.size),0) FROM media_names n JOIN media_blobs b ON b.account=n.account AND b.blob=n.blob WHERE n.account=?1",[account],|r|Ok((r.get(0)?,r.get(1)?)))?;
    if names > 8192 || bytes > 128 * 1024 * 1024 {
        return Err(Error::new("request_too_large"));
    }
    Ok(())
}
