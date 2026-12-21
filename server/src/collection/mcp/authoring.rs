// SPDX-License-Identifier: MIT
//! M12/M13 incremental authoring. The caller owns the transaction, frozen-plan
//! baseline, authority rechecks, receipt and rollback. Never call outside it.
use super::{Backend, Context, WriteRuntime, input, read, write, invalid, unsupported, too_large, sql_error};
use crate::{Error, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, Map, json};
use meguri_model::proto::ProtoBlob;
#[cfg(test)] use meguri_model::proto::BlobMessage;

#[path = "authoring/note_types.rs"] mod note_types;
#[path = "authoring/options.rs"] mod options;
#[path = "authoring/syntax.rs"] mod syntax;
#[cfg(test)] #[path = "authoring/tests.rs"] mod tests;

const MAX_TARGETS: usize = 200;
const MAX_TEXT: usize = 64 * 1024;
const MAX_ANALYSIS: usize = 2_000_000;
type Object = Map<String, Value>;
struct Stamp { now: i64, usn: i32 }
impl Stamp { fn seconds(&self) -> i64 { self.now.div_euclid(1000) } }

pub(super) fn descriptors() -> Vec<(&'static str, &'static str, Value)> {
    let mut list = note_types::descriptors();
    list.extend(options::descriptors());
    list
}

pub(super) fn execute(backend: &Backend, c: &Connection, ctx: &Context, name: &str,
    args: &Value, runtime: &impl WriteRuntime) -> Result<Value> {
    if !matches!(name,"create_note_type"|"update_note_type"|"update_deck_options"|"manage_presets"|"update_scheduling_preferences") { return Err(Error::new("unknown_tool")); }
    if c.is_autocommit() { return Err(invalid()); }
    if super::size(args)? > super::MAX_REQUEST_BYTES { return Err(invalid()); }
    no_null(args)?;
    let now = runtime.now_millis()?;
    let stamps = write::Stamps::read(c, now)?;
    let append_stamp = if name=="update_note_type" && args.get("append_fields").is_some()
        && args.get("full_sync_ok").and_then(Value::as_bool)==Some(true) {
        let (modified,schema,last_sync):(i64,i64,i64)=c.query_row(
            "SELECT mod,scm,ls FROM col WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(sql_error)?;
        Some(modified.max(schema).max(last_sync).checked_add(1).ok_or_else(unsupported)?.max(now))
    } else { None };
    let stamp = Stamp { now, usn: stamps.usn };
    let value = match name {
        "create_note_type" | "update_note_type" => note_types::execute(backend,c,ctx,name,args,runtime,&stamp)?,
        "update_deck_options" | "manage_presets" | "update_scheduling_preferences" => options::execute(backend,c,ctx,name,args,&stamp)?,
        _ => return Err(Error::new("unknown_tool")),
    };
    Backend::result_json(&value)?;
    if value["changed"].as_u64().ok_or_else(unsupported)? != 0 {
        stamps.save(c)?;
        if value["requires_full_sync"].as_bool()==Some(true) {
            let next=append_stamp.ok_or_else(unsupported)?;
            c.execute("UPDATE col SET mod=?1,scm=?1 WHERE id=1",[next]).map_err(sql_error)?;
        }
    }
    Ok(value)
}

fn no_null(v: &Value) -> Result<()> {
    match v {
        Value::Null => return Err(invalid()),
        Value::Object(m) => for v in m.values() { no_null(v)?; },
        Value::Array(a) => for v in a { no_null(v)?; },
        _ => (),
    }
    Ok(())
}
fn object<'a>(v: &'a Value, allowed: &[&str]) -> Result<&'a Object> {
    let m = v.as_object().ok_or_else(invalid)?;
    if m.keys().any(|k| !allowed.contains(&k.as_str())) { return Err(invalid()); }
    Ok(m)
}
fn required<'a>(m: &'a Object, key: &str) -> Result<&'a Value> { m.get(key).ok_or_else(invalid) }
fn text(v: &Value, cap: usize) -> Result<&str> {
    let s = v.as_str().ok_or_else(invalid)?;
    if s.len()>cap || s.contains('\0') { return Err(invalid()); }
    Ok(s)
}
fn name_text(v: &Value) -> Result<&str> {
    let s = text(v,1024)?;
    if s.is_empty() { return Err(invalid()); } Ok(s)
}
fn id(v: &Value) -> Result<i64> {
    input::id(v.as_str().ok_or_else(invalid)?)
}
fn uint(v: &Value, lo: u64, hi: u64) -> Result<u64> {
    let n=v.as_u64().ok_or_else(invalid)?;
    if n<lo || n>hi { return Err(invalid()); } Ok(n)
}
fn boolean(v: &Value) -> Result<bool> { v.as_bool().ok_or_else(invalid) }
fn float(v: &Value, lo: f64, hi: f64) -> Result<f32> {
    let n=v.as_f64().ok_or_else(invalid)?;
    if !n.is_finite() || n<lo || n>hi { return Err(invalid()); } Ok(n as f32)
}
fn array(v: &Value, cap: usize) -> Result<&[Value]> {
    let a=v.as_array().ok_or_else(invalid)?;
    if a.is_empty() || a.len()>cap { return Err(invalid()); } Ok(a)
}
fn ids(v: &Value) -> Result<Vec<i64>> {
    let mut seen=std::collections::BTreeSet::new();
    array(v,MAX_TARGETS)?.iter().map(|v| {
        let n=id(v)?; if !seen.insert(n) { return Err(invalid()); } Ok(n)
    }).collect()
}
fn schema(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}
fn id_schema() -> Value { json!({"type":"string","pattern":"^[1-9][0-9]{0,18}$","maxLength":19}) }
fn string_schema(cap: usize) -> Value { json!({"type":"string","maxLength":cap}) }
fn integer_schema(lo: u64, hi: u64) -> Value { json!({"type":"integer","minimum":lo,"maximum":hi}) }
fn bool_schema() -> Value { json!({"type":"boolean"}) }
fn list_schema(items: Value, cap: usize) -> Value { json!({"type":"array","items":items,"minItems":1,"maxItems":cap}) }
fn outcome(changed: usize, unchanged: usize, affected: Value, counts: Value, readback: Value) -> Value {
    json!({"changed":changed,"unchanged":unchanged,"affected":affected,"counts":counts,
        "losses":{"notes":0,"cards":0,"field_values":0,"scheduling":0},
        "requires_full_sync":false,"readback":readback})
}
fn exists(c: &Connection, table: &str, id: i64) -> Result<()> {
    if c.query_row(&format!("SELECT id FROM {table} WHERE id=?1"),[id],|r|r.get::<_,i64>(0))
        .optional().map_err(sql_error)?.is_none() { return Err(Error::new("not_found")); } Ok(())
}
#[cfg(test)]
fn blob<M: BlobMessage>(bytes: &[u8]) -> Result<ProtoBlob<M>> { ProtoBlob::decode(bytes).map_err(|_|unsupported()) }

// Only scalar domain keys are written here; unrelated JSON is never decoded or
// reserialized. C3's BLOB requirement and C4's same-value rule matter for no-ops.
fn config(c: &Connection, key: &str) -> Result<Option<Value>> {
    let value: Option<(bool, Option<Vec<u8>>)> = c.query_row(
        "SELECT typeof(val)='blob' AND octet_length(val)>1024, CASE WHEN typeof(val)='blob' AND octet_length(val)<=1024 THEN val END FROM config WHERE key=?1",
        [key],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(sql_error)?;
    let Some((oversized,bytes))=value else { return Ok(None); };
    // Admission bounds must refuse, never impersonate a missing domain value.
    if oversized { return Err(too_large()); }
    Ok(bytes.and_then(|b|serde_json::from_slice(&b).ok()))
}
fn set_config(c: &Connection, key: &str, value: &Value, stamp: &Stamp) -> Result<bool> {
    // R1 reads an existing config USN even for a same-value set. Every i64 is
    // valid (the domain wraps to i32), but other SQLite classes must refuse.
    let _usn: Option<i64>=c.query_row("SELECT usn FROM config WHERE key=?1",
        [key],|r|r.get(0)).optional().map_err(sql_error)?;
    if config(c,key)?.as_ref()==Some(value) { return Ok(false); }
    let bytes=serde_json::to_vec(value).map_err(|_|unsupported())?;
    c.execute("INSERT INTO config(key,usn,mtime_secs,val) VALUES(?1,?2,?3,?4) ON CONFLICT(key) DO UPDATE SET usn=excluded.usn,mtime_secs=excluded.mtime_secs,val=excluded.val",
        params![key,stamp.usn,stamp.seconds(),bytes]).map_err(sql_error)?;
    Ok(true)
}

// Revisions frame raw record components without expanding BLOBs into JSON.
struct RecordHash(sha2::Sha256);
impl RecordHash {
    fn new(entity: &[u8]) -> Self {
        use sha2::Digest;
        let mut hash=Self(sha2::Sha256::new());
        hash.part(b"mcp-authoring-v1");hash.part(entity);hash
    }
    fn part(&mut self, bytes: &[u8]) {
        use sha2::Digest;
        self.0.update((bytes.len() as u64).to_le_bytes());self.0.update(bytes);
    }
    fn finish(self,b: &Backend,ctx: &Context) -> Result<String> {
        use sha2::Digest;
        b.revision(ctx,&self.0.finalize().into())
    }
}

fn require_binary_index(c: &Connection,index: &str,column: &str) -> Result<()> {
    let good:bool=c.query_row("SELECT count(*)=1 FROM pragma_index_xinfo(?1) WHERE key=1 AND seqno=0 AND name=?2 AND coll='BINARY'",
        params![index,column],|r|r.get(0)).map_err(sql_error)?;
    if !good { return Err(unsupported()); } Ok(())
}

#[cfg(test)]
mod id_tests {
    use super::*;

    #[test]
    fn generated_id_vectors_keep_strict_string_and_canonical_positive_validation() {
        for n in [1,9_007_199_254_740_993,i64::MAX] {
            let value=n.to_string();
            assert_eq!(id(&json!(value)).unwrap(),n);
            for malformed in [format!("0{value}"),format!("+{value}"),format!("-{value}"),
                format!(" {value}"),format!("{value}\0"),format!("{value} ")] {
                assert_eq!(id(&json!(malformed)).unwrap_err().code,"invalid_input");
            }
        }
        for value in [json!(null),json!(true),json!(1),json!(1.0),json!([]),json!({}),
            json!(""),json!("0"),json!("00"),json!("１"),json!("1e3"),json!("1.0"),
            json!("9223372036854775808"),json!("99999999999999999999")] {
            assert_eq!(id(&value).unwrap_err().code,"invalid_input");
        }
        assert_eq!(ids(&json!(["1","1"])).unwrap_err().code,"invalid_input");
    }
}
